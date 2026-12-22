// SPDX-License-Identifier: MIT

//! The noise that the point estimate's projections bring into the first term.
//!
//! The leave-out ratios of the units enter the loads, and their leave-out factors the leave-out
//! residuals. The first term is evaluated again without each of a few groups of the projections, and
//! the spread of these evaluations (a jackknife) is its numerical variance. The loads are linear in the
//! ratios, so each evaluation takes one solve for each primitive target.

use super::split_panel_attachment::{
    control_loads, slices, two_way_residuals, with_sum, with_weights, Deferred, JointShift, LeftOut,
};
use super::split_panel_combinations::Batch;
use super::*;
use crate::residual_noise::{center_units, ControlAdjustment};
use crate::split_panel::{ControlOutcome, PanelOutcome, PanelReport, REPORTED, TARGETS};

/// The least leave-out factor's denominator of a joint fit without a group, as a share of the
/// full one: the change of the two-way leverage is an approximation there, which must not
/// change its sign.
const LEAST_SHARE: f64 = 0.1;

pub(super) struct Inputs<'a> {
    pub(super) panel: &'a SplitPanel,
    pub(super) report: &'a PanelReport,
    /// Further combinations of the components with their variances, which take the same solves.
    pub(super) batches: &'a [Batch],
    /// Of the reported estimate, without leading directions.
    pub(super) input: PanelOutcome<'a>,
    /// Two-way loads and target diagonals of the primitive targets and the two-way residuals.
    pub(super) influence: &'a [Vec<f64>; PRIMITIVE_TARGETS],
    pub(super) target_diagonal: &'a [Vec<f64>; PRIMITIVE_TARGETS],
    pub(super) residual: &'a [f64],
    /// The masses for the centring of the correction, or none without it.
    pub(super) center: Option<Option<&'a [f64]>>,
    pub(super) control: Option<Controls<'a>>,
}

pub(super) struct Controls<'a> {
    pub(super) adjustment: &'a ControlAdjustment,
    pub(super) left_out: &'a LeftOut,
    pub(super) joint: Option<&'a JointShift>,
    /// The kernel within the flagged units, which is kept.
    pub(super) own: Option<&'a [Vec<f64>; TARGETS]>,
}

/// The standard error of the reported variances from the projected ratios and leave-out factors, that
/// of the variances of every batch of combinations, and the number of solves. Zero with exact entries.
#[allow(clippy::type_complexity)]
pub(super) fn first_term_error(
    problem: &CompressedProblem,
    solver: &PreparedModelSolver<'_>,
    units: ComponentInferenceRows<'_>,
    inputs: &Inputs<'_>,
    (receipts, deferred): (&mut Vec<ComponentInferenceSolveReceipt>, &mut Deferred),
    interrupt: &mut dyn InterruptCheck,
) -> Result<([f64; TARGETS], Vec<[f64; TARGETS]>, u32)> {
    let groups = inputs.panel.replicates();
    // By group: for the four targets, and then for every batch.
    let mut found: Vec<Vec<[f64; TARGETS]>> = Vec::with_capacity(groups);
    for g in 0..groups {
        interrupt.checkpoint("split_panel_replicate")?;
        found.push(replicate(
            problem,
            solver,
            units,
            inputs,
            g,
            (receipts, deferred),
            interrupt,
        )?);
    }
    let count = groups as f64;
    let error = |k: usize| -> [f64; TARGETS] {
        core::array::from_fn(|t| {
            let mean = found.iter().map(|x| x[k][t]).sum::<f64>() / count;
            let square: f64 = found.iter().map(|x| (x[k][t] - mean).powi(2)).sum();
            if groups < 2 {
                0.0
            } else {
                (square * (count - 1.0) / count).sqrt()
            }
        })
    };
    let combined = (1..=inputs.batches.len()).map(error).collect();
    Ok((error(0), combined, (groups * PRIMITIVE_TARGETS) as u32))
}

