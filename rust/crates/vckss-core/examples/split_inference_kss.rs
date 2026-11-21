// SPDX-License-Identifier: MIT

//! Split-sample variance with KSS's archived Table IV prediction weights (private data).
//!
//! Reads a two-period CS_Leave file and a KSS export directory (`weights.tsv`, `movers.tsv`,
//! `pairs.tsv` and `kss_pieces.json`, keyed by original worker id; see kss_export.py), builds
//! the differenced design as `fevc_split` does (fixed full-sample year offset), maps KSS's
//! weights onto the movers, and evaluates the split variance estimate with exact leave-out
//! ratios, exact C entries and the exact bulk. Prints aggregates only.
//!
//!   observed: parity with KSS's archived run on the observed outcome (prediction weights,
//!             outcomes, C on KSS's pair records, the pair frame, every variance piece, the
//!             negative-variance replacement, and the Hutchinson trace's sampling SD) and the
//!             treatments below on the observed outcome.
//!   draws:    the treatments on each listed outcome file (same design; one JSON line each).
//!
//! Treatments: our fast / full short paths and KSS's archived weights, each with the
//! published pair rule; KSS's weights with Pat's mixed rule. Each reports the raw estimate
//! and KSS's replacement (first piece, then 4 sum (Cy)^2 (y - mean)^2).
//!
//! split_inference_kss CS_FILE KSS_DIR THREADS observed
//! split_inference_kss CS_FILE KSS_DIR THREADS draws TAG=FILE ...

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader};
use std::time::Instant;

use rayon::prelude::*;
use vckss_core::split_inference::driver::leave_one_out_set;
use vckss_core::split_inference::{
    exact_pair_forms, exact_ratios, split_paths, split_paths_fast, BulkMode, KernelContext,
    LaplacianSolver, MoverGraph, PairRule, PlanOptions, SketchOptions, SplitPaths, SplitPlan,
    SplitResult, Target,
};

type Workers = BTreeMap<i64, [Option<(i64, f64)>; 2]>;

fn read_cs(path: &str) -> Workers {
    let mut workers: Workers = BTreeMap::new();
    for l in BufReader::new(std::fs::File::open(path).unwrap()).lines() {
        let l = l.unwrap();
        let f: Vec<&str> = l.split('\t').collect();
        assert_eq!(f.len(), 8, "CS layout");
        let id: i64 = f[0].trim().parse::<f64>().unwrap() as i64;
        let firm = f[1].trim().parse::<f64>().unwrap() as i64;
        let y: f64 = f[2].trim().parse().unwrap();
        let slot = match f[7].trim().parse::<f64>().unwrap() as i64 {
            1999 => 0,
            2001 => 1,
            _ => panic!("year"),
        };
        let e = workers.entry(id).or_insert([None, None]);
        assert!(e[slot].is_none(), "duplicate worker-year");
        e[slot] = Some((firm, y));
    }
    workers
}

fn tsv(path: &str) -> Vec<Vec<String>> {
    BufReader::new(std::fs::File::open(path).unwrap())
        .lines()
        .map(|l| l.unwrap().split('\t').map(str::to_owned).collect())
        .collect()
}

/// Mover outcomes net of the fixed full-sample year offset, the movers' and stayers' raw
/// changes, and the offset (Frisch-Waugh over all retained workers).
struct Outcome {
    y: Vec<f64>,
    offset: f64,
    grand_mean: f64,
}

struct Design {
    ids: Vec<i64>, // worker id of each retained mover, in row order
    firms: Vec<(i64, i64)>,
    stayer_ids: Vec<i64>,
    tail: Vec<u32>,
    head: Vec<u32>,
    mass: Vec<f64>,
    nf: usize,
}

