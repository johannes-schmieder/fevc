// SPDX-License-Identifier: MIT

//! The loads of the split pass against the engine's own point estimate.
//!
//! With the controls fitted jointly the reported estimate is a quadratic form in the outcomes, for
//! given projections, so its symmetric difference along a direction is exact at any step. The
//! pass uses a unit's record loads through three products: with the unit sum, with the deviations
//! of the outcomes net of the controls, and with the unit's leave-out residuals. Each is compared with
//! the change of the estimate when the unit's outcomes move that way and the engine runs again.
use super::split_panel_attachment::{Taken, TAKEN};
use super::*;
use crate::component_inference::{prepare_split_sample_with_interrupt, ComponentInferenceOptions};
use crate::memory::MemoryBudget;
use crate::problem::CanonicalInput;
use crate::stayer_hybrid::{
    prepare_exact_stayer_hybrid, PreparedExactStayerHybrid, StayerAugmentationInput,
};
use crate::types::{Centering, InputColumns};

struct Uniform(u64);

impl Uniform {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64 - 0.5
    }
}

/// Twelve movers with two or three matches at four firms, one to six rows per match and some rows of
/// frequency two, and three stayers. Two controls drawn per record vary within the matches, and
/// with `constant` do not. The matches have fewer rows than the controls and one, and more.
fn panel(constant: bool) -> PreparedExactStayerHybrid {
    let mut rng = Uniform(20_261_222);
    let empty = || InputColumns {
        worker: Vec::new(),
        firm: Vec::new(),
        deletion: Vec::new(),
        outcome: Vec::new(),
        frequency: Vec::new(),
        target_weight: Vec::new(),
        controls: vec![Vec::new(), Vec::new()],
    };
    let (mut movers, mut stayers) = (empty(), empty());
    let mut matches = 0;
    for worker in 0..15_usize {
        let mover = worker < 12;
        let input = if mover { &mut movers } else { &mut stayers };
        let own = if mover { worker } else { worker - 12 };
        for m in 0..1 + usize::from(mover) + usize::from(mover && worker % 3 == 0) {
            matches += 1;
            let mut control = [0.0; 2];
            let records = if mover {
                1 + (worker + 2 * m) % 6
            } else {
                2 + worker % 3
            };
            for record in 0..records {
                if record == 0 || !constant || !mover {
                    control = [rng.next(), rng.next() + 0.3 * (worker % 2) as f64];
                }
                let frequency = 1 + u64::from(mover && record == 2);
                input.worker.push(own as u64 + 1);
                input.firm.push(((worker + m) % 4) as u64 + 1);
                input.deletion.push(matches);
                input.outcome.push(
                    2.0 + control[0] - 2.0 * control[1] + 0.2 * (worker % 5) as f64 + rng.next(),
                );
                input.frequency.push(frequency);
                input.target_weight.push(frequency as f64);
                for (column, x) in input.controls.iter_mut().zip(control) {
                    column.push(x);
                }
            }
        }
    }
    let rows = movers.worker.len();
    let problem = CanonicalInput::from_validated(movers.validate().unwrap())
        .unwrap()
        .compress(&vec![true; rows])
        .unwrap();
    let stayers = StayerAugmentationInput {
        worker: stayers.worker,
        firm: stayers.firm,
        outcome: stayers.outcome,
        frequency: stayers.frequency,
        target_weight: stayers.target_weight,
        controls: stayers.controls,
    };
    prepare_exact_stayer_hybrid(&problem, stayers).unwrap()
}

/// The four components, those less their recentred leading squares, and what the pass left.
fn engine(
    hybrid: &PreparedExactStayerHybrid,
    outcome: &[f64],
    centering: Centering,
) -> ([[f64; 4]; 2], Taken) {
    let result = engine_result(hybrid, outcome, centering, 0);
    let x = &result.corrected;
    let estimate = [x.worker, x.firm, x.covariance, x.total];
    let inference = result.component_inference.unwrap();
    let q1 = &inference.split_leading.as_ref().unwrap().q1;
    let remainder = core::array::from_fn(|t| estimate[t] - q1[t].leading_recentered_component);
    ([estimate, remainder], TAKEN.take())
}

