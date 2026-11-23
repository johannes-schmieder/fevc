// SPDX-License-Identifier: MIT

//! Known-mean diagnostic of the two-period match bound on one simulated outcome draw.
//!
//! Input: tab-separated, one line per worker,
//!     worker firm1 firm2 y1 y2 mu1 mu2 var1 var2 cov12
//! with the true record means and match covariances of the draw's DGP (cov12 = 0 for movers;
//! firm ids are arbitrary integers). One call returns the feasible bound with the leave-out
//! fit (`fit`) and with `--shrink S` (`shrink`), the oracle variants and the worker-level max
//! versions; see `match_bound_diagnostic`. Prints aggregate `key<TAB>value` lines only.
//!
//! match_known_mean FILE [--shrink S] [--threads N]

use std::collections::HashMap;
use std::time::Instant;

use vckss_core::split_inference::levels::{
    match_bound_diagnostic, DIAGNOSTIC_KERNELS, MAX_JUSTIFIED, U_VARIANTS,
};
use vckss_core::split_inference::{LevelRows, MatchBoundOptions};

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    let (mut file, mut shrink, mut threads) = (None, 1.0_f64, 1_usize);
    let mut k = 1;
    while k < argv.len() {
        match argv[k].as_str() {
            "--shrink" => {
                shrink = argv[k + 1].parse().expect("--shrink S");
                k += 1;
            }
            "--threads" => {
                threads = argv[k + 1].parse().expect("--threads N");
                k += 1;
            }
            path => file = Some(path.to_string()),
        }
        k += 1;
    }
    let file = file.expect("usage: match_known_mean FILE [--shrink S] [--threads N]");
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build_global()
        .unwrap();

    let t_read = Instant::now();
    let text = std::fs::read_to_string(&file).expect("read input");
    let mut firm_of: HashMap<i64, u32> = HashMap::new();
    let (mut f1, mut f2) = (vec![], vec![]);
    let mut v: [Vec<f64>; 7] = Default::default();
    let mut omega = vec![];
    for (line_no, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        assert!(
            parts.len() == 10,
            "line {}: expected 10 fields",
            line_no + 1
        );
        for (col, out) in [(1, &mut f1), (2, &mut f2)] {
            let id: i64 = parts[col].trim().parse().expect("integer firm id");
            let next = firm_of.len() as u32;
            out.push(*firm_of.entry(id).or_insert(next));
        }
        let x: Vec<f64> = parts[3..]
            .iter()
            .map(|s| s.trim().parse().expect("numeric field"))
            .collect();
        for c in 0..4 {
            v[c].push(x[c]);
        }
        omega.push([x[4], x[5], x[6]]);
    }
    let seconds_read = t_read.elapsed().as_secs_f64();
    let rows = LevelRows {
        firm1: &f1,
        firm2: &f2,
        y1: &v[0],
        y2: &v[1],
        n_firms: firm_of.len(),
    };
    let options = MatchBoundOptions {
        shrink,
        ..MatchBoundOptions::default()
    };
    let out = match_bound_diagnostic(&rows, &v[2], &v[3], &omega, options).expect("diagnostic");

    let n = f1.len();
    let input_movers = (0..n).filter(|&i| f1[i] != f2[i]).count();
    let kept = out.keep.iter().filter(|&&k| k).count();
    println!("workers\t{n}");
    println!("input_movers\t{input_movers}");
    println!("input_firms\t{}", firm_of.len());
    println!("movers\t{}", out.movers);
    println!("stayers\t{}", out.stayers);
    println!("firms\t{}", out.firms);
    println!("dropped\t{}", n - kept);
    println!("shrink\t{shrink:.17e}");
    println!("threads\t{threads}");
    println!("solves\t{}", out.solves);
    println!("load_error\t{:.3e}", out.load_error);
    for (k, name) in DIAGNOSTIC_KERNELS.iter().enumerate() {
        let kd = &out.kernels[k];
        println!("{name}.max_justified\t{}", u8::from(MAX_JUSTIFIED[k]));
        println!("{name}.T\t{:.17e}", kd.estimate);
        println!("{name}.theta\t{:.17e}", kd.theta);
        let mut parts = vec![("L".to_string(), kd.l), ("Qhat".to_string(), kd.qhat)];
        parts.extend(
            U_VARIANTS
                .iter()
                .zip(kd.u)
                .map(|(v, u)| (format!("U_{v}"), u)),
        );
        for (key, [mover, stayer]) in parts {
            println!("{name}.{key}\t{:.17e}", mover + stayer);
            println!("{name}.{key}_mover\t{mover:.17e}");
            println!("{name}.{key}_stayer\t{stayer:.17e}");
        }
    }
    println!("seconds_read\t{seconds_read:.3}");
    println!("seconds_diagonals\t{:.3}", out.seconds_diagonals);
    println!("seconds_scores\t{:.3}", out.seconds_scores);
    println!("seconds_diagnostic\t{:.3}", out.seconds);
}
