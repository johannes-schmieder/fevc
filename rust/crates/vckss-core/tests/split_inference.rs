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
    wrows: Vec<[Vec<(u32, f64)>; 2]>,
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
        wrows: vec![],
        expect: HashMap::new(),
        pdiag: vec![],
        bdiag: vec![],
        cy: vec![],
        mu: vec![],
        v: vec![],
    };
    let mut pending: Vec<Vec<(u32, f64)>> = Vec::new();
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
                let path: Vec<(u32, f64)> = if rest == ["-"] {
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
                    let sign = |p: &Vec<(u32, f64)>| -> Vec<(u32, i8)> {
                        p.iter()
                            .map(|&(e, w)| (e, if w > 0.0 { 1 } else { -1 }))
                            .collect()
                    };
                    f.rows.push([sign(&p1), sign(&p2)]);
                    f.wrows.push([p1, p2]);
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
        // Weighted (averaged) fixtures are not single-path supports; only their own tests read them.
        .filter(|n| n.starts_with(prefix) && (prefix == "wmulti_" || !n.starts_with("wmulti_")))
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

fn status_count(s: WitnessStatus) -> usize {
    match s {
        WitnessStatus::None => 0,
        WitnessStatus::One => 1,
        WitnessStatus::Two => 2,
    }
}

#[test]
fn dyad_fast_paths_match_exhaustive_cuts_on_multigraphs() {
    use vckss_core::split_inference::split_paths_dyads;
    let mut state = 0xD1AD_u64;
    let mut next = |m: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % m
    };
    let mut checked = 0;
    let mut classes = [0_usize; 4];
    for _ in 0..150 {
        let firms = 6;
        let (mut tail, mut head) = (Vec::new(), Vec::new());
        for _ in 0..(4 + next(5)) {
            let a = next(firms) as u32;
            let b = (a + 1 + next(firms - 1) as u32) % firms as u32;
            // Multiplicity 1-5 with random orientations (parallel and antiparallel workers).
            for _ in 0..(1 + next(5)) {
                if next(2) == 0 {
                    tail.push(a);
                    head.push(b);
                } else {
                    tail.push(b);
                    head.push(a);
                }
            }
        }
        let graph = MoverGraph::new(firms as usize, tail.clone(), head.clone()).unwrap();
        let paths = split_paths_dyads(&graph).unwrap();
        certify_paths(&graph, &paths).unwrap();
        for k in 0..4 {
            classes[k] += paths.telemetry.dyad_rows[k];
        }
        for focal in 0..tail.len() {
            let want = min_cut(&tail, &head, firms as usize, focal).min(2);
            assert_eq!(status_count(paths.status[focal]), want, "focal {focal}");
            checked += 1;
        }
    }
    assert!(
        classes.iter().all(|&c| c > 0),
        "every dyad class exercised: {classes:?}"
    );
    assert!(checked > 1000);
}

#[test]
fn dyad_fixtures_k33_parallel_bridge_orientation() {
    use vckss_core::split_inference::split_paths_dyads;
    // K3,3: every mover has two disjoint alternatives although no two spanning trees exist.
    let (mut t, mut h) = (Vec::new(), Vec::new());
    for a in 0..3_u32 {
        for b in 3..6_u32 {
            t.push(a);
            h.push(b);
        }
    }
    let g = MoverGraph::new(6, t, h).unwrap();
    let p = split_paths_dyads(&g).unwrap();
    certify_paths(&g, &p).unwrap();
    assert!(p.status.iter().all(|&s| s == WitnessStatus::Two));
    // Isolated dyad with 3 workers (one reversed): all two-path, all pairs mutual.
    let g3 = MoverGraph::new(2, vec![0, 1, 0], vec![1, 0, 1]).unwrap();
    let p3 = split_paths_dyads(&g3).unwrap();
    certify_paths(&g3, &p3).unwrap();
    assert!(p3.status.iter().all(|&s| s == WitnessStatus::Two));
    assert_eq!(p3.telemetry.mutual_peer_pairs, 6);
    // Five workers: no mutual pairs and each worker used once per slot.
    let g5 = MoverGraph::new(2, vec![0, 1, 0, 0, 1], vec![1, 0, 1, 1, 0]).unwrap();
    let p5 = split_paths_dyads(&g5).unwrap();
    certify_paths(&g5, &p5).unwrap();
    assert_eq!(p5.telemetry.mutual_peer_pairs, 0);
    assert_eq!(p5.telemetry.max_slot_load, [1, 1]);
    // Antiparallel peer carries sign -1.
    let (e, s) = p5.path(0, 1);
    assert_eq!((e[0], s[0]), (2, -1));
    // Two workers on a bridge of the simple graph: one prediction each.
    let gb = MoverGraph::new(4, vec![0, 1, 2, 0, 2, 2], vec![1, 2, 0, 3, 3, 3]).unwrap();
    // dyad (0,3) single worker 3 is joined by dyad (2,3) with two workers (4, 5); (0,3) makes
    // the (2,3) dyad a non-bridge, so check both cases on a separate bridge graph too.
    let pb = split_paths_dyads(&gb).unwrap();
    certify_paths(&gb, &pb).unwrap();
    let gbr = MoverGraph::new(4, vec![0, 1, 2, 2, 3], vec![1, 2, 0, 3, 2]).unwrap();
    let pbr = split_paths_dyads(&gbr).unwrap();
    certify_paths(&gbr, &pbr).unwrap();
    assert_eq!(pbr.status[3], WitnessStatus::One);
    assert_eq!(pbr.status[4], WitnessStatus::One);
    assert_eq!(pbr.telemetry.dyad_rows[2], 2);
}

