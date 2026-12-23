// SPDX-License-Identifier: MIT

//! The noise that the point estimate's projections bring into the first term.
//!
//! The leave-out ratios of the units enter the loads, and their leave-out factors the leave-out
//! residuals. The first term is evaluated again without each of a few groups of the projections, and
//! the spread of these evaluations (a jackknife) is its numerical variance. The loads are linear in the
//! ratios, so each evaluation takes one solve for each primitive target.

use super::split_panel_attachment::{
    control_loads, side_by_side, slices, two_way_fits, with_sum, with_weights, Deferred, JointFit,
    JointShift, LeftOut,
};
use super::split_panel_combinations::Batch;
use super::*;
use crate::residual_noise::{center_units, ControlAdjustment};
use crate::split_panel::{
    ControlOutcome, PanelOutcome, PanelReport, StayerRecord, Without, REPORTED, TARGETS,
};
use std::sync::Arc;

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

impl Inputs<'_> {
    fn geometry(&self) -> Geometry<'_> {
        Geometry {
            input: self.input,
            target_diagonal: self.target_diagonal,
            fit: self
                .control
                .as_ref()
                .and_then(|x| x.left_out.joint.as_ref()),
        }
    }
}

/// What the changes without a group rest on.
#[derive(Clone, Copy)]
pub(super) struct Geometry<'a> {
    pub(super) input: PanelOutcome<'a>,
    pub(super) target_diagonal: &'a [Vec<f64>; PRIMITIVE_TARGETS],
    pub(super) fit: Option<&'a JointFit>,
}

/// The changes without each of the groups, whose fits take three solves for each.
pub(super) fn changes(panel: &SplitPanel, geometry: &Geometry<'_>) -> Vec<Changed> {
    // One bit for every unit: of the stayers' records, which can be many, few are kept.
    let mut marked = vec![0_u64; geometry.input.outcome.len().div_ceil(64)];
    for record in panel.kept_records().iter() {
        marked[record.unit as usize / 64] |= 1 << (record.unit % 64);
    }
    let marked: Arc<[u64]> = marked.into();
    (0..panel.replicates())
        .map(|g| Changed::new(panel, geometry, g, &marked))
        .collect()
}

