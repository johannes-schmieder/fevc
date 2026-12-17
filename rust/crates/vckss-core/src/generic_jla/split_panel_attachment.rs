// SPDX-License-Identifier: MIT

//! Split-sample standard errors on the live generic-JLA solver.
//!
//! The prediction sets and the list of unit pairs are built before the first probe. The
//! leverage and target probes of the point estimate then supply the kernel entries of these
//! pairs, so the pass adds only the solves of the shared attachment: the influence of the
//! outcome, and the separable pair sum by signed pseudo-noise.

use std::time::Instant;

use super::residual_noise_attachment::{prepare_leading, remainder_rhs, LeadingState};
use super::*;
use crate::component_inference::{
    finish_q1_interval, residual_noise_result, ComponentQ0Status, ComponentQ1Status,
    ComponentQ1TargetResult, ComponentSpectrumDiagnostics,
};
use crate::residual_noise::{
    center_units, ControlAdjustment, Diagnostic, NoiseMoments, ResidualCovariance,
};
use crate::split_panel::{
    ControlOutcome, Leading, PanelOptions, PanelOutcome, PanelUnits, TARGETS,
};

/// Units whose prediction residuals the fitted controls can shrink by more than this share of
/// the error variance take the leave-out bound in the first term.
const CONTROL_LEVERAGE_LIMIT: f64 = 0.05;

pub(super) fn plan(
    problem: &CompressedProblem,
    prepared: &ComponentExecution<'_>,
    units: Option<(&MatchPlan, usize)>,
    (threads, probes): (usize, u32),
    interrupt: &mut dyn InterruptCheck,
) -> Result<SplitPanel> {
    interrupt.checkpoint("split_panel_plan")?;
    if probes < 4 {
        return Err(BackendError::invalid(
            "split_panel_plan",
            "split-sample standard errors need at least four random projections",
        ));
    }
    let (plan, movers) = units.ok_or_else(|| {
        BackendError::invariant("split_panel_plan", "the split pass needs deletion matches")
    })?;
    let worker: Vec<u32> = plan
        .cell
        .iter()
        .map(|&cell| problem.cell_worker[cell as usize])
        .collect();
    let firm: Vec<u32> = plan
        .cell
        .iter()
        .map(|&cell| problem.cell_firm[cell as usize])
        .collect();
    let mass: Vec<f64> = plan.physical_count.iter().map(|&x| x as f64).collect();
    let panel = SplitPanel::plan(
        PanelUnits {
            worker: &worker,
            firm: &firm,
            mass: &mass,
            movers,
            workers: problem.workers(),
            firms: problem.firms(),
        },
        PanelOptions {
            seed: prepared.options.seed,
            threads,
            ..PanelOptions::default()
        },
    )?;
    interrupt.checkpoint("split_panel_plan")?;
    Ok(panel)
}

/// Scaled prediction of a mover unit from the coefficients of one solve.
fn unit_value<'a>(
    problem: &'a CompressedProblem,
    plan: &'a MatchPlan,
    coefficients: impl Fn(usize) -> &'a ModelCoefficients + Sync + 'a,
) -> impl Fn(usize, usize) -> f64 + Sync + 'a {
    move |column, unit| {
        let cell = plan.cell[unit] as usize;
        let x = coefficients(column);
        (plan.physical_count[unit] as f64).sqrt()
            * (x.worker[problem.cell_worker[cell] as usize]
                + x.firm[problem.cell_firm[cell] as usize])
    }
}

pub(super) fn record_leverage(
    panel: &mut SplitPanel,
    problem: &CompressedProblem,
    plan: &MatchPlan,
    solution: &[ModelSolve],
    (first, probes): (usize, usize),
) {
    panel.record_leverage(
        (first, solution.len(), probes),
        unit_value(problem, plan, |column| &solution[column].coefficients),
    );
}