#[test]
fn cut_pair_classification_matches_exhaustive_cuts_and_full_search() {
    use vckss_core::split_inference::{cut_pair_classes, split_paths_classified};
    let mut state = 0xC07_u64;
    let mut next = |m: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % m
    };
    let mut checked = [0_usize; 3];
    for _ in 0..200 {
        let firms = 7;
        let (mut tail, mut head) = (Vec::new(), Vec::new());
        for _ in 0..(7 + next(8)) {
            let a = next(firms) as u32;
            let b = (a + 1 + next(firms - 1) as u32) % firms as u32;
            for _ in 0..(1 + next(3) * next(2)) {
                tail.push(a);
                head.push(b);
            }
        }
        let graph = MoverGraph::new(firms as usize, tail.clone(), head.clone()).unwrap();
        let class = cut_pair_classes(&graph, 99);
        let fast = split_paths_classified(&graph).unwrap();
        let full = split_paths(&graph).unwrap();
        for focal in 0..tail.len() {
            let cut = min_cut(&tail, &head, firms as usize, focal).min(2);
            let want = match cut {
                0 => 2,
                1 => 1,
                _ => 0,
            };
            assert_eq!(class[focal], want, "focal {focal}");
            checked[class[focal] as usize] += 1;
            assert_eq!(fast.status[focal], full.status[focal]);
            for s in 0..2 {
                assert_eq!(fast.path(s, focal), full.path(s, focal));
            }
        }
    }
    assert!(checked.iter().all(|&c| c > 50), "{checked:?}");
}

#[test]
fn fast_bidirectional_search_matches_exhaustive_cuts_and_certifies() {
    use vckss_core::split_inference::split_paths_fast;
    let mut state = 0xB1D1_u64;
    let mut next = |m: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % m
    };
    let mut checked = 0;
    for _ in 0..200 {
        let firms = 7;
        let (mut tail, mut head) = (Vec::new(), Vec::new());
        for _ in 0..(7 + next(9)) {
            let a = next(firms) as u32;
            let b = (a + 1 + next(firms - 1) as u32) % firms as u32;
            for _ in 0..(1 + next(3) * next(2)) {
                if next(2) == 0 {
                    tail.push(a);
                    head.push(b);
                } else {
                    tail.push(b);
                    head.push(a);
                }
            }
        }
        let graph = MoverGraph::new(firms as usize, tail.clone(), head.clone()).unwrap();
        let fast = split_paths_fast(&graph).unwrap();
        certify_paths(&graph, &fast).unwrap();
        for focal in 0..tail.len() {
            let want = min_cut(&tail, &head, firms as usize, focal).min(2);
            assert_eq!(status_count(fast.status[focal]), want, "focal {focal}");
            checked += 1;
        }
    }
    // Greedy trap: the shortest first path blocks the disjoint pair; rerouting is required.
    let edges = [
        (0, 1),
        (1, 2),
        (2, 7),
        (1, 3),
        (3, 4),
        (4, 7),
        (0, 5),
        (5, 6),
        (6, 2),
        (0, 7),
    ];
    let g = MoverGraph::new(
        8,
        edges.iter().map(|e| e.0).collect(),
        edges.iter().map(|e| e.1).collect(),
    )
    .unwrap();
    let p = split_paths_fast(&g).unwrap();
    certify_paths(&g, &p).unwrap();
    assert_eq!(p.status[9], WitnessStatus::Two);
    assert!(checked > 1500);
}

