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
    rmatrix: Option<(usize, usize, Vec<(usize, usize, f64)>)>,
    rows: Vec<[Vec<(u32, i8)>; 2]>,
    expect: HashMap<String, f64>,
    pdiag: Vec<f64>,
    bdiag: Vec<f64>,
    cy: Vec<f64>,
    mu: Vec<f64>,
    v: Vec<f64>,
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
        rmatrix: None,
        rows: vec![],
        expect: HashMap::new(),
        pdiag: vec![],
        bdiag: vec![],
        cy: vec![],
        mu: vec![],
        v: vec![],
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
            "rrows" => {
                f.rmatrix = Some((rest[0].parse().unwrap(), rest[1].parse().unwrap(), vec![]))
            }
            "rtrip" => f.rmatrix.as_mut().unwrap().2.push((
                rest[0].parse().unwrap(),
                rest[1].parse().unwrap(),
                rest[2].parse().unwrap(),
            )),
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
            "mu" => f.mu = floats(rest),
            "v" => f.v = floats(rest),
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

fn build_target(f: &Fixture, solver: &LaplacianSolver) -> Target {
    if let Some((rows, rank, trip)) = &f.rmatrix {
        let graph = MoverGraph::new(f.firms, f.tail.clone(), f.head.clone()).unwrap();
        let (component, _) = graph.components();
        let (target, info) = Target::low_rank(solver, &component, trip, *rows, 1e-10).unwrap();
        assert_eq!(info.rank, *rank, "effective rank");
        assert_eq!(info.submitted_rows, *rows);
        return target;
    }
    match &f.restricted {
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
    }
}