fn replicate(
    problem: &CompressedProblem,
    solver: &PreparedModelSolver<'_>,
    units: ComponentInferenceRows<'_>,
    inputs: &Inputs<'_>,
    g: usize,
    solves: (&mut Vec<ComponentInferenceSolveReceipt>, &mut Deferred),
    interrupt: &mut dyn InterruptCheck,
) -> Result<Vec<[f64; TARGETS]>> {
    let input = inputs.input;
    let without = inputs.panel.without(g);
    let movers = without.maker.len();
    // The maker inverse less the group: a factor on the full one, one for the stayers' records.
    let scaled = |x: &[f64]| -> Vec<f64> {
        let mut out = x.to_vec();
        for (x, factor) in out.iter_mut().zip(&without.maker) {
            *x *= factor;
        }
        out
    };
    let maker = scaled(input.maker_inverse);
    let left_out = scaled(input.left_out);
    let ratio: [Vec<f64>; PRIMITIVE_TARGETS] = core::array::from_fn(|t| {
        let mut out = input.ratio[t].to_vec();
        for u in 0..movers {
            out[u] = (inputs.target_diagonal[t][u] + without.target[t][u]) * maker[u];
        }
        out
    });
    let fit = inputs
        .control
        .as_ref()
        .and_then(|x| x.left_out.joint.as_ref());
    // Of the joint fit: the leave-out factor less the group over the full one. The projections of the
    // joint target diagonals are those of the two-way ones, whose noise stands for theirs.
    let joint_factor: Option<Vec<f64>> = fit.map(|fit| {
        (0..movers)
            .map(|u| 1.0 / (1.0 - without.leverage[u] * fit.maker_inverse[u]).max(LEAST_SHARE))
            .collect()
    });
    // The changes of the ratios behind the loads, times the outcome of the correction and times
    // the residuals.
    let mut change: [[Vec<f64>; PRIMITIVE_TARGETS]; 2] =
        core::array::from_fn(|_| core::array::from_fn(|_| vec![0.0; input.outcome.len()]));
    for t in 0..PRIMITIVE_TARGETS {
        for u in 0..movers {
            let (step, outcome) = match (fit, &joint_factor) {
                (Some(fit), Some(factor)) => {
                    let (b, m) = (fit.diagonal[t][u], fit.maker_inverse[u]);
                    (
                        ((b + without.target[t][u]) * factor[u] - b) * m,
                        fit.outcome[u],
                    )
                }
                _ => (ratio[t][u] - input.ratio[t][u], input.outcome[u]),
            };
            change[0][t][u] = step * outcome;
            change[1][t][u] = step * inputs.residual[u];
        }
        if let Some(mass) = inputs.center {
            center_units(&mut change[1][t], mass, interrupt)?;
        }
    }
    let [solve, of_residual] = change;
    let solved = two_way_residuals(problem, solver, units, &solve, solves, interrupt)?;
    let loads: [Vec<f64>; PRIMITIVE_TARGETS] = core::array::from_fn(|t| {
        inputs.influence[t]
            .iter()
            .zip(of_residual[t].iter().zip(&solved[t]))
            .map(|(load, (residual, solved))| load - 0.5 * residual - 0.5 * solved)
            .collect()
    });
    let (primitive, primitive_ratio) = (loads, ratio);
    let (loads, ratio) = (with_sum(&primitive), with_sum(&primitive_ratio));
    // The leave-out residuals of the units beside controls, over the root of the mass.
    let sum = inputs.control.as_ref().map(|x| {
        let mut sum = x.left_out.sum.clone();
        for (u, sum) in sum[..movers].iter_mut().enumerate() {
            *sum *= joint_factor.as_ref().map_or(without.maker[u], |f| f[u]);
        }
        sum
    });
    let of_controls = match (&inputs.control, &sum) {
        (Some(x), Some(sum)) => {
            // The loads above hold the change of the joint loads' unit part whole. In the fit to the
            // controls the residuals' part of that change cancels (`JointParts`).
            let shift = x
                .joint
                .map(|joint| joint.with_residuals(x.adjustment, &of_residual, &REPORTED));
            let shift = shift.transpose()?;
            let mut out = inputs.panel.install(|| {
                let residuals = (&sum[..], &x.left_out.within[..]);
                control_loads(x.adjustment, residuals, slices(&loads), shift.as_ref())
            })?;
            if let Some(own) = x.own {
                out.subtract_half(own);
            }
            Some(out)
        }
        _ => None,
    };
    let targets = PanelOutcome {
        load: slices(of_controls.as_ref().map_or(&loads, |x| &x.unit)),
        ratio: slices(&ratio),
        left_out: &left_out,
        maker_inverse: &maker,
        controls: of_controls
            .as_ref()
            .zip(input.controls)
            .map(|(x, full)| ControlOutcome {
                within: slices(&x.within),
                bound: slices(&x.bound),
                ..full
            }),
        ..input
    };
    let mut found = vec![inputs.panel.replicate(targets, inputs.report)?];
    for batch in inputs.batches {
        let ratio = with_weights(&primitive_ratio, &batch.weights);
        let controls = inputs.control.as_ref().zip(sum.as_ref());
        let shift = controls
            .and_then(|(x, _)| Some((x, batch.joint.as_ref()?)))
            .map(|(x, joint)| joint.with_residuals(x.adjustment, &of_residual, &batch.weights))
            .transpose()?;
        let controls = controls.map(|(x, sum)| (x.adjustment, x.left_out, &sum[..]));
        let loads = inputs
            .panel
            .install(|| batch.loads(&primitive, controls, shift.as_ref()))?;
        let combined = batch.found.as_ref().ok_or_else(|| {
            BackendError::invariant("split_combinations", "a combination has no variance yet")
        })?;
        let input = loads.input(batch, &ratio, targets);
        found.push(inputs.panel.replicate_combined(input, combined)?);
    }
    if found.iter().flatten().any(|x| !x.is_finite()) {
        return Err(nonfinite("a replicate of the first term is nonfinite"));
    }
    Ok(found)
}