pub(super) fn record_target(
    panel: &mut SplitPanel,
    problem: &CompressedProblem,
    plan: &MatchPlan,
    solution: &[ModelSolve],
    (first, probes): (usize, usize),
) {
    panel.record_target(
        (first, solution.len() / 2, probes),
        unit_value(problem, plan, |column| &solution[2 * column].coefficients),
        unit_value(problem, plan, |column| {
            &solution[2 * column + 1].coefficients
        }),
    );
}

/// Leave-out residuals of the fit with controls, by unit: their sum over the root of the mass,
/// and for each control the sum of products with its deviations from the unit mean.
pub(super) struct LeftOut {
    sum: Vec<f64>,
    within: Vec<f64>,
}

pub(super) fn left_out(
    problem: &CompressedProblem,
    plan: &MatchPlan,
    movers: usize,
    controls: &[Vec<f64>],
    deleted_adjusted: &[f64],
    interrupt: &mut dyn InterruptCheck,
) -> Result<LeftOut> {
    let units = plan.rows.len();
    let mut sum = vec![0.0; units];
    let mut within = vec![0.0; checked_matrix_length(units, controls.len(), "left-out products")?];
    for (unit, rows) in plan.rows.iter().enumerate() {
        checkpoint_chunk(interrupt, unit, "split_panel_left_out")?;
        // Stored rows of movers carry the root of their frequency; a stayer unit is one record.
        let weight = |row: usize| {
            if unit < movers {
                problem.frequency[row] as f64
            } else {
                1.0
            }
        };
        let mass = plan.physical_count[unit] as f64;
        let residual = |row: usize| weight(row).sqrt() * deleted_adjusted[row];
        sum[unit] = rows.iter().map(|&row| residual(row)).sum::<f64>() / mass.sqrt();
        for (k, control) in controls.iter().enumerate() {
            let mean = rows.iter().map(|&r| weight(r) * control[r]).sum::<f64>() / mass;
            within[k * units + unit] = rows
                .iter()
                .map(|&r| (control[r] - mean) * residual(r))
                .sum();
        }
    }
    Ok(LeftOut { sum, within })
}

/// Loads with estimated controls: `unit` is summed over the records of a unit, `within` and
/// `bound` are the load-weighted deviations of the outcomes from their unit mean and the
/// load-weighted leave-out residuals.
struct ControlLoads {
    unit: [Vec<f64>; TARGETS],
    within: [Vec<f64>; TARGETS],
    bound: [Vec<f64>; TARGETS],
}

/// The estimate is a form in the outcomes net of the fitted controls, so a record's load is its
/// unit's load less the residualized controls times their fit to all loads. No solve is needed.
fn control_loads(
    control: &ControlAdjustment,
    left_out: &LeftOut,
    influence: [&[f64]; TARGETS],
) -> Result<ControlLoads> {
    let (q, units) = (control.controls, influence[0].len());
    let mut out = ControlLoads {
        unit: influence.map(<[f64]>::to_vec),
        within: core::array::from_fn(|_| vec![0.0; units]),
        bound: core::array::from_fn(|_| vec![0.0; units]),
    };
    for target in 0..TARGETS {
        let score: Vec<f64> = (0..q)
            .map(|k| {
                component_prediction_inner(
                    &control.collapsed[k * units..(k + 1) * units],
                    influence[target],
                )
            })
            .collect::<Result<_>>()?;
        for k in 0..q {
            let fit: f64 = (0..q)
                .map(|j| control.precision[k * q + j] * score[j])
                .sum();
            for unit in 0..units {
                out.unit[target][unit] -= fit * control.residualized[k * units + unit];
                out.within[target][unit] -= fit * control.within[k * units + unit];
                out.bound[target][unit] -= fit * left_out.within[k * units + unit];
            }
        }
        for unit in 0..units {
            out.bound[target][unit] += out.unit[target][unit] * left_out.sum[unit];
        }
    }
    Ok(out)
}

