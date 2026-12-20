// SPDX-License-Identifier: MIT

//! Joint-year point, year-change variance term and q = 1 pieces against the dense reference
//! (fevc/tools/split_inference/make_q1_fixtures.py).

use std::collections::HashMap;
use std::path::PathBuf;

use vckss_core::split_inference::estimator::{BulkMode, PlanOptions, SplitPlan};
use vckss_core::split_inference::nuisance::{joint_point, year_terms};
use vckss_core::split_inference::q1::{assemble_q1, leading_firm_direction, Q1Options};
use vckss_core::split_inference::{
    certify_paths, KernelContext, LaplacianSolver, MoverGraph, SplitPaths, Target,
};

struct Fixture {
    firms: usize,
    tail: Vec<u32>,
    head: Vec<u32>,
    mass: Vec<f64>,
    y: Vec<f64>,
    stayer_dy: Vec<f64>,
    rows: Vec<[Vec<(u32, f64)>; 2]>,
    expect: HashMap<String, f64>,
}

fn read(name: &str) -> Fixture {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/split_q1")
        .join(name);
    let mut f = Fixture {
        firms: 0,
        tail: vec![],
        head: vec![],
        mass: vec![],
        y: vec![],
        stayer_dy: vec![],
        rows: vec![],
        expect: HashMap::new(),
    };
    let mut pending: Vec<Vec<(u32, f64)>> = Vec::new();
    for line in std::fs::read_to_string(path).unwrap().lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let (tag, rest) = (parts[0], &parts[1..]);
        let floats = || -> Vec<f64> { rest.iter().map(|x| x.parse().unwrap()).collect() };
        match tag {
            "firms" => f.firms = rest[0].parse().unwrap(),
            "edges" => {}
            "tail" => f.tail = rest.iter().map(|x| x.parse().unwrap()).collect(),
            "head" => f.head = rest.iter().map(|x| x.parse().unwrap()).collect(),
            "mass" => f.mass = floats(),
            "y" => f.y = floats(),
            "stayer_dy" => f.stayer_dy = floats(),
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
                    f.rows.push([p1, p2]);
                }
            }
            "expect" => {
                f.expect
                    .insert(rest[0].to_string(), rest[1].parse().unwrap());
            }
            _ => panic!("unknown tag {tag}"),
        }
    }
    f
}

fn close(label: &str, got: f64, want: f64, rel: f64) {
    assert!(
        (got - want).abs() <= rel * want.abs().max(1e-12) + 1e-11,
        "{label}: native {got:.15e} reference {want:.15e}"
    );
}