/// The panel with other outcomes.
fn with_outcome(hybrid: &PreparedExactStayerHybrid, outcome: &[f64]) -> CompressedProblem {
    let mut problem = hybrid.problem.clone();
    problem.outcome = outcome.to_vec();
    problem.cell_outcome_sum.fill(0.0);
    for (row, &cell) in problem.row_cell.iter().enumerate() {
        problem.cell_outcome_sum[cell as usize] += problem.frequency[row] as f64 * outcome[row];
    }
    problem
}

fn engine_result(
    hybrid: &PreparedExactStayerHybrid,
    outcome: &[f64],
    centering: Centering,
    exact_limit: usize,
) -> GenericJlaResult {
    let problem = with_outcome(hybrid, outcome);
    let execution = GenericJlaExecutionOptions {
        estimator: GenericJlaOptions {
            centering,
            deletion: DeletionMode::Match,
            nuisance: NuisanceMode::Joint,
            probes: 40,
            seed: 8_675_309,
            memory_budget: MemoryBudget::Unspecified,
            ..GenericJlaOptions::default()
        },
        leverage_batch: BatchRequest::Auto,
        target_batch: BatchRequest::Auto,
        ..GenericJlaExecutionOptions::default()
    };
    let mut cmg = FullCmgPlanOptions::production(2, 1.0e-12, None);
    cmg.memory_budget = MemoryBudget::Unspecified;
    let options = ComponentInferenceOptions {
        seed: 7,
        probes: 32,
        spectrum_iterations: 40,
        reference_distribution: ComponentReferenceDistribution::Q1,
        ..ComponentInferenceOptions::default()
    };
    let mut component =
        prepare_split_sample_with_interrupt(&problem, options, &mut NeverInterrupt).unwrap();
    component.exact_limit = exact_limit;
    run_generic_jla_with_resolved_execution_interrupt(
        &problem,
        execution,
        None,
        Some(&component),
        Some(&hybrid.plan),
        2,
        cmg,
        &mut NeverInterrupt,
    )
    .unwrap()
}

#[test]
fn the_loads_are_the_derivative_of_the_reported_joint_estimate() {
    for (constant, centering) in [
        (false, Centering::Mean),
        (false, Centering::None),
        (true, Centering::Mean),
    ] {
        let hybrid = panel(constant);
        let (y, frequency) = (hybrid.problem.outcome.clone(), &hybrid.problem.frequency);
        let taken = engine(&hybrid, &y, centering).1;
        assert_eq!(taken.loads.len(), 2);
        let (mut largest, mut tested) = ([[0.0_f64; 4]; 2], [0; 2]);
        let mut gaps = Vec::new();
        for (unit, rows) in taken.rows.iter().enumerate() {
            let weight = |r: usize| frequency[r] as f64;
            let mass: f64 = rows.iter().map(|&r| weight(r)).sum();
            let net: f64 = rows.iter().map(|&r| weight(r) * taken.net[r]).sum();
            for kind in 0..3 {
                let mut moved = [y.clone(), y.clone()];
                for &r in rows {
                    let step = match kind {
                        0 => 1.0 / mass.sqrt(),
                        1 => taken.net[r] - net / mass,
                        _ => taken.left_out[r] / weight(r).sqrt(),
                    };
                    moved[0][r] += 0.025 * step;
                    moved[1][r] -= 0.025 * step;
                }
                if kind == 1 && rows.len() == 1 {
                    continue;
                }
                // The order of a stayer's records, which addresses their projections, follows their
                // outcomes: a step that changes it changes the projected ratios.
                let worker = &hybrid.problem.row_worker;
                let order = |y: &[f64]| {
                    let mut order: Vec<usize> = (0..y.len())
                        .filter(|&r| rows.len() == 1 && worker[r] == worker[rows[0]])
                        .collect();
                    order.sort_by(|&a, &b| y[a].total_cmp(&y[b]));
                    order
                };
                if moved.iter().any(|x| order(x) != order(&y)) {
                    continue;
                }
                let [up, down] = moved.map(|y| engine(&hybrid, &y, centering).0);
                for form in 0..2 {
                    let loads = &taken.loads[form];
                    for t in 0..4 {
                        let of = [&loads.unit, &loads.within, &loads.bound][kind];
                        // y'Cy moves by 4 h d'Cy between the two.
                        let literal = (up[form][t] - down[form][t]) / 0.1;
                        // The bound of a flagged unit is net of half its kernel's part.
                        let own = &taken.own[t];
                        let own = if form == 0 && kind == 2 && !own.is_empty() {
                            0.5 * own[unit]
                        } else {
                            0.0
                        };
                        largest[form][t] = largest[form][t].max(literal.abs());
                        gaps.push((form, t, unit, kind, (literal - of[t][unit] - own).abs()));
                    }
                }
                tested[usize::from(rows.len() > 2)] += 1;
            }
        }
        assert!(tested[0] > 30 && tested[1] > 20, "{tested:?}");
        // The remainder rests on a direction found to 1e-3 or better.
        let mut worst = [0.0_f64; 2];
        for (form, t, unit, kind, gap) in gaps {
            let relative = gap / largest[form][t];
            worst[form] = worst[form].max(relative);
            assert!(
                relative < [1e-8, 1e-5][form],
                "constant {constant} {centering:?} form {form} target {t} unit {unit} \
                 direction {kind}: {relative:e}"
            );
        }
        eprintln!("constant {constant} {centering:?}: {worst:?}, {tested:?}");
    }
}