/// Units whose predictions the fitted controls influence too much.
fn flagged_units(
    panel: &SplitPanel,
    control: &ControlAdjustment,
    units: usize,
) -> Result<Vec<bool>> {
    let q = control.controls;
    // precision = L L', so the residualized controls times L are orthonormal.
    let mut factor = vec![0.0; q * q];
    for k in 0..q {
        for j in 0..=k {
            let rest = control.precision[k * q + j]
                - (0..j)
                    .map(|i| factor[k * q + i] * factor[j * q + i])
                    .sum::<f64>();
            factor[k * q + j] = if k == j {
                rest.max(0.0).sqrt()
            } else {
                rest / factor[j * q + j]
            };
        }
    }
    if factor.iter().any(|x| !x.is_finite()) {
        return Err(nonfinite(
            "the control factor of the split pass is nonfinite",
        ));
    }
    let orthonormal: Vec<Vec<f64>> = (0..q)
        .map(|j| {
            let mut x = vec![0.0; units];
            for k in j..q {
                let weight = factor[k * q + j];
                for (x, z) in x.iter_mut().zip(&control.residualized[k * units..]) {
                    *x += weight * z;
                }
            }
            x
        })
        .collect();
    Ok(panel.control_leverage(&orthonormal, CONTROL_LEVERAGE_LIMIT))
}

/// The three primitive vectors and their combination for the variance of the sum.
fn with_sum(x: &[Vec<f64>; PRIMITIVE_TARGETS]) -> [Vec<f64>; TARGETS] {
    let sum = (0..x[0].len())
        .map(|u| x[0][u] + x[1][u] + 2.0 * x[2][u])
        .collect();
    [x[0].clone(), x[1].clone(), x[2].clone(), sum]
}