/// The standard error of the reported variances from the projected ratios and leave-out factors, that
/// of the variances of every batch of combinations, and the number of solves. Zero with exact entries.
#[allow(clippy::type_complexity)]
pub(super) fn first_term_error(
    problem: &CompressedProblem,
    solver: &PreparedModelSolver<'_>,
    units: ComponentInferenceRows<'_>,
    inputs: &Inputs<'_>,
    // The changes with their fits, where these were solved for beside the leading directions.
    ahead: Option<(Vec<Changed>, Vec<ModelSolve>)>,
    (receipts, deferred): (&mut Vec<ComponentInferenceSolveReceipt>, &mut Deferred),
    interrupt: &mut dyn InterruptCheck,
) -> Result<([f64; TARGETS], Vec<[f64; TARGETS]>, u32)> {
    let groups = inputs.panel.replicates();
    let (changed, fits) = match ahead {
        Some(ahead) => ahead,
        None if groups == 0 => (Vec::new(), Vec::new()),
        None => {
            // The solves of all groups stand in one call.
            let geometry = inputs.geometry();
            let changed = changes(inputs.panel, &geometry);
            let fits = two_way_fits(
                problem,
                solver,
                units,
                (groups * PRIMITIVE_TARGETS, PRIMITIVE_TARGETS),
                |column, u| {
                    let (group, t) = (column / PRIMITIVE_TARGETS, column % PRIMITIVE_TARGETS);
                    changed[group].of_outcome(&geometry, t, u)
                },
                (receipts, deferred),
                interrupt,
            )?;
            (changed, fits)
        }
    };
    // By group: for the four targets, and then for every batch.
    let mut found: Vec<Vec<[f64; TARGETS]>> = Vec::with_capacity(groups);
    for (changed, fits) in changed.iter().zip(fits.chunks(PRIMITIVE_TARGETS)) {
        interrupt.checkpoint("split_panel_replicate")?;
        found.push(replicate(
            problem, solver, units, inputs, changed, fits, interrupt,
        )?);
    }
    drop((changed, fits));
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

/// The movers' units and the kept stayers' records without one group of projections.
pub(super) struct Changed {
    without: Without,
    /// Of the joint fit: the leave-out factor less the group over the full one. The projections of the
    /// joint target diagonals are those of the two-way ones, whose noise stands for theirs.
    joint_factor: Option<Vec<f64>>,
    movers: usize,
    kept: Arc<[StayerRecord]>,
    /// The bits of the kept records among those of all units.
    marked: Arc<[u64]>,
}

impl Changed {
    fn new(panel: &SplitPanel, geometry: &Geometry<'_>, g: usize, marked: &Arc<[u64]>) -> Self {
        let mut out = Self {
            without: panel.without(g),
            joint_factor: None,
            movers: panel.movers(),
            kept: panel.kept_records(),
            marked: Arc::clone(marked),
        };
        out.joint_factor = geometry.fit.map(|fit| {
            out.places()
                .map(|(place, u)| {
                    let share = 1.0 - out.without.leverage[place] * fit.maker_inverse[u];
                    1.0 / share.max(LEAST_SHARE)
                })
                .collect()
        });
        out
    }

    /// The places in `without` with their units.
    fn places(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let kept = self.kept.iter().map(|x| x.unit as usize);
        (0..self.movers).chain(kept).enumerate()
    }

    /// The place of a unit, none for a stayer's record that is not kept.
    fn place(&self, u: usize) -> Option<usize> {
        if u < self.movers {
            return Some(u);
        }
        if (self.marked[u / 64] >> (u % 64)) & 1 == 0 {
            return None;
        }
        let found = self.kept.binary_search_by_key(&(u as u32), |x| x.unit);
        found.ok().map(|k| self.movers + k)
    }

    /// The two-way ratio of unit `u` at its place.
    fn ratio(&self, geometry: &Geometry<'_>, t: usize, (place, u): (usize, usize)) -> f64 {
        let maker = geometry.input.maker_inverse[u] * self.without.maker[place];
        (geometry.target_diagonal[t][u] + self.without.target[t][place]) * maker
    }

    /// The change of the ratio behind the loads, and the outcome of the correction.
    fn step(&self, geometry: &Geometry<'_>, t: usize, (place, u): (usize, usize)) -> (f64, f64) {
        match (geometry.fit, &self.joint_factor) {
            (Some(fit), Some(factor)) => {
                let (b, m) = (fit.diagonal[t][u], fit.maker_inverse[u]);
                (
                    ((b + self.without.target[t][place]) * factor[place] - b) * m,
                    fit.outcome[u],
                )
            }
            _ => (
                self.ratio(geometry, t, (place, u)) - geometry.input.ratio[t][u],
                geometry.input.outcome[u],
            ),
        }
    }

    /// The change times the outcome of the correction, zero for the stayers' records that are not kept.
    pub(super) fn of_outcome(&self, geometry: &Geometry<'_>, t: usize, u: usize) -> f64 {
        let Some(place) = self.place(u) else {
            return 0.0;
        };
        let (step, outcome) = self.step(geometry, t, (place, u));
        step * outcome
    }
}

/// The variances without a group, given the two-way `fits` of the changes times the outcome.
fn replicate(
    problem: &CompressedProblem,
    solver: &PreparedModelSolver<'_>,
    units: ComponentInferenceRows<'_>,
    inputs: &Inputs<'_>,
    changed: &Changed,
    fits: &[ModelSolve],
    interrupt: &mut dyn InterruptCheck,
) -> Result<Vec<[f64; TARGETS]>> {
    let (input, geometry) = (inputs.input, &inputs.geometry());
    let (without, joint_factor) = (&changed.without, &changed.joint_factor);
    // The maker inverse less the group: a factor on the full one, one for the other stayers' records.
    let scaled = |x: &[f64]| -> Vec<f64> {
        let mut out = x.to_vec();
        for (place, u) in changed.places() {
            out[u] *= without.maker[place];
        }
        out
    };
    let maker = scaled(input.maker_inverse);
    let left_out = scaled(input.left_out);
    let ratio: [Vec<f64>; PRIMITIVE_TARGETS] = core::array::from_fn(|t| {
        let mut out = input.ratio[t].to_vec();
        for at in changed.places() {
            out[at.1] = changed.ratio(geometry, t, at);
        }
        out
    });
    // By target: the change of the ratio times the residuals, and the loads.
    let mut parts: [(Vec<f64>, Vec<f64>); PRIMITIVE_TARGETS] =
        core::array::from_fn(|_| (Vec::new(), Vec::new()));
    side_by_side(
        solver,
        parts.iter_mut(),
        "split_panel_replicate",
        |t, (of_residual, load), interrupt| {
            let rows = input.outcome.len();
            let mut change = vec![0.0; rows];
            for at in changed.places() {
                change[at.1] = changed.step(geometry, t, at).0 * inputs.residual[at.1];
            }
            if let Some(mass) = inputs.center {
                center_units(&mut change, mass, interrupt)?;
            }
            let mut fitted = vec![0.0; rows];
            let fit = &fits[t].coefficients;
            component_predict(problem, units, solver, fit, &mut fitted, interrupt)?;
            *load = (0..rows)
                .map(|u| {
                    let solved = changed.of_outcome(geometry, t, u) - fitted[u];
                    inputs.influence[t][u] - 0.5 * change[u] - 0.5 * solved
                })
                .collect();
            *of_residual = change;
            Ok(())
        },
        interrupt,
    )?;
    let of_residual: [Vec<f64>; PRIMITIVE_TARGETS] =
        core::array::from_fn(|t| core::mem::take(&mut parts[t].0));
    let loads: [Vec<f64>; PRIMITIVE_TARGETS] = parts.map(|x| x.1);
    let (primitive, primitive_ratio) = (loads, ratio);
    let (loads, ratio) = (with_sum(&primitive), with_sum(&primitive_ratio));
    // The leave-out residuals of the units beside controls, over the root of the mass.
    let sum = inputs.control.as_ref().map(|x| {
        let mut sum = x.left_out.sum.clone();
        for (place, u) in changed.places() {
            sum[u] *= joint_factor
                .as_ref()
                .map_or(without.maker[place], |f| f[place]);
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
                left_out: full.left_out.and(sum.as_deref()),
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