#[test]
fn oracle_true_variance_matches_dense_reference() {
    use vckss_core::split_inference::true_variance;
    for name in fixture_names("") {
        let f = read(&name);
        let solver = LaplacianSolver::new(f.firms, &f.tail, &f.head, 1e-13).unwrap();
        let target = build_target(&f, &solver);
        let ctx = KernelContext {
            tail: &f.tail,
            head: &f.head,
            solver: &solver,
            target: &target,
        };
        let r = true_variance(&ctx, &f.mu, &f.v).unwrap();
        close(
            &format!("{name} oracle variance"),
            r.variance,
            f.expect["true_variance"],
            1e-8,
        );
    }
}

#[test]
fn weighted_predictions_match_dense_reference_term_by_term() {
    use vckss_core::split_inference::{PairRule, PlanOptions, SplitPlan};
    for name in fixture_names("wmulti_") {
        let f = read(&name);
        let solver = LaplacianSolver::new(f.firms, &f.tail, &f.head, 1e-13).unwrap();
        let target = build_target(&f, &solver);
        let graph = MoverGraph::new(f.firms, f.tail.clone(), f.head.clone()).unwrap();
        let paths = SplitPaths::from_weighted_rows(f.wrows.clone(), f.tail.len()).unwrap();
        certify_paths(&graph, &paths).unwrap();
        assert!(
            paths.weights[0].iter().any(|w| w.abs() < 1.0),
            "{name} not averaged"
        );
        let ctx = KernelContext {
            tail: &f.tail,
            head: &f.head,
            solver: &solver,
            target: &target,
        };
        for (rule, suffix) in [(PairRule::Published, ""), (PairRule::Mixed, "_mixed")] {
            for dense in [false, true] {
                let plan = SplitPlan::build(
                    &ctx,
                    &paths,
                    PlanOptions {
                        dense,
                        rule,
                        ..PlanOptions::default()
                    },
                )
                .unwrap();
                let r = plan.evaluate(&ctx, &paths, &f.y, BulkMode::Exact).unwrap();
                close(&format!("{name} theta"), r.theta, f.expect["theta"], 1e-8);
                for label in ["variance", "bulk", "h_term", "addback"] {
                    let got = match label {
                        "variance" => r.variance,
                        "bulk" => r.bulk,
                        "h_term" => r.h_term,
                        _ => r.addback,
                    };
                    let want = f.expect[&format!("{label}{suffix}")];
                    close(
                        &format!("{name}{suffix} dense={dense} {label}"),
                        got,
                        want,
                        1e-7,
                    );
                }
                if suffix.is_empty() {
                    close(&format!("{name} first"), r.first, f.expect["first"], 1e-7);
                }
                if dense {
                    let e = plan
                        .expectation(&paths, &f.mu, &f.v, f.expect["center"])
                        .unwrap();
                    let key = if suffix.is_empty() {
                        "expected_estimate"
                    } else {
                        "expected_mixed"
                    };
                    close(
                        &format!("{name}{suffix} expectation"),
                        e.expected,
                        f.expect[key],
                        1e-8,
                    );
                    close(
                        &format!("{name} truth"),
                        e.truth,
                        f.expect["true_variance"],
                        1e-8,
                    );
                }
            }
        }
    }
}