fn design(workers: &Workers) -> Design {
    let mut firm_ids: Vec<i64> = workers
        .values()
        .flat_map(|w| [w[0].unwrap().0, w[1].unwrap().0])
        .collect();
    firm_ids.sort_unstable();
    firm_ids.dedup();
    let fidx = |f: i64| firm_ids.binary_search(&f).unwrap() as u32;
    let (mut t, mut h, mut ids, mut sfirm) = (vec![], vec![], vec![], vec![]);
    let mut sids = vec![];
    for (&id, w) in workers {
        let (a, b) = (w[0].unwrap().0, w[1].unwrap().0);
        if a == b {
            sfirm.push(fidx(a));
            sids.push(id);
        } else {
            t.push(fidx(a));
            h.push(fidx(b));
            ids.push(id);
        }
    }
    let (keep, map, nf) = leave_one_out_set(firm_ids.len(), &t, &h);
    let pick = |v: &Vec<u32>| -> Vec<u32> {
        v.iter()
            .zip(&keep)
            .filter(|p| *p.1)
            .map(|p| map[*p.0 as usize])
            .collect()
    };
    let (tail, head) = (pick(&t), pick(&h));
    let ids: Vec<i64> = ids
        .iter()
        .zip(&keep)
        .filter(|p| *p.1)
        .map(|p| *p.0)
        .collect();
    let firms = ids
        .iter()
        .map(|id| {
            let w = workers[id];
            (w[0].unwrap().0, w[1].unwrap().0)
        })
        .collect();
    let mut mass = vec![0.0; nf];
    for (&a, &b) in tail.iter().zip(&head) {
        mass[a as usize] += 1.0;
        mass[b as usize] += 1.0;
    }
    let mut stayer_ids = vec![];
    for (&f, &id) in sfirm.iter().zip(&sids) {
        if map[f as usize] != u32::MAX {
            mass[map[f as usize] as usize] += 2.0;
            stayer_ids.push(id);
        }
    }
    Design {
        ids,
        firms,
        stayer_ids,
        tail,
        head,
        mass,
        nf,
    }
}

fn outcome(workers: &Workers, d: &Design, ctx: &KernelContext<'_>) -> Outcome {
    let dy: Vec<f64> = d
        .ids
        .iter()
        .map(|id| {
            let w = workers[id];
            w[1].unwrap().1 - w[0].unwrap().1
        })
        .collect();
    // Stayers at firms retained in the leave-out set.
    let stayer_dy: Vec<f64> = d
        .stayer_ids
        .iter()
        .map(|id| {
            let w = workers[id];
            w[1].unwrap().1 - w[0].unwrap().1
        })
        .collect();
    let mut ws = ctx.solver.workspace();
    let (p1, _) = ctx.apply_p(&vec![1.0; dy.len()], &mut ws).unwrap();
    let (pdy, _) = ctx.apply_p(&dy, &mut ws).unwrap();
    let s = |v: &[f64]| v.iter().sum::<f64>();
    let n_all = (dy.len() + stayer_dy.len()) as f64;
    let offset = (s(&dy) + s(&stayer_dy) - s(&pdy)) / (n_all - s(&p1));
    let y: Vec<f64> = dy.iter().map(|v| v - offset).collect();
    let grand_mean = (s(&y) + s(&stayer_dy) - offset * stayer_dy.len() as f64) / n_all;
    Outcome {
        y,
        offset,
        grand_mean,
    }
}

/// KSS's replacement: the first piece when the estimate is negative, then the centered
/// one-application comparator 4 sum (Cy)^2 (y - mean)^2.
fn fallback(r: &SplitResult, y: &[f64], center: f64) -> (f64, u8) {
    if r.variance >= 0.0 {
        (r.variance, 0)
    } else if r.first >= 0.0 {
        (r.first, 1)
    } else {
        let v = 4.0
            * r.cy
                .iter()
                .zip(y)
                .map(|(c, x)| c * c * (x - center).powi(2))
                .sum::<f64>();
        (v, 2)
    }
}