fn run(f: &Fixture, bulk: BulkMode) -> vckss_core::split_inference::SplitResult {
    let solver = LaplacianSolver::new(f.firms, &f.tail, &f.head, 1e-13).unwrap();
    let target = build_target(f, &solver);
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

#[test]
fn dense_plan_matches_streaming_route_and_reference() {
    use vckss_core::split_inference::{PlanOptions, SplitPlan};
    for name in fixture_names("") {
        let f = read(&name);
        let solver = LaplacianSolver::new(f.firms, &f.tail, &f.head, 1e-13).unwrap();
        let target = build_target(&f, &solver);
        let paths = SplitPaths::from_rows(f.rows.clone(), f.tail.len()).unwrap();
        let ctx = KernelContext {
            tail: &f.tail,
            head: &f.head,
            solver: &solver,
            target: &target,
        };
        let plan = SplitPlan::build(
            &ctx,
            &paths,
            PlanOptions {
                dense: true,
                ..PlanOptions::default()
            },
        )
        .unwrap();
        let r = plan.evaluate(&ctx, &paths, &f.y, BulkMode::Exact).unwrap();
        for (label, got) in [
            ("theta", r.theta),
            ("variance", r.variance),
            ("bulk", r.bulk),
        ] {
            close(&format!("{name} dense {label}"), got, f.expect[label], 1e-7);
        }
    }
}

#[test]
fn general_restrictions_match_dense_reference_term_by_term() {
    for name in fixture_names("lowrank_") {
        check_exact(&name);
    }
}

#[test]
fn nonestimable_restriction_is_refused() {
    let f = read("firmvar_00.txt");
    let solver = LaplacianSolver::new(f.firms, &f.tail, &f.head, 1e-13).unwrap();
    let graph = MoverGraph::new(f.firms, f.tail.clone(), f.head.clone()).unwrap();
    let (component, _) = graph.components();
    // A single firm effect is not identified in differences.
    assert!(Target::low_rank(&solver, &component, &[(0, 1, 1.0)], 1, 1e-10).is_err());
}

#[test]
fn restriction_test_withholds_nonpositive_and_unresolved_variances() {
    use vckss_core::split_inference::{restriction_test, SplitResult, Withheld};
    let mut r = SplitResult {
        theta: 2.0,
        variance: -1.0,
        ..SplitResult::default()
    };
    let t = restriction_test(&r, 10, 0.05);
    assert_eq!(t.withheld, Some(Withheld::NonpositiveVariance));
    assert!(t.p_upper.is_none() && t.se.is_none());
    r.variance = 1.0;
    let t = restriction_test(&r, 10, 0.05);
    assert!(t.withheld.is_none());
    assert!((t.z.unwrap() - 2.0).abs() < 1e-12);
    assert!((t.p_upper.unwrap() - 0.022_750_13).abs() < 1e-6);
    // z = 1.7 at V = 1.38; a bulk MCSE band of +-0.4 in V straddles 1.645.
    r.theta = 1.7 * 1.38_f64.sqrt();
    r.variance = 1.38;
    r.bulk_mcse = 0.1;
    let t = restriction_test(&r, 10, 0.05);
    assert_eq!(t.withheld, Some(Withheld::NumericallyUnresolved));
    assert!(t.p_upper.is_none());
}

#[test]
fn native_paths_reproduce_reference_paths_on_fixtures() {
    let mut identical = 0;
    let mut total = 0;
    for name in fixture_names("") {
        let f = read(&name);
        let graph = MoverGraph::new(f.firms, f.tail.clone(), f.head.clone()).unwrap();
        let paths = split_paths(&graph).unwrap();
        for (i, row) in f.rows.iter().enumerate() {
            total += 1;
            let mut same = true;
            for s in 0..2 {
                let (e, g) = paths.path(s, i);
                let mut native: Vec<(u32, i8)> = e.iter().copied().zip(g.iter().copied()).collect();
                let mut want = row[s].clone();
                native.sort();
                want.sort();
                same &= native == want;
            }
            identical += same as usize;
        }
    }
    println!("identical rows {identical} of {total}");
    assert_eq!(identical, total);
}

#[test]
fn exact_expectation_matches_reference_derivation() {
    use vckss_core::split_inference::{PlanOptions, SplitPlan};
    for name in fixture_names("") {
        let f = read(&name);
        let solver = LaplacianSolver::new(f.firms, &f.tail, &f.head, 1e-13).unwrap();
        let target = build_target(&f, &solver);
        let paths = SplitPaths::from_rows(f.rows.clone(), f.tail.len()).unwrap();
        let ctx = KernelContext {
            tail: &f.tail,
            head: &f.head,
            solver: &solver,
            target: &target,
        };
        let plan = SplitPlan::build(
            &ctx,
            &paths,
            PlanOptions {
                dense: true,
                ..PlanOptions::default()
            },
        )
        .unwrap();
        let e = plan
            .expectation(&paths, &f.mu, &f.v, f.expect["center"])
            .unwrap();
        close(
            &format!("{name} true variance"),
            e.truth,
            f.expect["true_variance"],
            1e-8,
        );
        close(
            &format!("{name} expectation"),
            e.expected,
            f.expect["expected_estimate"],
            1e-8,
        );
        assert!(e.missing_slack >= 0.0 && e.sign_dropped >= 0.0 && e.sign_widened >= -1e-12);
    }
}

#[test]
fn rerouted_pairs_match_reference() {
    use vckss_core::split_inference::{PlanOptions, SplitPlan};
    for name in fixture_names("") {
        let f = read(&name);
        let solver = LaplacianSolver::new(f.firms, &f.tail, &f.head, 1e-13).unwrap();
        let target = build_target(&f, &solver);
        let paths = SplitPaths::from_rows(f.rows.clone(), f.tail.len()).unwrap();
        let ctx = KernelContext {
            tail: &f.tail,
            head: &f.head,
            solver: &solver,
            target: &target,
        };
        let plan = SplitPlan::build(
            &ctx,
            &paths,
            PlanOptions {
                dense: true,
                reroute: true,
                ..PlanOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            plan.rerouted_pairs as f64, f.expect["rerouted_pairs"],
            "{name}"
        );
        let r = plan.evaluate(&ctx, &paths, &f.y, BulkMode::Exact).unwrap();
        close(
            &format!("{name} rerouted variance"),
            r.variance,
            f.expect["variance_rerouted"],
            1e-7,
        );
        let e = plan
            .expectation(&paths, &f.mu, &f.v, f.expect["center"])
            .unwrap();
        close(
            &format!("{name} rerouted expectation"),
            e.expected,
            f.expect["expected_rerouted"],
            1e-8,
        );
    }
}

/// Brute-force 2-edge-connected classes: edges e, f share a class iff each lies on a cycle
/// with the other (equivalently, removing any single edge keeps their endpoints connected).
fn connected_without(
    tail: &[u32],
    head: &[u32],
    firms: usize,
    removed: usize,
    a: u32,
    b: u32,
) -> bool {
    let mut seen = vec![false; firms];
    let mut stack = vec![a];
    seen[a as usize] = true;
    while let Some(v) = stack.pop() {
        for k in 0..tail.len() {
            if k == removed {
                continue;
            }
            for (x, y) in [(tail[k], head[k]), (head[k], tail[k])] {
                if x == v && !seen[y as usize] {
                    seen[y as usize] = true;
                    stack.push(y);
                }
            }
        }
    }
    seen[b as usize]
}

#[test]
fn leave_one_out_set_matches_brute_force() {
    use vckss_core::split_inference::driver::leave_one_out_set;
    let mut state = 0xC0FFEE_u64;
    let mut next = |m: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % m
    };
    for _ in 0..200 {
        let firms = 8;
        let (mut tail, mut head) = (Vec::new(), Vec::new());
        for _ in 0..(6 + next(8)) {
            let a = next(firms) as u32;
            let b = (a + 1 + next(firms - 1) as u32) % firms as u32;
            tail.push(a);
            head.push(b);
        }
        let (keep, map, n) = leave_one_out_set(firms as usize, &tail, &head);
        // Bridges by brute force.
        let bridge: Vec<bool> = (0..tail.len())
            .map(|k| !connected_without(&tail, &head, firms as usize, k, tail[k], head[k]))
            .collect();
        for k in 0..tail.len() {
            if keep[k] {
                assert!(!bridge[k], "kept a bridge");
            }
        }
        // Kept edges form one connected bridge-free set; no non-bridge edge attached to it is dropped.
        let kt: Vec<u32> = (0..tail.len())
            .filter(|&k| keep[k])
            .map(|k| map[tail[k] as usize])
            .collect();
        let kh: Vec<u32> = (0..tail.len())
            .filter(|&k| keep[k])
            .map(|k| map[head[k] as usize])
            .collect();
        if kt.is_empty() {
            continue;
        }
        for k in 0..kt.len() {
            assert!(connected_without(&kt, &kh, n, usize::MAX, kt[0], kt[k]));
            assert!(
                connected_without(&kt, &kh, n, k, kt[k], kh[k]),
                "pruned set has a bridge"
            );
        }
        // Largest by edges among the 2-edge-connected classes: compare with every class size.
        let mut best = 0;
        for k in 0..tail.len() {
            if bridge[k] {
                continue;
            }
            let class = (0..tail.len())
                .filter(|&f| {
                    !bridge[f]
                        && connected_without(
                            &(0..tail.len())
                                .filter(|&g| !bridge[g])
                                .map(|g| tail[g])
                                .collect::<Vec<_>>(),
                            &(0..tail.len())
                                .filter(|&g| !bridge[g])
                                .map(|g| head[g])
                                .collect::<Vec<_>>(),
                            firms as usize,
                            usize::MAX,
                            tail[k],
                            tail[f],
                        )
                })
                .count();
            best = best.max(class);
        }
        assert_eq!(kt.len(), best);
    }
}

#[test]
fn sketched_plan_converges_to_exact_variance() {
    use vckss_core::split_inference::{PlanOptions, SketchOptions, SplitPlan};
    for name in fixture_names("firmvar_") {
        let f = read(&name);
        let solver = LaplacianSolver::new(f.firms, &f.tail, &f.head, 1e-13).unwrap();
        let target = build_target(&f, &solver);
        let paths = SplitPaths::from_rows(f.rows.clone(), f.tail.len()).unwrap();
        let ctx = KernelContext {
            tail: &f.tail,
            head: &f.head,
            solver: &solver,
            target: &target,
        };
        let plan = SplitPlan::build_sketched(
            &ctx,
            &paths,
            PlanOptions::default(),
            SketchOptions {
                diagonal_probes: 20_000,
                entry_probes: 20_000,
                seed: 11,
                refine_sd: 0.0,
            },
        )
        .unwrap();
        let r = plan
            .evaluate(
                &ctx,
                &paths,
                &f.y,
                BulkMode::SignedStrata {
                    draws: 4000,
                    seed: 3,
                },
            )
            .unwrap();
        let rel = (r.variance - f.expect["variance"]).abs() / f.expect["variance"].abs();
        println!(
            "{name}: sketched {:.6e} exact {:.6e} rel {:.3e} theta rel {:.3e}",
            r.variance,
            f.expect["variance"],
            rel,
            (r.theta - f.expect["theta"]).abs() / f.expect["theta"].abs()
        );
        assert!(rel < 0.05, "{name}: relative error {rel}");
    }
}

#[test]
fn mixed_rule_matches_reference_term_by_term() {
    use vckss_core::split_inference::{PairRule, PlanOptions, SplitPlan};
    for name in fixture_names("") {
        let f = read(&name);
        let solver = LaplacianSolver::new(f.firms, &f.tail, &f.head, 1e-13).unwrap();
        let target = build_target(&f, &solver);
        let paths = SplitPaths::from_rows(f.rows.clone(), f.tail.len()).unwrap();
        let ctx = KernelContext {
            tail: &f.tail,
            head: &f.head,
            solver: &solver,
            target: &target,
        };
        for dense in [false, true] {
            let plan = SplitPlan::build(
                &ctx,
                &paths,
                PlanOptions {
                    dense,
                    rule: PairRule::Mixed,
                    ..PlanOptions::default()
                },
            )
            .unwrap();
            let r = plan.evaluate(&ctx, &paths, &f.y, BulkMode::Exact).unwrap();
            for (label, got) in [
                ("variance", r.variance),
                ("bulk", r.bulk),
                ("h_term", r.h_term),
                ("addback", r.addback),
            ] {
                let want = f.expect[&format!("{label}_mixed")];
                close(
                    &format!("{name} mixed dense={dense} {label}"),
                    got,
                    want,
                    1e-7,
                );
            }
            assert_eq!(
                2.0 * r.exceptional_pairs as f64,
                f.expect["exceptional_pairs_mixed"],
                "{name} mixed frame"
            );
            if dense {
                let e = plan
                    .expectation(&paths, &f.mu, &f.v, f.expect["center"])
                    .unwrap();
                close(
                    &format!("{name} mixed expectation"),
                    e.expected,
                    f.expect["expected_mixed"],
                    1e-8,
                );
            }
            let s = plan
                .evaluate(
                    &ctx,
                    &paths,
                    &f.y,
                    BulkMode::SignedStrata {
                        draws: 4000,
                        seed: 5,
                    },
                )
                .unwrap();
            assert!(
                (s.bulk - f.expect["bulk_mixed"]).abs() <= 5.0 * s.bulk_mcse + 1e-9,
                "{name} mixed strata bulk {} vs {} (mcse {})",
                s.bulk,
                f.expect["bulk_mixed"],
                s.bulk_mcse
            );
        }
    }
}
