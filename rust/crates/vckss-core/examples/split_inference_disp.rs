// SPDX-License-Identifier: MIT

//! Dispersion of the split-sample variance estimate across known-DGP outcome draws on a fixed
//! real network (private data; prints aggregates only).
//!
//! Builds the differenced design and known DGP exactly as `split_inference_oracle`, draws
//! dy = dpsi + sqrt(3/5) sqrt(sigma) t5 (true year offset 0), and evaluates the split variance
//! estimate with exact leave-out ratios, exact C entries and the exact bulk, so the only
//! variation across configurations is the prediction construction:
//!   full   - full residual-flow two-witness search (exact route paths);
//!   fast   - bidirectional search (projection route paths);
//!   multiK - up to K edge-disjoint paths, averaged within two groups (inverse-length weights).
//! Draws are addressed by (draw, sample key), so configurations are paired draw by draw.
//!
//! split_inference_disp CS_FILE DGP_MOVERS THREADS DRAWS CONFIG [RULE]

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader};
use std::time::Instant;

use vckss_core::split_inference::driver::leave_one_out_set;
use vckss_core::split_inference::{
    certify_paths, exact_ratios, split_paths, split_paths_fast, split_paths_multi, true_variance,
    BulkMode, KernelContext, LaplacianSolver, MoverGraph, PairRule, PlanOptions, SplitPlan, Target,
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
        ((self.next() >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }
    fn normal(&mut self) -> f64 {
        let (u, w) = (self.uniform(), self.uniform());
        (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * w).cos()
    }
    /// Student t with 5 degrees of freedom: Z / sqrt(chi2_5 / 5).
    fn t5(&mut self) -> f64 {
        let z = self.normal();
        let chi: f64 = (0..5).map(|_| self.normal().powi(2)).sum();
        z / (chi / 5.0).sqrt()
    }
}

fn quantile(sorted: &[f64], q: f64) -> f64 {
    let k = ((sorted.len() - 1) as f64 * q).round() as usize;
    sorted[k]
}

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    let (cs, dgp, threads) = (&argv[1], &argv[2], argv[3].parse::<usize>().unwrap());
    let draws: usize = argv[4].parse().unwrap();
    let config = argv[5].clone();
    let rule = match argv.get(6).map(String::as_str) {
        Some("published") => PairRule::Published,
        _ => PairRule::Mixed,
    };
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build_global()
        .unwrap();
    // Workers: id -> (firm 1999, firm 2001).
    let mut workers: BTreeMap<i64, [Option<i64>; 2]> = BTreeMap::new();
    let mut rows = 0_usize;
    for line in BufReader::new(std::fs::File::open(cs).unwrap()).lines() {
        let line = line.unwrap();
        let f: Vec<&str> = line.split('\t').collect();
        assert_eq!(f.len(), 8, "CS layout");
        let id: i64 = f[0].parse().unwrap();
        let firm: i64 = f[1].trim().parse::<f64>().unwrap() as i64;
        let year: i64 = f[7].trim().parse::<f64>().unwrap() as i64;
        let slot = match year {
            1999 => 0,
            2001 => 1,
            _ => panic!("unexpected year"),
        };
        let e = workers.entry(id).or_insert([None, None]);
        assert!(e[slot].is_none(), "duplicate worker-year");
        e[slot] = Some(firm);
        rows += 1;
    }
    let mut dgp_rows: HashMap<i64, (i64, i64, f64, f64)> = HashMap::new();
    for line in BufReader::new(std::fs::File::open(dgp).unwrap()).lines() {
        let line = line.unwrap();
        let f: Vec<&str> = line.split('\t').collect();
        assert_eq!(f.len(), 5, "DGP layout");
        let id: i64 = f[0].trim().parse::<f64>().unwrap() as i64;
        dgp_rows.insert(
            id,
            (
                f[1].trim().parse::<f64>().unwrap() as i64,
                f[2].trim().parse::<f64>().unwrap() as i64,
                f[3].trim().parse().unwrap(),
                f[4].trim().parse().unwrap(),
            ),
        );
    }
    // Firm index by sorted firm id (Stata egen group).
    let mut firm_ids: Vec<i64> = workers
        .values()
        .flat_map(|w| [w[0].unwrap(), w[1].unwrap()])
        .collect();
    firm_ids.sort_unstable();
    firm_ids.dedup();
    let fidx = |f: i64| firm_ids.binary_search(&f).unwrap() as u32;
    let nf = firm_ids.len();
    let (mut t, mut h, mut mu, mut v) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut stayers_at: Vec<u32> = Vec::new();
    let mut matched = 0_usize;
    for (id, w) in &workers {
        let (a, b) = (w[0].unwrap(), w[1].unwrap());
        if a == b {
            stayers_at.push(fidx(a));
            continue;
        }
        let d = dgp_rows.get(id).expect("mover missing from DGP");
        assert_eq!((d.0, d.1), (a, b), "DGP firms differ from the sample");
        matched += 1;
        t.push(fidx(a));
        h.push(fidx(b));
        mu.push(d.2);
        v.push(d.3);
    }
    let (keep, map, n_firms) = leave_one_out_set(nf, &t, &h);
    let kept = keep.iter().filter(|&&k| k).count();
    let pick =
        |x: &Vec<f64>| -> Vec<f64> { x.iter().zip(&keep).filter(|p| *p.1).map(|p| *p.0).collect() };
    let tt: Vec<u32> = t
        .iter()
        .zip(&keep)
        .filter(|p| *p.1)
        .map(|p| map[*p.0 as usize])
        .collect();
    let hh: Vec<u32> = h
        .iter()
        .zip(&keep)
        .filter(|p| *p.1)
        .map(|p| map[*p.0 as usize])
        .collect();
    let (mu, v) = (pick(&mu), pick(&v));
    let mut mass = vec![0.0; n_firms];
    for (&a, &b) in tt.iter().zip(&hh) {
        mass[a as usize] += 1.0;
        mass[b as usize] += 1.0;
    }
    let mut stayers = 0;
    for &f in &stayers_at {
        if map[f as usize] != u32::MAX {
            mass[map[f as usize] as usize] += 2.0;
            stayers += 1;
        }
    }
    let solver = LaplacianSolver::new(n_firms, &tt, &hh, 1e-10).unwrap();
    let target = Target::firm_variance(mass).unwrap();
    let ctx = KernelContext {
        tail: &tt,
        head: &hh,
        solver: &solver,
        target: &target,
    };
    let _ = (rows, matched, kept, stayers);
    let truth = true_variance(&ctx, &mu, &v).unwrap();
    let graph = MoverGraph::new(n_firms, tt.clone(), hh.clone()).unwrap();
    let t0 = Instant::now();
    let paths = match config.as_str() {
        "full" => split_paths(&graph).unwrap(),
        "fast" => split_paths_fast(&graph).unwrap(),
        c if c.starts_with("multi") => split_paths_multi(&graph, c[5..].parse().unwrap()).unwrap(),
        _ => panic!("unknown config"),
    };
    certify_paths(&graph, &paths).unwrap();
    let path_seconds = t0.elapsed().as_secs_f64();
    let d = exact_ratios(&ctx).unwrap();
    let t0 = Instant::now();
    let plan = SplitPlan::build_with_d(
        &ctx,
        &paths,
        PlanOptions {
            rule,
            ..PlanOptions::default()
        },
        Some(&d),
    )
    .unwrap();
    let plan_seconds = t0.elapsed().as_secs_f64();
    let key = 0xD15_0000_u64 + n_firms as u64;
    let (mut rel, mut cover, mut first, mut corr, mut comp, mut theta, mut exc) =
        (vec![], 0_usize, 0.0, 0.0, 0.0, 0.0, 0_usize);
    let t0 = Instant::now();
    for draw in 1..=draws {
        let mut rng = Rng(key.wrapping_mul(0x1000_0000_0000_0001) ^ ((draw as u64) << 20));
        let y: Vec<f64> = mu
            .iter()
            .zip(&v)
            .map(|(&m, &s)| m + (0.6_f64).sqrt() * s.sqrt() * rng.t5())
            .collect();
        let r = plan.evaluate(&ctx, &paths, &y, BulkMode::Exact).unwrap();
        rel.push(r.variance / truth.variance);
        if r.variance > 0.0 && (r.theta - truth.theta).abs() <= 1.959964 * r.variance.sqrt() {
            cover += 1;
        }
        first += r.first / truth.variance;
        corr += 2.0 * (r.bulk + r.h_term + r.addback) / truth.variance;
        comp += r.comparator / truth.variance;
        theta += r.theta;
        exc = r.exceptional_pairs;
    }
    let eval_seconds = t0.elapsed().as_secs_f64() / draws as f64;
    let n = draws as f64;
    let mean = rel.iter().sum::<f64>() / n;
    let sd = (rel.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
    let mut sorted = rel.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let tel = &paths.telemetry;
    println!(
        "{{\"config\":\"{config}\",\"rule\":\"{:?}\",\"draws\":{draws},\"movers\":{},\"firms\":{n_firms},\"theta_true\":{:.10e},\"V_true\":{:.10e},\"two_paths\":{},\"one_path\":{},\"mean_route_length\":{:.3},\"max_column_load\":{},\"sum_squared_load\":{},\"exc_pairs\":{exc},\"V_over_true_mean\":{mean:.4},\"V_over_true_sd\":{sd:.4},\"V_over_true_q05\":{:.4},\"V_over_true_q25\":{:.4},\"V_over_true_median\":{:.4},\"V_over_true_q75\":{:.4},\"V_over_true_q95\":{:.4},\"share_nonpositive\":{:.4},\"coverage_95\":{:.4},\"first_over_true_mean\":{:.4},\"correction_over_true_mean\":{:.4},\"comparator_over_true_mean\":{:.4},\"theta_mean\":{:.10e},\"path_seconds\":{path_seconds:.2},\"plan_seconds\":{plan_seconds:.2},\"eval_seconds\":{eval_seconds:.2},\"V_over_true\":[{}]}}",
        rule, tt.len(), truth.theta, truth.variance, tel.two_paths, tel.one_path, tel.mean_route_length, tel.max_column_load, tel.sum_squared_load,
        quantile(&sorted, 0.05), quantile(&sorted, 0.25), quantile(&sorted, 0.5), quantile(&sorted, 0.75), quantile(&sorted, 0.95),
        rel.iter().filter(|&&x| x <= 0.0).count() as f64 / n, cover as f64 / n, first / n, corr / n, comp / n, theta / n,
        rel.iter().map(|x| format!("{x:.4}")).collect::<Vec<_>>().join(",")
    );
}