#[test]
fn joint_point_year_term_and_q1_pieces_match_dense_reference() {
    for name in ["q1_00.txt", "q1_01.txt", "q1_02.txt"] {
        let f = read(name);
        let e = |k: &str| f.expect[k];
        let solver = LaplacianSolver::new(f.firms, &f.tail, &f.head, 1e-13).unwrap();
        let target = Target::firm_variance(f.mass.clone()).unwrap();
        let ctx = KernelContext {
            tail: &f.tail,
            head: &f.head,
            solver: &solver,
            target: &target,
        };
        let graph = MoverGraph::new(f.firms, f.tail.clone(), f.head.clone()).unwrap();
        let paths = SplitPaths::from_weighted_rows(f.rows.clone(), f.tail.len()).unwrap();
        certify_paths(&graph, &paths).unwrap();
        let terms = year_terms(&ctx, &f.y, &f.stayer_dy).unwrap();
        close(&format!("{name} delta"), terms.delta, e("delta"), 1e-10);
        let dy: Vec<f64> = f.y.iter().map(|v| v - terms.delta).collect();
        let plan = SplitPlan::build(&ctx, &paths, PlanOptions::default()).unwrap();
        let result = plan.evaluate(&ctx, &paths, &dy, BulkMode::Exact).unwrap();
        close(
            &format!("{name} theta fixed"),
            result.theta,
            e("theta_fixed"),
            1e-9,
        );
        close(
            &format!("{name} variance fixed"),
            result.variance,
            e("variance_fixed"),
            1e-8,
        );
        let (tj, tf, _) = joint_point(
            &ctx,
            &terms,
            &plan.p_diag,
            &plan.b_diag,
            &plan.d,
            &f.y,
            &f.stayer_dy,
        )
        .unwrap();
        close(&format!("{name} joint point"), tj, e("theta_joint"), 1e-9);
        close(&format!("{name} fixed point"), tf, e("theta_fixed"), 1e-9);
        let s = plan.row_variances(&paths, &dy);
        close(
            &format!("{name} var delta"),
            terms.var_delta(&s),
            e("var_delta"),
            1e-9,
        );
        let g = -2.0 * result.cy.iter().sum::<f64>();
        let offset = g * g * terms.var_delta(&s) + 4.0 * g * terms.cov_delta(&result.cy, &s);
        close(
            &format!("{name} offset term"),
            offset,
            e("offset_variance"),
            1e-8,
        );

        let lead = leading_firm_direction(&ctx, 40, 1e-12, 16, 7).unwrap();
        close(
            &format!("{name} lambda"),
            lead.deflation.lambda,
            e("lambda"),
            1e-9,
        );
        let wabs: f64 = lead.w.iter().map(|x| x.abs()).sum();
        close(&format!("{name} |w|"), wabs, e("w_abs_sum"), 1e-8);
        let target1 = target.deflated(lead.deflation.clone()).unwrap();
        let ctx1 = KernelContext {
            tail: &f.tail,
            head: &f.head,
            solver: &solver,
            target: &target1,
        };
        let plan1 = SplitPlan::build(&ctx1, &paths, PlanOptions::default()).unwrap();
        let result1 = plan1.evaluate(&ctx1, &paths, &dy, BulkMode::Exact).unwrap();
        for (year, suffix) in [(None, ""), (Some(&terms), "_offset")] {
            let q = assemble_q1(
                &ctx,
                &lead,
                &plan.d,
                &plan.b_diag,
                &dy,
                &s,
                result.theta,
                &result1,
                year,
                false,
                0.05,
                Q1Options::default(),
            )
            .unwrap();
            close(&format!("{name} b"), q.b, e("b"), 1e-9);
            close(&format!("{name} v_b"), q.v_b, e("v_b"), 1e-9);
            close(&format!("{name} theta1"), q.theta1, e("theta1"), 1e-8);
            assert!(q.identity_error <= 1e-9 * result.theta.abs().max(1e-12));
            close(
                &format!("{name} s11{suffix}"),
                q.sigma[0],
                e(&format!("s11{suffix}")),
                1e-8,
            );
            close(
                &format!("{name} s12{suffix}"),
                q.sigma[1],
                e(&format!("s12{suffix}")),
                1e-7,
            );
            close(
                &format!("{name} s22{suffix}"),
                q.sigma[2],
                e(&format!("s22{suffix}")),
                1e-7,
            );
            if q.status == 0 {
                assert!(q.lower < q.upper && q.critical > 0.0);
                assert!(q.lower <= result.theta + q.lambda * q.v_b);
            }
        }
    }
}

#[test]
fn sketched_remainder_kernel_converges_to_exact() {
    use vckss_core::split_inference::estimator::SketchOptions;
    for name in ["q1_00.txt", "q1_02.txt"] {
        let f = read(name);
        let solver = LaplacianSolver::new(f.firms, &f.tail, &f.head, 1e-13).unwrap();
        let target = Target::firm_variance(f.mass.clone()).unwrap();
        let ctx = KernelContext {
            tail: &f.tail,
            head: &f.head,
            solver: &solver,
            target: &target,
        };
        let paths = SplitPaths::from_weighted_rows(f.rows.clone(), f.tail.len()).unwrap();
        let terms = year_terms(&ctx, &f.y, &f.stayer_dy).unwrap();
        let dy: Vec<f64> = f.y.iter().map(|v| v - terms.delta).collect();
        let lead = leading_firm_direction(&ctx, 40, 1e-12, 16, 7).unwrap();
        let target1 = target.deflated(lead.deflation.clone()).unwrap();
        let ctx1 = KernelContext {
            tail: &f.tail,
            head: &f.head,
            solver: &solver,
            target: &target1,
        };
        let plan = SplitPlan::build_sketched(
            &ctx1,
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
                &ctx1,
                &paths,
                &dy,
                BulkMode::SignedStrata {
                    draws: 4000,
                    seed: 3,
                },
            )
            .unwrap();
        let rt = (r.theta - f.expect["theta1"]).abs() / f.expect["theta1"].abs();
        let rv = (r.variance - f.expect["s22"]).abs() / f.expect["s22"].abs();
        println!("{name}: theta1 rel {rt:.3e} s22 rel {rv:.3e}");
        assert!(rt < 0.02 && rv < 0.05, "{name}: theta1 {rt} s22 {rv}");
    }
}