/// With exact geometry the loads are the derivative of the exact estimate, which its own estimator
/// computes here from dense matrices and no projections, along the same three directions of every
/// unit. Of the last one the bound of a flagged unit takes the kernel within the unit away, as above.
#[test]
fn with_exact_geometry_the_loads_are_the_derivative_of_the_exact_estimate() {
    use crate::exact_estimator::{run_exact_stayer_hybrid, ExactEstimatorOptions};
    for (constant, centering) in [
        (false, Centering::Mean),
        (false, Centering::None),
        (true, Centering::Mean),
    ] {
        let hybrid = panel(constant);
        let (y, frequency) = (hybrid.problem.outcome.clone(), &hybrid.problem.frequency);
        let report = engine_result(&hybrid, &y, centering, usize::MAX);
        let report = report.component_inference.unwrap().split_panel.unwrap();
        assert!(report.exact);
        let taken = TAKEN.take();
        let estimate = |y: &[f64]| -> [f64; 4] {
            let options = ExactEstimatorOptions {
                centering,
                memory_budget: MemoryBudget::Unspecified,
                ..ExactEstimatorOptions::default()
            };
            let problem = with_outcome(&hybrid, y);
            let found = run_exact_stayer_hybrid(&problem, &hybrid.plan, options).unwrap();
            let x = found.estimator.corrected;
            [x.worker, x.firm, x.covariance, x.total]
        };
        let (mut gaps, mut largest) = (Vec::new(), [0.0_f64; 4]);
        for (unit, rows) in taken.rows.iter().enumerate() {
            let weight = |r: usize| frequency[r] as f64;
            let mass: f64 = rows.iter().map(|&r| weight(r)).sum();
            let net: f64 = rows.iter().map(|&r| weight(r) * taken.net[r]).sum();
            for kind in 0..3 {
                let [up, down] = [0.025, -0.025].map(|h| {
                    let mut y = y.clone();
                    for &r in rows {
                        y[r] += h * match kind {
                            0 => 1.0 / mass.sqrt(),
                            1 => taken.net[r] - net / mass,
                            _ => taken.left_out[r] / weight(r).sqrt(),
                        };
                    }
                    estimate(&y)
                });
                let loads = &taken.loads[0];
                for t in 0..4 {
                    let of = [&loads.unit, &loads.within, &loads.bound][kind];
                    let literal = (up[t] - down[t]) / 0.1;
                    let own = taken.own[t].get(unit).filter(|_| kind == 2);
                    let own = own.map_or(0.0, |x| 0.5 * x);
                    largest[t] = largest[t].max(literal.abs());
                    gaps.push((t, unit, kind, (literal - of[t][unit] - own).abs()));
                }
            }
        }
        let mut worst = 0.0_f64;
        for (t, unit, kind, gap) in gaps {
            worst = worst.max(gap / largest[t]);
            assert!(
                gap < 1e-8 * largest[t],
                "constant {constant} {centering:?} target {t} unit {unit} direction {kind}: {gap:e}"
            );
        }
        eprintln!("constant {constant} {centering:?}: {worst:e}");
    }
}

