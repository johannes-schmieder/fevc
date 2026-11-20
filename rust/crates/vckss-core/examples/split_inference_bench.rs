// SPDX-License-Identifier: MIT

//! Paired point-only / split-inference timings on synthetic two-period mover networks.
//!
//! Each repetition runs, in alternating order, a cold point-only estimate (solver build, exact
//! diagonals, y'Cy) and a cold estimate with split inference (solver build, witness paths, pair
//! frame, one pass of two solves per row, signed-stratum bulk). Output: one JSON object per run.
//!
//! cargo run --release -p vckss-core --example split_inference_bench -- \
//!     --movers 100000 --firms 30000 --regions 8 --draws 32 --reps 5 --threads 8

use std::time::Instant;

use vckss_core::split_inference::{
    certify_paths, point_estimate, point_estimate_sketched, split_paths, split_paths_classified,
    split_paths_dyads, split_paths_fast, split_variance, BulkMode, KernelContext, LaplacianSolver,
    MoverGraph, PairRule, PlanOptions, SketchOptions, SplitOptions, SplitPlan, Target,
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
        (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }
    fn normal(&mut self) -> f64 {
        let (u, v) = (self.uniform().max(1e-300), self.uniform());
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }
}

struct Args {
    movers: usize,
    firms: usize,
    regions: usize,
    cross: f64,
    draws: usize,
    reps: usize,
    threads: usize,
    seed: u64,
    dump: Option<String>,
    route: String,
    kd: usize,
    ke: usize,
    rule: String,
    only: String,
    noref: bool,
    refine: f64,
    dyads: bool,
    paths: String,
}

fn parse() -> Args {
    let mut a = Args {
        movers: 20_000,
        firms: 6_000,
        regions: 4,
        cross: 0.02,
        draws: 32,
        reps: 3,
        threads: 4,
        seed: 1,
        dump: None,
        route: "exact".to_string(),
        kd: 200,
        ke: 100,
        rule: "published".to_string(),
        only: "both".to_string(),
        noref: false,
        refine: 0.0,
        dyads: false,
        paths: "full".to_string(),
    };
    let argv: Vec<String> = std::env::args().skip(1).collect();
    for pair in argv.chunks(2) {
        let v = &pair[1];
        match pair[0].as_str() {
            "--movers" => a.movers = v.parse().unwrap(),
            "--firms" => a.firms = v.parse().unwrap(),
            "--regions" => a.regions = v.parse().unwrap(),
            "--cross" => a.cross = v.parse().unwrap(),
            "--draws" => a.draws = v.parse().unwrap(),
            "--reps" => a.reps = v.parse().unwrap(),
            "--threads" => a.threads = v.parse().unwrap(),
            "--seed" => a.seed = v.parse().unwrap(),
            "--dump" => a.dump = Some(v.clone()),
            "--route" => a.route = v.clone(),
            "--kd" => a.kd = v.parse().unwrap(),
            "--ke" => a.ke = v.parse().unwrap(),
            "--rule" => a.rule = v.clone(),
            "--only" => a.only = v.clone(),
            "--noref" => a.noref = v == "1",
            "--refine" => a.refine = v.parse().unwrap(),
            "--dyads" => a.dyads = v == "1",
            "--paths" => a.paths = v.clone(),
            other => panic!("unknown option {other}"),
        }
    }
    a
}

/// Firms with Pareto sizes in regions; movers pick both firms by size, mostly within region.
fn generate(a: &Args, rng: &mut Rng) -> (usize, Vec<u32>, Vec<u32>, Vec<f64>) {
    let size: Vec<f64> = (0..a.firms)
        .map(|_| (1.0 - rng.uniform()).powf(-1.0 / 1.3).min(500.0))
        .collect();
    let region: Vec<usize> = (0..a.firms).map(|f| f % a.regions).collect();
    let mut cum: Vec<Vec<(f64, u32)>> = vec![Vec::new(); a.regions];
    for f in 0..a.firms {
        let c = &mut cum[region[f]];
        let prev = c.last().map_or(0.0, |x| x.0);
        c.push((prev + size[f], f as u32));
    }
    let pick = |rng: &mut Rng, r: usize| -> u32 {
        let c = &cum[r];
        let target = rng.uniform() * c.last().unwrap().0;
        c[c.partition_point(|x| x.0 < target).min(c.len() - 1)].1
    };
    let (mut tail, mut head) = (Vec::new(), Vec::new());
    while tail.len() < a.movers {
        let r = (rng.next() % a.regions as u64) as usize;
        let r2 = if rng.uniform() < a.cross {
            (rng.next() % a.regions as u64) as usize
        } else {
            r
        };
        let (x, y) = (pick(rng, r), pick(rng, r2));
        if x != y {
            tail.push(x);
            head.push(y);
        }
    }
    let stayer_mass: Vec<f64> = size.iter().map(|s| 2.0 * (4.0 * s).round()).collect();
    (a.firms, tail, head, stayer_mass)
}