fn slices(x: &[Vec<f64>; TARGETS]) -> [&[f64]; TARGETS] {
    core::array::from_fn(|t| x[t].as_slice())
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(super) fn run(
    problem: &CompressedProblem,
    prepared: &ComponentExecution<'_>,
    solver: &PreparedModelSolver<'_>,
    coefficients: &ModelCoefficients,
    units: ComponentInferenceRows<'_>,
    working_y: &[f64],
    centered: bool,
    residual: &[f64],
    leverage: &[f64],
    maker_inverse: &[f64],
    target_diagonal: &[Vec<f64>; PRIMITIVE_TARGETS],
    ratios: &[Vec<f64>; PRIMITIVE_TARGETS],
    proxy: &[f64],
    addresses: &ComponentInferenceAddresses,
    mass: Option<&[f64]>,
    (panel, left_out): (SplitPanel, Option<LeftOut>),
    control: Option<&ControlAdjustment>,
    peak_forecast_bytes: u64,
    counter_plan: ComponentInferenceCounterPlan,
    identity_error: f64,
    interrupt: &mut dyn InterruptCheck,
) -> Result<ComponentInferenceResult> {
    let started = Instant::now();
    let rows = units.len(problem);
    let (workers, firms) = (problem.workers(), problem.firms());
    let draws = crate::component_inference::residual_noise_draws(prepared.options.probes)?;
    let mut receipts = Vec::new();
    // Right-hand sides of the kernel images of one unit vector, given its worker-firm fit.
    let kernel_rhs = |outcome: &[f64],
                      fit: &ModelCoefficients,
                      worker: &mut [f64],
                      firm: &mut [f64],
                      interrupt: &mut dyn InterruptCheck|
     -> Result<()> {
        for target in 0..PRIMITIVE_TARGETS {
            let (a, b, _) = primitive_target_rhs(problem, fit, target, interrupt)?;
            let score = component_transpose_rhs_by(
                problem,
                units,
                |row| 0.5 * ratios[target][row] * outcome[row],
                interrupt,
            )?;
            for index in 0..workers {
                worker[target * workers + index] = a[index] + score.0[index];
            }
            for index in 0..firms {
                firm[target * firms + index] = b[index] + score.1[index];
            }
        }
        Ok(())
    };
    let finish = |image: &ModelCoefficients,
                  target: usize,
                  outcome: &[f64],
                  residual: &[f64],
                  prediction: &mut [f64],
                  interrupt: &mut dyn InterruptCheck|
     -> Result<Vec<f64>> {
        component_predict(problem, units, solver, image, prediction, interrupt)?;
        let mut value = finish_influence(prediction, &ratios[target], outcome, residual)?;
        if centered {
            center_units(&mut value, mass, interrupt)?;
        }
        Ok(value)
    };

    // Loads Cy of the realized outcome.
    let mut prediction = vec![0.0; rows];
    let mut worker_rhs = vec![0.0; workers * PRIMITIVE_TARGETS];
    let mut firm_rhs = vec![0.0; firms * PRIMITIVE_TARGETS];
    kernel_rhs(
        working_y,
        coefficients,
        &mut worker_rhs,
        &mut firm_rhs,
        interrupt,
    )?;
    let solved = solver.solve_batch_with_interrupt(
        &worker_rhs,
        &firm_rhs,
        &[],
        PRIMITIVE_TARGETS,
        PRIMITIVE_TARGETS,
        interrupt,
    )?;
    let mut influence: [Vec<f64>; PRIMITIVE_TARGETS] = core::array::from_fn(|_| Vec::new());
    for (target, influence) in influence.iter_mut().enumerate() {
        let solution = &solved.solution[target];
        *influence = finish(
            &solution.coefficients,
            target,
            working_y,
            residual,
            &mut prediction,
            interrupt,
        )?;
        receipts.push(component_solve_receipt(
            ComponentInferenceSolvePhase::Influence,
            target as u32,
            solution,
        ));
    }
    drop(solved);

    let leading = if prepared.options.reference_distribution == ComponentReferenceDistribution::Q1 {
        Some(prepare_leading(
            problem,
            prepared,
            solver,
            coefficients,
            units,
            working_y,
            centered,
            residual,
            maker_inverse,
            target_diagonal,
            &influence,
            proxy,
            mass,
            &mut receipts,
            interrupt,
        )?)
    } else {
        None
    };

    // sum_{u,v} C_uv^2 a_u a_v over all pairs: with v = sqrt(a+) z or sqrt(a-) z, the mean over
    // the normals z of sum_u a_u (Cv)_u^2 is the part of the positive or of the negative a_v.
    let product = panel.leave_out_products(working_y);
    let part = [1.0, -1.0].map(|sign: f64| -> Vec<f64> {
        product
            .iter()
            .map(|&a| (sign * a).max(0.0).sqrt())
            .collect()
    });
    let unit = vec![1.0; rows];
    let rng = CounterRng::new(prepared.options.seed);
    let mut separable = vec![[0.0_f64; TARGETS]; draws / 2];
    let mut remainder = [0.0_f64; TARGETS];
    let width_limit = prepared.options.batch_width.clamp(1, draws);
    for first in (0..draws).step_by(width_limit) {
        crate::progress::advance(crate::progress::INFERENCE, first, draws);
        interrupt.checkpoint("split_panel_batch")?;
        let width = width_limit.min(draws - first);
        let mut outcome = vec![0.0; rows * width];
        let mut worker = vec![0.0; workers * width];
        let mut firm = vec![0.0; firms * width];
        solver.statistical_work(
            outcome
                .chunks_mut(rows)
                .zip(worker.chunks_mut(workers).zip(firm.chunks_mut(firms))),
            "split_panel_noise",
            |local, (outcome, (worker, firm)), interrupt| {
                fill_gaussian_pseudo_outcome(
                    rng,
                    (first + local) as u64,
                    &addresses.entity,
                    &addresses.subdraw,
                    &unit,
                    outcome,
                    interrupt,
                )?;
                for (value, root) in outcome.iter_mut().zip(&part[(first + local) % 2]) {
                    *value *= root;
                }
                if centered {
                    center_units(outcome, mass, interrupt)?;
                }
                let rhs = component_transpose_rhs(problem, units, outcome, interrupt)?;
                worker.copy_from_slice(&rhs.0);
                firm.copy_from_slice(&rhs.1);
                Ok(())
            },
            interrupt,
        )?;
        let fitted =
            solver.solve_batch_with_interrupt(&worker, &firm, &[], width, width, interrupt)?;
        let columns = width * PRIMITIVE_TARGETS;
        let mut worker = vec![0.0; workers * columns];
        let mut firm = vec![0.0; firms * columns];
        solver.statistical_work(
            worker
                .chunks_mut(workers * PRIMITIVE_TARGETS)
                .zip(firm.chunks_mut(firms * PRIMITIVE_TARGETS)),
            "split_panel_kernel_rhs",
            |local, (worker, firm), interrupt| {
                kernel_rhs(
                    &outcome[local * rows..(local + 1) * rows],
                    &fitted.solution[local].coefficients,
                    worker,
                    firm,
                    interrupt,
                )
            },
            interrupt,
        )?;
        let images =
            solver.solve_batch_with_interrupt(&worker, &firm, &[], columns, width, interrupt)?;
        drop((worker, firm));
        // The remainder kernels of the four targets on the same pseudo-noise.
        let remainder_images = match &leading {
            Some(state) => {
                let columns = width * TARGETS;
                let mut worker = vec![0.0; workers * columns];
                let mut firm = vec![0.0; firms * columns];
                solver.statistical_work(
                    worker
                        .chunks_mut(workers * TARGETS)
                        .zip(firm.chunks_mut(firms * TARGETS)),
                    "split_panel_remainder_rhs",
                    |local, (worker, firm), interrupt| {
                        remainder_rhs(
                            problem,
                            units,
                            state,
                            &outcome[local * rows..(local + 1) * rows],
                            &fitted.solution[local].coefficients,
                            worker,
                            firm,
                            interrupt,
                        )
                    },
                    interrupt,
                )?;
                Some(solver.solve_batch_with_interrupt(
                    &worker,
                    &firm,
                    &[],
                    columns,
                    width,
                    interrupt,
                )?)
            }
            None => None,
        };
        let mut sums = vec![[[0.0; TARGETS]; 2]; width];
        solver.statistical_work(
            sums.iter_mut(),
            "split_panel_kernel_images",
            |local, sums, interrupt| {
                let outcome = &outcome[local * rows..(local + 1) * rows];
                let mut prediction = vec![0.0; rows];
                component_predict(
                    problem,
                    units,
                    solver,
                    &fitted.solution[local].coefficients,
                    &mut prediction,
                    interrupt,
                )?;
                let residual: Vec<f64> = outcome
                    .iter()
                    .zip(&prediction)
                    .map(|(y, p)| y - p)
                    .collect();
                let mut image: [Vec<f64>; PRIMITIVE_TARGETS] = core::array::from_fn(|_| Vec::new());
                for (target, image) in image.iter_mut().enumerate() {
                    *image = finish(
                        &images.solution[local * PRIMITIVE_TARGETS + target].coefficients,
                        target,
                        outcome,
                        &residual,
                        &mut prediction,
                        interrupt,
                    )?;
                }
                let mut sum = [StableAccumulator::default(); TARGETS];
                for row in 0..rows {
                    let [w, f, c] = [image[0][row], image[1][row], image[2][row]];
                    for (sum, value) in sum.iter_mut().zip([w, f, c, w + f + 2.0 * c]) {
                        sum.add(product[row] * value * value);
                    }
                }
                sums[0] = sum.map(|x| x.finish());
                if let (Some(state), Some(images)) = (&leading, &remainder_images) {
                    for (target, sum) in sums[1].iter_mut().enumerate() {
                        let image = &images.solution[local * TARGETS + target].coefficients;
                        component_predict(
                            problem,
                            units,
                            solver,
                            image,
                            &mut prediction,
                            interrupt,
                        )?;
                        let direction = &state.direction[target];
                        let mut value = finish_q1_influence(
                            &prediction,
                            &state.ratio[target],
                            outcome,
                            &residual,
                            &direction.mode,
                            direction.eigenvalue,
                            component_prediction_inner(&direction.mode, outcome)?,
                        )?;
                        if centered {
                            center_units(&mut value, mass, interrupt)?;
                        }
                        let mut total = StableAccumulator::default();
                        for row in 0..rows {
                            total.add(product[row] * value[row] * value[row]);
                        }
                        *sum = total.finish();
                    }
                }
                Ok(())
            },
            interrupt,
        )?;
        for local in 0..width {
            let draw = first + local;
            receipts.push(component_solve_receipt(
                ComponentInferenceSolvePhase::CovarianceProbe,
                draw as u32,
                &fitted.solution[local],
            ));
            for target in 0..PRIMITIVE_TARGETS {
                receipts.push(component_solve_receipt(
                    ComponentInferenceSolvePhase::Influence,
                    target as u32,
                    &images.solution[local * PRIMITIVE_TARGETS + target],
                ));
            }
            if let Some(images) = &remainder_images {
                for target in 0..TARGETS {
                    receipts.push(component_solve_receipt(
                        ComponentInferenceSolvePhase::Influence,
                        (PRIMITIVE_TARGETS + target) as u32,
                        &images.solution[local * TARGETS + target],
                    ));
                }
            }
            let sign = if draw % 2 == 0 { 1.0 } else { -1.0 };
            for target in 0..TARGETS {
                separable[draw / 2][target] += sign * sums[local][0][target];
                remainder[target] += sign * sums[local][1][target];
            }
        }
    }
    crate::progress::advance(crate::progress::INFERENCE, draws, draws);
    let pairs = separable.len() as f64;
    let mean: [f64; TARGETS] =
        core::array::from_fn(|t| separable.iter().map(|x| x[t]).sum::<f64>() / pairs);
    let error: [f64; TARGETS] = core::array::from_fn(|t| {
        let square: f64 = separable.iter().map(|x| (x[t] - mean[t]).powi(2)).sum();
        (square / (pairs - 1.0).max(1.0) / pairs).sqrt()
    });
    let solves = started.elapsed().as_secs_f64();
    interrupt.checkpoint("split_panel_evaluate")?;
    let all_loads = with_sum(&influence);
    let all_ratios = with_sum(ratios);
    let controls = match (control, &left_out) {
        (Some(control), Some(left_out)) => Some((
            control_loads(control, left_out, slices(&all_loads))?,
            flagged_units(&panel, control, rows)?,
        )),
        (None, None) => None,
        _ => {
            return Err(BackendError::invariant(
                "split_panel",
                "the split pass lost its control inputs",
            ))
        }
    };
    let mut report = panel.report(
        PanelOutcome {
            outcome: working_y,
            load: slices(controls.as_ref().map_or(&all_loads, |x| &x.0.unit)),
            ratio: slices(&all_ratios),
            records: problem.physical_total as f64,
            controls: controls.as_ref().map(|(x, flagged)| ControlOutcome {
                within: slices(&x.within),
                flagged,
                bound: slices(&x.bound),
            }),
            leading: None,
        },
        mean,
        error,
    )?;
    report.seconds.solves = solves;
    let split_leading = match leading {
        Some(state) => Some(finish_leading(
            prepared,
            &panel,
            PanelOutcome {
                outcome: working_y,
                load: slices(&all_loads),
                ratio: slices(&all_ratios),
                records: problem.physical_total as f64,
                controls: None,
                leading: None,
            },
            &state,
            control.zip(left_out.as_ref()),
            controls.as_ref().map(|x| x.1.as_slice()),
            (remainder.map(|x| x / pairs), mean),
            draws as u32,
        )?),
        None => None,
    };

    let covariance = ResidualCovariance::split(&report)?;
    let moments = NoiseMoments::split(draws as u32);
    let diagnostic = Diagnostic::split(&moments)?;
    let mut result = residual_noise_result(rows, &covariance, &moments, diagnostic)?;
    result.probes = prepared.options.probes;
    for receipt in &receipts {
        result.maximum_iterations = result.maximum_iterations.max(receipt.iterations);
        result.maximum_reduced_residual = result
            .maximum_reduced_residual
            .max(receipt.reduced_residual);
        result.maximum_complete_residual = result
            .maximum_complete_residual
            .max(receipt.complete_residual);
    }
    result.solve_receipts = receipts;
    result.full_residual_tolerance = solver.options().full_residual_tolerance();
    result.peak_forecast_bytes = peak_forecast_bytes;
    result.leverage = leverage.to_vec();
    result.maker_inverse = maker_inverse.to_vec();
    result.target_diagonal = target_diagonal.clone();
    result.influence = influence;
    result.point_correction_identity_error = identity_error;
    result.counter_atoms = counter_plan.logical_atoms;
    result.counter_words = counter_plan.unique_words;
    result.inference_unit = prepared.inference_unit;
    result.nuisance_uncertainty_conditioned_away = control.is_none();
    result.mixed_units = prepared
        .mixed_units
        .map(|(movers, stayers)| (movers as u64, stayers as u64));
    let movers = match units {
        ComponentInferenceRows::Match { mover_units, .. } => mover_units.unwrap_or(rows),
        ComponentInferenceRows::Observation { .. } => 0,
    };
    residual_noise_attachment::match_diagnostics(
        &mut result,
        mass,
        movers,
        leverage,
        maker_inverse,
    )?;
    result.variance_source = prepared.variance_source;
    // Every reported component keeps its own estimate; the correlations come from one positive
    // semidefinite matrix of unit influences.
    result.covariance = report.covariance;
    for (target, status) in result.q0_status.iter_mut().enumerate() {
        *status = if report.covariance[target * REPORTED_TARGETS + target] > 0.0 {
            ComponentQ0Status::Computed
        } else {
            ComponentQ0Status::NonpositiveVariance
        };
    }
    result.split_panel = Some(report);
    result.split_leading = split_leading;
    Ok(result)
}

/// The q = 1 decomposition of every target: theta = value (score^2 - its leave-out variance) +
/// remainder, with the covariance of the score and the remainder from the split-sample terms.
/// When that estimate is not positive definite, the bound with one squared residual per unit
/// takes its place.
fn finish_leading(
    prepared: &ComponentExecution<'_>,
    panel: &SplitPanel,
    input: PanelOutcome<'_>,
    state: &LeadingState,
    control: Option<(&ControlAdjustment, &LeftOut)>,
    flagged: Option<&[bool]>,
    (separable, full): ([f64; TARGETS], [f64; TARGETS]),
    draws: u32,
) -> Result<crate::residual_noise::RepeatLeading> {
    let modes: [&[f64]; TARGETS] = core::array::from_fn(|t| state.direction[t].mode.as_slice());
    let adjusted = control
        .map(|(control, left_out)| -> Result<_> {
            Ok((
                control_loads(control, left_out, slices(&state.influence))?,
                control_loads(control, left_out, modes)?,
            ))
        })
        .transpose()?;
    let value = core::array::from_fn(|t| state.direction[t].eigenvalue);
    let covariance = panel.leading_covariance(
        PanelOutcome {
            load: slices(adjusted.as_ref().map_or(&state.influence, |x| &x.0.unit)),
            ratio: slices(&state.ratio),
            controls: adjusted
                .as_ref()
                .zip(flagged)
                .map(|((loads, _), flagged)| ControlOutcome {
                    within: slices(&loads.within),
                    flagged,
                    bound: slices(&loads.bound),
                }),
            leading: Some(Leading {
                value,
                mode: modes,
                weight: adjusted.as_ref().map_or(modes, |x| slices(&x.1.unit)),
                within: adjusted.as_ref().map(|x| slices(&x.1.within)),
                bound: adjusted.as_ref().map(|x| slices(&x.1.bound)),
            }),
            ..input
        },
        separable,
    )?;
    let mut spectrum = [ComponentSpectrumDiagnostics::default(); REPORTED_TARGETS];
    let mut q1 = [ComponentQ1TargetResult::default(); REPORTED_TARGETS];
    for t in 0..TARGETS {
        let found = &state.direction[t];
        let x = &covariance[t];
        let determinant = |[a, b, c]: [f64; 3]| 1.0 - b * b / (a * c);
        let tolerance = prepared.options.psd_tolerance;
        let definite = |x: [f64; 3]| x[0] > 0.0 && x[2] > 0.0 && determinant(x) > tolerance;
        let chosen = if definite(x.estimate) {
            x.estimate
        } else {
            x.bound
        };
        let [leading, cross, remaining] = chosen;
        let status = if !(leading > 0.0 && remaining > 0.0) {
            ComponentQ1Status::NonpositiveVariance
        } else if !definite(chosen) {
            ComponentQ1Status::SingularCovariance
        } else {
            ComponentQ1Status::Computed
        };
        let score = state.leading_score[t];
        let recentered = found.eigenvalue * (score * score - state.leading_leave_out[t]);
        let remainder = state.point_estimate[t] - recentered;
        let error = (remainder - state.direct_remainder[t]).abs();
        let scale = state.point_estimate[t].abs().max(remainder.abs()).max(1.0);
        if !error.is_finite() || error > state.identity_tolerance[t] * scale {
            return Err(BackendError::new(
                ErrorCode::TargetIdentityFailed,
                "split_panel_leading",
                "the q=1 recentering does not reproduce the rank-one-subtracted target",
            ));
        }
        q1[t] = finish_q1_interval(
            ComponentQ1TargetResult {
                status,
                point_estimate: state.point_estimate[t],
                leading_score: score,
                leading_variance_correction: state.leading_leave_out[t],
                leading_variance: leading,
                leading_recentered_component: recentered,
                remainder_estimate: remainder,
                remainder_identity_error: error,
                leading_remainder_covariance: cross,
                remainder_variance: remaining,
                standardized_determinant: determinant(chosen),
                remainder_influence_variance: x.first,
                remainder_trace_variance: x.pair,
                curvature: if status == ComponentQ1Status::Computed {
                    2.0 * found.eigenvalue.abs() * leading
                        / (remaining * determinant(chosen)).sqrt()
                } else {
                    f64::NAN
                },
                critical_value: f64::NAN,
                confidence_lower: f64::NAN,
                confidence_upper: f64::NAN,
                leading_f_statistic: if leading > 0.0 {
                    score * score / leading
                } else {
                    f64::NAN
                },
                ..ComponentQ1TargetResult::default()
            },
            prepared.options.seed,
            t,
            found.eigenvalue,
            prepared.options.confidence_level,
            prepared.options.critical_simulations,
        )?;
        spectrum[t] = ComponentSpectrumDiagnostics {
            certified: found.converged,
            leading_eigenvalue: found.eigenvalue,
            second_eigenvalue: found.second_eigenvalue,
            trace_square_raw: full[t],
            trace_square: full[t],
            leading_share: if full[t] > 0.0 {
                (found.eigenvalue * leading).powi(2) / full[t]
            } else {
                f64::NAN
            },
            maximum_mode_weight_squared: found.mode.iter().fold(0.0, |a, w| a.max(w * w)),
            leading_residual: found.residual,
            second_residual: f64::NAN,
            probes: draws,
            iterations: found.steps,
            ..ComponentSpectrumDiagnostics::default()
        };
    }
    Ok(crate::residual_noise::RepeatLeading {
        spectrum,
        q1,
        leading_variance_fitted: core::array::from_fn(|t| q1[t].leading_variance),
        remainder_pair_term: covariance.map(|x| x.pair),
        direction_solves: state.direction_solves,
        influence_solves: REPORTED_TARGETS as u32,
        kernel_solves: draws * REPORTED_TARGETS as u32,
        critical_simulations: prepared.options.critical_simulations,
    })
}
