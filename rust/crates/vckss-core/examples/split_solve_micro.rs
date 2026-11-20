// SPDX-License-Identifier: MIT
//! Micro timing of one CMG solve, matvec and preconditioner apply (development diagnostic).
use cmg::{CmgOptions, CmgPreconditioner, Laplacian};
use std::time::Instant;
fn main() {
    let n: usize = 4800;
    let m = 19000;
    let mut s = 12345u64;
    let mut r = || {
        s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (s >> 33) as usize
    };
    let mut edges = Vec::new();
    for k in 0..m {
        let a = if k < n - 1 { k } else { r() % n };
        let b = if k < n - 1 { k + 1 } else { r() % n };
        if a != b {
            edges.push((a, b, 1.0));
        }
    }
    let g = Laplacian::from_edges(n, edges.iter().copied()).unwrap();
    let t = Instant::now();
    let p = CmgPreconditioner::build(
        &g,
        CmgOptions {
            direct_threshold: std::env::args().nth(1).map_or(700, |x| x.parse().unwrap()),
            ..CmgOptions::default()
        },
    )
    .unwrap();
    println!(
        "build {:.4}s levels {}",
        t.elapsed().as_secs_f64(),
        p.hierarchy().levels().len()
    );
    let mut rhs = vec![0.0; n];
    rhs[0] = 1.0;
    rhs[n / 2] = -1.0;
    let mut out = vec![0.0; n];
    let t = Instant::now();
    for _ in 0..1000 {
        g.matvec_into(&rhs, &mut out).unwrap();
    }
    println!("matvec {:.1} us", t.elapsed().as_secs_f64() * 1e3);
    let mut ws = p.workspace();
    let t = Instant::now();
    for _ in 0..1000 {
        p.apply_into(&rhs, &mut out, &mut ws).unwrap();
    }
    println!("precond apply {:.1} us", t.elapsed().as_secs_f64() * 1e3);
    let mut pw = cmg::PcgWorkspace::new(&p);
    let opts = cmg::PcgOptions {
        relative_tolerance: 1e-10,
        ..cmg::PcgOptions::default()
    };
    let t = Instant::now();
    let mut it = 0;
    for _ in 0..200 {
        let res =
            cmg::solve_pcg_with(&g, &p, &rhs, opts, &mut pw, cmg::SolveContext::default()).unwrap();
        it += res.iterations();
    }
    println!(
        "solve {:.1} us, iterations {}",
        t.elapsed().as_secs_f64() * 1e6 / 200.0,
        it / 200
    );
}