/// Bridges of an undirected multigraph (iterative Tarjan with edge identities).
fn bridges(n: usize, tail: &[u32], head: &[u32]) -> Vec<bool> {
    let mut adj: Vec<Vec<(u32, u32)>> = vec![Vec::new(); n];
    for (k, (&a, &b)) in tail.iter().zip(head).enumerate() {
        adj[a as usize].push((b, k as u32));
        adj[b as usize].push((a, k as u32));
    }
    let mut disc = vec![u32::MAX; n];
    let mut low = vec![0_u32; n];
    let mut is_bridge = vec![false; tail.len()];
    let mut time = 0_u32;
    for root in 0..n {
        if disc[root] != u32::MAX {
            continue;
        }
        let mut stack: Vec<(u32, u32, usize)> = vec![(root as u32, u32::MAX, 0)];
        disc[root] = time;
        low[root] = time;
        time += 1;
        while let Some(&mut (v, pe, ref mut it)) = stack.last_mut() {
            if *it < adj[v as usize].len() {
                let (w, e) = adj[v as usize][*it];
                *it += 1;
                if e == pe {
                    continue;
                }
                if disc[w as usize] == u32::MAX {
                    disc[w as usize] = time;
                    low[w as usize] = time;
                    time += 1;
                    stack.push((w, e, 0));
                } else {
                    low[v as usize] = low[v as usize].min(disc[w as usize]);
                }
            } else {
                stack.pop();
                if let Some(&(p, _, _)) = stack.last() {
                    low[p as usize] = low[p as usize].min(low[v as usize]);
                    if low[v as usize] > disc[p as usize] {
                        is_bridge[pe as usize] = true;
                    }
                }
            }
        }
    }
    is_bridge
}

/// Leave-one-out connected set: drop bridges, keep the largest component, repeat.
fn prune(
    n: usize,
    mut tail: Vec<u32>,
    mut head: Vec<u32>,
    mass: Vec<f64>,
) -> (usize, Vec<u32>, Vec<u32>, Vec<f64>) {
    let mut firms: Vec<u32> = (0..n as u32).collect();
    let mut n = n;
    let mut mass = mass;
    loop {
        let br = bridges(n, &tail, &head);
        let keep: Vec<usize> = (0..tail.len()).filter(|&k| !br[k]).collect();
        let t2: Vec<u32> = keep.iter().map(|&k| tail[k]).collect();
        let h2: Vec<u32> = keep.iter().map(|&k| head[k]).collect();
        let g = MoverGraph::new(n, t2.clone(), h2.clone()).unwrap();
        let (label, count) = g.components();
        let mut sizes = vec![0_usize; count];
        for (&a, _) in t2.iter().zip(&h2) {
            sizes[label[a as usize] as usize] += 1;
        }
        let big = (0..count).max_by_key(|&c| sizes[c]).unwrap() as u32;
        let mut newid = vec![u32::MAX; n];
        let mut next = 0_u32;
        let mut nf = Vec::new();
        let mut nm = Vec::new();
        for f in 0..n {
            if label[f] == big {
                let has_edge = true;
                if has_edge {
                    newid[f] = next;
                    next += 1;
                    nf.push(firms[f]);
                    nm.push(mass[f]);
                }
            }
        }
        let (mut t3, mut h3) = (Vec::new(), Vec::new());
        for (&a, &b) in t2.iter().zip(&h2) {
            if label[a as usize] == big {
                t3.push(newid[a as usize]);
                h3.push(newid[b as usize]);
            }
        }
        // Remove firms of the component that lost every edge (isolated after bridge removal).
        let mut deg = vec![0_usize; next as usize];
        for (&a, &b) in t3.iter().zip(&h3) {
            deg[a as usize] += 1;
            deg[b as usize] += 1;
        }
        let done = t3.len() == tail.len();
        let mut id2 = vec![u32::MAX; next as usize];
        let mut k = 0_u32;
        let mut nf2 = Vec::new();
        let mut nm2 = Vec::new();
        for f in 0..next as usize {
            if deg[f] > 0 {
                id2[f] = k;
                k += 1;
                nf2.push(nf[f]);
                nm2.push(nm[f]);
            }
        }
        tail = t3.iter().map(|&a| id2[a as usize]).collect();
        head = h3.iter().map(|&a| id2[a as usize]).collect();
        firms = nf2;
        mass = nm2;
        n = k as usize;
        if done {
            return (n, tail, head, mass);
        }
    }
}

