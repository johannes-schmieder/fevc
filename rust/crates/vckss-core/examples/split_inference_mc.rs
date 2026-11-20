// SPDX-License-Identifier: MIT

//! Development Monte Carlo of split-sample inference on a fixed synthetic design.
//!
//! The design (network, firm effects, noise variances) is fixed; outcomes are redrawn. For each
//! cell the true sampling variance of y'Cy is computed exactly from the dense kernel,
//! 4 sum (C mu)_i^2 v_i + 2 sum C_ij^2 v_i v_j, and compared with the split estimate. Targets:
//! the person-year-weighted firm variance (two-sided 95% interval) and the test of equal firm
//! schedules across two groups under the null (one-sided 5% test). Output: one JSON per cell.
//!
//! cargo run --release -p vckss-core --example split_inference_mc -- --reps 2000 --threads 4

use vckss_core::split_inference::driver::leave_one_out_set;
use vckss_core::split_inference::{
    certify_paths, split_paths, BulkMode, KernelContext, LaplacianSolver, MoverGraph, PairRule,
    PlanOptions, SplitPlan, Target,
};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn uniform(&mut self) -> f64 {
        ((self.next() >> 11) as f64 + 0.5) / (1_u64 << 53) as f64
    }
    fn normal(&mut self) -> f64 {
        let (u, v) = (self.uniform(), self.uniform());
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }
    /// Mean-zero unit-variance draw: normal, or a centered exponential (skewness 2).
    fn shock(&mut self, skewed: bool) -> f64 {
        if skewed {
            -self.uniform().ln() - 1.0
        } else {
            self.normal()
        }
    }
}

/// Movers between Pareto-sized firms in `regions` regions, crossing with probability `cross`.
fn movers(
    rng: &mut Rng,
    firms: usize,
    n: usize,
    regions: usize,
    cross: f64,
) -> (Vec<u32>, Vec<u32>) {
    let size: Vec<f64> = (0..firms)
        .map(|_| (1.0 - rng.uniform()).powf(-1.0 / 1.3).min(200.0))
        .collect();
    let mut cum: Vec<Vec<(f64, u32)>> = vec![Vec::new(); regions];
    for f in 0..firms {
        let c = &mut cum[f % regions];
        let prev = c.last().map_or(0.0, |x| x.0);
        c.push((prev + size[f], f as u32));
    }
    let pick = |rng: &mut Rng, r: usize| -> u32 {
        let c = &cum[r];
        let t = rng.uniform() * c.last().unwrap().0;
        c[c.partition_point(|x| x.0 < t).min(c.len() - 1)].1
    };
    let (mut t, mut h) = (Vec::new(), Vec::new());
    while t.len() < n {
        let r = (rng.next() % regions as u64) as usize;
        let r2 = if rng.uniform() < cross {
            (rng.next() % regions as u64) as usize
        } else {
            r
        };
        let (a, b) = (pick(rng, r), pick(rng, r2));
        if a != b {
            t.push(a);
            h.push(b);
        }
    }
    (t, h)
}

fn prune(firms: usize, t: &[u32], h: &[u32]) -> (usize, Vec<u32>, Vec<u32>, Vec<u32>) {
    let (keep, map, n) = leave_one_out_set(firms, t, h);
    let (mut tt, mut hh) = (Vec::new(), Vec::new());
    for k in 0..t.len() {
        if keep[k] {
            tt.push(map[t[k] as usize]);
            hh.push(map[h[k] as usize]);
        }
    }
    (n, tt, hh, map)
}

struct Cell<'a> {
    name: &'a str,
    skewed: bool,
    hetero: bool,
}

#[derive(Default)]
struct Tally {
    theta: Vec<f64>,
    var: Vec<f64>,
    var_strata: Vec<f64>,
    comparator: Vec<f64>,
}