fn result_json(r: &SplitResult, y: &[f64], center: f64) -> String {
    let (vf, code) = fallback(r, y, center);
    format!(
        "\"theta\":{:.12e},\"V_raw\":{:.10e},\"V_fallback\":{vf:.10e},\"fallback\":{code},\"first\":{:.10e},\"bulk\":{:.10e},\"h_term\":{:.10e},\"addback\":{:.10e},\"exc_pairs\":{},\"cases\":{:?},\"seconds\":{:.2}",
        r.theta, r.variance, r.first, r.bulk, r.h_term, r.addback, r.exceptional_pairs, r.case_counts, r.timings.total
    )
}

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    let (cs, kss, threads, mode) = (
        &argv[1],
        &argv[2],
        argv[3].parse::<usize>().unwrap(),
        argv[4].as_str(),
    );
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build_global()
        .unwrap();
    let t_load = Instant::now();
    let workers = read_cs(cs);
    let d = design(&workers);
    let n = d.ids.len();
    let row_of: HashMap<i64, u32> = d
        .ids
        .iter()
        .enumerate()
        .map(|(r, &id)| (id, r as u32))
        .collect();
    let solver = LaplacianSolver::new(d.nf, &d.tail, &d.head, 1e-10).unwrap();
    let target = Target::firm_variance(d.mass.clone()).unwrap();
    let ctx = KernelContext {
        tail: &d.tail,
        head: &d.head,
        solver: &solver,
        target: &target,
    };
    let graph = MoverGraph::new(d.nf, d.tail.clone(), d.head.clone()).unwrap();

    // KSS weights onto our mover rows (focal and contributing workers by original id).
    let mut rows: Vec<[Vec<(u32, f64)>; 2]> = vec![[vec![], vec![]]; n];
    let (mut unmapped, mut stayer_contrib) = (0_usize, 0_usize);
    for f in tsv(&format!("{kss}/weights.tsv")) {
        let (focal, slot, other): (i64, usize, i64) = (
            f[0].parse().unwrap(),
            f[1].parse().unwrap(),
            f[2].parse().unwrap(),
        );
        let w: f64 = f[3].parse().unwrap();
        match (row_of.get(&focal), row_of.get(&other)) {
            (Some(&i), Some(&e)) => rows[i as usize][slot - 1].push((e, w)),
            (Some(_), None) => stayer_contrib += 1,
            _ => unmapped += 1,
        }
    }
    let kss_movers = tsv(&format!("{kss}/movers.tsv"));
    let mut kss_y = vec![f64::NAN; n];
    let mut kss_no2 = vec![false; n];
    let mut kss_vec = vec![f64::NAN; n];
    let mut firm_mismatch = 0_usize;
    for f in &kss_movers {
        let id: i64 = f[0].parse().unwrap();
        let r = row_of[&id] as usize;
        kss_y[r] = f[1].parse().unwrap();
        kss_no2[r] = f[2] == "1";
        kss_vec[r] = f[3].parse().unwrap();
    }
    let _ = &d.firms;
    let no2_ours: usize = rows.iter().filter(|r| r[1].is_empty()).count();
    let no2_mismatch = rows
        .iter()
        .zip(&kss_no2)
        .filter(|(r, &k)| r[1].is_empty() != k)
        .count();
    firm_mismatch += kss_movers.len().abs_diff(n);
    let kss_paths = SplitPaths::from_weighted_rows(rows.clone(), n).unwrap();
    // Telescoping residual of each weighted prediction and own/overlap violations.
    let mut max_resid = 0.0_f64;
    let mut violations = 0_usize;
    let mut net = vec![0.0_f64; d.nf];
    for i in 0..n {
        let mut seen = std::collections::HashSet::new();
        for s in 0..2 {
            if rows[i][s].is_empty() {
                continue;
            }
            for &(e, w) in &rows[i][s] {
                if e as usize == i || !seen.insert(e) {
                    violations += 1;
                }
                net[d.head[e as usize] as usize] += w;
                net[d.tail[e as usize] as usize] -= w;
            }
            net[d.head[i] as usize] -= 1.0;
            net[d.tail[i] as usize] += 1.0;
            let mut touched: Vec<usize> = rows[i][s]
                .iter()
                .flat_map(|&(e, _)| [d.head[e as usize] as usize, d.tail[e as usize] as usize])
                .collect();
            touched.extend([d.head[i] as usize, d.tail[i] as usize]);
            for v in touched {
                max_resid = max_resid.max(net[v].abs());
                net[v] = 0.0;
            }
        }
    }
    let load_seconds = t_load.elapsed().as_secs_f64();
    let t0 = Instant::now();
    let dexact = exact_ratios(&ctx).unwrap();
    let ratio_seconds = t0.elapsed().as_secs_f64();
    let t0 = Instant::now();
    let fast = split_paths_fast(&graph).unwrap();
    let fast_seconds = t0.elapsed().as_secs_f64();
    let t0 = Instant::now();
    let full = split_paths(&graph).unwrap();
    let full_seconds = t0.elapsed().as_secs_f64();
    let obs = outcome(&workers, &d, &ctx);
    let center = obs.grand_mean;
    if mode == "folds" {
        // Design-only: with movers dealt at random into K folds, which movers have a
        // prediction from another fold (endpoints connected within that fold) and from their
        // own fold without themselves (not a bridge of the fold's graph)?
        for k in [2_usize, 3, 4] {
            for seed in 0..3_u64 {
                let fold: Vec<usize> = (0..n)
                    .map(|i| {
                        let mut z = (seed + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                            ^ (i as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                        ((z ^ (z >> 31)) % k as u64) as usize
                    })
                    .collect();
                let mut comp: Vec<Vec<u32>> = Vec::new();
                let mut own = vec![false; n];
                for h in 0..k {
                    let idx: Vec<usize> = (0..n).filter(|&i| fold[i] == h).collect();
                    let g = MoverGraph::new(
                        d.nf,
                        idx.iter().map(|&i| d.tail[i]).collect(),
                        idx.iter().map(|&i| d.head[i]).collect(),
                    )
                    .unwrap();
                    comp.push(g.components().0);
                    let sp = split_paths_fast(&g).unwrap();
                    for (j, &i) in idx.iter().enumerate() {
                        own[i] = !sp.path(0, j).0.is_empty();
                    }
                }
                let mut hist = vec![0_usize; k];
                let (mut two_others, mut two_total, mut one_total, mut own_n) =
                    (0_usize, 0_usize, 0_usize, 0_usize);
                for i in 0..n {
                    let (t, h) = (d.tail[i] as usize, d.head[i] as usize);
                    let others = (0..k)
                        .filter(|&f| f != fold[i] && comp[f][t] == comp[f][h])
                        .count();
                    hist[others] += 1;
                    own_n += own[i] as usize;
                    two_others += (others >= 2) as usize;
                    two_total += (others + own[i] as usize >= 2) as usize;
                    one_total += (others + own[i] as usize >= 1) as usize;
                }
                println!(
                    "{{\"config\":\"folds\",\"K\":{k},\"seed\":{seed},\"movers\":{n},\"other_fold_predictions_hist\":{hist:?},\"own_fold_share\":{:.4},\"two_from_other_folds_share\":{:.4},\"two_any_share\":{:.4},\"one_any_share\":{:.4}}}",
                    own_n as f64 / n as f64, two_others as f64 / n as f64, two_total as f64 / n as f64, one_total as f64 / n as f64
                );
            }
        }
        return;
    }
    if mode == "ceiling" {
        // Infeasible benchmarks on known-DGP draws: the true mean changes give the errors, so
        // "predictions" are perfect. B1 = 4 sum (Cy)^2 e^2 - 2 sum C^2 e_i^2 e_l^2 (unbiased);
        // B1y uses y e in the pair term; B0 also knows C mu. One-path first-term squares:
        // true sigma^2, (y - mean)^2, y^2 and the squared single-prediction residual.
        let mut mu = vec![f64::NAN; n];
        let mut sg = vec![f64::NAN; n];
        for f in tsv(&argv[5]) {
            let id = f[0].trim().parse::<f64>().unwrap() as i64;
            if let Some(&r) = row_of.get(&id) {
                mu[r as usize] = f[3].trim().parse().unwrap();
                sg[r as usize] = f[4].trim().parse().unwrap();
            }
        }
        assert!(
            mu.iter().chain(&sg).all(|v| v.is_finite()),
            "DGP rows missing"
        );
        let mut ws = ctx.solver.workspace();
        let cmu = ctx.apply_c(&mu, &dexact, &mut ws, None).unwrap();
        let q_kss: Vec<usize> = (0..n).filter(|&i| rows[i][1].is_empty()).collect();
        let q_fast: Vec<usize> = (0..n).filter(|&i| fast.path(1, i).0.is_empty()).collect();
        let pred1 = |p: &SplitPaths, i: usize, y: &[f64]| -> f64 {
            p.path(0, i)
                .0
                .iter()
                .zip(p.weights_of(0, i))
                .map(|(&e, &w)| w * y[e as usize])
                .sum()
        };
        let mut draws = Vec::new();
        let mut weights: Vec<(Vec<f64>, Vec<f64>)> = Vec::new();
        for spec in &argv[6..] {
            let (tag, file) = spec.split_once('=').unwrap();
            let w = read_cs(file);
            let o = outcome(&w, &d, &ctx);
            let eps: Vec<f64> = (0..n).map(|i| o.y[i] + o.offset - mu[i]).collect();
            let cy = ctx.apply_c(&o.y, &dexact, &mut ws, None).unwrap();
            let e2: Vec<f64> = eps.iter().map(|e| e * e).collect();
            let ye: Vec<f64> = (0..n).map(|i| o.y[i] * eps[i]).collect();
            weights.push((e2.clone(), e2));
            weights.push((ye.clone(), ye));
            draws.push((tag.to_owned(), o, eps, cy));
        }
        let (_, forms) = exact_pair_forms(&ctx, &dexact, &draws[0].1.y, &weights).unwrap();
        for (k, (tag, o, eps, cy)) in draws.iter().enumerate() {
            let y = &o.y;
            let theta: f64 = (0..n).map(|i| y[i] * cy[i]).sum();
            let first: f64 = (0..n).map(|i| 4.0 * cy[i] * cy[i] * eps[i] * eps[i]).sum();
            let lin: f64 = (0..n)
                .map(|i| 4.0 * cmu[i] * cmu[i] * eps[i] * eps[i])
                .sum();
            let (fee, fyy) = (forms[2 * k], forms[2 * k + 1]);
            let one = |q: &[usize], p: &SplitPaths| -> String {
                let (mut ssig, mut smean, mut szero, mut spred) = (0.0, 0.0, 0.0, 0.0);
                for &i in q {
                    let c = 4.0 * cy[i] * cy[i];
                    ssig += c * sg[i];
                    smean += c * (y[i] - o.grand_mean).powi(2);
                    szero += c * y[i] * y[i];
                    spred += c * (y[i] - pred1(p, i, y)).powi(2);
                }
                format!("{{\"n\":{},\"sigma\":{ssig:.8e},\"mean\":{smean:.8e},\"zero\":{szero:.8e},\"pred\":{spred:.8e}}}", q.len())
            };
            println!(
                "{{\"config\":\"ceiling\",\"outcome\":\"{tag}\",\"theta\":{theta:.12e},\"B0\":{:.10e},\"B1\":{:.10e},\"B1y\":{:.10e},\"first_e2\":{first:.10e},\"lin_oracle\":{lin:.10e},\"F_ee\":{fee:.10e},\"F_yy\":{fyy:.10e},\"one_path_kss\":{},\"one_path_fast\":{}}}",
                lin + 2.0 * fee, first - 2.0 * fee, first - 2.0 * fyy, one(&q_kss, &kss_paths), one(&q_fast, &fast)
            );
        }
        return;
    }
    let plan = |paths: &SplitPaths, rule: PairRule| -> (SplitPlan, f64) {
        let t0 = Instant::now();
        let mut p = SplitPlan::build_with_d(
            &ctx,
            paths,
            PlanOptions {
                rule,
                ..PlanOptions::default()
            },
            Some(&dexact),
        )
        .unwrap();
        // KSS's convention: the uncorrected (Cy)^2, centered squares at the mean of every
        // delta row and y^2 for a mover without a second prediction.
        p.own_term_correction = false;
        p.center = Some(center);
        p.missing_center = Some(0.0);
        (p, t0.elapsed().as_secs_f64())
    };
    let t_plans = Instant::now();
    let configs: Vec<(&str, &SplitPaths, PairRule)> = vec![
        ("fast_published", &fast, PairRule::Published),
        ("full_published", &full, PairRule::Published),
        ("kss_published", &kss_paths, PairRule::Published),
        ("kss_mixed", &kss_paths, PairRule::Mixed),
    ];
    let plans: Vec<(&str, &SplitPaths, SplitPlan, f64)> = configs
        .iter()
        .map(|&(l, p, r)| {
            let (pl, s) = plan(p, r);
            (l, p, pl, s)
        })
        .collect();
    let plan_seconds = t_plans.elapsed().as_secs_f64();
    let support = |p: &SplitPaths, s: usize| -> f64 {
        (0..n).map(|i| p.path(s, i).0.len()).sum::<usize>() as f64 / n as f64
    };
    println!(
        "{{\"config\":\"design\",\"movers\":{n},\"firms\":{},\"stayers\":{},\"year_offset\":{:.12e},\"grand_mean\":{:.12e},\"kss_movers\":{},\"unmapped_weights\":{unmapped},\"stayer_contributors\":{stayer_contrib},\"movers_mismatch\":{firm_mismatch},\"no_second_ours\":{no2_ours},\"no_second_mismatch\":{no2_mismatch},\"weight_resid_max\":{max_resid:.3e},\"weight_violations\":{violations},\"support_kss\":[{:.3},{:.3}],\"support_fast\":[{:.3},{:.3}],\"support_full\":[{:.3},{:.3}],\"no_second_fast\":{},\"no_second_full\":{},\"seconds\":{{\"load_map\":{load_seconds:.2},\"exact_ratios\":{ratio_seconds:.2},\"fast_search\":{fast_seconds:.2},\"full_search\":{full_seconds:.2},\"plans\":{plan_seconds:.2},\"plan_each\":[{}]}}}}",
        d.nf, d.stayer_ids.len(), obs.offset, obs.grand_mean, kss_movers.len(),
        support(&kss_paths, 0), support(&kss_paths, 1), support(&fast, 0), support(&fast, 1), support(&full, 0), support(&full, 1),
        (0..n).filter(|&i| fast.path(1, i).0.is_empty()).count(), (0..n).filter(|&i| full.path(1, i).0.is_empty()).count(),
        plans.iter().map(|p| format!("{:.2}", p.3)).collect::<Vec<_>>().join(",")
    );

    if mode == "sketch" {
        // Projection route on KSS's archived weights (and the fast paths), observed outcome:
        // projected leave-out ratios and entry banks, signed-strata bulk; seeds 0..2.
        let y = &obs.y;
        for (label, paths) in [("kss", &kss_paths), ("fast", &fast)] {
            let mut exact = plan(paths, PairRule::Published).0;
            exact.own_term_correction = true;
            let ref_v = exact.evaluate(&ctx, paths, y, BulkMode::Exact).unwrap();
            for rule in [PairRule::Published, PairRule::Mixed] {
                for (kd, b) in [(200_usize, 16_usize), (1000, 64), (4000, 256)] {
                    for s in 0..3_u64 {
                        let t0 = Instant::now();
                        let sk = SketchOptions {
                            diagonal_probes: kd,
                            entry_probes: 0,
                            seed: 77 + s,
                            refine_sd: 0.0,
                        };
                        let mut p = SplitPlan::build_sketched(
                            &ctx,
                            paths,
                            PlanOptions {
                                rule,
                                ..PlanOptions::default()
                            },
                            sk,
                        )
                        .unwrap();
                        p.center = Some(center);
                        p.missing_center = Some(0.0);
                        let build = t0.elapsed().as_secs_f64();
                        let r = p
                            .evaluate(
                                &ctx,
                                paths,
                                y,
                                BulkMode::SignedStrata {
                                    draws: b,
                                    seed: 3000 + s,
                                },
                            )
                            .unwrap();
                        println!(
                            "{{\"config\":\"sketch_{label}\",\"rule\":\"{rule:?}\",\"kd\":{kd},\"draws\":{b},\"seed\":{s},\"V\":{:.10e},\"V_exact_published\":{:.10e},\"bulk_mcse\":{:.3e},\"theta\":{:.12e},\"build_seconds\":{build:.2},\"total_seconds\":{:.2}}}",
                            r.variance, ref_v.variance, r.bulk_mcse, r.theta, t0.elapsed().as_secs_f64()
                        );
                    }
                }
            }
        }
        return;
    }
    if mode == "observed" {
        let y = &obs.y;
        // KSS stores C NT, C~ NT^2 and its variance pieces times NT^2 (NT person-years).
        let nt = 2.0 * (n + d.stayer_ids.len()) as f64;
        let ydiff = y
            .iter()
            .zip(&kss_y)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        let mut ws = ctx.solver.workspace();
        let cy = ctx.apply_c(y, &dexact, &mut ws, None).unwrap();
        let vdiff = cy
            .iter()
            .zip(&kss_vec)
            .map(|(a, b)| (a * nt - b).abs())
            .fold(0.0, f64::max);
        let vmax = kss_vec.iter().map(|v| v.abs()).fold(0.0, f64::max);
        println!("{{\"config\":\"outcome_parity\",\"NT\":{nt},\"max_abs_y_minus_kss\":{ydiff:.3e},\"max_abs_cy_minus_kss_vec\":{vdiff:.3e},\"max_abs_kss_vec\":{vmax:.3e}}}");
        // Pair records: C_ij against ours and membership in our published frame.
        let kplan = &plans[2].2;
        let (pairs, cases, ctil) = kplan.frame();
        let index: HashMap<(u32, u32), usize> =
            pairs.iter().enumerate().map(|(k, &p)| (p, k)).collect();
        let recs: Vec<(u32, u32, f64, f64, i64)> = tsv(&format!("{kss}/pairs.tsv"))
            .into_iter()
            .map(|f| {
                (
                    row_of[&f[0].parse::<i64>().unwrap()],
                    row_of[&f[1].parse::<i64>().unwrap()],
                    f[2].parse().unwrap(),
                    f[3].parse().unwrap(),
                    f[5].parse().unwrap(),
                )
            })
            .collect();
        let mut by_i: BTreeMap<u32, Vec<(u32, f64)>> = BTreeMap::new();
        for &(i, j, c, _, _) in &recs {
            by_i.entry(i).or_default().push((j, c));
        }
        let cerr: Vec<(f64, f64)> = by_i
            .par_iter()
            .map_init(
                || ctx.solver.workspace(),
                |ws, (&i, list)| {
                    let row = ctx.row(i as usize, ws, None).unwrap();
                    list.iter().fold((0.0_f64, 0.0_f64), |acc, &(j, c)| {
                        let (b, m) = ctx.entries(&row, i as usize, j as usize);
                        let ours = nt * (b - 0.5 * m * (dexact[i as usize] + dexact[j as usize]));
                        (acc.0.max((ours - c).abs()), acc.1.max(c.abs()))
                    })
                },
            )
            .collect();
        let (cmax, cscale) = cerr
            .iter()
            .fold((0.0_f64, 0.0_f64), |a, b| (a.0.max(b.0), a.1.max(b.1)));
        let (mut in_frame, mut mag_err, mut mag_scale, mut sign_agree, mut out_mag) =
            (0_usize, 0.0_f64, 0.0_f64, 0_usize, 0.0_f64);
        let mut kss_keys = std::collections::HashSet::new();
        for &(i, j, _, mag, _) in &recs {
            let k = if i < j { (i, j) } else { (j, i) };
            kss_keys.insert(k);
            match index.get(&k) {
                Some(&idx) => {
                    in_frame += 1;
                    mag_err = mag_err.max((nt * nt * ctil[idx] - mag).abs());
                    mag_scale = mag_scale.max(mag.abs());
                    sign_agree += ((ctil[idx] < 0.0) == (mag < 0.0)) as usize;
                }
                None => out_mag += mag.abs(),
            }
        }
        let mut extra_cases = [0_usize; 7];
        for (k, p) in pairs.iter().enumerate() {
            if !kss_keys.contains(p) {
                extra_cases[cases[k].0 as usize] += 1;
                extra_cases[cases[k].1 as usize] += 1;
            }
        }
        let mut tags: BTreeMap<i64, usize> = BTreeMap::new();
        for r in &recs {
            *tags.entry(r.4).or_default() += 1;
        }
        println!(
            "{{\"config\":\"pair_parity\",\"kss_records\":{},\"kss_unordered\":{},\"in_our_frame\":{in_frame},\"our_frame_unordered\":{},\"our_extra_ordered_cases\":{extra_cases:?},\"max_abs_cij_err\":{cmax:.3e},\"max_abs_cij\":{cscale:.3e},\"max_abs_ctilde_err\":{mag_err:.3e},\"max_abs_ctilde\":{mag_scale:.3e},\"ctilde_sign_agree\":{sign_agree},\"abs_ctilde_outside_frame\":{out_mag:.3e},\"kss_tags\":{:?}}}",
            recs.len(), kss_keys.len(), pairs.len(), tags
        );
        // Products: ours per ordered pair against KSS's stored sigma_product, by KSS tag and
        // our case; fourth-piece contributions in our units.
        let prods: Vec<f64> = tsv(&format!("{kss}/pairs.tsv"))
            .into_iter()
            .map(|f| f[4].parse().unwrap())
            .collect();
        let mut cells: BTreeMap<(i64, u8), (usize, usize, f64, f64, f64, f64)> = BTreeMap::new();
        let ours: HashMap<(u32, u32), vckss_core::split_inference::OrderedProduct> = kplan
            .pair_products(&kss_paths, y)
            .into_iter()
            .map(|t| ((t.p, t.q), t))
            .collect();
        let a1: Vec<f64> = (0..n)
            .map(|i| {
                let p: f64 = kss_paths
                    .path(0, i)
                    .0
                    .iter()
                    .zip(kss_paths.weights_of(0, i))
                    .map(|(&e, &w)| w * y[e as usize])
                    .sum();
                y[i] * (y[i] - p)
            })
            .collect();
        for (&(i, j, _, mag, tag), &kp) in recs.iter().zip(&prods) {
            let t = ours[&(i, j)];
            let c = cells
                .entry((tag, t.case))
                .or_insert((0, 0, 0.0, 0.0, 0.0, 0.0));
            c.0 += 1;
            c.1 += ((kp - t.product).abs() > 1e-12 * (1.0 + kp.abs())) as usize;
            c.2 += 2.0 * mag * (kp - a1[i as usize] * a1[j as usize]) / (nt * nt);
            c.3 += 2.0 * t.ctilde * (t.product - t.default);
            c.4 = c.4.max((kp - t.product).abs());
            c.5 += 2.0 * mag * (kp - t.product) / (nt * nt);
        }
        let cell_json: Vec<String> = cells
            .iter()
            .map(|(&(tag, case), c)| {
                format!(
                    "{{\"kss_tag\":{tag},\"our_case\":{case},\"n\":{},\"n_product_differs\":{},\"kss_fourth\":{:.6e},\"our_2addback\":{:.6e},\"max_abs_product_diff\":{:.3e},\"fourth_from_product_diff\":{:.6e}}}",
                    c.0, c.1, c.2, c.3, c.4, c.5
                )
            })
            .collect();
        println!(
            "{{\"config\":\"product_parity\",\"cells\":[{}]}}",
            cell_json.join(",")
        );
        // Sampling SD of one Gaussian Hutchinson term x'C S C S x (S = diag(y(y - yhat1)) with
        // KSS's weights); KSS averages 1000 such terms and doubles the mean.
        let a: Vec<f64> = (0..n)
            .map(|i| {
                let p: f64 = kss_paths
                    .path(0, i)
                    .0
                    .iter()
                    .zip(kss_paths.weights_of(0, i))
                    .map(|(&e, &w)| w * y[e as usize])
                    .sum();
                y[i] * (y[i] - p)
            })
            .collect();
        let k = 200_u64;
        let q: Vec<f64> = (0..k)
            .into_par_iter()
            .map_init(
                || ctx.solver.workspace(),
                |ws, s| {
                    let mut st = 0x4855_5443_u64 ^ (s << 20);
                    let mut next = || {
                        st = st.wrapping_add(0x9E37_79B9_7F4A_7C15);
                        let mut z = st;
                        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
                            + 0.5 / (1u64 << 53) as f64
                    };
                    let x: Vec<f64> = (0..n)
                        .map(|_| {
                            let (u, w) = (next(), next());
                            (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * w).cos()
                        })
                        .collect();
                    let left = ctx.apply_c(&x, &dexact, ws, None).unwrap();
                    let sx: Vec<f64> = x.iter().zip(&a).map(|(u, v)| u * v).collect();
                    let right = ctx.apply_c(&sx, &dexact, ws, None).unwrap();
                    left.iter()
                        .zip(&a)
                        .zip(&right)
                        .map(|((l, s), r)| l * s * r)
                        .sum::<f64>()
                },
            )
            .collect();
        let qm = q.iter().sum::<f64>() / k as f64;
        let qsd = (q.iter().map(|v| (v - qm).powi(2)).sum::<f64>() / (k - 1) as f64).sqrt();
        println!(
            "{{\"config\":\"hutchinson\",\"terms\":{k},\"mean_term\":{qm:.10e},\"sd_term\":{qsd:.10e},\"sd_kss_second_piece\":{:.10e}}}",
            2.0 * qsd / 1000f64.sqrt()
        );
        for (label, paths, p, _) in &plans {
            let r = p.evaluate(&ctx, paths, y, BulkMode::Exact).unwrap();
            println!(
                "{{\"config\":\"{label}\",\"outcome\":\"observed\",{}}}",
                result_json(&r, y, center)
            );
        }
    } else {
        for spec in &argv[5..] {
            let (tag, file) = spec.split_once('=').unwrap();
            let w = read_cs(file);
            assert!(
                w.len() == workers.len()
                    && w.iter().zip(&workers).all(|(a, b)| a.0 == b.0
                        && a.1[0].unwrap().0 == b.1[0].unwrap().0
                        && a.1[1].unwrap().0 == b.1[1].unwrap().0),
                "draw design differs"
            );
            let o = outcome(&w, &d, &ctx);
            for (label, paths, p, _) in &plans {
                let mut p = p.clone();
                p.center = Some(o.grand_mean);
                let r = p.evaluate(&ctx, paths, &o.y, BulkMode::Exact).unwrap();
                println!(
                    "{{\"config\":\"{label}\",\"outcome\":\"{tag}\",\"year_offset\":{:.12e},{}}}",
                    o.offset,
                    result_json(&r, &o.y, o.grand_mean)
                );
            }
        }
    }
}
