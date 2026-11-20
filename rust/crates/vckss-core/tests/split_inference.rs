// SPDX-License-Identifier: MIT

//! Native split-sample inference against the dense Python reference and exhaustive cuts.

use std::collections::HashMap;
use std::path::PathBuf;

use vckss_core::split_inference::{
    certify_paths, split_paths, split_variance, BulkMode, KernelContext, LaplacianSolver,
    MoverGraph, SplitOptions, SplitPaths, Target, WitnessStatus,
};

struct Fixture {
    firms: usize,
    tail: Vec<u32>,
    head: Vec<u32>,
    mass: Vec<f64>,
    y: Vec<f64>,
    restricted: Option<(usize, usize, Vec<u32>)>,
    rows: Vec<[Vec<(u32, i8)>; 2]>,
    expect: HashMap<String, f64>,
    pdiag: Vec<f64>,
    bdiag: Vec<f64>,
    cy: Vec<f64>,
}

fn floats(parts: &[&str]) -> Vec<f64> {
    parts.iter().map(|x| x.parse().unwrap()).collect()
}

fn read(name: &str) -> Fixture {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/split_inference")
        .join(name);
    let text = std::fs::read_to_string(path).unwrap();
    let mut f = Fixture {
        firms: 0,
        tail: vec![],
        head: vec![],
        mass: vec![],
        y: vec![],
        restricted: None,
        rows: vec![],
        expect: HashMap::new(),
        pdiag: vec![],
        bdiag: vec![],
        cy: vec![],
    };
    let mut pending: Vec<Vec<(u32, i8)>> = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let (tag, rest) = (parts[0], &parts[1..]);
        match tag {
            "firms" => f.firms = rest[0].parse().unwrap(),
            "edges" => {}
            "tail" => f.tail = rest.iter().map(|x| x.parse().unwrap()).collect(),
            "head" => f.head = rest.iter().map(|x| x.parse().unwrap()).collect(),
            "mass" => f.mass = floats(rest),
            "y" => f.y = floats(rest),
            "restricted" => {
                f.restricted = Some((rest[0].parse().unwrap(), rest[1].parse().unwrap(), vec![]))
            }
            "map" => {
                f.restricted.as_mut().unwrap().2 = rest.iter().map(|x| x.parse().unwrap()).collect()
            }
            "p1" | "p2" => {
                let path: Vec<(u32, i8)> = if rest == ["-"] {
                    vec![]
                } else {
                    rest.iter()
                        .map(|x| {
                            let (e, s) = x.split_once(':').unwrap();
                            (e.parse().unwrap(), s.parse().unwrap())
                        })
                        .collect()
                };
                pending.push(path);
                if tag == "p2" {
                    let p2 = pending.pop().unwrap();
                    let p1 = pending.pop().unwrap();
                    f.rows.push([p1, p2]);
                }
            }
            "expect" => {
                f.expect
                    .insert(rest[0].to_string(), rest[1].parse().unwrap());
            }
            "pdiag" => f.pdiag = floats(rest),
            "bdiag" => f.bdiag = floats(rest),
            "cy" => f.cy = floats(rest),
            _ => panic!("unknown tag {tag}"),
        }
    }
    f
}

fn close(label: &str, got: f64, want: f64, rel: f64) {
    let scale = want.abs().max(1e-12);
    assert!(
        (got - want).abs() <= rel * scale + 1e-11,
        "{label}: native {got:.15e} reference {want:.15e}"
    );
}

fn fixture_names(prefix: &str) -> Vec<String> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/split_inference");
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with(prefix))
        .collect();
    names.sort();
    assert!(!names.is_empty());
    names
}

fn run(f: &Fixture, bulk: BulkMode) -> vckss_core::split_inference::SplitResult {
    let solver = LaplacianSolver::new(f.firms, &f.tail, &f.head, 1e-13).unwrap();
    let target = match &f.restricted {
        None => Target::firm_variance(f.mass.clone()).unwrap(),
        Some((firms, rank, map)) => {
            let rt: Vec<u32> = f.tail.iter().map(|&a| map[a as usize]).collect();
            let rh: Vec<u32> = f.head.iter().map(|&a| map[a as usize]).collect();
            Target::Equality {
                restricted: Box::new(LaplacianSolver::new(*firms, &rt, &rh, 1e-13).unwrap()),
                map: map.clone(),
                rank: *rank,
            }
        }
    };
    let graph = MoverGraph::new(f.firms, f.tail.clone(), f.head.clone()).unwrap();
    let paths = SplitPaths::from_rows(f.rows.clone(), f.tail.len()).unwrap();
    certify_paths(&graph, &paths).unwrap();
    let ctx = KernelContext {
        tail: &f.tail,
        head: &f.head,
        solver: &solver,
        target: &target,
    };
    split_variance(
        &ctx,
        &paths,
        &f.y,
        SplitOptions {
            bulk,
            ..SplitOptions::default()
        },
    )
    .unwrap()
}