/// Inverse of a positive definite matrix by Gauss-Jordan elimination.
fn inverse(mut a: Vec<Vec<f64>>) -> Vec<Vec<f64>> {
    let n = a.len();
    for (i, row) in a.iter_mut().enumerate() {
        row.extend((0..n).map(|j| f64::from(u8::from(i == j))));
    }
    for k in 0..n {
        let largest = |&i: &usize, &j: &usize| a[i][k].abs().total_cmp(&a[j][k].abs());
        let pivot = (k..n).max_by(largest).unwrap();
        a.swap(k, pivot);
        let scale = a[k][k];
        assert!(scale.abs() > 1e-10);
        a[k].iter_mut().for_each(|x| *x /= scale);
        let own = a[k].clone();
        for (_, row) in a.iter_mut().enumerate().filter(|x| x.0 != k) {
            let factor = row[k];
            for (x, y) in row.iter_mut().zip(&own) {
                *x -= factor * y;
            }
        }
    }
    a.into_iter().map(|row| row[n..].to_vec()).collect()
}

/// With exact geometry the leave-out variance of a leading score is the sum over the units of the
/// score's weights times the outcomes, net of the controls at the coefficients of the fit without the
/// unit, and the same weights times the residuals of that fit. The fits are least squares over the
/// other rows, one for each unit, and the weights follow from the direction and the full fit.
#[test]
fn the_variance_of_a_score_is_that_of_the_fits_without_each_unit() {
    for (constant, centering) in [
        (false, Centering::Mean),
        (false, Centering::None),
        (true, Centering::Mean),
    ] {
        let hybrid = panel(constant);
        let problem = &hybrid.problem;
        let y = &problem.outcome;
        let q1 = engine_result(&hybrid, y, centering, usize::MAX);
        let q1 = q1.component_inference.unwrap().split_leading.unwrap().q1;
        let taken = TAKEN.take();
        let weight = |r: usize| problem.frequency[r] as f64;
        let (workers, firms) = (problem.workers(), problem.firms());
        let first = workers + firms - 1;
        let row = |r: usize| -> Vec<f64> {
            let mut x = vec![0.0; first + 2];
            x[problem.row_worker[r] as usize] = 1.0;
            let firm = workers + problem.row_firm[r] as usize;
            if firm < first {
                x[firm] = 1.0;
            }
            for k in 0..2 {
                x[first + k] = problem.controls[k][r];
            }
            x
        };
        let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
        // The inverse cross product and the coefficients over the rows not in `out`.
        let fit = |out: &[usize]| {
            let mut a = vec![vec![0.0; first + 2]; first + 2];
            let mut b = vec![0.0; first + 2];
            for r in (0..y.len()).filter(|r| !out.contains(r)) {
                let x = row(r);
                for i in 0..x.len() {
                    b[i] += weight(r) * x[i] * y[r];
                    for j in 0..x.len() {
                        a[i][j] += weight(r) * x[i] * x[j];
                    }
                }
            }
            let inverse = inverse(a);
            let beta: Vec<f64> = inverse.iter().map(|row| dot(row, &b)).collect();
            (inverse, beta)
        };
        let (full, beta) = fit(&[]);
        let index = |r: usize, beta: &[f64]| -> f64 { dot(&row(r)[first..], &beta[first..]) };
        let total: f64 = (0..y.len()).map(weight).sum();
        let net = (0..y.len()).map(|r| weight(r) * (y[r] - index(r, &beta)));
        let mean = match centering {
            Centering::None => 0.0,
            _ => net.sum::<f64>() / total,
        };
        for t in 0..4 {
            // The weight of a row before the fit of the controls, and after it.
            let mut plain = vec![0.0; y.len()];
            for (rows, mode) in taken.rows.iter().zip(&taken.mode[t]) {
                let mass: f64 = rows.iter().map(|&r| weight(r)).sum();
                for &r in rows {
                    plain[r] = mode * weight(r) / mass.sqrt();
                }
            }
            let slope = [0, 1].map(|k| dot(&plain, &problem.controls[k]));
            let own: Vec<f64> = (0..y.len())
                .map(|r| {
                    let x = row(r);
                    let of = |k: usize| slope[k] * dot(&full[first + k], &x);
                    plain[r] - weight(r) * (of(0) + of(1))
                })
                .collect();
            // The direction is orthogonal to a constant as far as it is found.
            let score = dot(&own, y) - mean * plain.iter().sum::<f64>();
            assert!((score - q1[t].leading_score).abs() < 1e-8);
            let mut want = [0.0; 2];
            for (unit, rows) in taken.rows.iter().enumerate() {
                let without = fit(rows).1;
                let (mut p, mut q) = (0.0, 0.0);
                for &r in rows {
                    p += own[r] * (y[r] - index(r, &without) - mean);
                    q += own[r] * (y[r] - dot(&row(r), &without));
                }
                want[0] += p * q;
                if !hybrid.plan.stayer_rows[rows[0]] {
                    want[1] += p * q;
                }
                assert!(unit < taken.mode[t].len());
            }
            for (found, want) in [taken.score[0][t], taken.score[1][t]].iter().zip(want) {
                assert!(
                    (found - want).abs() < 1e-8 * want.abs().max(1e-3),
                    "constant {constant} {centering:?} target {t}: {found:e} against {want:e}"
                );
            }
            assert_eq!(q1[t].leading_variance_correction, taken.score[0][t]);
        }
    }
}

