// SPDX-License-Identifier: MIT

//! Exact oracle for the differenced split-sample target under a known DGP (private data).
//!
//! Reads a two-period CS_Leave file (8 tab-separated columns: id, firm, y, ..., year; sorted
//! by id then year) and a DGP mover table (id, firm_1999, firm_2001, dpsi, sigma), builds the
//! design exactly as `fevc_split` does (workers in id order, firms indexed by sorted id,
//! leave-one-out pruning, person-year masses including stayers), and prints one JSON line of
//! aggregates: theta = mu'C mu and the exact variance 4 sum (C mu)^2 v + 2 sum C^2 v v with
//! mu = dpsi and v = sigma. No row-level values are printed.
//!
//! split_inference_oracle CS_FILE DGP_MOVERS THREADS

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader};

use vckss_core::split_inference::driver::leave_one_out_set;
use vckss_core::split_inference::{true_variance, KernelContext, LaplacianSolver, Target};

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    let (cs, dgp, threads) = (&argv[1], &argv[2], argv[3].parse::<usize>().unwrap());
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
    let r = true_variance(&ctx, &mu, &v).unwrap();
    println!(
        "{{\"rows\":{rows},\"workers\":{},\"movers_in_dgp\":{matched},\"movers\":{kept},\"stayers\":{stayers},\"firms\":{n_firms},\"theta_true\":{:.12e},\"linear\":{:.10e},\"quadratic\":{:.10e},\"variance\":{:.10e},\"se_true\":{:.10e},\"linear_share\":{:.4},\"seconds\":{:.1}}}",
        workers.len(), r.theta, r.linear, r.quadratic, r.variance, r.variance.sqrt(), r.linear / r.variance, r.seconds
    );
}