fn main() {
    let a = parse();
    rayon::ThreadPoolBuilder::new()
        .num_threads(a.threads)
        .build_global()
        .unwrap();
    let mut rng = Rng(a.seed);
    let (n0, t0, h0, stayers) = generate(&a, &mut rng);
    let (nf, tail, head, stayer_mass) = prune(n0, t0, h0, stayers);
    let mut mass = stayer_mass.clone();
    for (&x, &y) in tail.iter().zip(&head) {
        mass[x as usize] += 1.0;
        mass[y as usize] += 1.0;
    }
    let psi: Vec<f64> = (0..nf).map(|_| rng.normal()).collect();
    let y: Vec<f64> = tail
        .iter()
        .zip(&head)
        .map(|(&x, &z)| {
            let sd = 0.5 + 0.5 * (1.0 / (1.0 + mass[z as usize].min(mass[x as usize]) / 20.0));
            psi[z as usize] - psi[x as usize] + sd * rng.normal()
        })
        .collect();
    eprintln!("design: firms {nf}, movers {}", tail.len());
    if let Some(path) = &a.dump {
        // Two-period levels panel with the same wage changes for movers (worker effect plus
        // firm effect; the period-2 shock carries the change) and stayers at retained firms.
        use std::io::Write;
        let mut f = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
        writeln!(f, "worker,firm,year,y").unwrap();
        let mut w = 0_u64;
        for k in 0..tail.len() {
            w += 1;
            let alpha = rng.normal();
            let y1 = alpha + psi[tail[k] as usize];
            writeln!(f, "{w},{},1,{y1:.17e}", tail[k] + 1).unwrap();
            writeln!(f, "{w},{},2,{:.17e}", head[k] + 1, y1 + y[k]).unwrap();
        }
        for (firm, &m) in stayer_mass.iter().enumerate() {
            for _ in 0..(m as usize / 2) {
                w += 1;
                let base = rng.normal() + psi[firm];
                writeln!(f, "{w},{},1,{:.17e}", firm + 1, base + 0.7 * rng.normal()).unwrap();
                writeln!(f, "{w},{},2,{:.17e}", firm + 1, base + 0.7 * rng.normal()).unwrap();
            }
        }
        eprintln!("panel written: {w} workers");
        return;
    }
    if a.route == "sketch" {
        sketch_runs(&a, nf, &tail, &head, &mass, &y);
        return;
    }
    if a.route == "driver_reference" {
        // Exact-leverage reference on the design exactly as the Stata driver sees it: worker
        // order, firm relabeling by first appearance, fast paths and the requested rule.
        let (keep, map, nfr) =
            vckss_core::split_inference::driver::leave_one_out_set(nf, &tail, &head);
        assert!(keep.iter().all(|&k| k));
        let t2: Vec<u32> = tail.iter().map(|&f| map[f as usize]).collect();
        let h2: Vec<u32> = head.iter().map(|&f| map[f as usize]).collect();
        let mut m2 = vec![0.0; nfr];
        for f in 0..nf {
            if map[f] != u32::MAX {
                m2[map[f] as usize] = mass[f];
            }
        }
        let solver = LaplacianSolver::new(nfr, &t2, &h2, 1e-10).unwrap();
        let target = Target::firm_variance(m2).unwrap();
        let ctx = KernelContext {
            tail: &t2,
            head: &h2,
            solver: &solver,
            target: &target,
        };
        let graph = MoverGraph::new(nfr, t2.clone(), h2.clone()).unwrap();
        let paths = split_paths_fast(&graph).unwrap();
        certify_paths(&graph, &paths).unwrap();
        let rule = if a.rule == "mixed" {
            PairRule::Mixed
        } else {
            PairRule::Published
        };
        let start = Instant::now();
        let plan = SplitPlan::build(
            &ctx,
            &paths,
            PlanOptions {
                rule,
                ..PlanOptions::default()
            },
        )
        .unwrap();
        let r = plan
            .evaluate(
                &ctx,
                &paths,
                &y,
                BulkMode::SignedStrata {
                    draws: 512,
                    seed: 99,
                },
            )
            .unwrap();
        println!(
            "{{\"route\":\"driver_reference\",\"rule\":\"{}\",\"movers\":{},\"firms\":{nfr},\"seconds\":{:.2},\"theta\":{:.12},\"variance\":{:.10e},\"se\":{:.10e},\"bulk_mcse\":{:.3e},\"one_path\":{},\"exceptional_pairs\":{}}}",
            a.rule, t2.len(), start.elapsed().as_secs_f64(), r.theta, r.variance, r.variance.sqrt(), r.bulk_mcse,
            paths.telemetry.one_path, r.exceptional_pairs
        );
        return;
    }
    for rep in 0..a.reps {
        let order = if rep % 2 == 0 { [0, 1] } else { [1, 0] };
        for which in order {
            let start = Instant::now();
            let solver = LaplacianSolver::new(nf, &tail, &head, 1e-10).unwrap();
            let t_solver = start.elapsed().as_secs_f64();
            let target = Target::firm_variance(mass.clone()).unwrap();
            let ctx = KernelContext {
                tail: &tail,
                head: &head,
                solver: &solver,
                target: &target,
            };
            if which == 0 {
                let p = point_estimate(&ctx, &y, 1e-9).unwrap();
                let total = start.elapsed().as_secs_f64();
                println!(
                    "{{\"rep\":{rep},\"route\":\"point\",\"firms\":{nf},\"movers\":{},\"threads\":{},\"seconds\":{total:.4},\"solver_build\":{t_solver:.4},\"theta\":{:.10},\"solves\":{},\"pcg_iterations\":{}}}",
                    tail.len(), a.threads, p.theta, p.solves, p.pcg_iterations
                );
            } else {
                let tp = Instant::now();
                let graph = MoverGraph::new(nf, tail.clone(), head.clone()).unwrap();
                let paths = split_paths(&graph).unwrap();
                certify_paths(&graph, &paths).unwrap();
                let t_paths = tp.elapsed().as_secs_f64();
                let r = split_variance(
                    &ctx,
                    &paths,
                    &y,
                    SplitOptions {
                        bulk: BulkMode::SignedStrata {
                            draws: a.draws,
                            seed: a.seed ^ rep as u64,
                        },
                        ..SplitOptions::default()
                    },
                )
                .unwrap();
                let total = start.elapsed().as_secs_f64();
                let tel = &paths.telemetry;
                println!(
                    "{{\"rep\":{rep},\"route\":\"split\",\"firms\":{nf},\"movers\":{},\"threads\":{},\"draws\":{},\"seconds\":{total:.4},\"solver_build\":{t_solver:.4},\"paths\":{t_paths:.4},\"frame\":{:.4},\"rows\":{:.4},\"bulk_time\":{:.4},\"theta\":{:.10},\"variance\":{:.6e},\"se\":{:.6e},\"first\":{:.6e},\"bulk\":{:.6e},\"bulk_mcse\":{:.3e},\"h_term\":{:.6e},\"addback\":{:.6e},\"addback_sign\":{:.6e},\"comparator\":{:.6e},\"exceptional_pairs\":{},\"missing_rows\":{},\"cases\":{:?},\"solves\":{},\"pcg_iterations\":{},\"max_route\":{},\"mean_route\":{:.2},\"max_load\":{},\"sum_sq_load\":{},\"cross_work\":{},\"scanned\":{},\"max_scanned\":{},\"min_m\":{:.3e}}}",
                    tail.len(), a.threads, a.draws, r.timings.frame, r.timings.rows, r.timings.bulk, r.theta, r.variance,
                    r.variance.max(0.0).sqrt(), r.first, r.bulk, r.bulk_mcse, r.h_term, r.addback, r.addback_sign_branch,
                    r.comparator, r.exceptional_pairs, r.missing_rows, &r.case_counts[1..], r.solves, r.pcg_iterations,
                    tel.max_route_length, tel.mean_route_length, tel.max_column_load, tel.sum_squared_load,
                    tel.cross_support_work, tel.total_scanned, tel.max_scanned, r.min_m
                );
            }
        }
    }
}

