// SPDX-License-Identifier: MIT

//! Numerical-accuracy diagnostic of the split-sample SE on fixed outcomes (private data).
//!
//! Builds the differenced design from a two-period CS_Leave file exactly as `fevc_split` does
//! (fixed full-sample year offset, mixed pair rule) and evaluates the variance estimate with
//! one ingredient at a time replaced by its projected version, on fixed paths:
//!   D (leave-out ratios): exact or projected (paired P/M treatment, kd probes, seed s);
//!   entries of C on supports and exceptional pairs: exact, or projected from the halves of
//!   the leverage bank or from two independent banks;
//!   bulk trace: exact (full rows) or signed strata with b draws (seed s);
//!   paths: fast (projection route) or full search (exact route).
//! Prints one JSON line of aggregates per configuration; no row-level values.
//!
//! split_inference_diag CS_FILE THREADS

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::time::Instant;

use vckss_core::split_inference::driver::leave_one_out_set;
use vckss_core::split_inference::{
    certify_paths, exact_ratios, projected_ratios, split_paths, split_paths_fast, BulkMode,
    KernelContext, LaplacianSolver, MoverGraph, PairRule, PlanOptions, SketchOptions, SplitPaths,
    SplitPlan, SplitResult, Target,
};

fn line(label: &str, extra: &str, r: &SplitResult, seconds: f64) {
    println!(
        "{{\"config\":\"{label}\",{extra}\"variance\":{:.10e},\"se\":{:.10e},\"theta\":{:.12e},\"first\":{:.10e},\"bulk\":{:.10e},\"bulk_mcse\":{:.3e},\"h_term\":{:.10e},\"addback\":{:.10e},\"exc_pairs\":{},\"seconds\":{:.2}}}",
        r.variance, r.variance.max(0.0).sqrt(), r.theta, r.first, r.bulk, r.bulk_mcse, r.h_term, r.addback, r.exceptional_pairs, seconds
    );
}

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    let (cs, threads) = (&argv[1], argv[2].parse::<usize>().unwrap());
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build_global()
        .unwrap();
    let mut workers: BTreeMap<i64, [Option<(i64, f64)>; 2]> = BTreeMap::new();
    for l in BufReader::new(std::fs::File::open(cs).unwrap()).lines() {
        let l = l.unwrap();
        let f: Vec<&str> = l.split('\t').collect();
        assert_eq!(f.len(), 8);
        let id: i64 = f[0].parse().unwrap();
        let firm = f[1].trim().parse::<f64>().unwrap() as i64;
        let y: f64 = f[2].trim().parse().unwrap();
        let slot = if f[7].trim().parse::<f64>().unwrap() as i64 == 1999 {
            0
        } else {
            1
        };
        workers.entry(id).or_insert([None, None])[slot] = Some((firm, y));
    }
    let mut firm_ids: Vec<i64> = workers
        .values()
        .flat_map(|w| [w[0].unwrap().0, w[1].unwrap().0])
        .collect();
    firm_ids.sort_unstable();
    firm_ids.dedup();
    let fidx = |f: i64| firm_ids.binary_search(&f).unwrap() as u32;
    let (mut t, mut h, mut dy, mut sdy, mut sfirm) = (vec![], vec![], vec![], vec![], vec![]);
    for w in workers.values() {
        let ((a, ya), (b, yb)) = (w[0].unwrap(), w[1].unwrap());
        if a == b {
            sdy.push(yb - ya);
            sfirm.push(fidx(a));
        } else {
            t.push(fidx(a));
            h.push(fidx(b));
            dy.push(yb - ya);
        }
    }
    let (keep, map, nf) = leave_one_out_set(firm_ids.len(), &t, &h);
    let pick_u = |v: &Vec<u32>| -> Vec<u32> {
        v.iter()
            .zip(&keep)
            .filter(|p| *p.1)
            .map(|p| map[*p.0 as usize])
            .collect()
    };
    let (t, h) = (pick_u(&t), pick_u(&h));
    let dy: Vec<f64> = dy
        .iter()
        .zip(&keep)
        .filter(|p| *p.1)
        .map(|p| *p.0)
        .collect();
    let mut mass = vec![0.0; nf];
    for (&a, &b) in t.iter().zip(&h) {
        mass[a as usize] += 1.0;
        mass[b as usize] += 1.0;
    }
    let mut stayer_dy = vec![];
    for (&f, &d) in sfirm.iter().zip(&sdy) {
        if map[f as usize] != u32::MAX {
            mass[map[f as usize] as usize] += 2.0;
            stayer_dy.push(d);
        }
    }
    let solver = LaplacianSolver::new(nf, &t, &h, 1e-10).unwrap();
    let target = Target::firm_variance(mass).unwrap();
    let ctx = KernelContext {
        tail: &t,
        head: &h,
        solver: &solver,
        target: &target,
    };
    // Fixed full-sample year offset (Frisch-Waugh, as in the driver).
    let mut ws = solver.workspace();
    let (p1, _) = ctx.apply_p(&vec![1.0; dy.len()], &mut ws).unwrap();
    let (pdy, _) = ctx.apply_p(&dy, &mut ws).unwrap();
    let sum = |v: &[f64]| v.iter().sum::<f64>();
    let offset =
        (sum(&dy) + sum(&stayer_dy) - sum(&pdy)) / ((dy.len() + stayer_dy.len()) as f64 - sum(&p1));
    let y: Vec<f64> = dy.iter().map(|v| v - offset).collect();
    println!("{{\"config\":\"design\",\"movers\":{},\"stayers\":{},\"firms\":{nf},\"year_offset\":{offset:.10}}}", y.len(), stayer_dy.len());
    let graph = MoverGraph::new(nf, t.clone(), h.clone()).unwrap();
    let fast = split_paths_fast(&graph).unwrap();
    let full = split_paths(&graph).unwrap();
    certify_paths(&graph, &fast).unwrap();
    certify_paths(&graph, &full).unwrap();
    let opts = PlanOptions {
        rule: PairRule::Mixed,
        ..PlanOptions::default()
    };
    let t0 = Instant::now();
    let d_exact = exact_ratios(&ctx).unwrap();
    println!(
        "{{\"config\":\"exact_ratios\",\"seconds\":{:.2}}}",
        t0.elapsed().as_secs_f64()
    );
    let eval = |label: &str,
                extra: &str,
                plan: &SplitPlan,
                paths: &SplitPaths,
                bulk: BulkMode,
                t0: Instant| {
        let r = plan.evaluate(&ctx, paths, &y, bulk).unwrap();
        line(
            label,
            &format!("{extra}\"own_term\":\"corrected\","),
            &r,
            t0.elapsed().as_secs_f64(),
        );
        let mut raw = plan.clone();
        raw.own_term_correction = false;
        let r = raw.evaluate(&ctx, paths, &y, bulk).unwrap();
        line(
            label,
            &format!("{extra}\"own_term\":\"included\","),
            &r,
            t0.elapsed().as_secs_f64(),
        );
    };
    // 1. Everything exact (fast paths), then with the bulk randomized.
    let t0 = Instant::now();
    let exact_plan = SplitPlan::build_with_d(&ctx, &fast, opts, Some(&d_exact)).unwrap();
    eval(
        "exactD_exactC_exactbulk_fast",
        "",
        &exact_plan,
        &fast,
        BulkMode::Exact,
        t0,
    );
    for (b, seeds) in [(16_usize, 5_u64), (256, 2)] {
        for s in 0..seeds {
            let t0 = Instant::now();
            eval(
                "exactD_exactC_strata_fast",
                &format!("\"draws\":{b},\"seed\":{s},"),
                &exact_plan,
                &fast,
                BulkMode::SignedStrata {
                    draws: b,
                    seed: 1000 + s,
                },
                t0,
            );
        }
    }
    // 2. Paths: full search, everything else exact.
    let t0 = Instant::now();
    let full_plan = SplitPlan::build_with_d(&ctx, &full, opts, Some(&d_exact)).unwrap();
    eval(
        "exactD_exactC_exactbulk_full",
        "",
        &full_plan,
        &full,
        BulkMode::Exact,
        t0,
    );
    // 3. Projected D only (exact entries, exact bulk).
    for kd in [200_usize, 1000, 4000] {
        for s in 0..(if kd == 200 { 5 } else { 2 }) {
            let t0 = Instant::now();
            let d = projected_ratios(&ctx, kd, 77 + s).unwrap();
            let plan = SplitPlan::build_with_d(&ctx, &fast, opts, Some(&d)).unwrap();
            eval(
                "projD_exactC_exactbulk_fast",
                &format!("\"kd\":{kd},\"seed\":{s},"),
                &plan,
                &fast,
                BulkMode::Exact,
                t0,
            );
        }
    }
    // 4. Projected entries only (exact D, strata 256).
    for (kd, ke) in [(200_usize, 0_usize), (200, 100), (200, 400), (1000, 0)] {
        for s in 0..3_u64 {
            let t0 = Instant::now();
            let sk = SketchOptions {
                diagonal_probes: kd,
                entry_probes: ke,
                seed: 77 + s,
                refine_sd: 0.0,
            };
            let plan =
                SplitPlan::build_sketched_with_d(&ctx, &fast, opts, sk, Some(&d_exact)).unwrap();
            eval(
                "exactD_projC_strata256_fast",
                &format!("\"kd\":{kd},\"ke\":{ke},\"seed\":{s},"),
                &plan,
                &fast,
                BulkMode::SignedStrata {
                    draws: 256,
                    seed: 2000 + s,
                },
                t0,
            );
        }
    }
    // 5. Full projection route as shipped, and with more probes.
    for (kd, ke, b, seeds) in [
        (200_usize, 0_usize, 16_usize, 5_u64),
        (200, 0, 256, 2),
        (1000, 0, 16, 3),
        (4000, 0, 16, 2),
        (200, 200, 16, 3),
    ] {
        for s in 0..seeds {
            let t0 = Instant::now();
            let sk = SketchOptions {
                diagonal_probes: kd,
                entry_probes: ke,
                seed: 77 + s,
                refine_sd: 0.0,
            };
            let plan = SplitPlan::build_sketched(&ctx, &fast, opts, sk).unwrap();
            eval(
                "projD_projC_strata_fast",
                &format!("\"kd\":{kd},\"ke\":{ke},\"draws\":{b},\"seed\":{s},"),
                &plan,
                &fast,
                BulkMode::SignedStrata {
                    draws: b,
                    seed: 3000 + s,
                },
                t0,
            );
        }
    }
}