#[test]
fn multi_path_predictions_certify_and_reduce_to_fast_search() {
    use vckss_core::split_inference::{split_paths_fast, split_paths_multi};
    let mut state = 0x3417_u64;
    let mut next = |m: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % m
    };
    let mut averaged = 0;
    for _ in 0..100 {
        let firms = 6;
        let (mut tail, mut head) = (Vec::new(), Vec::new());
        for _ in 0..(10 + next(14)) {
            let a = next(firms) as u32;
            let b = (a + 1 + next(firms - 1) as u32) % firms as u32;
            tail.push(a);
            head.push(b);
        }
        let graph = MoverGraph::new(firms as usize, tail.clone(), head.clone()).unwrap();
        let fast = split_paths_fast(&graph).unwrap();
        // Two paths: identical supports and unit weights.
        let two = split_paths_multi(&graph, 2).unwrap();
        for i in 0..tail.len() {
            assert_eq!(two.status[i], fast.status[i]);
            for s in 0..2 {
                let mut a: Vec<(u32, i8)> = {
                    let (e, g) = two.path(s, i);
                    e.iter().copied().zip(g.iter().copied()).collect()
                };
                let mut b: Vec<(u32, i8)> = {
                    let (e, g) = fast.path(s, i);
                    e.iter().copied().zip(g.iter().copied()).collect()
                };
                a.sort();
                b.sort();
                assert_eq!(a, b, "row {i} slot {s}");
                assert!(two.weights_of(s, i).iter().all(|w| w.abs() == 1.0));
            }
        }
        for k in [3, 5, 8] {
            let multi = split_paths_multi(&graph, k).unwrap();
            certify_paths(&graph, &multi).unwrap();
            for i in 0..tail.len() {
                // Same witness classification as the two-path search.
                assert_eq!(multi.status[i], fast.status[i]);
                for s in 0..2 {
                    let w = multi.weights_of(s, i);
                    averaged += w.iter().any(|x| x.abs() < 1.0) as usize;
                }
            }
        }
    }
    assert!(averaged > 100, "{averaged}");
}

fn random_multigraph(
    state: &mut u64,
    firms: u64,
    edges: u64,
    parallel: u64,
) -> (Vec<u32>, Vec<u32>) {
    let mut next = |m: u64| {
        *state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (*state >> 33) % m
    };
    let (mut tail, mut head) = (Vec::new(), Vec::new());
    for _ in 0..edges {
        let a = next(firms) as u32;
        let b = (a + 1 + next(firms - 1) as u32) % firms as u32;
        for _ in 0..(1 + next(parallel + 1) * next(2)) {
            if next(2) == 0 {
                tail.push(a);
                head.push(b);
            } else {
                tail.push(b);
                head.push(a);
            }
        }
    }
    (tail, head)
}

#[test]
fn kss_predictions_are_local_least_squares_fits_on_disjoint_sets() {
    use vckss_core::split_inference::{kss_predictions, split_paths_fast, GroupOptions};
    let mut state = 0x4B55_u64;
    let (mut averaged, mut rows_checked) = (0_usize, 0_usize);
    for trial in 0..120 {
        let firms = 5 + trial as u64 % 6;
        let (tail, head) = random_multigraph(&mut state, firms, 8 + trial as u64 % 17, 4);
        let graph = MoverGraph::new(firms as usize, tail.clone(), head.clone()).unwrap();
        let options = GroupOptions::default();
        let (paths, tel) = kss_predictions(&graph, options).unwrap();
        // Unbiased, disjoint, no own weight.
        certify_paths(&graph, &paths).unwrap();
        // Deterministic.
        let (again, _) = kss_predictions(&graph, options).unwrap();
        assert_eq!(paths.edges, again.edges);
        assert_eq!(paths.weights, again.weights);
        let fast = split_paths_fast(&graph).unwrap();
        assert!(tel.paths_hist.len() == options.max_paths + 1);
        for i in 0..tail.len() {
            rows_checked += 1;
            // A second prediction exists exactly when the witness search finds one (Menger).
            assert_eq!(paths.status[i], fast.status[i], "trial {trial} row {i}");
            for s in 0..2 {
                let (edges, _) = paths.path(s, i);
                let w = paths.weights_of(s, i);
                if edges.is_empty() {
                    continue;
                }
                assert!(w.iter().all(|x| x.abs() <= 1.0 + 1e-12));
                averaged += w.iter().any(|x| x.abs() < 1.0 - 1e-12) as usize;
                // Gradient form on the support: potentials u with w_e = u_head - u_tail. With
                // the unbiasedness above this is the least-squares fit on the support.
                let mut u: std::collections::HashMap<u32, f64> = std::collections::HashMap::new();
                u.insert(tail[i], 0.0);
                let mut changed = true;
                while changed {
                    changed = false;
                    for (&e, &we) in edges.iter().zip(w) {
                        let (a, b) = (tail[e as usize], head[e as usize]);
                        match (u.get(&a).copied(), u.get(&b).copied()) {
                            (Some(ua), None) => {
                                u.insert(b, ua + we);
                                changed = true;
                            }
                            (None, Some(ub)) => {
                                u.insert(a, ub - we);
                                changed = true;
                            }
                            _ => {}
                        }
                    }
                }
                for (&e, &we) in edges.iter().zip(w) {
                    let (a, b) = (tail[e as usize], head[e as usize]);
                    let gap = u[&b] - u[&a] - we;
                    assert!(
                        gap.abs() < 1e-9,
                        "trial {trial} row {i} slot {s}: not a gradient ({gap})"
                    );
                }
            }
            // A one-witness row keeps its witness path with unit weights.
            if paths.path(1, i).0.is_empty() && !paths.path(0, i).0.is_empty() {
                let mut a: Vec<(u32, i8)> = {
                    let (e, g) = paths.path(0, i);
                    e.iter().copied().zip(g.iter().copied()).collect()
                };
                let mut b: Vec<(u32, i8)> = {
                    let (e, g) = fast.path(0, i);
                    e.iter().copied().zip(g.iter().copied()).collect()
                };
                a.sort();
                b.sort();
                assert_eq!(a, b);
            }
        }
    }
    assert!(averaged > rows_checked / 4, "{averaged} of {rows_checked}");
}

