// SPDX-License-Identifier: MIT

//! Time of the plan of the split-sample standard errors, and a fingerprint of its predictions.
//!
//! cargo run --release -p vckss-core --example split_plan_bench -- FILE.csv THREADS [REPS]
//!
//! The file has the columns worker and firm; every row is one match of a mover.

use std::time::Instant;

use vckss_core::split_panel::{
    predictions, Network, PanelOptions, PanelUnits, PredictionOptions, SplitPanel,
};

fn dense(ids: &[u64]) -> (Vec<u32>, usize) {
    let mut levels = ids.to_vec();
    levels.sort_unstable();
    levels.dedup();
    let index = ids
        .iter()
        .map(|x| levels.binary_search(x).unwrap() as u32)
        .collect();
    (index, levels.len())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let text = std::fs::read_to_string(&args[0]).expect("input");
    let threads: usize = args.get(1).map_or(16, |x| x.parse().unwrap());
    let reps: usize = args.get(2).map_or(1, |x| x.parse().unwrap());
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().unwrap().split(',').collect();
    let column = |name: &str| header.iter().position(|x| *x == name).expect("column");
    let (w, f) = (column("worker"), column("firm"));
    let rows: Vec<(u64, u64)> = lines
        .map(|line| {
            let x: Vec<&str> = line.split(',').collect();
            (x[w].parse().unwrap(), x[f].parse().unwrap())
        })
        .collect();
    let (worker, workers) = dense(&rows.iter().map(|x| x.0).collect::<Vec<_>>());
    let (firm, firms) = dense(&rows.iter().map(|x| x.1).collect::<Vec<_>>());
    let mass = vec![1.0; rows.len()];
    let units = PanelUnits {
        outcome: &[],
        worker: &worker,
        firm: &firm,
        mass: &mass,
        movers: rows.len(),
        workers,
        firms,
    };
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap();
    for rep in 0..reps {
        let network = Network::new(units).unwrap();
        let start = Instant::now();
        let paths = pool
            .install(|| predictions(&network.graph, PredictionOptions::default()))
            .unwrap();
        let search = start.elapsed().as_secs_f64();
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        let mut add = |x: u64| hash = (hash ^ x).wrapping_mul(0x0100_0000_01b3).rotate_left(17);
        for s in 0..2 {
            paths.offsets[s].iter().for_each(|&x| add(x as u64));
            paths.edges[s].iter().for_each(|&x| add(u64::from(x)));
            paths.weights[s].iter().for_each(|&x| add(x.to_bits()));
        }
        let start = Instant::now();
        let options = PanelOptions {
            threads,
            ..PanelOptions::default()
        };
        let panel = SplitPanel::plan(units, options).unwrap();
        println!(
            "rep {rep}: matches {} predictions {search:.2}s whole plan {:.2}s edges used {} fingerprint {hash:016x}",
            rows.len(),
            start.elapsed().as_secs_f64(),
            paths.edges[0].len() + paths.edges[1].len(),
        );
        drop(panel);
    }
}