fn dense_truth(c: &[f64], n: usize, mu: &[f64], v: &[f64]) -> (f64, f64) {
    let mut theta = 0.0;
    let mut lin = 0.0;
    let mut quad = 0.0;
    for i in 0..n {
        let row = &c[i * n..(i + 1) * n];
        let cm: f64 = row.iter().zip(mu).map(|(a, b)| a * b).sum();
        theta += mu[i] * cm;
        lin += 4.0 * cm * cm * v[i];
        for j in 0..n {
            quad += 2.0 * row[j] * row[j] * v[i] * v[j];
        }
    }
    (theta, lin + quad)
}

fn report(
    label: &str,
    cell: &Cell<'_>,
    n: usize,
    missing: usize,
    truth: (f64, f64),
    lin_share: f64,
    t: &Tally,
    one_sided: bool,
    e: &vckss_core::split_inference::Expectation,
) {
    let reps = t.theta.len() as f64;
    let mean = t.theta.iter().sum::<f64>() / reps;
    let sd = (t.theta.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / (reps - 1.0)).sqrt();
    let mean_v = t.var.iter().sum::<f64>() / reps;
    let mean_vs = t.var_strata.iter().sum::<f64>() / reps;
    let mean_u = t.comparator.iter().sum::<f64>() / reps;
    let sd_v = (t
        .var
        .iter()
        .map(|x| (x - mean_v) * (x - mean_v))
        .sum::<f64>()
        / (reps - 1.0))
        .sqrt();
    let z = if one_sided {
        1.644_853_626_951_472_2
    } else {
        1.959_963_984_540_054
    };
    let rate = |vars: &[f64]| -> (f64, f64) {
        let mut hits = 0.0;
        let mut nonpos = 0.0;
        for (th, v) in t.theta.iter().zip(vars) {
            if *v <= 0.0 {
                nonpos += 1.0;
                continue;
            }
            let se = v.sqrt();
            let hit = if one_sided {
                (th - truth.0) / se > z
            } else {
                (th - truth.0).abs() <= z * se
            };
            hits += hit as u8 as f64;
        }
        (hits / reps, nonpos / reps)
    };
    let (cov, np) = rate(&t.var);
    let (cov_s, np_s) = rate(&t.var_strata);
    let (cov_u, _) = rate(&t.comparator);
    let what = if one_sided { "reject" } else { "cover" };
    println!(
        "{{\"target\":\"{label}\",\"cell\":\"{}\",\"rows\":{n},\"one_split\":{missing},\"reps\":{reps},\"theta\":{:.6e},\"bias\":{:.3e},\"sd\":{:.5e},\"true_sd\":{:.5e},\"linear_share\":{lin_share:.3},\"mean_V_over_true\":{:.4},\"mean_V_strata_over_true\":{:.4},\"mean_comparator_over_true\":{:.4},\"{what}\":{cov:.4},\"{what}_strata16\":{cov_s:.4},\"{what}_comparator\":{cov_u:.4},\"nonpositive\":{np:.4},\"nonpositive_strata\":{np_s:.4},\"mcse_rate\":{:.4},\"sd_V_over_true\":{:.4},\"expected_over_true\":{:.4},\"missing_slack\":{:.4},\"sign_dropped\":{:.4},\"sign_widened\":{:.4}}}",
        cell.name,
        truth.0,
        mean - truth.0,
        sd,
        truth.1.sqrt(),
        mean_v / truth.1,
        mean_vs / truth.1,
        mean_u / truth.1,
        ((if one_sided { 0.05 } else { 0.95 }) * (1.0 - if one_sided { 0.05 } else { 0.95 }) / reps).sqrt(),
        sd_v / truth.1,
        e.expected / truth.1,
        e.missing_slack / truth.1,
        e.sign_dropped / truth.1,
        e.sign_widened / truth.1
    );
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut reps = 500;
    let mut threads = 4;
    let mut movers_n = 1500;
    let mut firms_n = 500;
    let mut reroute = false;
    let mut rule = PairRule::Published;
    for pair in argv.chunks(2) {
        match pair[0].as_str() {
            "--reps" => reps = pair[1].parse().unwrap(),
            "--threads" => threads = pair[1].parse().unwrap(),
            "--movers" => movers_n = pair[1].parse().unwrap(),
            "--firms" => firms_n = pair[1].parse().unwrap(),
            "--reroute" => reroute = pair[1] == "1",
            "--rule" => {
                rule = if pair[1] == "mixed" {
                    PairRule::Mixed
                } else {
                    PairRule::Published
                }
            }
            o => panic!("unknown option {o}"),
        }
    }
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build_global()
        .unwrap();
    let cells = [
        Cell {
            name: "homoskedastic_normal",
            skewed: false,
            hetero: false,
        },
        Cell {
            name: "heteroskedastic_normal",
            skewed: false,
            hetero: true,
        },
        Cell {
            name: "heteroskedastic_skewed",
            skewed: true,
            hetero: true,
        },
    ];

    // Firm variance on one pooled network with a regional bottleneck.
    let mut rng = Rng(20261119);
    let (t0, h0) = movers(&mut rng, firms_n, movers_n, 3, 0.03);
    let (nf, tail, head, _) = prune(firms_n, &t0, &h0);
    let mut mass = vec![0.0; nf];
    for (&a, &b) in tail.iter().zip(&head) {
        mass[a as usize] += 1.0;
        mass[b as usize] += 1.0;
    }
    for m in mass.iter_mut() {
        *m += 2.0 * (3.0 * rng.uniform()).floor();
    }
    let psi: Vec<f64> = (0..nf).map(|_| 0.3 * rng.normal()).collect();
    let solver = LaplacianSolver::new(nf, &tail, &head, 1e-12).unwrap();
    let target = Target::firm_variance(mass).unwrap();
    let ctx = KernelContext {
        tail: &tail,
        head: &head,
        solver: &solver,
        target: &target,
    };
    let graph = MoverGraph::new(nf, tail.clone(), head.clone()).unwrap();
    let paths = split_paths(&graph).unwrap();
    certify_paths(&graph, &paths).unwrap();
    let plan = SplitPlan::build(
        &ctx,
        &paths,
        PlanOptions {
            dense: true,
            reroute,
            rule,
            ..PlanOptions::default()
        },
    )
    .unwrap();
    eprintln!(
        "firm variance: rows {}, sign-branch {}, rerouted {}",
        tail.len(),
        plan.sign_branch_pairs,
        plan.rerouted_pairs
    );
    run_cells(
        "firm_variance",
        &cells,
        &ctx,
        &paths,
        &plan,
        &tail,
        &head,
        &psi,
        reps,
        false,
        &mut rng,
    );

    // Equal schedules across two groups under the null (common schedule plus a group shift).
    let (ta, ha) = movers(&mut rng, firms_n / 2, movers_n / 2, 2, 0.05);
    let (tb, hb) = movers(&mut rng, firms_n / 2, movers_n / 2, 2, 0.05);
    let (na, ta, ha, mapa) = prune(firms_n / 2, &ta, &ha);
    let (nb, tb, hb, mapb) = prune(firms_n / 2, &tb, &hb);
    let mut tail = ta.clone();
    let mut head = ha.clone();
    tail.extend(tb.iter().map(|&x| x + na as u32));
    head.extend(hb.iter().map(|&x| x + na as u32));
    let n_unres = na + nb;
    let mut rmap: Vec<u32> = (0..n_unres as u32).collect();
    let mut common = 0;
    for f in 0..firms_n / 2 {
        if mapa[f] != u32::MAX && mapb[f] != u32::MAX {
            rmap[(mapb[f] as usize) + na] = mapa[f];
            common += 1;
        }
    }
    let mut compact = vec![u32::MAX; n_unres];
    let mut next = 0;
    for v in rmap.iter_mut() {
        if compact[*v as usize] == u32::MAX {
            compact[*v as usize] = next;
            next += 1;
        }
        *v = compact[*v as usize];
    }
    let base: Vec<f64> = (0..firms_n / 2).map(|_| 0.3 * rng.normal()).collect();
    let mut psi2 = vec![0.0; n_unres];
    for f in 0..firms_n / 2 {
        if mapa[f] != u32::MAX {
            psi2[mapa[f] as usize] = base[f];
        }
        if mapb[f] != u32::MAX {
            psi2[mapb[f] as usize + na] = base[f] + 0.5;
        }
    }
    let rt: Vec<u32> = tail.iter().map(|&a| rmap[a as usize]).collect();
    let rh: Vec<u32> = head.iter().map(|&a| rmap[a as usize]).collect();
    let solver = LaplacianSolver::new(n_unres, &tail, &head, 1e-12).unwrap();
    let target = Target::Equality {
        restricted: Box::new(LaplacianSolver::new(next as usize, &rt, &rh, 1e-12).unwrap()),
        map: rmap,
        rank: common - 1,
    };
    let ctx = KernelContext {
        tail: &tail,
        head: &head,
        solver: &solver,
        target: &target,
    };
    let graph = MoverGraph::new(n_unres, tail.clone(), head.clone()).unwrap();
    let paths = split_paths(&graph).unwrap();
    certify_paths(&graph, &paths).unwrap();
    let plan = SplitPlan::build(
        &ctx,
        &paths,
        PlanOptions {
            dense: true,
            reroute,
            rule,
            ..PlanOptions::default()
        },
    )
    .unwrap();
    eprintln!(
        "equality test: rank {}, rows {}, sign-branch {}, rerouted {}",
        common - 1,
        tail.len(),
        plan.sign_branch_pairs,
        plan.rerouted_pairs
    );
    run_cells(
        "equal_schedules_null",
        &cells,
        &ctx,
        &paths,
        &plan,
        &tail,
        &head,
        &psi2,
        reps,
        true,
        &mut rng,
    );
}