#[test]
fn kss_predictions_take_every_parallel_mover_on_the_second_path() {
    use vckss_core::split_inference::{kss_predictions, GroupOptions};
    // Five parallel movers between firms 0 and 1, plus a detour 0-2-1 with one mover each way.
    let mut tail = vec![0, 0, 1, 0, 1];
    let mut head = vec![1, 1, 0, 1, 0];
    tail.extend([0, 2]);
    head.extend([2, 1]);
    let graph = MoverGraph::new(3, tail.clone(), head.clone()).unwrap();
    let (paths, tel) = kss_predictions(&graph, GroupOptions::default()).unwrap();
    certify_paths(&graph, &paths).unwrap();
    // Focal 0: first witness one parallel mover, the second set holds every other parallel
    // mover on (0, 1), and the detour joins a set as a further path.
    let (e1, _) = paths.path(0, 0);
    let (e2, _) = paths.path(1, 0);
    let mut all: Vec<u32> = e1.iter().chain(e2).copied().collect();
    all.sort();
    assert_eq!(all, vec![1, 2, 3, 4, 5, 6], "{e1:?} {e2:?}");
    assert!(e1.len() == 1 || e2.len() >= 3);
    assert_eq!(tel.no_path, 0);
}

#[test]
fn kss_predictions_keep_the_estimator_conservative_in_expectation() {
    use vckss_core::split_inference::{
        kss_predictions, GroupOptions, PairRule, PlanOptions, SplitPlan,
    };
    let mut state = 0xC0_5E_u64;
    let mut checked = 0;
    for trial in 0..40 {
        let firms = 5 + trial as u64 % 4;
        let (tail, head) = random_multigraph(&mut state, firms, 10 + trial as u64 % 9, 3);
        let n = tail.len();
        let graph = MoverGraph::new(firms as usize, tail.clone(), head.clone()).unwrap();
        let (paths, _) = kss_predictions(&graph, GroupOptions::default()).unwrap();
        if paths.status.iter().any(|s| *s == WitnessStatus::None) {
            continue;
        }
        let solver = match LaplacianSolver::new(firms as usize, &tail, &head, 1e-13) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let mut mass = vec![1.0; firms as usize];
        for (&a, &b) in tail.iter().zip(&head) {
            mass[a as usize] += 1.0;
            mass[b as usize] += 1.0;
        }
        let target = Target::firm_variance(mass).unwrap();
        let ctx = KernelContext {
            tail: &tail,
            head: &head,
            solver: &solver,
            target: &target,
        };
        let mu: Vec<f64> = (0..n)
            .map(|k| ((k * 7 + 3) % 11) as f64 / 11.0 - 0.4)
            .collect();
        let v: Vec<f64> = (0..n).map(|k| 0.3 + ((k * 5) % 7) as f64 / 7.0).collect();
        for rule in [PairRule::Published, PairRule::Mixed] {
            let plan = match SplitPlan::build(
                &ctx,
                &paths,
                PlanOptions {
                    dense: true,
                    rule,
                    ..PlanOptions::default()
                },
            ) {
                Ok(p) => p,
                Err(_) => continue,
            };
            let e = plan.expectation(&paths, &mu, &v, 0.1).unwrap();
            assert!(
                e.expected >= e.truth - 1e-10 * e.truth.abs().max(1.0),
                "trial {trial} {rule:?}: {} < {}",
                e.expected,
                e.truth
            );
            checked += 1;
        }
    }
    assert!(checked > 30, "{checked}");
}
