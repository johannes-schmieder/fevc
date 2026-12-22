// SPDX-License-Identifier: MIT

//! Cost of the prediction sets of the general-panel split variance on Veneto-like panels.
//!
//! cargo run --release -p vckss-core --example split_panel_plan -- WORKERS FIRMS [PATHS] [PARALLEL] [CAP] [THREADS]

use std::time::Instant;

use vckss_core::split_inference::{certify_paths, driver::bridges};
use vckss_core::split_panel::{predictions, Network, PanelUnits, PredictionOptions};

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
}

/// Mover units (worker, firm) with the six-year Veneto mix: of all workers 29, 8.5 and 2.5 per
/// cent have two, three and four matches. Pareto firm sizes, moves mostly within regions of
/// about 250 firms.
fn movers(workers: usize, firms: usize, rng: &mut Rng) -> (Vec<u32>, Vec<u32>) {
    let regions = (firms / 250).max(1);
    let mut cumulative: Vec<Vec<f64>> = vec![Vec::new(); regions];
    for _ in 0..firms.div_ceil(regions) {
        for c in &mut cumulative {
            let size = (1.0 - rng.uniform()).powf(-1.0 / 1.3);
            let last = c.last().copied().unwrap_or(0.0);
            c.push(last + size);
        }
    }
    let per_region = cumulative[0].len();
    let total: Vec<f64> = cumulative.iter().map(|c| *c.last().unwrap()).collect();
    let mut region_cumulative = Vec::new();
    let mut sum = 0.0;
    for t in &total {
        sum += t;
        region_cumulative.push(sum);
    }
    let (mut w_out, mut f_out) = (Vec::new(), Vec::new());
    for w in 0..workers {
        let u = rng.uniform();
        let matches = match u {
            u if u < 0.60 => continue,
            u if u < 0.89 => 2,
            u if u < 0.975 => 3,
            _ => 4,
        };
        let mut used: Vec<u32> = Vec::new();
        let mut region = usize::MAX;
        while used.len() < matches {
            if region == usize::MAX || rng.uniform() < 0.15 {
                let x = rng.uniform() * sum;
                region = region_cumulative
                    .partition_point(|&c| c < x)
                    .min(regions - 1);
            }
            let x = rng.uniform() * total[region];
            let k = cumulative[region]
                .partition_point(|&c| c < x)
                .min(per_region - 1);
            let f = (region * per_region + k) as u32;
            if !used.contains(&f) {
                used.push(f);
                w_out.push(w as u32);
                f_out.push(f);
            }
        }
    }
    (w_out, f_out)
}

/// Movers' units in the largest component with every bridge removed, to a fixed point.
fn prune(mut w: Vec<u32>, mut f: Vec<u32>, workers: usize, firms: usize) -> (Vec<u32>, Vec<u32>) {
    loop {
        let head: Vec<u32> = w.iter().map(|&x| firms as u32 + x).collect();
        let bridge = bridges(firms + workers, &f, &head);
        let mut parent: Vec<u32> = (0..(firms + workers) as u32).collect();
        fn find(p: &mut [u32], mut x: u32) -> u32 {
            while p[x as usize] != x {
                p[x as usize] = p[p[x as usize] as usize];
                x = p[x as usize];
            }
            x
        }
        for k in 0..w.len() {
            if !bridge[k] {
                let (a, b) = (find(&mut parent, f[k]), find(&mut parent, head[k]));
                parent[a as usize] = b;
            }
        }
        let mut size = vec![0_usize; firms + workers];
        for k in 0..w.len() {
            if !bridge[k] {
                size[find(&mut parent, f[k]) as usize] += 1;
            }
        }
        let best = (0..size.len()).max_by_key(|&c| size[c]).unwrap() as u32;
        let mut keep: Vec<bool> = (0..w.len())
            .map(|k| !bridge[k] && find(&mut parent, f[k]) == best)
            .collect();
        let mut count = vec![0_u32; workers];
        for k in 0..w.len() {
            count[w[k] as usize] += u32::from(keep[k]);
        }
        for k in 0..w.len() {
            keep[k] &= count[w[k] as usize] >= 2;
        }
        let before = w.len();
        let mut it = keep.iter();
        w.retain(|_| *it.next().unwrap());
        let mut it = keep.iter();
        f.retain(|_| *it.next().unwrap());
        if w.len() == before {
            return (w, f);
        }
    }
}

fn main() {
    let a: Vec<usize> = std::env::args()
        .skip(1)
        .map(|x| x.parse().unwrap())
        .collect();
    let (workers, firms) = (a[0], a[1]);
    let paths_max = a.get(2).copied().unwrap_or(6);
    let parallel = a.get(3).copied().unwrap_or(3);
    let cap = a.get(4).copied().unwrap_or(40);
    let threads = a.get(5).copied().unwrap_or(16);
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build_global()
        .unwrap();
    let mut rng = Rng(20261216);
    let (w, f) = movers(workers, firms, &mut rng);
    let drawn = w.len();
    let t = Instant::now();
    let (w, f) = prune(w, f, workers, firms);
    let prune_s = t.elapsed().as_secs_f64();
    let mass = vec![1.0; w.len()];
    let t = Instant::now();
    let net = Network::new(PanelUnits {
        outcome: &[],
        worker: &w,
        firm: &f,
        mass: &mass,
        movers: w.len(),
        workers,
        firms,
    })
    .unwrap();
    let net_s = t.elapsed().as_secs_f64();
    let t = Instant::now();
    let options = PredictionOptions {
        paths: paths_max,
        parallel,
        cap,
        ..PredictionOptions::default()
    };
    let paths = predictions(&net.graph, options).unwrap();
    let plan_s = t.elapsed().as_secs_f64();
    certify_paths(&net.graph, &paths).unwrap();
    let two = paths.offsets[1].windows(2).filter(|x| x[1] > x[0]).count();
    let mean = [
        paths.edges[0].len() as f64 / net.edges() as f64,
        paths.edges[1].len() as f64 / two as f64,
    ];
    let square: f64 = (0..2)
        .map(|s| paths.weights[s].iter().map(|w| w * w).sum::<f64>())
        .sum::<f64>()
        / (net.edges() + two) as f64;
    let mut load = vec![0_u64; net.edges()];
    for s in 0..2 {
        for &e in &paths.edges[s] {
            load[e as usize] += 1;
        }
    }
    let pairs: u64 = load.iter().map(|d| d * d.saturating_sub(1) / 2).sum();
    println!(
        "units {drawn}->{} edges {} (contrasts {}) prune {prune_s:.2}s network {net_s:.2}s | plan {plan_s:.2}s \
         sizes {:.1}/{:.1} one-path {} mean sum of squared weights {square:.3} | support entries {:.2}M shared pairs {:.1}M max load {}",
        w.len(),
        net.edges(),
        net.contrasts,
        mean[0],
        mean[1],
        net.edges() - two,
        (paths.edges[0].len() + paths.edges[1].len()) as f64 / 1e6,
        pairs as f64 / 1e6,
        load.iter().max().unwrap(),
    );
}