#[allow(clippy::too_many_arguments)]
fn run_cells(
    label: &str,
    cells: &[Cell<'_>],
    ctx: &KernelContext<'_>,
    paths: &vckss_core::split_inference::SplitPaths,
    plan: &SplitPlan,
    tail: &[u32],
    head: &[u32],
    psi: &[f64],
    reps: usize,
    one_sided: bool,
    rng: &mut Rng,
) {
    let n = tail.len();
    let c = plan.dense_kernel().unwrap();
    let mu: Vec<f64> = tail
        .iter()
        .zip(head)
        .map(|(&a, &b)| psi[b as usize] - psi[a as usize])
        .collect();
    let missing: Vec<bool> = plan.missing.clone();
    for cell in cells {
        // Noise variance rises with leverage and is higher for one-split movers.
        let v: Vec<f64> = (0..n)
            .map(|i| {
                if cell.hetero {
                    0.2 + 1.5 * plan.p_diag[i] * plan.p_diag[i] + if missing[i] { 0.5 } else { 0.0 }
                } else {
                    0.5
                }
            })
            .collect();
        let truth = dense_truth(c, n, &mu, &v);
        let lin: f64 = (0..n)
            .map(|i| {
                let cm: f64 = c[i * n..(i + 1) * n]
                    .iter()
                    .zip(&mu)
                    .map(|(a, b)| a * b)
                    .sum();
                4.0 * cm * cm * v[i]
            })
            .sum();
        let mut tally = Tally::default();
        for r in 0..reps {
            let y: Vec<f64> = (0..n)
                .map(|i| mu[i] + v[i].sqrt() * rng.shock(cell.skewed))
                .collect();
            let exact = plan.evaluate(ctx, paths, &y, BulkMode::Exact).unwrap();
            let strata = plan
                .evaluate(
                    ctx,
                    paths,
                    &y,
                    BulkMode::SignedStrata {
                        draws: 16,
                        seed: 7 + r as u64,
                    },
                )
                .unwrap();
            tally.theta.push(exact.theta);
            tally.var.push(exact.variance);
            tally.var_strata.push(strata.variance);
            tally.comparator.push(exact.comparator);
        }
        let center = mu.iter().sum::<f64>() / n as f64;
        let e = plan.expectation(paths, &mu, &v, center).unwrap();
        report(
            label,
            cell,
            n,
            missing.iter().filter(|&&m| m).count(),
            truth,
            lin / truth.1,
            &tally,
            one_sided,
            &e,
        );
    }
}