fn check_exact(name: &str) {
    let f = read(name);
    let r = run(&f, BulkMode::Exact);
    for (i, (&p, &b)) in f.pdiag.iter().zip(&f.bdiag).enumerate() {
        close(&format!("{name} P_{i}{i}"), r.p_diag[i], p, 1e-9);
        close(&format!("{name} B_{i}{i}"), r.b_diag[i], b, 1e-8);
        close(&format!("{name} (Cy)_{i}"), r.cy[i], f.cy[i], 1e-8);
    }
    for (label, got) in [
        ("theta", r.theta),
        ("variance", r.variance),
        ("first", r.first),
        ("bulk", r.bulk),
        ("h_term", r.h_term),
        ("addback", r.addback),
    ] {
        close(&format!("{name} {label}"), got, f.expect[label], 1e-7);
    }
    assert_eq!(
        2.0 * r.exceptional_pairs as f64,
        f.expect["exceptional_pairs"],
        "{name} frame (ordered)"
    );
    assert_eq!(
        r.missing_rows as f64, f.expect["missing_rows"],
        "{name} missing"
    );
}

#[test]
fn firm_variance_matches_dense_reference_term_by_term() {
    for name in fixture_names("firmvar_") {
        check_exact(&name);
    }
}

#[test]
fn equality_restriction_matches_dense_reference_term_by_term() {
    for name in fixture_names("equality_") {
        check_exact(&name);
    }
}

#[test]
fn signed_strata_bulk_converges_to_exact_bulk() {
    for name in fixture_names("") {
        let f = read(&name);
        let r = run(
            &f,
            BulkMode::SignedStrata {
                draws: 4000,
                seed: 17,
            },
        );
        let tol = 5.0 * r.bulk_mcse + 1e-9;
        assert!(
            (r.bulk - f.expect["bulk"]).abs() <= tol,
            "{name}: strata {} exact {} mcse {}",
            r.bulk,
            f.expect["bulk"],
            r.bulk_mcse
        );
        close(
            &format!("{name} theta via operator"),
            r.theta,
            f.expect["theta"],
            1e-8,
        );
        close(
            &format!("{name} first via operator"),
            r.first,
            f.expect["first"],
            1e-7,
        );
    }
}

/// Exhaustive s-t min cut after removing the focal edge (independent oracle).
fn min_cut(tail: &[u32], head: &[u32], firms: usize, focal: usize) -> usize {
    let (s, t) = (tail[focal] as usize, head[focal] as usize);
    let others: Vec<usize> = (0..firms).filter(|&v| v != s && v != t).collect();
    let mut best = usize::MAX;
    for mask in 0..(1_u32 << others.len()) {
        let mut side = vec![false; firms];
        side[s] = true;
        for (b, &v) in others.iter().enumerate() {
            if (mask >> b) & 1 == 1 {
                side[v] = true;
            }
        }
        let crossing = (0..tail.len())
            .filter(|&k| k != focal && side[tail[k] as usize] != side[head[k] as usize])
            .count();
        best = best.min(crossing);
    }
    best
}

#[test]
fn native_witnesses_match_exhaustive_cuts_and_certify() {
    let mut state = 0x5EED_u64;
    let mut next = |m: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % m
    };
    let mut checked = 0;
    for _ in 0..80 {
        let firms = 7;
        let mut tail = Vec::new();
        let mut head = Vec::new();
        for _ in 0..12 {
            let a = next(firms as u64) as u32;
            let mut b = next(firms as u64) as u32;
            if a == b {
                b = (a + 1) % firms as u32;
            }
            tail.push(a);
            head.push(b);
        }
        let graph = MoverGraph::new(firms, tail.clone(), head.clone()).unwrap();
        let paths = split_paths(&graph).unwrap();
        certify_paths(&graph, &paths).unwrap();
        for focal in 0..tail.len() {
            let want = min_cut(&tail, &head, firms, focal).min(2);
            let got = match paths.status[focal] {
                WitnessStatus::None => 0,
                WitnessStatus::One => 1,
                WitnessStatus::Two => 2,
            };
            assert_eq!(got, want, "focal {focal}");
            checked += 1;
        }
    }
    assert_eq!(checked, 960);
}