/// A flagged unit enters with the squared change of the estimate when its outcomes are replaced by
/// their prediction from the fit without it, 2 d'(Cy)_g - d'C_gg d. The first term is tested above.
/// The second is what the centring leaves of C_gg: the engine's second differences along d with
/// centring less those without it, in which the noise of the projected ratios on the diagonal
/// is the same. Without centring nothing is subtracted.
#[test]
fn a_flagged_units_bound_has_the_kernel_of_the_reported_joint_estimate() {
    for constant in [false, true] {
        let hybrid = panel(constant);
        let (y, frequency) = (hybrid.problem.outcome.clone(), &hybrid.problem.frequency);
        let [centered, plain] =
            [Centering::Mean, Centering::None].map(|centering| engine(&hybrid, &y, centering));
        let taken = &centered.1;
        assert!(plain.1.own.iter().all(Vec::is_empty));
        let stayer = &hybrid.plan.stayer_rows;
        let (mut tested, mut largest, mut worst) = (0, [0.0_f64; 4], [0.0_f64; 4]);
        for (unit, rows) in taken.rows.iter().enumerate() {
            if !taken.flagged[unit] {
                assert!(taken.own.iter().all(|x| x[unit] == 0.0));
                continue;
            }
            if stayer[rows[0]] {
                continue;
            }
            tested += 1;
            // A small step, which keeps the order of the outcomes: the engine addresses its
            // projections by it where records agree in everything else.
            const STEP: f64 = 0.05;
            let both = [(&centered, Centering::Mean), (&plain, Centering::None)];
            let second = both.map(|(base, centering)| {
                let [up, down] = [1.0, -1.0].map(|sign| {
                    let mut moved = y.clone();
                    for &r in rows {
                        moved[r] += sign * STEP * taken.left_out[r] / (frequency[r] as f64).sqrt();
                    }
                    engine(&hybrid, &moved, centering).0[0]
                });
                core::array::from_fn::<f64, 4, _>(|t| {
                    (0.5 * (up[t] + down[t]) - base.0[0][t]) / (STEP * STEP)
                })
            });
            for t in 0..4 {
                let literal = second[0][t] - second[1][t];
                largest[t] = largest[t].max(literal.abs());
                worst[t] = worst[t].max((literal - taken.own[t][unit]).abs());
            }
        }
        eprintln!("constant {constant}: {tested} units, {worst:?} of {largest:?}");
        assert!(tested > 10, "{tested}");
        for t in 0..4 {
            assert!(largest[t] > 0.0, "constant {constant} target {t}");
            assert!(worst[t] <= 1e-8 * largest[t], "constant {constant} {t}");
        }
    }
}