/// JLA-matched timings and precision: point-only with a k_d-probe leverage bank (T0) against
/// the sketched split route (same bank plus the entry banks and the signed-stratum bulk). The
/// exact-leverage route under the same pair rule on the same outcomes is the precision reference.
fn sketch_runs(a: &Args, nf: usize, tail: &[u32], head: &[u32], mass: &[f64], y: &[f64]) {
    let rule = if a.rule == "mixed" {
        PairRule::Mixed
    } else {
        PairRule::Published
    };
    let target = Target::firm_variance(mass.to_vec()).unwrap();
    let (mut ref_theta, mut ref_var) = (f64::NAN, f64::NAN);
    if !a.noref {
        let solver = LaplacianSolver::new(nf, tail, head, 1e-10).unwrap();
        let ctx = KernelContext {
            tail,
            head,
            solver: &solver,
            target: &target,
        };
        let graph = MoverGraph::new(nf, tail.to_vec(), head.to_vec()).unwrap();
        let paths = match a.paths.as_str() {
            "classified" => split_paths_classified(&graph).unwrap(),
            "fast" => split_paths_fast(&graph).unwrap(),
            _ if a.dyads => split_paths_dyads(&graph).unwrap(),
            _ => split_paths(&graph).unwrap(),
        };
        let start = Instant::now();
        let plan = SplitPlan::build(
            &ctx,
            &paths,
            PlanOptions {
                rule,
                ..PlanOptions::default()
            },
        )
        .unwrap();
        let exact = plan
            .evaluate(
                &ctx,
                &paths,
                y,
                BulkMode::SignedStrata {
                    draws: 256,
                    seed: 99,
                },
            )
            .unwrap();
        println!(
            "{{\"route\":\"exact_reference\",\"rule\":\"{}\",\"movers\":{},\"firms\":{nf},\"seconds\":{:.3},\"theta\":{:.10},\"variance\":{:.8e},\"bulk_mcse\":{:.3e},\"exceptional_pairs\":{}}}",
            a.rule, tail.len(), start.elapsed().as_secs_f64(), exact.theta, exact.variance, exact.bulk_mcse, exact.exceptional_pairs
        );
        let tel = &paths.telemetry;
        println!(
            "{{\"route\":\"paths\",\"dyads\":{},\"one_path\":{},\"mean_len\":{:.3},\"max_len\":{},\"cross_work\":{},\"max_slot_load\":{:?},\"sum_sq_load\":{},\"dyad_rows\":{:?},\"mutual_pairs\":{},\"sign_branch_pairs\":{},\"addback_sign_over_V\":{:.4e}}}",
            a.dyads, tel.one_path, tel.mean_route_length, tel.max_route_length, tel.cross_support_work, tel.max_slot_load,
            tel.sum_squared_load, tel.dyad_rows, vckss_core::split_inference::mutual_inclusions(&paths), plan.sign_branch_pairs,
            exact.addback_sign_branch / exact.variance
        );
        ref_theta = exact.theta;
        ref_var = exact.variance;
    }
    if a.paths == "classified" {
        let graph = MoverGraph::new(nf, tail.to_vec(), head.to_vec()).unwrap();
        let t0 = Instant::now();
        let full = split_paths(&graph).unwrap();
        let t_full = t0.elapsed().as_secs_f64();
        let t1 = Instant::now();
        let fast = split_paths_classified(&graph).unwrap();
        let t_fast = t1.elapsed().as_secs_f64();
        let same = (0..tail.len()).all(|i| (0..2).all(|s| full.path(s, i) == fast.path(s, i)));
        println!(
            "{{\"route\":\"path_check\",\"identical\":{same},\"full_seconds\":{t_full:.4},\"classified_seconds\":{t_fast:.4},\"one_path\":{}}}",
            fast.telemetry.one_path
        );
        assert!(same, "classified paths differ from the full search");
    }
    for rep in 0..a.reps {
        let seed = a.seed.wrapping_mul(1000) + rep as u64;
        for which in if rep % 2 == 0 { [0, 1] } else { [1, 0] } {
            if (which == 0 && a.only == "split") || (which == 1 && a.only == "point") {
                continue;
            }
            let start = Instant::now();
            // Cold: rebuild the solver as a standalone command would.
            let solver = LaplacianSolver::new(nf, tail, head, 1e-10).unwrap();
            let ctx = KernelContext {
                tail,
                head,
                solver: &solver,
                target: &target,
            };
            if which == 0 {
                let p = point_estimate_sketched(&ctx, y, a.kd, seed, a.refine).unwrap();
                println!(
                    "{{\"rep\":{rep},\"route\":\"jla_point\",\"kd\":{},\"seconds\":{:.4},\"theta\":{:.10},\"theta_error_over_se\":{:.4e},\"solves\":{},\"refined\":{}}}",
                    a.kd, start.elapsed().as_secs_f64(), p.theta, (p.theta - ref_theta) / ref_var.sqrt(), p.solves, p.pcg_iterations
                );
            } else {
                let tp = Instant::now();
                let graph = MoverGraph::new(nf, tail.to_vec(), head.to_vec()).unwrap();
                let paths = match a.paths.as_str() {
                    "classified" => split_paths_classified(&graph).unwrap(),
                    "fast" => split_paths_fast(&graph).unwrap(),
                    _ if a.dyads => split_paths_dyads(&graph).unwrap(),
                    _ => split_paths(&graph).unwrap(),
                };
                let t_paths = tp.elapsed().as_secs_f64();
                let plan = SplitPlan::build_sketched(
                    &ctx,
                    &paths,
                    PlanOptions {
                        rule,
                        ..PlanOptions::default()
                    },
                    SketchOptions {
                        diagonal_probes: a.kd,
                        entry_probes: a.ke,
                        seed,
                        refine_sd: a.refine,
                    },
                )
                .unwrap();
                let r = plan
                    .evaluate(
                        &ctx,
                        &paths,
                        y,
                        BulkMode::SignedStrata {
                            draws: a.draws,
                            seed: seed ^ 0xB0,
                        },
                    )
                    .unwrap();
                let se = r.variance.max(0.0).sqrt();
                println!(
                    "{{\"rep\":{rep},\"route\":\"jla_split\",\"rule\":\"{}\",\"kd\":{},\"ke\":{},\"draws\":{},\"seconds\":{:.4},\"paths\":{t_paths:.4},\"frame\":{:.4},\"banks\":{:.4},\"entries\":{:.4},\"evaluate\":{:.4},\"bulk_time\":{:.4},\"theta\":{:.10},\"variance\":{:.8e},\"se_rel_error\":{:.4e},\"theta_error_over_se\":{:.4e},\"first\":{:.6e},\"bulk\":{:.6e},\"bulk_mcse\":{:.3e},\"h_term\":{:.6e},\"addback\":{:.6e},\"exceptional_pairs\":{},\"missing_rows\":{},\"solves\":{}}}",
                    a.rule, a.kd, a.ke, a.draws, start.elapsed().as_secs_f64(), plan.timings.frame, plan.timings.diagonal,
                    plan.timings.rows, r.timings.total, r.timings.bulk, r.theta, r.variance,
                    se / ref_var.sqrt() - 1.0, (r.theta - ref_theta) / ref_var.sqrt(),
                    r.first, r.bulk, r.bulk_mcse, r.h_term, r.addback, r.exceptional_pairs, r.missing_rows, plan.solves + r.solves
                );
            }
        }
    }
}
