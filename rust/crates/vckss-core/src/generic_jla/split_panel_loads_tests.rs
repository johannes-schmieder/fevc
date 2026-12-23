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
    panel_with(constant, false)
}

/// With `copies` a row of frequency two is two rows.
fn panel_with(constant: bool, copies: bool) -> PreparedExactStayerHybrid {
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
                let outcome =
                    2.0 + control[0] - 2.0 * control[1] + 0.2 * (worker % 5) as f64 + rng.next();
                let (rows, frequency) = if copies {
                    (frequency, 1)
                } else {
                    (1, frequency)
                };
                for _ in 0..rows {
                    input.worker.push(own as u64 + 1);
                    input.firm.push(((worker + m) % 4) as u64 + 1);
                    input.deletion.push(matches);
                    input.outcome.push(outcome);
                    input.frequency.push(frequency);
                    input.target_weight.push(frequency as f64);
                    for (column, x) in input.controls.iter_mut().zip(control) {
                        column.push(x);
                    }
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
    let estimate = (centering, NuisanceMode::Joint);
    engine_with(hybrid, outcome, estimate, exact_limit, 0)
}

/// The same under either nuisance rule, and with sensitivity diagnostics from `least` donors on.
fn engine_with(
    hybrid: &PreparedExactStayerHybrid,
    outcome: &[f64],
    estimate: (Centering, NuisanceMode),
    exact_limit: usize,
    least: usize,
) -> GenericJlaResult {
    engine_blocks(hybrid, outcome, estimate, exact_limit, (least, false))
}

/// The same with every stayer as one block, or its records as units.
fn engine_blocks(
    hybrid: &PreparedExactStayerHybrid,
    outcome: &[f64],
    estimate: (Centering, NuisanceMode),
    exact_limit: usize,
    (least, blocks): (usize, bool),
) -> GenericJlaResult {
    engine_rules(
        hybrid,
        outcome,
        estimate,
        exact_limit,
        (least, blocks, false),
        None,
    )
}

/// And with the matches of a two-match worker by themselves, and beside an exact `point` estimate.
fn engine_rules(
    hybrid: &PreparedExactStayerHybrid,
    outcome: &[f64],
    (centering, nuisance): (Centering, NuisanceMode),
    exact_limit: usize,
    (least, blocks, squares): (usize, bool, bool),
    point: Option<[f64; PRIMITIVE_TARGETS]>,
) -> GenericJlaResult {
    let problem = with_outcome(hybrid, outcome);
    let execution = GenericJlaExecutionOptions {
        estimator: GenericJlaOptions {
            centering,
            deletion: DeletionMode::Match,
            nuisance,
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
    component.combinations.sensitivity = least;
    component.stayer_blocks = blocks;
    component.two_match_squares = squares;
    component.reported_point = point;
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

/// The forms of the stayers behind the sensitivity diagnostics, sum_r (C_gg 1)_r e_r^2 - e'C_gg e, against the
/// kernel of the exact estimate, whose entries within a stayer are the exact estimator's own second
/// differences along pairs of records. The sum 1'C_gg 1 is (n/N)(1 - n/N) beside controls. The
/// diagnostics are the estimate plus the forms, less these weights times the noise of the record
/// means. For both nuisance rules, since the kernels differ.
#[test]
fn the_stayers_forms_are_those_of_the_exact_estimates_kernel() {
    use crate::exact_estimator::{run_exact_stayer_hybrid, ExactEstimatorOptions};
    for (constant, centering, nuisance) in [
        (false, Centering::Mean, NuisanceMode::Joint),
        (false, Centering::None, NuisanceMode::Joint),
        (true, Centering::Mean, NuisanceMode::FixedOffset),
    ] {
        let hybrid = panel(constant);
        let (y, records) = (
            hybrid.problem.outcome.clone(),
            hybrid.problem.physical_total,
        );
        let estimate = |y: &[f64]| -> [f64; 2] {
            let options = ExactEstimatorOptions {
                centering,
                nuisance,
                memory_budget: MemoryBudget::Unspecified,
                ..ExactEstimatorOptions::default()
            };
            let problem = with_outcome(&hybrid, y);
            let found = run_exact_stayer_hybrid(&problem, &hybrid.plan, options).unwrap();
            let x = found.estimator.corrected;
            [x.worker, x.total]
        };
        let result = engine_with(&hybrid, &y, (centering, nuisance), usize::MAX, 1);
        let point = [result.corrected.worker, result.corrected.total];
        let found = result
            .component_inference
            .unwrap()
            .split_sensitivity
            .unwrap();
        let taken = TAKEN.take();
        let stayer = |rows: &Vec<usize>| hybrid.plan.stayer_rows[rows[0]];
        let rows: Vec<usize> = taken
            .rows
            .iter()
            .filter(|x| stayer(x))
            .flatten()
            .copied()
            .collect();
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for r in rows {
            let worker = hybrid.problem.row_worker[r];
            match groups.last_mut() {
                Some(x) if hybrid.problem.row_worker[x[0]] == worker => x.push(r),
                _ => groups.push(vec![r]),
            }
        }
        assert_eq!(groups.len(), 3);
        let (mut expected, mut apart) = (point, 0.0_f64);
        for (g, group) in groups.iter().enumerate() {
            // Half the second difference at zero outcomes is the form itself.
            let form = |step: &dyn Fn(usize) -> f64| -> [f64; 2] {
                let mut moved = vec![0.0; y.len()];
                for (k, &r) in group.iter().enumerate() {
                    moved[r] = step(k);
                }
                estimate(&moved)
            };
            let n = group.len();
            let entry: Vec<[f64; 2]> = (0..n * n)
                .map(|x| {
                    let (i, j) = (x / n, x % n);
                    let one = |k: usize| f64::from(u8::from(k == i));
                    let two = |k: usize| f64::from(u8::from(k == j));
                    let [sum, gap] = [1.0, -1.0].map(|s| form(&|k| one(k) + s * two(k)));
                    [0, 1].map(|t| (sum[t] - gap[t]) / 4.0)
                })
                .collect();
            let mean = group.iter().map(|&r| taken.net[r]).sum::<f64>() / n as f64;
            let e: Vec<f64> = group.iter().map(|&r| taken.net[r] - mean).collect();
            let share = n as f64 / records as f64;
            let weight = share * (1.0 - share);
            let square = e.iter().map(|e| e * e).sum::<f64>();
            for t in 0..2 {
                let (mut one, mut q) = (0.0, 0.0);
                for (x, entry) in entry.iter().enumerate() {
                    let (i, j) = (x / n, x % n);
                    one += entry[t];
                    q += entry[t] * (e[i] * e[i] - e[i] * e[j]);
                }
                assert!((one - weight).abs() < 1e-10, "{one} against {weight}");
                let got = taken.forms[t][g];
                assert!((got - q).abs() < 1e-9 * q.abs(), "stayer {g}: {got} {q}");
                let plain = weight * square / (n - 1) as f64;
                apart = apart.max((q / plain - 1.0).abs());
                expected[t] += got - weight * found.record_variance;
            }
        }
        // On this small panel the controls' part of the kernel is large for some stayer.
        eprintln!(
            "constant {constant} {centering:?} {nuisance:?}: up to {apart:.3} from no controls"
        );
        assert!(apart > 0.05);
        // Controls that are constant within the matches flag every mover here, and none is a donor.
        assert_eq!(found.donors == 0, constant);
        for (got, want) in found.by_record.iter().zip(expected).filter(|_| !constant) {
            assert!((got.estimate - want).abs() < 1e-11, "{got:?} {want}");
        }
    }
}

/// The sensitivity diagnostics count a row of frequency two as two records: with exact geometry they are
/// those of the panel in which it is two rows.
#[test]
fn the_sensitivity_diagnostics_count_copies_as_records() {
    let [stored, copied] = [false, true].map(|copies| {
        let hybrid = panel_with(false, copies);
        let y = hybrid.problem.outcome.clone();
        let estimate = (Centering::Mean, NuisanceMode::Joint);
        let result = engine_with(&hybrid, &y, estimate, usize::MAX, 1);
        let point = [result.corrected.worker, result.corrected.total];
        let inference = result.component_inference.unwrap();
        (y.len(), point, inference.split_sensitivity.unwrap())
    });
    assert!(copied.0 > stored.0 && stored.2.donors > 0);
    let same = |a: f64, b: f64| assert!((a - b).abs() < 1e-9 * a.abs().max(1e-3), "{a} {b}");
    let (a, b) = (&stored.2, &copied.2);
    assert_eq!((a.donors, a.singles), (b.donors, b.singles));
    same(a.unit_variance, b.unit_variance);
    same(a.record_variance, b.record_variance);
    for (x, y) in a.lengths.iter().zip(&b.lengths) {
        assert_eq!((x.records, x.donors), (y.records, y.donors));
        assert_eq!(x.source, y.source);
        same(x.variance, y.variance);
    }
    for t in 0..4 {
        assert_eq!(a.variance[t].status, b.variance[t].status);
        same(a.variance[t].variance, b.variance[t].variance);
    }
    // The point estimates have the noise of their projections, which differ; the corrections do not.
    for t in 0..2 {
        same(
            a.by_record[t].estimate - stored.1[t],
            b.by_record[t].estimate - copied.1[t],
        );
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
        let leading = engine_result(&hybrid, y, centering, usize::MAX);
        let leading = leading.component_inference.unwrap().split_leading.unwrap();
        let (q1, spectrum) = (leading.q1, leading.spectrum);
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
        let total: f64 = (0..y.len()).map(weight).sum();
        // The controls stand less their means, so that no constant added to one of them matters.
        let level = [0, 1].map(|k| {
            let of = |r: usize| weight(r) * problem.controls[k][r];
            (0..y.len()).map(of).sum::<f64>() / total
        });
        let index = |r: usize, beta: &[f64]| -> f64 {
            dot(&row(r)[first..], &beta[first..]) - dot(&level, &beta[first..])
        };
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
            let slope = [0, 1]
                .map(|k| dot(&plain, &problem.controls[k]) - level[k] * plain.iter().sum::<f64>());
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
            // The largest share of a unit in the squared weights, which sum to one: here a stayer's record is
            // a unit.
            let square = |r: usize| own[r] * own[r] / weight(r);
            let total: f64 = (0..y.len()).map(square).sum();
            let of_unit = |rows: &Vec<usize>| rows.iter().map(|&r| square(r)).sum::<f64>();
            let largest = taken.rows.iter().map(of_unit).fold(0.0, f64::max);
            assert!((total - 1.0).abs() < 1e-8, "{total}");
            assert!((spectrum[t].maximum_mode_weight_squared - largest).abs() < 1e-10);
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

/// The largest squared weight of an independent unit in the leading score of every component: over the
/// records of a mover's match, of which the unit sum misses the part within the match, and over a
/// stayer's records together where they may depend on each other. Two designs of an outside review.
#[test]
fn the_concentration_of_a_score_is_that_of_its_independent_units() {
    let estimate = (Centering::Mean, NuisanceMode::Joint);
    let of = |hybrid: &PreparedExactStayerHybrid, blocks: bool| -> [f64; 4] {
        let y = hybrid.problem.outcome.clone();
        let result = engine_blocks(hybrid, &y, estimate, usize::MAX, (0, blocks));
        let leading = result.component_inference.unwrap().split_leading.unwrap();
        leading.spectrum.map(|x| x.maximum_mode_weight_squared)
    };
    let close = |found: [f64; 4], want: [Option<f64>; 4]| {
        for (found, want) in found.iter().zip(want) {
            let gap = want.map_or(0.0, |x| (found - x).abs());
            assert!(gap < 1e-4, "{found} against {want:?}");
        }
    };
    let mut rng = Uniform(3);
    // Twenty workers with two matches of two records at three firms, and a control that varies within
    // the first eleven matches and between the first worker and the others. The unit sums alone gave
    // 0.0796 for the worker variance, 0.0442 for the covariance and 0.0792 for the sum.
    let mut input = InputColumns {
        worker: Vec::new(),
        firm: Vec::new(),
        deletion: Vec::new(),
        outcome: Vec::new(),
        frequency: vec![1; 80],
        target_weight: vec![1.0; 80],
        controls: vec![Vec::new()],
    };
    for row in 0..80_usize {
        let (worker, half) = (row / 4, row % 4 / 2);
        let between: f64 = if worker == 0 {
            (19.0 / 80.0_f64).sqrt()
        } else {
            -1.0 / 1_520.0_f64.sqrt()
        };
        let sign = if row % 2 == 0 { 1.0 } else { -1.0 };
        let varies = f64::from(u8::from(2 * worker + half < 11));
        input.worker.push(worker as u64 + 1);
        input.firm.push(((worker + half) % 3) as u64 + 1);
        input.deletion.push((2 * worker + half) as u64 + 1);
        input.outcome.push(rng.next());
        input.controls[0].push(5.0_f64.sqrt() * between + sign * varies / 22.0_f64.sqrt());
    }
    let problem = |input: InputColumns, stayers: StayerAugmentationInput| {
        let rows = input.worker.len();
        let problem = CanonicalInput::from_validated(input.validate().unwrap())
            .unwrap()
            .compress(&vec![true; rows])
            .unwrap();
        prepare_exact_stayer_hybrid(&problem, stayers).unwrap()
    };
    let none = StayerAugmentationInput {
        worker: Vec::new(),
        firm: Vec::new(),
        outcome: Vec::new(),
        frequency: Vec::new(),
        target_weight: Vec::new(),
        controls: vec![Vec::new()],
    };
    let hybrid = problem(input, none);
    let want = [0.15483, 0.05263, 0.05178, 0.15492];
    close(of(&hybrid, true), want.map(Some));
    // Thirty movers between two firms and two stayers with twenty records each. Each stayer has 0.30 of
    // the squared weights for the worker variance, and one of its records 0.015. The sum has no
    // direction of its own without controls.
    let mut input = InputColumns {
        worker: (0..60).map(|r| r / 2 + 1).collect(),
        firm: (0..60).map(|r| r % 2 + 1).collect(),
        deletion: (1..61).collect(),
        outcome: Vec::new(),
        frequency: vec![1; 60],
        target_weight: vec![1.0; 60],
        controls: Vec::new(),
    };
    input.outcome.extend((0..60).map(|_| rng.next()));
    let stayers = StayerAugmentationInput {
        worker: (0..40).map(|r| r / 20 + 1).collect(),
        firm: (0..40).map(|r| r / 20 + 1).collect(),
        outcome: (0..40).map(|_| rng.next()).collect(),
        frequency: vec![1; 40],
        target_weight: vec![1.0; 40],
        controls: Vec::new(),
    };
    let hybrid = problem(input, stayers);
    let (together, apart) = (of(&hybrid, true), of(&hybrid, false));
    close(together, [Some(0.3), Some(0.01667), Some(0.09189), None]);
    close(apart, [Some(0.015), Some(0.01667), Some(0.0136), None]);
}

/// The kernel of the joint estimate between two units, from second differences of the exact estimator along the
/// unit sums, against the two-way kernel with what `JointPairs` adds: with controls that vary within the matches and with
/// others, centred and not. The entries of the firm variance on the contrasts of the two-match workers are the
/// projection of the kernel on them.
#[test]
fn the_pairs_have_the_kernel_of_the_joint_estimate() {
    use crate::exact_estimator::{run_exact_stayer_hybrid, ExactEstimatorOptions};
    for (constant, centering) in [
        (false, Centering::Mean),
        (false, Centering::None),
        (true, Centering::Mean),
    ] {
        let hybrid = panel(constant);
        let y = hybrid.problem.outcome.clone();
        engine_result(&hybrid, &y, centering, usize::MAX);
        let taken = TAKEN.take();
        let (problem, n) = (&hybrid.problem, taken.rows.len());
        let stayer = |u: usize| hybrid.plan.stayer_rows[taken.rows[u][0]];
        let weight = |u: usize, r: usize| {
            if stayer(u) {
                1.0
            } else {
                problem.frequency[r] as f64
            }
        };
        let mass: Vec<f64> = (0..n)
            .map(|u| taken.rows[u].iter().map(|&r| weight(u, r)).sum())
            .collect();
        let total: f64 = mass.iter().sum();
        let estimate = |units: &[usize]| -> [f64; 3] {
            let mut y = vec![0.0; y.len()];
            for &u in units {
                for &r in &taken.rows[u] {
                    y[r] += 1.0 / mass[u].sqrt();
                }
            }
            let options = ExactEstimatorOptions {
                centering,
                memory_budget: MemoryBudget::Unspecified,
                ..ExactEstimatorOptions::default()
            };
            let problem = with_outcome(&hybrid, &y);
            let found = run_exact_stayer_hybrid(&problem, &hybrid.plan, options).unwrap();
            let x = found.estimator.corrected;
            [x.worker, x.firm, x.covariance]
        };
        let own: Vec<[f64; 3]> = (0..n).map(|u| estimate(&[u])).collect();
        let entry = |u: usize, v: usize| -> [f64; 3] {
            let both = estimate(&[u, v]);
            core::array::from_fn(|t| 0.5 * (both[t] - own[u][t] - own[v][t]))
        };
        // The two-way kernel, centred where the correction outcome is.
        let two_way = |t: usize| -> Vec<f64> {
            let mut c: Vec<f64> = taken.pairs.iter().map(|x| x.0[t]).collect();
            if centering == Centering::None {
                return c;
            }
            for by_row in [true, false] {
                for i in 0..n {
                    let at = |j: usize| if by_row { i * n + j } else { j * n + i };
                    let mean = (0..n).map(|j| c[at(j)] * mass[j].sqrt()).sum::<f64>() / total;
                    (0..n).for_each(|j| c[at(j)] -= mean * mass[j].sqrt());
                }
            }
            c
        };
        let two_way = [0, 1, 2].map(two_way);
        let worker = |u: usize| problem.row_worker[taken.rows[u][0]];
        let partner: Vec<Option<usize>> = (0..n)
            .map(|u| {
                let others: Vec<usize> = (0..n)
                    .filter(|&v| v != u && worker(u) == worker(v))
                    .collect();
                (!stayer(u) && others.len() == 1).then(|| others[0])
            })
            .collect();
        let (mut largest, mut worst, mut size, mut tested) =
            ([0.0_f64; 4], [0.0_f64; 4], [0.0_f64; 3], [0; 2]);
        for u in 0..n {
            for v in u + 1..n {
                let change = taken.pairs[u * n + v].1;
                if stayer(u) && stayer(v) || partner[u] == Some(v) {
                    assert_eq!(change, [0.0; 4]);
                    continue;
                }
                assert_eq!(change, taken.pairs[v * n + u].1);
                if (u + v) % 3 != 0 {
                    continue;
                }
                let want = entry(u, v);
                for t in 0..3 {
                    let found = two_way[t][u * n + v] + change[t];
                    largest[t] = largest[t].max(want[t].abs());
                    size[t] = size[t].max(change[t].abs());
                    worst[t] = worst[t].max((found - want[t]).abs());
                }
                tested[0] += 1;
                // The firm variance on the contrasts, for a few pairs.
                if partner[u].is_some() && (u + v) % 5 == 0 {
                    let side = |u: usize| {
                        let Some(x) = partner[u] else {
                            return vec![(u, 1.0)];
                        };
                        let both = mass[u] + mass[x];
                        let (k, l) = ((mass[x] / both).sqrt(), -(mass[u] / both).sqrt());
                        vec![(u, k * k), (x, k * l)]
                    };
                    // The centring puts a part of order 1/N off the contrasts into the two-way entries.
                    let (mut want, mut found) = (0.0, change[3]);
                    for (a, s) in side(u) {
                        for (b, r) in side(v) {
                            want += s * r * entry(a, b)[1];
                            found += s * r * two_way[1][a * n + b];
                        }
                    }
                    largest[3] = largest[3].max(want.abs());
                    worst[3] = worst[3].max((found - want).abs());
                    tested[1] += 1;
                }
            }
        }
        eprintln!(
            "constant {constant} {centering:?}: {worst:?} of {largest:?}, {size:?}, {tested:?}"
        );
        assert!(tested[0] > 100 && tested[1] > 10, "{tested:?}");
        for t in 0..4 {
            assert!(worst[t] < 1e-8 * largest[t], "constant {constant} {t}");
        }
        assert!((0..3).all(|t| size[t] > 0.01 * largest[t]));
    }
}

/// The outside review's example against the two-way kernel in the pair term: 100 movers between two firms, a
/// control (s + 1/8)(1, -1) with s = -1 for the first half of them and 1 for the others, and errors in one record of
/// each of the last two. The first term has the loads of the joint estimate; the pair term with the two-way
/// kernel took more away than these hold, and the mean of the variance estimate of the firm variance was 0.47 of the
/// variance. With the kernel of the joint estimate it is 1.17. The dense reference has 0.39 and 1.05 with
/// prediction sets of its own (`test_panel_split.py`).
#[test]
fn the_pair_term_beside_joint_loads_takes_out_no_more_than_they_hold() {
    const MOVERS: usize = 100;
    let rows = 2 * MOVERS;
    let side = |r: usize| 1.0 - 2.0 * (r % 2) as f64;
    let input = InputColumns {
        worker: (0..rows).map(|r| r as u64 / 2 + 1).collect(),
        firm: (0..rows).map(|r| r as u64 % 2 + 1).collect(),
        deletion: (0..rows).map(|r| r as u64 + 1).collect(),
        outcome: (0..rows).map(|r| r as f64).collect(),
        frequency: vec![1; rows],
        target_weight: vec![1.0; rows],
        controls: vec![(0..rows)
            .map(|r| (if r < MOVERS { -0.875 } else { 1.125 }) * side(r))
            .collect()],
    };
    let noisy = [rows - 4, rows - 2];
    let (estimate, variance) = beside_exact_points(input, |a, b| {
        let mut y = vec![0.0; rows];
        (y[noisy[0]], y[noisy[1]]) = (a, b);
        y
    });
    let ratio = estimate[1] / variance[1];
    assert!((ratio - 1.1748).abs() < 1e-3, "{ratio}");
}

/// The outside review's example in which a control takes up a mover's own error: two movers between A and B
/// and 82 between B and C, shocks in one record of the first mover and, a tenth of the size, of the last, and a
/// control whose coefficient moves with the first shock by as much as the mover's wage change does. The
/// mover's contrast has one prediction and takes its own square; net of the control at the coefficient of the
/// full sample it does not move at all, and the mean of the variance estimate of the sum was 0.0003 of the
/// variance over the four equally likely outcomes. The dense reference gives 1.001 (`test_panel_split.py`).
#[test]
fn a_control_does_not_take_a_movers_own_error_out_of_its_square() {
    const MOVERS: usize = 82;
    let change = |worker: usize| match worker {
        0 => 101.6,
        1 => 100.0,
        w if w < MOVERS => 1.0 - 2.0 * (w % 2) as f64,
        _ => 0.0,
    };
    let rows = 2 * (MOVERS + 2);
    let input = InputColumns {
        worker: (0..rows).map(|r| r as u64 / 2 + 1).collect(),
        firm: (0..rows)
            .map(|r| r as u64 % 2 + 1 + u64::from(r >= 4))
            .collect(),
        deletion: (0..rows).map(|r| r as u64 + 1).collect(),
        outcome: (0..rows).map(|r| r as f64).collect(),
        frequency: vec![1; rows],
        target_weight: vec![1.0; rows],
        controls: vec![(0..rows)
            .map(|r| (0.5 - (r % 2) as f64) * change(r / 2))
            .collect()],
    };
    let (estimate, variance) = beside_exact_points(input, |a, b| {
        let mut y = vec![0.0; rows];
        (y[0], y[1], y[rows - 2]) = (1.0 + 0.001 * a, 1.0, 0.0001 * b);
        y
    });
    let ratio = estimate[3] / variance[3];
    assert!((ratio - 1.001).abs() < 2e-3, "{ratio}");
}

/// Over the four outcomes `outcome(a, b)` with a and b one or minus one: the mean variance estimates of the
/// default rules and the variances of the exact estimates. The panel has movers alone and an outcome that
/// numbers its rows. Its control does not vary within a match, so the pass stands beside the exact
/// estimate, which has certified the deletions.
fn beside_exact_points(
    input: InputColumns,
    outcome: impl Fn(f64, f64) -> Vec<f64>,
) -> ([f64; 4], [f64; 4]) {
    use crate::exact_estimator::{run_exact_stayer_hybrid, ExactEstimatorOptions};
    let rows = input.worker.len();
    let problem = CanonicalInput::from_validated(input.validate().unwrap())
        .unwrap()
        .compress(&vec![true; rows])
        .unwrap();
    let none = StayerAugmentationInput {
        worker: Vec::new(),
        firm: Vec::new(),
        outcome: Vec::new(),
        frequency: Vec::new(),
        target_weight: Vec::new(),
        controls: vec![Vec::new()],
    };
    let hybrid = prepare_exact_stayer_hybrid(&problem, none).unwrap();
    let (mut estimate, mut point) = ([0.0; 4], Vec::new());
    for (a, b) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
        // The stored rows have the numbers of the input's as their outcomes.
        let given = outcome(a, b);
        let y: Vec<f64> = problem.outcome.iter().map(|&r| given[r as usize]).collect();
        let options = ExactEstimatorOptions {
            memory_budget: MemoryBudget::Unspecified,
            ..ExactEstimatorOptions::default()
        };
        let exact = run_exact_stayer_hybrid(&with_outcome(&hybrid, &y), &hybrid.plan, options);
        let x = exact.unwrap().estimator.corrected;
        point.push([x.worker, x.firm, x.covariance, x.total]);
        let result = engine_rules(
            &hybrid,
            &y,
            (Centering::Mean, NuisanceMode::Joint),
            usize::MAX,
            (0, true, true),
            Some([x.worker, x.firm, x.covariance]),
        );
        let report = result.component_inference.unwrap().split_panel.unwrap();
        assert!(report.exact && report.flagged_solves == 0);
        for (t, estimate) in estimate.iter_mut().enumerate() {
            *estimate += report.covariance[5 * t] / 4.0;
        }
    }
    let variance = core::array::from_fn(|t| {
        let mean = point.iter().map(|x| x[t]).sum::<f64>() / 4.0;
        point.iter().map(|x| (x[t] - mean).powi(2)).sum::<f64>() / 4.0
    });
    (estimate, variance)
}

/// Every reported number of the split pass, by name.
fn reported(result: GenericJlaResult) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    let mut add = |name: &str, x: &[f64]| {
        for (k, x) in x.iter().enumerate() {
            out.push((format!("{name} {k}"), *x));
        }
    };
    let x = &result.corrected;
    add("point", &[x.worker, x.firm, x.covariance, x.total]);
    let x = result.component_inference.unwrap();
    let panel = x.split_panel.unwrap();
    add("covariance", &panel.covariance);
    add("replaced", &panel.replaced.map(f64::from));
    add("share variance", &panel.share_variance);
    add("share score", &panel.share_score);
    add("numerical error", &panel.numerical_error);
    add("concentration", &panel.concentration);
    add("control share", &[panel.control_share]);
    let leading = x.split_leading.unwrap();
    for (q1, spectrum) in leading.q1.iter().zip(&leading.spectrum) {
        add("eigenvalue", &[spectrum.leading_eigenvalue]);
        let score = [q1.leading_variance_correction, q1.leading_variance];
        add("score's variance", &score);
        add("remainder's variance", &[q1.remainder_variance]);
        add("status", &[f64::from(q1.status as u8)]);
        add("interval", &[q1.confidence_lower, q1.confidence_upper]);
    }
    for x in &x.split_combinations {
        add("combination", &[x.estimate, x.variance]);
    }
    let sensitivity = x.split_sensitivity.unwrap();
    add("sensitivity", &sensitivity.variance.map(|x| x.variance));
    add("sensitivity", &sensitivity.by_record.map(|x| x.estimate));
    out
}

/// A constant added to a control, such as a calendar year in place of the year from one, leaves every
/// reported number as it is. The one exception is not tested: without centring the estimate with
/// `nuisance(fixedoffset)` is itself a function of the level of the outcomes net of the controls.
#[test]
fn a_controls_origin_changes_nothing() {
    use Centering::{Corrected, Mean, None};
    use NuisanceMode::{FixedOffset, Joint};
    let mut hybrid = panel(false);
    let mut moved = panel(false);
    // Levels of the outcomes as those of log wages, which matter without centring.
    for problem in [&mut hybrid.problem, &mut moved.problem] {
        problem.outcome.iter_mut().for_each(|y| *y += 3.0);
    }
    // In standard deviations of the control about as far from zero as a calendar year.
    for x in &mut moved.problem.controls[0] {
        *x += 300.0;
    }
    let y = hybrid.problem.outcome.clone();
    for (centering, nuisance) in [
        (Mean, Joint),
        (None, Joint),
        (Corrected, Joint),
        (Mean, FixedOffset),
        (Corrected, FixedOffset),
    ] {
        for (limit, tolerance) in [(usize::MAX, 1e-8), (0, 1e-7)] {
            let of = |hybrid| reported(engine_with(hybrid, &y, (centering, nuisance), limit, 1));
            let (found, other) = (of(&hybrid), of(&moved));
            assert_eq!(found.len(), other.len());
            let mut worst = 0.0_f64;
            for ((name, a), (_, b)) in found.iter().zip(&other) {
                let gap = if a == b { 0.0 } else { (a - b).abs() / a.abs() };
                worst = worst.max(gap);
                assert!(
                    gap < tolerance || (a.is_nan() && b.is_nan()),
                    "{centering:?} {nuisance:?} limit {limit} {name}: {a:e} against {b:e}"
                );
            }
            eprintln!("{centering:?} {nuisance:?} limit {limit}: {worst:e}");
        }
    }
}

/// The same for repeat-measurement standard errors, the default method, with match and observation
/// units: estimates and their variances whatever the centring, and without it the `q = 1` pieces as
/// well. With it these keep a trace of the origin: the search of the leading direction stops with a small
/// part along the constant vector, which the controls' own means multiply.
#[test]
fn a_controls_origin_changes_no_repeat_measurement_standard_error() {
    let run = |shift: f64, unit: ComponentInferenceUnit, centering: Centering| {
        let mut hybrid = panel_with(false, true);
        hybrid.problem.controls[0]
            .iter_mut()
            .for_each(|x| *x += shift);
        // Near zero in the mean: at a higher level so small a panel has no positive unit variances.
        let y: Vec<f64> = hybrid.problem.outcome.iter().map(|y| y - 2.0).collect();
        let problem = with_outcome(&hybrid, &y);
        let by_match = unit == ComponentInferenceUnit::Match;
        let execution = GenericJlaExecutionOptions {
            estimator: GenericJlaOptions {
                centering,
                deletion: if by_match {
                    DeletionMode::Match
                } else {
                    DeletionMode::Observation
                },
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
        let component = crate::component_inference::prepare_repeat_measurement_with_interrupt(
            &problem,
            unit,
            options,
            Default::default(),
            &mut NeverInterrupt,
        )
        .unwrap();
        let result = run_generic_jla_with_resolved_execution_interrupt(
            &problem,
            execution,
            None,
            Some(&component),
            by_match.then_some(&hybrid.plan),
            2,
            cmg,
            &mut NeverInterrupt,
        )
        .unwrap();
        let point = &result.corrected;
        let mut out = vec![point.worker, point.firm, point.covariance, point.total];
        let inference = result.component_inference.unwrap();
        out.extend((0..REPORTED_TARGETS).map(|t| inference.covariance[t * (REPORTED_TARGETS + 1)]));
        if centering == Centering::None {
            let repeat = inference.residual_noise.unwrap().repeat.unwrap();
            for q1 in &repeat.leading.unwrap().q1 {
                out.extend([
                    q1.leading_variance,
                    q1.remainder_variance,
                    q1.confidence_lower,
                    q1.confidence_upper,
                ]);
            }
        }
        out
    };
    for unit in [
        ComponentInferenceUnit::Match,
        ComponentInferenceUnit::Observation,
    ] {
        for centering in [Centering::None, Centering::Mean] {
            let (found, moved) = (run(0.0, unit, centering), run(300.0, unit, centering));
            for (k, (a, b)) in found.iter().zip(&moved).enumerate() {
                assert!(
                    (a - b).abs() < 1e-8 * a.abs() || (a.is_nan() && b.is_nan()),
                    "{unit:?} {centering:?} number {k}: {a:e} against {b:e}"
                );
            }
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