/// The largest share of a direction's residual variation in one block, against the block of the hat
/// matrix of the controls from dense fits, and in another basis of the controls.
#[test]
fn the_controls_share_of_a_block_does_not_depend_on_their_basis() {
    let of = |hybrid: &PreparedExactStayerHybrid| {
        engine_result(hybrid, &hybrid.problem.outcome, Centering::Mean, 0)
            .component_inference
            .unwrap()
            .split_panel
            .unwrap()
            .control_share
    };
    for constant in [false, true] {
        let hybrid = panel(constant);
        let mut turned = panel(constant);
        let [a, b] = [0, 1].map(|k| hybrid.problem.controls[k].clone());
        for (r, (a, b)) in a.iter().zip(&b).enumerate() {
            turned.problem.controls[0][r] = a + b;
            turned.problem.controls[1][r] = 3.0 * a - 0.5 * b;
        }
        let (found, other) = (of(&hybrid), of(&turned));
        assert!((found - other).abs() < 1e-10, "{found} {other}");
        // The controls net of the worker and firm effects, by alternating means to convergence.
        let problem = &hybrid.problem;
        let weight: Vec<f64> = problem.frequency.iter().map(|&f| f as f64).collect();
        let net = [a, b].map(|mut x| {
            for _ in 0..20_000 {
                for (group, count) in [
                    (&problem.row_worker, problem.workers()),
                    (&problem.row_firm, problem.firms()),
                ] {
                    let mut sum = vec![[0.0; 2]; count];
                    for (r, &g) in group.iter().enumerate() {
                        sum[g as usize][0] += weight[r] * x[r];
                        sum[g as usize][1] += weight[r];
                    }
                    for (x, &g) in x.iter_mut().zip(group) {
                        *x -= sum[g as usize][0] / sum[g as usize][1];
                    }
                }
            }
            x
        });
        let product = |rows: &[usize]| {
            let term = |i: usize, j: usize, r: usize| weight[r] * net[i][r] * net[j][r];
            let of = |i: usize, j: usize| rows.iter().map(|&r| term(i, j, r)).sum::<f64>();
            [of(0, 0), of(0, 1), of(1, 1)]
        };
        let rows: Vec<usize> = (0..weight.len()).collect();
        let [a, b, c] = product(&rows);
        let mut blocks = std::collections::BTreeMap::<(u32, u32), Vec<usize>>::new();
        for &r in &rows {
            let key = (problem.row_worker[r], problem.row_firm[r]);
            blocks.entry(key).or_default().push(r);
        }
        // The larger root of det(block - s total) = 0.
        let want = blocks.values().map(|rows| {
            let [x, y, z] = product(rows);
            let (p, m, n) = (a * c - b * b, a * z + c * x - 2.0 * b * y, x * z - y * y);
            (m + (m * m - 4.0 * p * n).max(0.0).sqrt()) / (2.0 * p)
        });
        let want = want.fold(0.0, f64::max);
        assert!((found - want).abs() < 1e-8, "{found} against {want}");
        assert!(found > 0.05 && found < 1.0);
    }
}
