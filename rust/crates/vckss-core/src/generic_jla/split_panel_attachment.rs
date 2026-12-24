// SPDX-License-Identifier: MIT

//! Split-sample standard errors on the live generic-JLA solver.
//!
//! The prediction sets and the list of unit pairs are built before the first probe. The
//! leverage and target probes of the point estimate then supply the kernel entries of these
//! pairs, so the pass adds only the solves of the shared attachment: the influence of the
//! outcome, and the separable pair sum by signed pseudo-noise.

use std::borrow::Cow;
use std::time::Instant;

use rayon::prelude::*;

use super::leading_direction::{Confirmed, ControlFit, Filler};
use super::residual_noise_attachment::{
    prepare_leading, remainder_target_rhs, LeadingState, Operative,
};
use super::split_panel_blocks::{varies_within, BlockParts};
use super::split_panel_certificate::Certificate;
use super::split_panel_combinations::{self as combinations, Batch};
use super::split_panel_joint_pairs::JointPairs;
use super::split_panel_stayers::{
    coefficients as coefficients_of_controls, solve_complement, Inputs, Stayers, RANK_TOLERANCE,
};
use super::split_panel_waiting::{Noise, Value, Waiting};
use super::*;
use crate::component_inference::{
    finish_q1_interval, residual_noise_result, ComponentJointStatus, ComponentQ0Status,
    ComponentQ1Status, ComponentQ1TargetResult, ComponentSpectrumDiagnostics,
};
use crate::model_solver::ModelBatchSolve;
use crate::residual_noise::{
    center_units, ControlAdjustment, Diagnostic, NoiseMoments, RepeatControl, ResidualCovariance,
};
use crate::split_panel::choices::{mixing, ChoiceOptions};
use crate::split_panel::estimator::PanelSolves;
use crate::split_panel::{
    combine, ControlOutcome, ImputedVariance, Leading, OwnControls, PanelOptions, PanelOutcome,
    PanelUnits, SensitivityStatus, StayerBlocks, StayerRecord, Weights, FIRM, REPORTED, TARGETS,
};

/// Units whose prediction residuals the fitted controls can shrink by more than this share of
/// the error variance take the leave-out bound in the first term.
const CONTROL_LEVERAGE_LIMIT: f64 = 0.05;

/// Units with extreme outcomes that are taken out of the pseudo-noise and solved for.
const EXTREME_UNITS: usize = 8;

/// The most units with exact rows, over the planned width of the pass, whose solutions are held together
/// (four for each): at most what the draws of one batch take, twenty solutions and right-hand sides each.
const MOST_ROWS: usize = 5;

/// Solver columns of the pass that were accepted with the direct solver's verdict deferred.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Deferred {
    /// The most columns of one call of the solver where it has a pool with an admitted capacity and
    /// solves the columns side by side; zero on the route without one, whose calls keep the
    /// width of the pass.
    wide: usize,
    columns: u64,
    /// Largest residual of the direct solver's own check among them.
    direct: f64,
    /// Largest complete residual of the model operator among them.
    accurate: f64,
}

impl Deferred {
    /// Whether the solver takes so many columns side by side in one call.
    pub(super) fn takes(&self, columns: usize) -> bool {
        self.wide >= columns
    }

    /// `columns`, or as many of them as the solver takes side by side in one call.
    pub(super) fn most(&self, columns: usize) -> usize {
        self.wide.min(columns)
    }

    /// One solver call of the split-sample pass. Every solve of the pass is certified by the
    /// complete residual of the model operator at the solver's gate, which forms the prediction
    /// of each row first and is the only certificate on the routes without the direct solver.
    /// The direct solver's own check of the same residual cancels at firms with many records
    /// and can refuse a column that this residual certifies, so its verdict is set aside here.
    ///
    /// The columns come out as from calls of `width` columns each, bit for bit, but the solver
    /// takes up to `wide` of them at once.
    pub(super) fn solve(
        &mut self,
        solver: &PreparedModelSolver<'_>,
        worker: &[f64],
        firm: &[f64],
        columns: usize,
        width: usize,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<ModelBatchSolve> {
        let groups: Vec<usize> = (0..columns)
            .step_by(width)
            .map(|first| width.min(columns - first))
            .collect();
        self.solve_groups(solver, worker, firm, &groups, interrupt)
    }

    /// The same with the columns as from one call for each of the `groups`, given by their numbers
    /// of columns.
    pub(super) fn solve_groups(
        &mut self,
        solver: &PreparedModelSolver<'_>,
        worker: &[f64],
        firm: &[f64],
        groups: &[usize],
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<ModelBatchSolve> {
        let (solved, verdicts) = self.solve_apart(solver, worker, firm, groups, interrupt)?;
        verdicts.into_iter().for_each(|x| self.count(x));
        Ok(solved)
    }

    /// Adds an accepted column to the count of those with a deferred verdict, if it is one.
    pub(super) fn count(&mut self, Verdict { direct, accurate }: Verdict) {
        if direct > 0.0 {
            self.columns += 1;
            self.direct = self.direct.max(direct);
            self.accurate = self.accurate.max(accurate);
        }
    }

    /// `solve_groups`, with the verdicts on the columns left to the caller to count.
    pub(super) fn solve_apart(
        &self,
        solver: &PreparedModelSolver<'_>,
        worker: &[f64],
        firm: &[f64],
        groups: &[usize],
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<(ModelBatchSolve, Vec<Verdict>)> {
        let width = groups.iter().fold(self.wide, |a, &b| a.max(b));
        let (solved, direct) = solver.solve_batch_deferring_with_interrupt(
            worker,
            firm,
            &[],
            groups.iter().sum(),
            (width, groups),
            interrupt,
        )?;
        let verdict = |(k, solution): (usize, &ModelSolve)| Verdict {
            direct: direct.get(k).copied().unwrap_or(0.0),
            accurate: solution.receipt.full_residual,
        };
        let verdicts = solved.solution.iter().enumerate().map(verdict).collect();
        Ok((solved, verdicts))
    }
}

/// The residuals of a column by the direct solver's own check, zero where that accepts it, and by the
/// model operator.
#[derive(Clone, Copy, Debug)]
pub(super) struct Verdict {
    direct: f64,
    accurate: f64,
}

/// Failures of a solve for exact rows after which the pass goes on without them: the solver
/// did not certify a column, or its iteration did not converge or broke down.
pub(super) fn uncertified(error: &BackendError) -> bool {
    matches!(
        error.code,
        ErrorCode::FullResidualFailed
            | ErrorCode::PcgMaxIterations
            | ErrorCode::PcgStagnation
            | ErrorCode::PcgCurvatureBreakdown
            | ErrorCode::PcgPreconditionerBreakdown
    )
}

pub(super) fn plan(
    problem: &CompressedProblem,
    prepared: &ComponentExecution<'_>,
    units: Option<(&MatchPlan, usize)>,
    // By row, net of the fitted controls; for the sampling of pairs.
    outcome: &[f64],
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
    let of_units: Vec<f64> = plan.rows[..movers]
        .iter()
        .zip(&mass)
        .map(|(rows, mass)| {
            let sum: f64 = rows
                .iter()
                .map(|&row| problem.frequency[row] as f64 * outcome[row])
                .sum();
            sum / mass.sqrt()
        })
        .collect();
    let exact = split_panel_exact::applies(problem, prepared);
    let wanted = prepared.combinations.prediction_sets;
    let mut panel = SplitPanel::plan(
        PanelUnits {
            worker: &worker,
            firm: &firm,
            mass: &mass,
            outcome: &of_units,
            movers,
            workers: problem.workers(),
            firms: problem.firms(),
        },
        PanelOptions {
            seed: prepared.options.seed,
            two_match_squares: prepared.two_match_squares,
            choices: ChoiceOptions {
                count: wanted.count,
                seed: wanted.seed,
                exact,
            },
            threads,
            ..PanelOptions::default()
        },
    )?;
    interrupt.checkpoint("split_panel_plan")?;
    if !exact {
        panel.keep_records(noisy_stayers(problem, plan, &panel, outcome))?;
    }
    Ok(panel)
}

/// The most records of stayers whose diagonal entries are kept by group of projections. They take 160 bytes
/// each to the end of the pass, and some 400 more in the replicates: less than 3 MB in all, on panels of
/// any size. Those of all records of 4 million stayers with four records each would take 9 GB.
const KEPT_RECORDS: usize = 4_096;

/// The records of the stayers in whose loads the noise of the projected ratios can matter most, as many
/// stayers as have `KEPT_RECORDS` records.
///
/// A stayer's record has a ratio of about 1 / (N (T - 1)) with T records, whose relative noise is the same
/// for all, and the change of its load is this noise times the ratio and its outcome. So the stayers are
/// taken by the sum of the squares of their outcomes, net of the mean over all records, over T - 1.
/// The choice does not look at the projections.
fn noisy_stayers(
    problem: &CompressedProblem,
    plan: &MatchPlan,
    panel: &SplitPanel,
    outcome: &[f64],
) -> Vec<StayerRecord> {
    let weight = |r: usize| problem.frequency[r] as f64;
    let total: f64 = (0..outcome.len()).map(weight).sum();
    let mean = (0..outcome.len())
        .map(|r| weight(r) * outcome[r])
        .sum::<f64>()
        / total;
    let size = |k: usize| {
        let units = panel.stayer(k);
        let square = |u: &u32| (outcome[plan.rows[*u as usize][0]] - mean).powi(2);
        units.iter().map(square).sum::<f64>() / (units.len() as f64 - 1.0)
    };
    let mut order: Vec<(f64, usize)> = panel.install(|| {
        let stayers = (0..panel.stayer_count()).into_par_iter();
        stayers.map(|k| (size(k), k)).collect()
    });
    let larger = |a: &(f64, usize), b: &(f64, usize)| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1));
    // Every stayer has two records or more.
    const MOST: usize = KEPT_RECORDS / 2;
    if order.len() > MOST {
        order.select_nth_unstable_by(MOST, larger);
        order.truncate(MOST);
    }
    order.sort_unstable_by(larger);
    let mut units: Vec<u32> = Vec::new();
    for (_, k) in order {
        let own = panel.stayer(k);
        if units.len() + own.len() > KEPT_RECORDS {
            break;
        }
        units.extend_from_slice(own);
    }
    units.sort_unstable();
    units
        .into_iter()
        .map(|unit| {
            let u = unit as usize;
            let row = plan.rows[u][0];
            // The copies of a stored row are successive units.
            let copy = plan.rows[..u]
                .iter()
                .rev()
                .take_while(|rows| rows[0] == row)
                .count();
            StayerRecord {
                unit,
                cell: plan.cell[u],
                row: row as u32,
                copy: copy as u32,
            }
        })
        .collect()
}

/// Scaled prediction of a mover unit from the coefficients of one solve, and of the kept stayers' records at
/// the places after the movers'.
fn place_value<'a>(
    problem: &'a CompressedProblem,
    plan: &'a MatchPlan,
    panel: &SplitPanel,
    coefficients: impl Fn(usize) -> &'a ModelCoefficients + Sync + 'a,
) -> impl Fn(usize, usize) -> f64 + Sync + 'a {
    let (movers, kept) = (panel.movers(), panel.kept_records());
    move |column, place| {
        let (cell, root) = match place.checked_sub(movers) {
            None => (plan.cell[place], (plan.physical_count[place] as f64).sqrt()),
            Some(k) => (kept[k].cell, 1.0),
        };
        let (cell, x) = (cell as usize, coefficients(column));
        let worker = x.worker[problem.cell_worker[cell] as usize];
        root * (worker + x.firm[problem.cell_firm[cell] as usize])
    }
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
    // Of a projection of the batch on a mover's unit: the sum of its signs over the unit's records.
    atom: impl Fn(usize, usize) -> f64 + Sync,
    // Its sign on a stayer's record.
    sign: impl Fn(usize, &StayerRecord) -> f64 + Sync,
) -> Result<()> {
    let batch = (first, solution.len(), probes);
    let value = place_value(problem, plan, panel, |column| {
        &solution[column].coefficients
    });
    panel.record_leverage(batch, &value)?;
    let (movers, kept) = (panel.movers(), panel.kept_records());
    panel.record_groups(batch, |column, place| {
        let prediction = value(column, place);
        let own = match place.checked_sub(movers) {
            None => atom(column, place) / (plan.physical_count[place] as f64).sqrt(),
            Some(k) => sign(column, &kept[k]),
        };
        [prediction, own - prediction]
    });
    Ok(())
}

pub(super) fn record_target(
    panel: &mut SplitPanel,
    problem: &CompressedProblem,
    plan: &MatchPlan,
    solution: &[ModelSolve],
    (first, probes): (usize, usize),
) -> Result<()> {
    let [worker, firm] = [0, 1].map(|side| {
        place_value(problem, plan, panel, move |column| {
            &solution[2 * column + side].coefficients
        })
    });
    panel.record_target((first, solution.len() / 2, probes), worker, firm)
}

/// Leave-out residuals of the fit with controls, by unit: their sum over the root of the mass,
/// and for each control the sum of products with its deviations from the unit mean. And the
/// leverage of the fitted controls on the deviations of a unit's records from their mean.
pub(super) struct LeftOut {
    pub(super) sum: Vec<f64>,
    pub(super) within: Vec<f64>,
    deviations: Vec<f64>,
    /// Units within which a control varies.
    varies: Vec<bool>,
    /// For every two-match worker whose contrast has one prediction, the deviations of the
    /// controls of its records from the match means, record by record, scaled by the root of the
    /// record's frequency.
    single: Vec<Vec<f64>>,
    /// `control_share`.
    share: f64,
    /// Present when the point estimate fits the controls jointly (`nuisance(joint)`); without it
    /// the estimate is the two-way estimate of the outcome net of the fitted controls.
    pub(super) joint: Option<JointFit>,
}

/// The joint point estimate's own correction outcome and ratios, by unit. The pass works on the
/// two-way estimate of the outcome net of the fitted controls; with these it takes the loads of
/// the joint estimate. On the units of `blocks`, within which a control varies, the correction is
/// a matrix, and their ratios are zero.
pub(super) struct JointFit {
    pub(super) outcome: Vec<f64>,
    pub(super) ratio: [Vec<f64>; PRIMITIVE_TARGETS],
    pub(super) blocks: Option<BlockParts>,
    /// The joint fit's target diagonals and leave-out factors of all units, those of `blocks`
    /// along their sums; for the numerical error alone.
    pub(super) diagonal: [Vec<f64>; PRIMITIVE_TARGETS],
    pub(super) maker_inverse: Vec<f64>,
}

/// The plan of the pass with the entries recorded for it, the leave-out residuals beside controls,
/// the exact geometry of a small panel, the controls by stored row, the point estimates of the
/// primitive components and the outcomes net of the fitted controls by stored row.
pub(super) type Parts<'a> = (
    SplitPanel,
    Option<LeftOut>,
    (
        Option<&'a Exact>,
        &'a [Vec<f64>],
        [f64; PRIMITIVE_TARGETS],
        &'a [f64],
    ),
);

impl LeftOut {
    pub(super) fn set_joint_fit(&mut self, fit: JointFit) {
        self.joint = Some(fit);
    }

    pub(super) fn residuals(&self) -> (&[f64], &[f64]) {
        (&self.sum, &self.within)
    }

    /// The ratios of the joint fit for combinations of the primitive targets, with what the units of
    /// `JointFit::blocks` add to their level: the kernel of `Stayers::estimate`.
    #[allow(clippy::type_complexity)]
    pub(super) fn joint_ratios(
        &self,
        weights: &[Weights; TARGETS],
    ) -> Option<([Vec<f64>; TARGETS], Option<[Vec<f64>; TARGETS]>)> {
        self.joint.as_ref().map(|fit| {
            let level = fit.blocks.as_ref();
            let level = level.map(|x| with_weights(&x.level, weights));
            (with_weights(&fit.ratio, weights), level)
        })
    }
}

/// `residualized` holds the controls net of the worker and firm effects by stored row, control
/// by control, and `precision` the inverse of their cross product over the records.
#[allow(clippy::too_many_arguments)]
pub(super) fn left_out(
    problem: &CompressedProblem,
    plan: &MatchPlan,
    movers: usize,
    panel: &SplitPanel,
    controls: &[Vec<f64>],
    deleted_adjusted: &[f64],
    (residualized, precision): (&[f64], &[f64]),
    interrupt: &mut dyn InterruptCheck,
) -> Result<LeftOut> {
    let units = plan.rows.len();
    let (q, rows_total) = (controls.len(), problem.outcome.len());
    if residualized.len() != checked_matrix_length(rows_total, q, "residualized controls")?
        || precision.len() != q * q
    {
        return Err(BackendError::invariant(
            "split_panel",
            "the control geometry of the split pass has inconsistent dimensions",
        ));
    }
    let mut sum = vec![0.0; units];
    let mut within = vec![0.0; checked_matrix_length(units, controls.len(), "left-out products")?];
    let mut deviations = vec![0.0; units];
    let mut deviation = vec![0.0; q];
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
        // sum_r f_r d_r' precision d_r over the records' deviations d_r from the unit mean of the
        // residualized controls: their squares in a basis in which these are orthonormal.
        if rows.len() > 1 {
            let column = |k: usize| &residualized[k * rows_total..(k + 1) * rows_total];
            let means: Vec<f64> = (0..q)
                .map(|k| rows.iter().map(|&r| weight(r) * column(k)[r]).sum::<f64>() / mass)
                .collect();
            for &r in rows {
                for (k, d) in deviation.iter_mut().enumerate() {
                    *d = column(k)[r] - means[k];
                }
                let mut square = 0.0;
                for k in 0..q {
                    for j in 0..q {
                        square += deviation[k] * precision[k * q + j] * deviation[j];
                    }
                }
                deviations[unit] += weight(r) * square;
            }
            if !deviations[unit].is_finite() {
                return Err(nonfinite(
                    "the controls' leverage on a unit's records is nonfinite",
                ));
            }
        }
    }
    let mut single = Vec::new();
    for e in panel.single_contrasts() {
        let matches = panel.network().edge_units[e];
        let of = |unit: u32| match_deviations(&plan.rows[unit as usize], problem, controls);
        single.push(matches.into_iter().flat_map(of).collect());
    }
    #[cfg(test)]
    TAKEN.with_borrow_mut(|x| {
        *x = Taken {
            rows: plan.rows.clone(),
            left_out: deleted_adjusted.to_vec(),
            ..Taken::default()
        }
    });
    let factor = precision_factor(precision, q)?;
    let units = (plan, movers);
    let share = control_share(problem, units, panel, residualized, &factor, interrupt)?;
    let varies = |rows: &Vec<usize>| varies_within(controls, rows);
    Ok(LeftOut {
        sum,
        within,
        deviations,
        varies: plan.rows.iter().map(varies).collect(),
        single,
        share,
        joint: None,
    })
}

/// Over all directions of the controls, the largest share of a direction's variation net of the
/// worker and firm effects that one block holds: a mover's match, or all records of a stayer. It is the
/// largest eigenvalue of the block of the controls' hat matrix over the blocks, so it does not
/// depend on the basis of the controls. The flags look at one unit's own products. A block with a large
/// share moves the fitted coefficients, and with them the leave-out products of all units
/// together, which no flag shows.
fn control_share(
    problem: &CompressedProblem,
    (plan, movers): (&MatchPlan, usize),
    panel: &SplitPanel,
    residualized: &[f64],
    factor: &[f64],
    interrupt: &mut dyn InterruptCheck,
) -> Result<f64> {
    let total = problem.outcome.len();
    let q = residualized.len() / total;
    // The rows of a block in the basis in which the controls are orthonormal over the records.
    let basis = |block: usize| -> Vec<f64> {
        let mut out = Vec::new();
        let mut row = |r: usize, weight: f64| {
            out.extend((0..q).map(|j| {
                let x = (j..q).map(|k| residualized[k * total + r] * factor[k * q + j]);
                weight.sqrt() * x.sum::<f64>()
            }));
        };
        if block < movers {
            for &r in &plan.rows[block] {
                row(r, problem.frequency[r] as f64);
            }
        } else {
            for &u in panel.stayer(block - movers) {
                row(plan.rows[u as usize][0], 1.0);
            }
        }
        out
    };
    let blocks = movers + panel.stayer_count();
    let mut trace: Vec<(f64, usize)> = panel.install(|| {
        let of = |block: usize| (basis(block).iter().map(|x| x * x).sum(), block);
        (0..blocks).into_par_iter().map(of).collect()
    });
    // The trace bounds the eigenvalue, so few blocks need one.
    trace.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut largest = 0.0_f64;
    for &(trace, block) in &trace {
        if trace <= largest {
            break;
        }
        let rows = basis(block);
        let n = rows.len() / q;
        let share = if n == 1 || q == 1 {
            trace
        } else {
            // The smaller of the two cross products of the rows.
            let (size, vectors): (usize, Vec<Vec<f64>>) = if n < q {
                (n, rows.chunks(q).map(<[f64]>::to_vec).collect())
            } else {
                let column = |j: usize| (0..n).map(|i| rows[i * q + j]).collect();
                (q, (0..q).map(column).collect())
            };
            let mut product = vec![0.0; size * size];
            for (i, a) in vectors.iter().enumerate() {
                for (j, b) in vectors.iter().enumerate() {
                    product[i * size + j] = a.iter().zip(b).map(|(a, b)| a * b).sum();
                }
            }
            symmetric_eigen_extremes(&product, size, interrupt, "split_panel_control_share")?
                .largest_upper
                .min(trace)
        };
        largest = largest.max(share);
    }
    if !trace.iter().all(|x| x.0.is_finite()) || !largest.is_finite() {
        return Err(nonfinite("the controls' share of a unit is nonfinite"));
    }
    Ok(largest.min(1.0))
}

/// The controls of the records of one match less their means, by stored row and times the root of
/// its frequency: their products sum to those of the deviations over the records. None for a
/// match of one row.
fn match_deviations(
    rows: &[usize],
    problem: &CompressedProblem,
    controls: &[Vec<f64>],
) -> Vec<f64> {
    if rows.len() == 1 {
        return Vec::new();
    }
    let weight = |row: usize| problem.frequency[row] as f64;
    let mass: f64 = rows.iter().map(|&r| weight(r)).sum();
    let means: Vec<f64> = controls
        .iter()
        .map(|control| rows.iter().map(|&r| weight(r) * control[r]).sum::<f64>() / mass)
        .collect();
    let of = |&r: &usize| {
        let row = controls.iter().zip(&means);
        row.map(move |(control, mean)| weight(r).sqrt() * (control[r] - mean))
    };
    rows.iter().flat_map(of).collect()
}

/// For every two-match worker whose contrast has one prediction, the control coefficients of the
/// full sample less those of the fit without the worker; none where the other records do not
/// identify them.
///
/// Without the worker's records the cross product S = Z'M_0 Z of the residualized controls loses
/// F'F, with a row of F for every record's deviation from its match mean and one for the contrast
/// z_c of the two scaled match sums over the root of its leave-out factor M_w: the block of the
/// two-way residual maker on these records is the identity on the deviations and M_w on the contrast,
/// and zero on the worker's own effect. With e the joint residuals and e_c their contrast the
/// difference is (S - F'F)^-1 (the products of the deviations of Z and e + z_c e_c / M_w).
///
/// `factor` is L with L L' = S^-1. A projected leave-out factor differs from M_w by its noise, and the
/// worker's outcomes then keep that share of their part in the coefficients.
fn coefficients_without_workers(
    panel: &SplitPanel,
    control: &ControlAdjustment,
    factor: &[f64],
    single: &[Vec<f64>],
    (residual, maker_inverse): (&[f64], &[f64]),
) -> Result<Vec<Option<Vec<f64>>>> {
    let (q, units, mass) = (control.controls, residual.len(), panel.mass());
    let contrasts = panel.single_contrasts();
    if single.len() != contrasts.len() {
        return Err(BackendError::invariant(
            "split_panel",
            "the split pass lost the controls of a two-match worker",
        ));
    }
    let of = |(&e, deviations): (&usize, &Vec<f64>)| -> Option<Vec<f64>> {
        let [a, b] = panel.network().edge_units[e].map(|u| u as usize);
        let total = mass[a] + mass[b];
        let k = [(mass[b] / total).sqrt(), -(mass[a] / total).sqrt()];
        let contrast = |x: &[f64]| k[0] * x[a] + k[1] * x[b];
        let maker = 1.0 / maker_inverse[a] + 1.0 / maker_inverse[b];
        let own: Vec<f64> = control.residualized.chunks(units).map(contrast).collect();
        let error = contrast(residual) / maker;
        let within = |j: usize| control.within[j * units + a] + control.within[j * units + b];
        let score: Vec<f64> = (0..q).map(|j| within(j) + own[j] * error).collect();
        // x -> L'x, in which S is the identity.
        let basis = |x: &[f64]| -> Vec<f64> {
            (0..q)
                .map(|j| (j..q).map(|k| x[k] * factor[k * q + j]).sum())
                .collect()
        };
        let rows: Vec<f64> = deviations
            .chunks(q)
            .flat_map(basis)
            .chain(basis(&own).iter().map(|x| x / maker.sqrt()))
            .collect();
        // (I - F'F)^-1 x = x + F'(I - F F')^-1 F x.
        let mut x = basis(&score);
        let mut y: Vec<f64> = rows
            .chunks(q)
            .map(|row| row.iter().zip(&x).map(|(a, b)| a * b).sum())
            .collect();
        if !solve_complement(&rows, q, RANK_TOLERANCE, &mut y) {
            return None;
        }
        for (row, y) in rows.chunks(q).zip(&y) {
            for (x, f) in x.iter_mut().zip(row) {
                *x += f * y;
            }
        }
        let moved: Vec<f64> = (0..q)
            .map(|k| (0..=k).map(|j| factor[k * q + j] * x[j]).sum())
            .collect();
        moved.iter().all(|x| x.is_finite()).then_some(moved)
    };
    Ok(panel.install(|| contrasts.par_iter().zip(single).map(of).collect()))
}

/// Loads with estimated controls: `unit` is summed over the records of a unit, `within` and
/// `bound` are the load-weighted deviations of the outcomes from their unit mean and the
/// load-weighted leave-out residuals.
#[cfg_attr(test, derive(Clone))]
pub(super) struct ControlLoads {
    pub(super) unit: [Vec<f64>; TARGETS],
    pub(super) within: [Vec<f64>; TARGETS],
    pub(super) bound: [Vec<f64>; TARGETS],
}

impl ControlLoads {
    /// Takes half of `flagged_blocks` from the bounds.
    pub(super) fn subtract_half(&mut self, own: &[Vec<f64>; TARGETS]) {
        for (bound, own) in self.bound.iter_mut().zip(own) {
            for (bound, own) in bound.iter_mut().zip(own) {
                *bound -= 0.5 * own;
            }
        }
    }
}

/// The last pass with the controls fitted jointly on the test's thread: the records of the units,
/// by stored row the leave-out residuals times the root of the frequency and the outcome net of the
/// fitted controls, and the loads of the estimate and of the remainders.
#[cfg(test)]
#[derive(Clone, Default)]
pub(super) struct Taken {
    pub(super) rows: Vec<Vec<usize>>,
    pub(super) left_out: Vec<f64>,
    pub(super) net: Vec<f64>,
    pub(super) loads: Vec<ControlLoads>,
    /// `split_panel_sensitivity::forms` of the worker variance and the sum.
    pub(super) forms: Vec<Vec<f64>>,
    /// The flags, and `flagged_blocks`.
    pub(super) flagged: Vec<bool>,
    pub(super) own: [Vec<f64>; TARGETS],
    /// The leading directions by unit, and the leave-out variances of their scores over all units and
    /// over the movers'.
    pub(super) mode: Vec<Vec<f64>>,
    pub(super) score: [[f64; TARGETS]; 2],
    /// For every pair of units of a panel of at most 100, by rows: the two-way kernel of the primitive targets
    /// without centring, and what the joint estimate adds to it, centred.
    pub(super) pairs: Vec<([f64; PRIMITIVE_TARGETS], [f64; 4])>,
}

#[cfg(test)]
thread_local! {
    pub(super) static TAKEN: std::cell::RefCell<Taken> = std::cell::RefCell::default();
}

/// The fixed-offset estimate is a form in the outcomes net of the fitted controls, so a record's
/// load is its unit's load less the residualized controls times their fit to all loads; no solve
/// is needed. With `joint` the loads are those of the joint estimate: `joint` adds its unit part
/// to the unit loads and its score to the fit (`joint_shift`). `left_out` holds `LeftOut`'s sums and
/// products with the deviations.
pub(super) fn control_loads(
    control: &ControlAdjustment,
    left_out: (&[f64], &[f64]),
    influence: [&[f64]; TARGETS],
    joint: Option<&JointShift>,
) -> Result<ControlLoads> {
    let (q, units) = (control.controls, influence[0].len());
    let mut out = ControlLoads {
        unit: influence.map(<[f64]>::to_vec),
        within: core::array::from_fn(|_| vec![0.0; units]),
        bound: core::array::from_fn(|_| vec![0.0; units]),
    };
    let of_target = |target: usize, [load, within, bound]: [&mut Vec<f64>; 3]| -> Result<()> {
        let mut score: Vec<f64> = (0..q)
            .map(|k| {
                component_prediction_inner(
                    &control.collapsed[k * units..(k + 1) * units],
                    influence[target],
                )
            })
            .collect::<Result<_>>()?;
        if let Some(joint) = joint {
            for (score, extra) in score.iter_mut().zip(&joint.score[target]) {
                *score += extra;
            }
            for (load, extra) in load.iter_mut().zip(&joint.unit[target]) {
                *load += extra;
            }
            for block in &joint.blocks {
                within[block.unit] += block.within[target];
                bound[block.unit] += block.bound[target];
            }
        }
        for k in 0..q {
            let fit: f64 = (0..q)
                .map(|j| control.precision[k * q + j] * score[j])
                .sum();
            for unit in 0..units {
                load[unit] -= fit * control.residualized[k * units + unit];
                within[unit] -= fit * control.within[k * units + unit];
                bound[unit] -= fit * left_out.1[k * units + unit];
            }
        }
        for unit in 0..units {
            bound[unit] += load[unit] * left_out.0[unit];
        }
        Ok(())
    };
    out.unit
        .par_iter_mut()
        .zip(&mut out.within)
        .zip(&mut out.bound)
        .enumerate()
        .try_for_each(|(target, ((load, within), bound))| {
            of_target(target, [load, within, bound])
        })?;
    Ok(out)
}

/// The vectors from which the loads of the joint estimate follow, by unit and primitive target.
///
/// With R = I - Z H' (R y = y - Z delta_hat, H = M_0 Z (Z'M_0 Z)^-1) and M_J = M_0 R the joint
/// residual maker, the joint estimate's loads are
///     C_J y = R'B_0 R y - (1/2) c(D_J e) - (1/2) M_J D_J z,
/// with z its correction outcome, e = M_J y its residuals, D_J its ratios and c the centring of
/// the correction outcome. The pass's two-way loads of its outcome u = c(R y) are
/// g = B_0 u - (1/2) c(D e) - (1/2) M_0 D u with the two-way ratios D, and B_0 R y = B_0 u, so
///     C_J y = R'g - (1/2) c((D_J - D) e) - (1/2) H Z'c(D e) - (1/2) M_J s,   s = D_J z - D u.
/// The term in s is of first order: s holds D_J times the fitted controls, which the loads of
/// the fixed-offset estimate R'g lack.
///
/// On a unit within which a control varies D_J is a matrix, D_J e a vector a over its records and
/// D_J' z a vector b (`BlockParts`). The parts of the two along the unit sum take the places of
/// D_J e and D_J z here. The rest of either is orthogonal to the unit sum: c and M_0 leave it as it
/// is, so it adds -(1/2) (a + b) to the records' loads and Z'b to (M_0 Z)'s (`joint_shift`).
struct JointParts {
    /// s, to which the caller applies M_0.
    solve: [Vec<f64>; PRIMITIVE_TARGETS],
    /// c((D_J - D) e).
    ratio: [Vec<f64>; PRIMITIVE_TARGETS],
    /// c(D e).
    residual: [Vec<f64>; PRIMITIVE_TARGETS],
}

fn joint_parts(
    fit: &JointFit,
    ratios: &[Vec<f64>; PRIMITIVE_TARGETS],
    (outcome, residual): (&[f64], &[f64]),
    center: Option<Option<&[f64]>>,
    interrupt: &mut dyn InterruptCheck,
) -> Result<JointParts> {
    let units = outcome.len();
    if residual.len() != units
        || fit.outcome.len() != units
        || ratios.iter().chain(&fit.ratio).any(|x| x.len() != units)
    {
        return Err(BackendError::invariant(
            "split_panel",
            "the joint fit of the split pass has inconsistent dimensions",
        ));
    }
    let centered = |mut x: Vec<f64>, interrupt: &mut dyn InterruptCheck| -> Result<Vec<f64>> {
        if let Some(mass) = center {
            center_units(&mut x, mass, interrupt)?;
        }
        Ok(x)
    };
    let mut parts = JointParts {
        solve: core::array::from_fn(|_| Vec::new()),
        ratio: core::array::from_fn(|_| Vec::new()),
        residual: core::array::from_fn(|_| Vec::new()),
    };
    for t in 0..PRIMITIVE_TARGETS {
        let (joint, own) = (&fit.ratio[t], &ratios[t]);
        parts.solve[t] = (0..units)
            .map(|u| joint[u] * fit.outcome[u] - own[u] * outcome[u])
            .collect();
        let mut ratio: Vec<f64> = (0..units)
            .map(|u| (joint[u] - own[u]) * residual[u])
            .collect();
        for block in fit.blocks.as_ref().map_or(&[][..], |x| &x.block) {
            parts.solve[t][block.unit] += block.outcome[t];
            ratio[block.unit] += block.residual[t];
        }
        parts.ratio[t] = centered(ratio, interrupt)?;
        parts.residual[t] = centered(
            (0..units).map(|u| own[u] * residual[u]).collect(),
            interrupt,
        )?;
    }
    Ok(parts)
}

/// What the joint fit adds to the loads, for `control_loads`: since M_J s = M_0 s - M_0 Z H's,
/// a record's load is the unit part g - (1/2) c((D_J - D) e) - (1/2) M_0 s less (M_0 Z)_r times
/// (Z'M_0 Z)^-1 [Z'g + (1/2) Z'c(D e) - (1/2) (M_0 Z)'s]. `residual_of_solve` holds M_0 s.
#[derive(Clone)]
pub(super) struct JointShift {
    unit: [Vec<f64>; TARGETS],
    score: [Vec<f64>; TARGETS],
    /// What the loads within the units of `BlockParts` add to the within terms and bounds.
    blocks: Vec<BlockLoad>,
}

#[derive(Clone)]
struct BlockLoad {
    unit: usize,
    within: [f64; TARGETS],
    bound: [f64; TARGETS],
}

impl JointShift {
    /// The shift of the remainders' loads when the leave-out variance V of `score` recentres the leading
    /// squares in place of the two-way one, and the change of the remainders, their product with the
    /// `outcome`. The loads change by the eigenvalue times the vectors of `split_panel_score`, whose
    /// parts x_1 and M_0 x_2 along the unit sums are its `own` and `residual_of_solve`; as in
    /// `joint_shift` the fit to the controls takes Z'x_1 and (M_0 Z)'x_2.
    fn recentred(
        &self,
        value: impl Iterator<Item = f64>,
        score: &split_panel_score::ScoreVariance,
        residual_of_solve: &[Vec<f64>; TARGETS],
        outcome: &[f64],
    ) -> Result<(Self, [f64; TARGETS])> {
        let mut out = self.clone();
        let mut change = [0.0; TARGETS];
        let half: Vec<f64> = value.map(|x| 0.5 * x).collect();
        for t in 0..TARGETS {
            let added: Vec<f64> = score.own[t]
                .iter()
                .zip(&residual_of_solve[t])
                .map(|(a, b)| half[t] * (a + b))
                .collect();
            change[t] = component_prediction_inner(&added, outcome)?;
            for (load, added) in out.unit[t].iter_mut().zip(&added) {
                *load += added;
            }
            for (fit, x) in out.score[t].iter_mut().zip(&score.score[t]) {
                *fit += half[t] * x;
            }
        }
        for (unit, within, bound) in &score.within {
            let scaled = |x: &[f64; TARGETS]| core::array::from_fn(|t| half[t] * x[t]);
            let block = BlockLoad {
                unit: *unit,
                within: scaled(within),
                bound: scaled(bound),
            };
            for (change, x) in change.iter_mut().zip(&block.within) {
                *change += x;
            }
            out.blocks.push(block);
        }
        let mut values = out.unit.iter().chain(&out.score).flatten();
        if values.any(|x| !x.is_finite()) {
            return Err(nonfinite("the loads of a remainder are nonfinite"));
        }
        Ok((out, change))
    }

    /// The shift of linear combinations of the components: the first three entries are those of the
    /// primitive ones.
    pub(super) fn combined(&self, weights: &[Weights; TARGETS]) -> Self {
        let of = |x: [f64; TARGETS]| weights.map(|w| combine(&w, [x[0], x[1], x[2]]));
        Self {
            unit: with_weights(&self.unit, weights),
            score: with_weights(&self.score, weights),
            blocks: self
                .blocks
                .iter()
                .map(|x| BlockLoad {
                    unit: x.unit,
                    within: of(x.within),
                    bound: of(x.bound),
                })
                .collect(),
        }
    }

    /// With (1/2) Z'x added to the score, x by primitive target: what loads that already hold
    /// -(1/2) x take too much of the score. The targets are these combinations of the primitive ones.
    pub(super) fn with_residuals(
        &self,
        control: &ControlAdjustment,
        x: &[Vec<f64>; PRIMITIVE_TARGETS],
        weights: &[Weights; TARGETS],
    ) -> Result<Self> {
        let (q, units) = (control.controls, x[0].len());
        let mut out = self.clone();
        for k in 0..q {
            let column = &control.collapsed[k * units..(k + 1) * units];
            let mut found = [0.0; PRIMITIVE_TARGETS];
            for (found, x) in found.iter_mut().zip(x) {
                *found = 0.5 * component_prediction_inner(column, x)?;
            }
            for (score, weights) in out.score.iter_mut().zip(weights) {
                score[k] += combine(weights, found);
            }
        }
        Ok(out)
    }
}

fn joint_shift(
    control: &ControlAdjustment,
    parts: &JointParts,
    blocks: Option<&BlockParts>,
    residual_of_solve: &[Vec<f64>; PRIMITIVE_TARGETS],
) -> Result<JointShift> {
    let (q, units) = (control.controls, parts.solve[0].len());
    let mut unit: [Vec<f64>; PRIMITIVE_TARGETS] = core::array::from_fn(|_| Vec::new());
    let mut score: [Vec<f64>; PRIMITIVE_TARGETS] = core::array::from_fn(|_| Vec::new());
    for t in 0..PRIMITIVE_TARGETS {
        if residual_of_solve[t].len() != units {
            return Err(BackendError::invariant(
                "split_panel",
                "the joint fit of the split pass has inconsistent dimensions",
            ));
        }
        unit[t] = (0..units)
            .map(|u| -0.5 * parts.ratio[t][u] - 0.5 * residual_of_solve[t][u])
            .collect();
        score[t] = (0..q)
            .map(|k| -> Result<f64> {
                let range = k * units..(k + 1) * units;
                let collapsed = component_prediction_inner(
                    &control.collapsed[range.clone()],
                    &parts.residual[t],
                )?;
                let residualized =
                    component_prediction_inner(&control.residualized[range], &parts.solve[t])?;
                Ok(0.5 * collapsed - 0.5 * residualized)
            })
            .collect::<Result<_>>()?;
        if let Some(blocks) = blocks {
            for (score, products) in score[t].iter_mut().zip(&blocks.score[t]) {
                *score -= 0.5 * products;
            }
        }
    }
    if unit.iter().chain(&score).flatten().any(|x| !x.is_finite()) {
        return Err(nonfinite("the joint loads of the split pass are nonfinite"));
    }
    let of = |[w, f, c]: [f64; PRIMITIVE_TARGETS]| [w, f, c, w + f + 2.0 * c];
    let blocks = blocks.map_or(&[][..], |x| &x.block).iter();
    Ok(JointShift {
        unit: with_sum(&unit),
        score: with_sum(&score),
        blocks: blocks
            .map(|x| BlockLoad {
                unit: x.unit,
                within: of(x.within),
                bound: of(x.bound),
            })
            .collect(),
    })
}

/// D_J'1 along the unit sums, by unit and primitive target: the ratio times the root of the mass, or the
/// part along the unit sum where the correction is a matrix.
fn joint_ones(fit: &JointFit, mass: &[f64]) -> [Vec<f64>; PRIMITIVE_TARGETS] {
    core::array::from_fn(|t| {
        let mut ones: Vec<f64> = fit.ratio[t]
            .iter()
            .zip(mass)
            .map(|(ratio, mass)| ratio * mass.sqrt())
            .collect();
        for block in fit.blocks.iter().flat_map(|x| &x.block) {
            ones[block.unit] = block.ones[t];
        }
        ones
    })
}

/// The coefficients of the controls in the fit of D_J'1 for a primitive target, (Z'M_0 Z)^-1 (M_0 Z)'D_J'1.
fn controls_of_ones(
    control: &ControlAdjustment,
    fit: &JointFit,
    mass: &[f64],
    t: usize,
) -> Vec<f64> {
    let (q, units) = (control.controls, mass.len());
    // (M_0 Z)'D_J'1: the units with a ratio, and the level of those with a matrix.
    let score: Vec<f64> = (0..q)
        .map(|k| {
            let mut sum = StableAccumulator::default();
            sum.add(fit.blocks.as_ref().map_or(0.0, |x| x.level[t][k]));
            let column = &control.residualized[k * units..(k + 1) * units];
            for ((ratio, mass), z) in fit.ratio[t].iter().zip(mass).zip(column) {
                sum.add(ratio * mass.sqrt() * z);
            }
            sum.finish()
        })
        .collect();
    let row = |k: usize| control.precision[k * q..(k + 1) * q].iter();
    (0..q)
        .map(|k| row(k).zip(&score).map(|(a, b)| a * b).sum())
        .collect()
}

/// M_J D_J'1 along the unit sums, from M_0 on the unit part of D_J'1.
fn residuals_of_ones(
    control: &ControlAdjustment,
    fit: &JointFit,
    mass: &[f64],
    residual_of_ones: &[Vec<f64>; PRIMITIVE_TARGETS],
) -> [Vec<f64>; PRIMITIVE_TARGETS] {
    let units = mass.len();
    core::array::from_fn(|t| {
        let fitted = controls_of_ones(control, fit, mass, t);
        let mut out = residual_of_ones[t].clone();
        for (fitted, column) in fitted.iter().zip(control.residualized.chunks(units)) {
            for (out, z) in out.iter_mut().zip(column) {
                *out -= fitted * z;
            }
        }
        out
    })
}

/// d'C_gg d for the flagged units, with d a unit's leave-out residuals and C the kernel of the joint
/// estimate; zero for the others.
///
/// The change of the estimate when a unit's outcomes are replaced by their prediction from the fit
/// without the unit is 2 d'(Cy)_g - d'C_gg d. The leave-out correction makes C_gg zero, up to the noise
/// of the projected ratios, but for the centring of its outcome over the N records, which leaves
///     C_gg = (1/2N) (1 h' + h 1'),   h = M_J D_J'1,
/// so that d'C_gg d = (1'd) (h'd) / N. `residual_of_ones` holds M_0 on D_J'1 along the unit sums
/// (`joint_ones`); M_J x = M_0 x - (M_0 Z) (Z'M_0 Z)^-1 (M_0 Z)'x.
fn flagged_blocks(
    (control, left_out, fit): (&ControlAdjustment, &LeftOut, &JointFit),
    flagged: &[bool],
    mass: &[f64],
    residual_of_ones: &[Vec<f64>; PRIMITIVE_TARGETS],
) -> Result<[Vec<f64>; TARGETS]> {
    let units = mass.len();
    let records: f64 = mass.iter().sum();
    let mut out: [Vec<f64>; PRIMITIVE_TARGETS] = core::array::from_fn(|_| vec![0.0; units]);
    for (t, out) in out.iter_mut().enumerate() {
        let fitted = controls_of_ones(control, fit, mass, t);
        for u in (0..units).filter(|&u| flagged[u]) {
            let mut product = residual_of_ones[t][u] * left_out.sum[u];
            for (k, fitted) in fitted.iter().enumerate() {
                let at = k * units + u;
                let row = control.residualized[at] * left_out.sum[u] + left_out.within[at];
                product -= fitted * row;
            }
            out[u] = product;
        }
        for block in fit.blocks.iter().flat_map(|x| &x.block) {
            if flagged[block.unit] {
                out[block.unit] += block.ones_bound[t];
            }
        }
        for u in (0..units).filter(|&u| flagged[u]) {
            out[u] *= mass[u].sqrt() * left_out.sum[u] / records;
        }
    }
    if out.iter().flatten().any(|x| !x.is_finite()) {
        return Err(nonfinite("the kernel of a flagged unit is nonfinite"));
    }
    Ok(with_sum(&out))
}

/// x less its two-way fit, for one vector over the units per target: one solve each.
pub(super) fn two_way_residuals<const N: usize>(
    problem: &CompressedProblem,
    solver: &PreparedModelSolver<'_>,
    units: ComponentInferenceRows<'_>,
    vectors: &[Vec<f64>; N],
    (receipts, deferred): (&mut Vec<ComponentInferenceSolveReceipt>, &mut Deferred),
    interrupt: &mut dyn InterruptCheck,
) -> Result<[Vec<f64>; N]> {
    let fits = two_way_fits(
        problem,
        solver,
        units,
        (N, N),
        |column, unit| vectors[column][unit],
        (receipts, deferred),
        interrupt,
    )?;
    let vectors = vectors.each_ref().map(Vec::as_slice);
    less_two_way_fits(problem, solver, units, vectors, &fits, interrupt)
}

/// The two-way fits of the vectors `value(column, unit)`, one solve each, as in calls of `group` of
/// them.
pub(super) fn two_way_fits(
    problem: &CompressedProblem,
    solver: &PreparedModelSolver<'_>,
    units: ComponentInferenceRows<'_>,
    (columns, group): (usize, usize),
    value: impl Fn(usize, usize) -> f64 + Sync,
    (receipts, deferred): (&mut Vec<ComponentInferenceSolveReceipt>, &mut Deferred),
    interrupt: &mut dyn InterruptCheck,
) -> Result<Vec<ModelSolve>> {
    let (worker, firm) = right_hand_sides(
        problem,
        solver,
        columns,
        |column, worker, firm, interrupt| {
            let value = |unit: usize| value(column, unit);
            let rhs = settled_transpose_rhs(problem, solver, units, value, interrupt)?;
            worker.copy_from_slice(&rhs.0);
            firm.copy_from_slice(&rhs.1);
            Ok(())
        },
        interrupt,
    )?;
    let solved = deferred.solve(solver, &worker, &firm, columns, group, interrupt)?;
    for (column, solution) in solved.solution.iter().enumerate() {
        receipts.push(component_solve_receipt(
            ComponentInferenceSolvePhase::Influence,
            (column % group) as u32,
            solution,
        ));
    }
    Ok(solved.solution)
}

/// Each vector less the prediction of its fit.
pub(super) fn less_two_way_fits<const N: usize>(
    problem: &CompressedProblem,
    solver: &PreparedModelSolver<'_>,
    units: ComponentInferenceRows<'_>,
    vectors: [&[f64]; N],
    fits: &[ModelSolve],
    interrupt: &mut dyn InterruptCheck,
) -> Result<[Vec<f64>; N]> {
    let mut out: [Vec<f64>; N] = core::array::from_fn(|_| Vec::new());
    side_by_side(
        solver,
        out.iter_mut(),
        "split_panel_predict",
        |t, out, interrupt| {
            let mut prediction = vec![0.0; vectors[t].len()];
            let fit = &fits[t].coefficients;
            component_predict(problem, units, solver, fit, &mut prediction, interrupt)?;
            for (x, p) in vectors[t].iter().zip(&mut prediction) {
                *p = x - *p;
            }
            *out = prediction;
            Ok(())
        },
        interrupt,
    )?;
    Ok(out)
}

/// The lower triangle L with precision = L L': the residualized controls times L are orthonormal
/// over the records.
pub(super) fn precision_factor(precision: &[f64], q: usize) -> Result<Vec<f64>> {
    let mut factor = vec![0.0; q * q];
    for k in 0..q {
        for j in 0..=k {
            let rest = precision[k * q + j]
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
    Ok(factor)
}

/// Units whose products the fitted controls influence too much, for every choice of the prediction sets.
fn flagged_units(
    panel: &SplitPanel,
    control: &ControlAdjustment,
    factor: &[f64],
    left_out: &LeftOut,
    units: usize,
) -> Vec<Vec<bool>> {
    let q = control.controls;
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
    panel.flags_of_choices(&orthonormal, &left_out.deviations, CONTROL_LEVERAGE_LIMIT)
}

/// The three primitive vectors and their combination for the variance of the sum.
pub(super) fn with_sum(x: &[Vec<f64>; PRIMITIVE_TARGETS]) -> [Vec<f64>; TARGETS] {
    let sum = (0..x[0].len())
        .map(|u| x[0][u] + x[1][u] + 2.0 * x[2][u])
        .collect();
    [x[0].clone(), x[1].clone(), x[2].clone(), sum]
}

/// Linear combinations of the first three vectors, those of the primitive targets.
pub(super) fn with_weights(x: &[Vec<f64>], weights: &[Weights; TARGETS]) -> [Vec<f64>; TARGETS] {
    weights.map(|weights| {
        x[0].iter()
            .zip(x[1].iter().zip(&x[2]))
            .map(|(w, (f, c))| combine(&weights, [*w, *f, *c]))
            .collect()
    })
}

pub(super) fn slices(x: &[Vec<f64>; TARGETS]) -> [&[f64]; TARGETS] {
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
    deleted_adjusted: &[f64],
    addresses: &ComponentInferenceAddresses,
    mass: Option<&[f64]>,
    (mut panel, left_out, (exact, columns, point, net)): Parts<'_>,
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
    // The solver takes at most `admitted` columns in one call, fewer than the planned width
    // where a memory budget lowered its capacity.
    let capacity = solver.owned_batch_capacity()?;
    let admitted = capacity.unwrap_or(usize::MAX).max(1);
    let mut deferred = Deferred {
        wide: capacity.unwrap_or(0),
        ..Deferred::default()
    };
    // The targets whose image of the fitted coefficients is zero up to rounding. A target that the
    // design makes zero is among them. Only their right-hand sides can be all rounding.
    let mut null = [false; PRIMITIVE_TARGETS];
    for (target, null) in null.iter_mut().enumerate() {
        let (mut worker, mut firm, _) =
            primitive_target_rhs(problem, coefficients, target, interrupt)?;
        let sides = (&mut worker[..], &mut firm[..]);
        *null = clear_null_rhs(problem, units, coefficients, |_| 0.0, sides, interrupt)?;
    }
    // Right-hand side of the kernel image of one unit vector, given its worker-firm fit.
    let kernel_rhs = |target: usize,
                      outcome: &[f64],
                      fit: &ModelCoefficients,
                      worker: &mut [f64],
                      firm: &mut [f64],
                      interrupt: &mut dyn InterruptCheck|
     -> Result<()> {
        let (a, b, _) = primitive_target_rhs(problem, fit, target, interrupt)?;
        let value = |row: usize| 0.5 * ratios[target][row] * outcome[row];
        let score = component_transpose_rhs_by(problem, units, value, interrupt)?;
        for index in 0..workers {
            worker[index] = a[index] + score.0[index];
        }
        for index in 0..firms {
            firm[index] = b[index] + score.1[index];
        }
        if null[target] {
            let sides = (&mut *worker, &mut *firm);
            if clear_null_rhs(problem, units, fit, value, sides, interrupt)? {
                return Ok(());
            }
        }
        let fit = Some(fit);
        settle_kernel_rhs(problem, solver, units, fit, value, worker, firm, interrupt)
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
    for target in 0..PRIMITIVE_TARGETS {
        kernel_rhs(
            target,
            working_y,
            coefficients,
            &mut worker_rhs[target * workers..(target + 1) * workers],
            &mut firm_rhs[target * firms..(target + 1) * firms],
            interrupt,
        )?;
    }
    let solved = deferred.solve(
        solver,
        &worker_rhs,
        &firm_rhs,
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

    let q1 = prepared.options.reference_distribution == ComponentReferenceDistribution::Q1;
    // The two-way coefficients of the controls, for the leading directions and for stayers as blocks.
    let factor = control
        .map(|control| precision_factor(&control.precision, control.controls))
        .transpose()?;
    let block_inputs = match (control, &factor) {
        (Some(control), Some(factor)) => Some(Inputs {
            panel: &panel,
            plan: match_units(units)?,
            control,
            factor,
            centered,
            records: problem.physical_total as f64,
        }),
        _ => None,
    };
    let mut stayer_solves = 0;
    let control_coefficients = match &block_inputs {
        Some(inputs) if q1 || prepared.stayer_blocks => {
            stayer_solves = inputs.control.controls as u32;
            Some(coefficients_of_controls(
                problem,
                solver,
                units,
                inputs,
                prepared.options.batch_width.min(admitted).max(1),
                (&mut receipts, &mut deferred),
                interrupt,
            )?)
        }
        _ => None,
    };
    let operative = block_inputs
        .as_ref()
        .zip(control_coefficients.as_ref())
        .map(|(inputs, x)| Operative {
            controls: ControlFit {
                collapsed: &inputs.control.collapsed,
                precision: &inputs.control.precision,
                worker: &x.worker,
                firm: &x.firm,
            },
            sum: x.sum_direction(inputs.factor, inputs.records),
        });

    // sum_{u,v} C_uv^2 a_u a_v over all pairs: with v = sqrt(a+) z or sqrt(a-) z, the mean over
    // the random signs z of sum_u a_u (Cv)_u^2 is the part of the positive or of the negative a_v.
    // Signs rather than normals: the terms C_uv^2 a_u a_v are then exact in every draw and only
    // the cross products of two different v are noise, which matters where few a_v are large.
    // The firm variance has products a of its own, so every draw holds two vectors v.
    const VECTORS: usize = 2;
    // Target and vector of the four kernel images of a draw.
    const IMAGES: [(usize, usize); 4] = [(0, 0), (1, 0), (2, 0), (FIRM, 1)];
    let vector_of = |target: usize| usize::from(target == FIRM);
    // Those of every choice of the prediction sets.
    let mut products = panel.products_of_choices(working_y);
    let all_loads = with_sum(&influence);
    let all_ratios = with_sum(ratios);
    // Further combinations of the components, beside the four targets.
    prepared.combinations.validate()?;
    let quantities = prepared.combinations.quantities(point);
    let mut batches = combinations::batches(&quantities, ratios, draws / 2);
    // With the controls fitted jointly, M_0 s by one solve of the three primitive targets.
    let joint = match (control, left_out.as_ref().and_then(|x| x.joint.as_ref())) {
        (Some(control), Some(fit)) => {
            let center = centered.then_some(mass);
            let blocks = fit.blocks.as_ref();
            let inputs = (working_y, residual);
            let parts = joint_parts(fit, ratios, inputs, center, interrupt)?;
            let residual_of_solve = match exact {
                Some(exact) => exact.residuals(problem, match_units(units)?, &parts.solve),
                None => two_way_residuals(
                    problem,
                    solver,
                    units,
                    &parts.solve,
                    (&mut receipts, &mut deferred),
                    interrupt,
                )?,
            };
            Some(joint_shift(control, &parts, blocks, &residual_of_solve)?)
        }
        _ => None,
    };
    let mut flagged_solves = 0;
    let mut flagged_own = None;
    let mut further_flags: Vec<Vec<bool>> = Vec::new();
    let controls = match (control, &left_out, &factor) {
        (Some(control), Some(left_out), Some(factor)) => {
            let outcomes = left_out.residuals();
            let mut loads = control_loads(control, outcomes, slices(&all_loads), joint.as_ref())?;
            let mut of_choices = flagged_units(&panel, control, factor, left_out, rows);
            // Of every choice of the prediction sets. The bounds of all units that one of them flags are
            // made ready; a choice reads those of its own.
            let mut flagged = of_choices[0].clone();
            for own in &of_choices[1..] {
                for (any, own) in flagged.iter_mut().zip(own) {
                    *any |= own;
                }
            }
            if let (Some(fit), true) = (&left_out.joint, centered && flagged.contains(&true)) {
                let mass = panel.mass();
                let ones = joint_ones(fit, mass);
                let residual_of_ones = match exact {
                    Some(exact) => exact.residuals(problem, match_units(units)?, &ones),
                    None => {
                        flagged_solves = PRIMITIVE_TARGETS as u32;
                        two_way_residuals(
                            problem,
                            solver,
                            units,
                            &ones,
                            (&mut receipts, &mut deferred),
                            interrupt,
                        )?
                    }
                };
                let fits = (control, left_out, fit);
                let own = flagged_blocks(fits, &flagged, mass, &residual_of_ones)?;
                loads.subtract_half(&own);
                #[cfg(test)]
                TAKEN.with_borrow_mut(|x| x.own.clone_from(&own));
                flagged_own = Some(own);
            }
            let flagged = of_choices.remove(0);
            further_flags = of_choices;
            #[cfg(test)]
            TAKEN.with_borrow_mut(|x| x.flagged.clone_from(&flagged));
            Some((loads, flagged))
        }
        (None, None, None) => None,
        _ => {
            return Err(BackendError::invariant(
                "split_panel",
                "the split pass lost its control inputs",
            ))
        }
    };
    for batch in &mut batches {
        batch.joint = joint.as_ref().map(|x| x.combined(&batch.weights));
        batch.own = flagged_own
            .as_ref()
            .map(|x| with_weights(x, &batch.weights));
    }
    #[cfg(test)]
    TAKEN.with_borrow_mut(|x| x.loads = controls.iter().map(|x| x.0.clone()).collect());
    let movers = match units {
        ComponentInferenceRows::Match { mover_units, .. } => mover_units.unwrap_or(rows),
        ComponentInferenceRows::Observation { .. } => 0,
    };
    // Which contrasts with one prediction take their own square, chosen from outcomes net of the
    // controls at the coefficients of the fit without the contrast's worker.
    let own_square = match (control, &factor, &left_out) {
        (Some(control), Some(factor), Some(left_out)) => {
            let moved = coefficients_without_workers(
                &panel,
                control,
                factor,
                &left_out.single,
                (residual, maker_inverse),
            )?;
            let columns: Vec<&[f64]> = control.collapsed.chunks(rows).collect();
            let mut own = panel.squares_of_choices(working_y, &columns, maker_inverse, &moved)?;
            let first = own.remove(0);
            Some((first, own))
        }
        _ => None,
    };
    // A flagged unit enters with its bound alone: none of its products is in the pair sums.
    if let Some((_, flagged)) = &controls {
        let flags = core::iter::once(flagged).chain(&further_flags);
        for (product, flagged) in products.iter_mut().zip(flags) {
            for (u, _) in flagged.iter().enumerate().filter(|x| *x.1) {
                for product in &mut *product {
                    product[u] = 0.0;
                }
            }
        }
    }
    let own_square = own_square.map(|(first, further)| {
        let own = further_flags.into_iter().zip(further);
        panel.set_choice_controls(own.map(|(flagged, square)| OwnControls {
            flagged,
            own_square: Some(square),
        }));
        first
    });
    // Stayers as blocks: their records enter through the change of the estimate at the centre of
    // each stayer. With controls the centre comes from the fit without the stayer, and the
    // change takes the kernel of the reported estimate.
    let mut deviation = if prepared.stayer_blocks {
        let ComponentInferenceRows::Match { plan, .. } = units else {
            return Err(BackendError::invariant(
                "split_panel",
                "the split pass needs deletion matches",
            ));
        };
        let effect: Vec<f64> = plan
            .cell
            .iter()
            .map(|&cell| coefficients.worker[problem.cell_worker[cell as usize] as usize])
            .collect();
        Some(panel.stayer_deviations(residual, &effect)?)
    } else {
        None
    };
    let mut block_controls = None;
    let mut found_stayers = None;
    if let (Some(deviation), Some(inputs), Some(coefficients), Some(left_out)) = (
        deviation.as_mut(),
        &block_inputs,
        &control_coefficients,
        &left_out,
    ) {
        let raw: Vec<f64> = inputs
            .plan
            .rows
            .iter()
            .map(|rows| problem.outcome[rows[0]])
            .collect();
        let found = Stayers::new(
            problem,
            inputs,
            coefficients,
            core::mem::take(deviation),
            (residual, &raw),
            interrupt,
        )?;
        let kernel = |weights: &[Weights; TARGETS], ratios: &[Vec<f64>; TARGETS]| {
            let joint = left_out.joint_ratios(weights);
            let joint = joint.as_ref().map(|(ratio, level)| (ratio, level.as_ref()));
            found.estimate(problem, inputs, weights, ratios, joint)
        };
        for batch in &mut batches {
            batch.blocks = Some(kernel(&batch.weights, &batch.ratio)?);
        }
        block_controls = Some(kernel(&REPORTED, &all_ratios)?);
        found_stayers = Some(found);
    }
    let deviation = match &found_stayers {
        Some(found) => Some(found.deviation.as_slice()),
        None => deviation.as_deref(),
    };
    let mut input = PanelOutcome {
        outcome: working_y,
        load: slices(controls.as_ref().map_or(&all_loads, |x| &x.0.unit)),
        ratio: slices(&all_ratios),
        left_out: deleted_adjusted,
        maker_inverse,
        records: problem.physical_total as f64,
        controls: controls
            .as_ref()
            .zip(left_out.as_ref())
            .map(|((x, flagged), left_out)| ControlOutcome {
                within: slices(&x.within),
                varies: &left_out.varies,
                flagged,
                bound: slices(&x.bound),
                own_square: own_square.as_deref(),
                left_out: left_out.joint.as_ref().map(|_| left_out.sum.as_slice()),
            }),
        blocks: deviation.map(|deviation| StayerBlocks {
            deviation,
            pairs: [0.0; TARGETS],
            centered,
            controls: block_controls.as_ref().map(slices),
        }),
        leading: None,
    };
    // The records of a stayer in a block have no product in the pair sums. The lead shares rest on
    // the estimate with independent records, whose pairs with a stayer's record are formed beside
    // the sums: those of two stayers' records here, those of a mover's unit and a stayer's
    // record from the kernel images of the movers' pseudo-noise and from the exact rows.
    let stayers = deviation.map(|_| {
        // They are the same for every choice of the prediction sets.
        let pairs = panel.stayer_pairs(&input, &products[0]);
        let mut own = [Vec::new(), Vec::new()];
        for (k, x) in products.iter_mut().flat_map(|x| x.iter_mut().enumerate()) {
            own[k] = x[movers..].to_vec();
            x[movers..].fill(0.0);
        }
        (own, pairs)
    });
    let choices = products.len();
    // The mean over the choices, where there are several.
    let of_all = (choices > 1).then(|| {
        [0, 1].map(|which| -> Vec<f64> {
            let sum = |u: usize| products.iter().map(|x| x[which][u]).sum::<f64>();
            (0..rows).map(|u| sum(u) / choices as f64).collect()
        })
    });
    let mut beside = [0.0_f64; TARGETS];
    // Rows of the kernel by solves: for the entries with most of the noise of the projections, and
    // for the units with most of the noise of the sum over the draws. The pairs of all these units
    // are summed from their rows and left out of the draws.
    let mut wanted = panel.heavy_units(input)?;
    if exact.is_none() {
        let product = of_all.as_ref().unwrap_or(&products[0]);
        for unit in extreme_units(product, ratios, leverage, movers) {
            if !wanted.contains(&unit) {
                wanted.push(unit);
            }
        }
    }
    let width_limit = prepared.options.batch_width.min(admitted).clamp(1, draws);
    // The replicates' vectors and the exact rows wait for no leading direction: beside the searches where
    // these leave threads, and where the solutions of all rows together take no more than those of a batch
    // of draws. A planned width below three splits the images of a unit over calls.
    let geometry = split_panel_replicates::Geometry {
        input,
        target_diagonal,
        fit: left_out.as_ref().and_then(|x| x.joint.as_ref()),
    };
    let ahead = q1
        && exact.is_none()
        && width_limit >= PRIMITIVE_TARGETS
        && wanted.len() <= MOST_ROWS * width_limit
        && deferred.most(solver.owned_batch_workers()?) >= TARGETS + PRIMITIVE_TARGETS;
    let changed = if ahead {
        split_panel_replicates::changes(&panel, &geometry)
    } else {
        Vec::new()
    };
    let of_groups = |column: usize, unit: usize| {
        let (group, target) = (column / PRIMITIVE_TARGETS, column % PRIMITIVE_TARGETS);
        changed[group].of_outcome(&geometry, target, unit)
    };
    let rng = CounterRng::new(prepared.options.seed);
    // The products of the units that stay in the draws, those without exact rows.
    let left_in_draws = |chosen: &[u32]| {
        let left = |product: &[Vec<f64>; 2]| {
            product.each_ref().map(|product| {
                if exact.is_some() {
                    return vec![0.0; product.len()];
                }
                let mut product = product.clone();
                for &unit in chosen {
                    product[unit as usize] = 0.0;
                }
                product
            })
        };
        let of = if exact.is_some() { 1 } else { choices };
        let own = products[..of].iter().map(left).collect();
        Drawn::new(own, draws / 2, prepared.options.seed)
    };
    // The vectors v of `width` draws from the first on, one after the other.
    let pseudo_noise = |drawn: &Drawn,
                        (first, width): (usize, usize),
                        interrupt: &mut dyn InterruptCheck|
     -> Result<Vec<f64>> {
        // One set of roots serves all draws of one choice of the prediction sets.
        let sets = if drawn.own.len() == 1 {
            1
        } else {
            (first + width).div_ceil(2) - first / 2
        };
        let parts: Vec<_> = (0..sets)
            .map(|set| {
                drawn.vector(first / 2 + set).each_ref().map(|product| {
                    [1.0, -1.0].map(|sign: f64| -> Vec<f64> {
                        product
                            .iter()
                            .map(|&a| (sign * a).max(0.0).sqrt())
                            .collect()
                    })
                })
            })
            .collect();
        let mut outcome = vec![0.0; rows * width * VECTORS];
        side_by_side(
            solver,
            outcome.chunks_mut(rows),
            "split_panel_noise",
            |column, outcome, interrupt| {
                let (draw, vector) = (first + column / VECTORS, column % VECTORS);
                let part = &parts[(draw / 2 - first / 2) % sets];
                for (row, value) in outcome.iter_mut().enumerate() {
                    checkpoint_chunk(interrupt, row, "split_panel_noise")?;
                    let sign = rng.rademacher(
                        ProbeDomain::ComponentInference,
                        draw as u64,
                        addresses.entity[row],
                        addresses.subdraw[row],
                    );
                    *value = f64::from(sign) * part[vector][draw % 2][row];
                }
                if centered {
                    center_units(outcome, mass, interrupt)?;
                }
                Ok(())
            },
            interrupt,
        )?;
        Ok(outcome)
    };
    // The place of the vector of a kernel image among those of all draws.
    let vector_of_image =
        |column: usize| column / IMAGES.len() * VECTORS + IMAGES[column % IMAGES.len()].1;
    // Where one batch holds all draws their fits and kernel images are solved for ahead too, with the
    // units that will have exact rows if no solve fails. Beside the solutions for the rows these are
    // fewer than the solutions and right-hand sides that a batch of draws takes (`MOST_ROWS`).
    let rows_ahead = wanted.clone();
    let noise_ahead = if ahead && draws <= width_limit {
        let drawn = left_in_draws(&rows_ahead);
        Some(pseudo_noise(&drawn, (0, draws), interrupt)?)
    } else {
        None
    };
    let noise_value = |column: usize, unit: usize| {
        let outcome = noise_ahead.as_deref().unwrap_or_default();
        outcome[column * rows + unit]
    };
    let noise_image = |column: usize,
                       fit: &ModelCoefficients,
                       worker: &mut [f64],
                       firm: &mut [f64],
                       interrupt: &mut dyn InterruptCheck| {
        let outcome = noise_ahead.as_deref().unwrap_or_default();
        let outcome = &outcome[vector_of_image(column) * rows..][..rows];
        let target = IMAGES[column % IMAGES.len()].0;
        kernel_rhs(target, outcome, fit, worker, firm, interrupt)
    };
    let mut waiting = ahead.then(|| {
        let of_groups: (usize, Value<'_>) = (changed.len() * PRIMITIVE_TARGETS, &of_groups);
        let rows = (&rows_ahead[..], width_limit, null);
        let mut waiting = Waiting::new(problem, solver, units, rows, Some(of_groups));
        if noise_ahead.is_some() {
            waiting.add_noise(Noise {
                vectors: draws * VECTORS,
                value: &noise_value,
                images: draws * IMAGES.len(),
                vector: &vector_of_image,
                image: &noise_image,
            });
        }
        waiting
    });
    let leading = if q1 {
        // For the variance of the sum the eigenvalues are known (`confirm_directions`). The second
        // searches start with no direction close to theirs, so they have twice the cap.
        let second = prepared.options.spectrum_iterations.saturating_mul(2);
        let (mut state, confirmed) = prepare_leading(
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
            Some(&mut deferred),
            operative.as_ref(),
            Some((TARGETS - 1, second)),
            waiting.as_mut().map(|x| x as &mut dyn Filler),
            interrupt,
        )?;
        let tolerance = prepared.options.spectrum_tolerance;
        let found = (confirmed, operative.as_ref(), tolerance);
        confirm_directions(&mut state, found, &mut receipts);
        if exact.is_some() {
            interrupt.checkpoint("split_panel_certificate")?;
            // The controls of the matrix that was searched.
            let (columns, factor) = match (&operative, &factor) {
                (Some(_), Some(factor)) => (columns, &factor[..]),
                _ => (&[][..], &[][..]),
            };
            panel.install(|| {
                let certificate = Certificate::new(problem, columns, factor);
                certify_directions(&mut state, &certificate, tolerance);
            });
        }
        Some(state)
    } else {
        None
    };
    // The scores of the leading directions as forms in the outcomes. With the controls fitted
    // jointly their leave-out variance is that of the joint fit, which also recentres the leading
    // squares, and the loads of the remainders follow it.
    let mode_loads = match (&leading, control, &left_out) {
        (Some(state), Some(control), Some(left_out)) => Some(control_loads(
            control,
            left_out.residuals(),
            state.modes(),
            None,
        )?),
        _ => None,
    };
    let score_inputs = match (&leading, &mode_loads, control, &factor, &left_out) {
        (Some(state), Some(adjusted), Some(control), Some(factor), Some(left_out)) => {
            left_out.joint.as_ref().map(|fit| -> Result<_> {
                Ok(split_panel_score::Inputs {
                    problem,
                    panel: &panel,
                    plan: match_units(units)?,
                    movers,
                    columns,
                    control,
                    factor,
                    left_out,
                    fit,
                    mode: state.modes(),
                    adjusted,
                    outcome: working_y,
                    two_way: (deleted_adjusted, maker_inverse),
                    centered,
                    blocks: prepared.stayer_blocks,
                })
            })
        }
        _ => None,
    }
    .transpose()?;
    let joint_score = match (&leading, &score_inputs, &joint) {
        (Some(state), Some(inputs), Some(joint)) => {
            let variance = inputs.variance(interrupt)?;
            #[cfg(test)]
            TAKEN.with_borrow_mut(|x| {
                x.mode = state.modes().map(<[f64]>::to_vec).to_vec();
                x.score = [variance.all, variance.movers];
            });
            let residual_of_solve = match exact {
                Some(exact) => exact.residuals(problem, match_units(units)?, &variance.solve),
                None => two_way_residuals(
                    problem,
                    solver,
                    units,
                    &variance.solve,
                    (&mut receipts, &mut deferred),
                    interrupt,
                )?,
            };
            let value = state.direction.iter().map(|x| x.eigenvalue);
            let (shift, change) =
                joint.recentred(value, &variance, &residual_of_solve, working_y)?;
            Some(JointScore {
                variance,
                shift,
                change,
                solves: if exact.is_some() { 0 } else { TARGETS as u32 },
            })
        }
        _ => None,
    };
    let stayer_controls = match (
        (&found_stayers, &block_inputs, &block_controls),
        (&leading, &mode_loads),
    ) {
        ((Some(found), Some(inputs), Some(estimate)), (Some(state), Some(weight))) => {
            let weight = slices(&weight.unit);
            let score = score_inputs.as_ref().zip(joint_score.as_ref());
            let score = score.map(|(inputs, x)| (inputs, &x.variance));
            Some(found.remainder(inputs, estimate, &all_ratios, state, weight, score)?)
        }
        _ => None,
    };
    // For the four targets, and then for every batch of further combinations, of every choice of the
    // prediction sets in turn.
    let mut solved_part = vec![[[0.0_f64; TARGETS]; 2]; choices * (1 + batches.len())];
    // These rows are a refinement. The matches that need them most bridge weakly joined parts of
    // the network, and the solution for such a unit vector is large against its right-hand side:
    // the residual can then stay above the solver's gate, or the iteration can fail to reach its
    // target. The unit of a column that fails so, alone, and the units after it stay in the
    // draws and keep their projected entries, and no further rows are asked for.
    let center = if centered && !wanted.is_empty() {
        let found = Center::new(
            problem,
            solver,
            units,
            &mut panel,
            (&all_ratios, leading.as_ref(), mass),
            &batches,
            width_limit,
            (&mut receipts, &mut deferred),
            interrupt,
        );
        match found {
            Ok(center) => Some(center),
            Err(error) if uncertified(&error) => {
                wanted.clear();
                None
            }
            Err(error) => return Err(error),
        }
    } else {
        None
    };
    let mut chosen: Vec<u32> = Vec::with_capacity(wanted.len());
    let mut solved_rows = Vec::with_capacity(wanted.len());
    let kernels = Kernels {
        products: &products,
        ratios: &all_ratios,
        leading: leading.as_ref(),
        stayers: stayers.as_ref().map(|x| &x.0),
        center: center.as_ref(),
        weights: &REPORTED,
        batch: None,
        joint: None,
    };
    let all_kernels = kernels.with(&batches);
    // A unit takes one solve for its row of P and one for each of the three rows of B. Beside each
    // other the solutions of two widths of units take less than those of a batch of draws.
    let together = match &waiting {
        Some(_) => wanted.len().max(1),
        None if deferred.wide > width_limit => 2 * width_limit,
        None => width_limit,
    };
    for some in wanted.chunks(together) {
        let mut own;
        let waiting = match waiting.as_mut() {
            Some(waiting) => waiting,
            None => {
                own = Waiting::new(problem, solver, units, (some, width_limit, null), None);
                &mut own
            }
        };
        let (done, rows) = exact_rows(
            (problem, match_units(units)?),
            &mut panel,
            (some, &wanted),
            waiting,
            &all_kernels,
            width_limit,
            (&mut receipts, &mut deferred),
            interrupt,
        )?;
        chosen.extend_from_slice(&some[..done]);
        solved_rows.extend(rows);
        if done < some.len() {
            break;
        }
    }
    // Every unordered pair is counted twice: a pair of two units with rows is in the row of
    // each, any other pair twice in the row of its unit with a row. The sum runs over the rows
    // in the order of `wanted`, so it does not depend on how the solves were cut into calls.
    for rows in &solved_rows {
        for (solved, row) in solved_part.iter_mut().zip(rows) {
            let mut sum = row.rest;
            for (unit, pair) in wanted.iter().zip(&row.wanted) {
                let times = if chosen.contains(unit) { 1.0 } else { 2.0 };
                for (sum, pair) in sum.iter_mut().flatten().zip(pair.iter().flatten()) {
                    *sum += times * pair;
                }
            }
            for (total, sum) in solved.iter_mut().flatten().zip(sum.iter().flatten()) {
                *total += sum;
            }
        }
        // Linear in the products of the movers' units: the mean over the choices.
        for row in rows.iter().step_by(1 + batches.len()) {
            for (total, sum) in beside.iter_mut().zip(&row.stayers) {
                *total += sum / choices as f64;
            }
        }
    }
    // With exact geometry every pair is summed from the kernels. The draws below have nothing left
    // to estimate; they run on zeros, so that the counts of the pass are those of any other run.
    // Beside jointly fitted controls the pairs have the kernel of the joint estimate, as the loads have.
    let mut between = None;
    if let Some(exact) = exact {
        let plan = match_units(units)?;
        let fit = left_out.as_ref().and_then(|x| x.joint.as_ref());
        let pairs = match (control, &factor, fit) {
            (Some(control), Some(factor), Some(fit)) => {
                let ones = centered.then(|| {
                    let of_units = joint_ones(fit, panel.mass());
                    let residual = exact.residuals(problem, plan, &of_units);
                    residuals_of_ones(control, fit, panel.mass(), &residual)
                });
                let inputs = split_panel_joint_pairs::Inputs {
                    exact,
                    problem,
                    plan,
                    panel: &panel,
                    movers,
                    control,
                    factor,
                    fit,
                    ratios,
                };
                Some(JointPairs::new(&inputs, ones.as_ref())?)
            }
            _ => None,
        };
        let leverage = |u: usize, v: usize| exact.pair(problem, plan, u, v)[0];
        let change = pairs
            .as_ref()
            .map(|pairs| |u: usize, v: usize| pairs.change((u, v), leverage, centered));
        #[cfg(test)]
        if let Some(change) = &change {
            let of = |at: usize| {
                let (u, v) = (at / rows, at % rows);
                let [p, b @ ..] = exact.pair(problem, plan, u, v);
                let ratio = |t: usize| 0.5 * (ratios[t][u] + ratios[t][v]);
                let share = if u == v { p - 1.0 } else { p };
                let two_way = core::array::from_fn(|t| b[t] + share * ratio(t));
                (two_way, change(u, v))
            };
            let found = if rows <= 100 { rows * rows } else { 0 };
            TAKEN.with_borrow_mut(|x| x.pairs = (0..found).map(of).collect());
        }
        if let Some(pairs) = &pairs {
            let weight = mode_loads.as_ref();
            between = weight.map(|x| pairs.between(slices(&x.unit)));
            panel.set_exact_kernel(|u, v| {
                let [p, w, f, c] = exact.pair(problem, plan, u, v);
                let [dw, df, dc, on_contrasts] = pairs.change((u, v), leverage, false);
                [p, w + dw, f + df, c + dc, f + on_contrasts]
            });
        }
        let joint = pairs.as_ref().zip(change.as_ref()).map(|(pairs, change)| {
            let change: &(dyn Fn(usize, usize) -> [f64; 4] + Sync) = change;
            Joint {
                pairs,
                change,
                between: between.as_ref(),
            }
        });
        let geometry = (problem, plan, exact, &panel);
        let kernels = (Kernels { joint, ..kernels }, &batches[..]);
        let sums = exact_sums(geometry, kernels, centered.then_some(mass), interrupt)?;
        beside = [0.0; TARGETS];
        for own in sums.iter().step_by(1 + batches.len()) {
            for (total, sum) in beside.iter_mut().zip(&own.1) {
                *total += sum / choices as f64;
            }
        }
        solved_part = sums.into_iter().map(|x| x.0).collect();
    }
    // The means over the choices of the prediction sets, and the four targets for every choice.
    let solved_by: Vec<[f64; TARGETS]> = solved_part
        .iter()
        .step_by(1 + batches.len())
        .map(|x| x[0])
        .collect();
    if choices > 1 {
        let mut mean = vec![[[0.0_f64; TARGETS]; 2]; 1 + batches.len()];
        for own in solved_part.chunks(mean.len()) {
            let terms = own.iter().flatten().flatten();
            for (mean, x) in mean.iter_mut().flatten().flatten().zip(terms) {
                *mean += x / choices as f64;
            }
        }
        solved_part = mean;
    }
    drop(all_kernels);
    drop(center);
    let mut solved_noise = None;
    let of_groups = match waiting {
        Some(mut waiting) => {
            waiting.drop_rows();
            if noise_ahead.is_some() {
                if chosen == rows_ahead {
                    solved_noise = Some(waiting.finish_noise(&mut deferred, interrupt)?);
                } else {
                    // The draws are made again with the units that have no rows in them.
                    let spare = waiting.solved_noise();
                    receipts.extend(spare_receipts(&receipts, spare));
                }
            }
            let solved = waiting.finish_others(&mut deferred, interrupt)?;
            // Of rows that were solved for before the solves for the centering failed.
            let rows = waiting.receipts_of_rows();
            panel.count_exact_solves(rows.len() as u64);
            receipts.extend(rows);
            receipts.extend(waiting.receipts_of_others());
            Some(solved)
        }
        None => None,
    };
    let drawn = left_in_draws(&chosen);
    let mut separable = vec![[0.0_f64; TARGETS]; draws / 2];
    // With several choices of the prediction sets: the sums that show the noise of the draws, and by
    // choice the mean over the pairs of draws of sum_{u,v} C_uv^2 a_ku b_v.
    let mut steady = vec![[0.0_f64; TARGETS]; if choices > 1 { draws / 2 } else { 0 }];
    let mut drawn_by = vec![[0.0_f64; TARGETS]; choices];
    let mut remainder = [0.0_f64; TARGETS];
    for first in (0..draws).step_by(width_limit) {
        crate::progress::advance(crate::progress::INFERENCE, first, draws);
        interrupt.checkpoint("split_panel_batch")?;
        let width = width_limit.min(draws - first);
        let columns = width * IMAGES.len();
        let made;
        let outcome = match (&solved_noise, &noise_ahead) {
            (Some(_), Some(outcome)) => outcome,
            _ => {
                made = pseudo_noise(&drawn, (first, width), interrupt)?;
                &made
            }
        };
        let (fitted, images) = match solved_noise.take() {
            Some(solved) => solved,
            None => {
                let value = |column: usize, unit: usize| outcome[column * rows + unit];
                let image = |column: usize,
                             fit: &ModelCoefficients,
                             worker: &mut [f64],
                             firm: &mut [f64],
                             interrupt: &mut dyn InterruptCheck| {
                    let outcome = &outcome[vector_of_image(column) * rows..][..rows];
                    let target = IMAGES[column % IMAGES.len()].0;
                    kernel_rhs(target, outcome, fit, worker, firm, interrupt)
                };
                let mut waiting = Waiting::new(problem, solver, units, (&[], width, null), None);
                waiting.add_noise(Noise {
                    vectors: width * VECTORS,
                    value: &value,
                    images: columns,
                    vector: &vector_of_image,
                    image: &image,
                });
                waiting.finish_noise(&mut deferred, interrupt)?
            }
        };
        let vector = |local: usize, vector: usize| {
            let column = local * VECTORS + vector;
            (
                &outcome[column * rows..(column + 1) * rows],
                &fitted[column].coefficients,
            )
        };
        // The remainder kernels of the four targets on the same pseudo-noise.
        let remainder_images = match &leading {
            Some(state) => {
                let (worker, firm) = right_hand_sides(
                    problem,
                    solver,
                    columns,
                    |column, worker, firm, interrupt| {
                        let target = column % TARGETS;
                        let (outcome, fit) = vector(column / TARGETS, vector_of(target));
                        remainder_target_rhs(
                            problem,
                            solver,
                            units,
                            (state, target),
                            outcome,
                            fit,
                            worker,
                            firm,
                            interrupt,
                        )
                    },
                    interrupt,
                )?;
                Some(deferred.solve(solver, &worker, &firm, columns, width, interrupt)?)
            }
            None => None,
        };
        let mut sums = vec![DrawSums::new(batches.len()); width];
        admitted_work(
            solver,
            admitted,
            sums.iter_mut(),
            "split_panel_kernel_images",
            |local, sums, interrupt| {
                let mut prediction = vec![0.0; rows];
                let mut residual = [0, 1].map(|_| Vec::new());
                for (which, residual) in residual.iter_mut().enumerate() {
                    let (outcome, fit) = vector(local, which);
                    component_predict(problem, units, solver, fit, &mut prediction, interrupt)?;
                    *residual = outcome
                        .iter()
                        .zip(&prediction)
                        .map(|(y, p)| y - p)
                        .collect::<Vec<f64>>();
                }
                let mut image: [Vec<f64>; IMAGES.len()] = core::array::from_fn(|_| Vec::new());
                for ((k, image), (target, which)) in image.iter_mut().enumerate().zip(IMAGES) {
                    *image = finish(
                        &images[local * IMAGES.len() + k].coefficients,
                        target,
                        vector(local, which).0,
                        &residual[which],
                        &mut prediction,
                        interrupt,
                    )?;
                }
                // sum_u a_u (C v)_u^2 with the products a of the rows from `first` on.
                let squares = |products: &[Vec<f64>; 2], first: usize| {
                    let mut sum = [StableAccumulator::default(); TARGETS];
                    for row in first..rows {
                        let [w, f, c, own] = image.each_ref().map(|image| image[row]);
                        let [a, b] = products.each_ref().map(|product| product[row - first]);
                        sum[0].add(a * w * w);
                        sum[FIRM].add(b * own * own);
                        sum[2].add(a * c * c);
                        let total = w + f + 2.0 * c;
                        sum[3].add(a * total * total);
                    }
                    sum.map(|x| x.finish())
                };
                let pair = (first + local) / 2;
                let drawn_for = drawn.vector(pair);
                let three = [&image[0][..], &image[1][..], &image[2][..]];
                sums.of[0] = squares(&drawn_for, 0);
                for (batch, sum) in batches.iter().zip(sums.combined[0].iter_mut()) {
                    *sum = batch.squares(three, &drawn_for[0]);
                }
                if let Some(steady) = drawn.steady(pair) {
                    sums.steady = squares(&steady, 0);
                    for (batch, sum) in batches.iter().zip(sums.combined[1].iter_mut()) {
                        *sum = batch.squares(three, &steady[0]);
                    }
                    sums.by_choice = drawn.own.iter().map(|own| squares(own, 0)).collect();
                }
                if let Some((stayer, _)) = &stayers {
                    sums.of[2] = squares(stayer, movers);
                }
                if let (Some(state), Some(images)) = (&leading, &remainder_images) {
                    for (target, sum) in sums.of[1].iter_mut().enumerate() {
                        let which = vector_of(target);
                        let outcome = vector(local, which).0;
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
                            &residual[which],
                            &direction.mode,
                            direction.eigenvalue,
                            component_prediction_inner(&direction.mode, outcome)?,
                        )?;
                        if centered {
                            center_units(&mut value, mass, interrupt)?;
                        }
                        let mut total = StableAccumulator::default();
                        for (a, value) in drawn_for[which].iter().zip(&value) {
                            total.add(a * value * value);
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
            for which in 0..VECTORS {
                receipts.push(component_solve_receipt(
                    ComponentInferenceSolvePhase::CovarianceProbe,
                    draw as u32,
                    &fitted[local * VECTORS + which],
                ));
            }
            for (k, (target, _)) in IMAGES.into_iter().enumerate() {
                receipts.push(component_solve_receipt(
                    ComponentInferenceSolvePhase::Influence,
                    target as u32,
                    &images[local * IMAGES.len() + k],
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
            let DrawSums {
                of: sums,
                combined,
                steady: of_steady,
                by_choice,
            } = &sums[local];
            for target in 0..TARGETS {
                separable[draw / 2][target] += sign * sums[0][target];
                remainder[target] += sign * sums[1][target];
                beside[target] += sign * sums[2][target] / (draws / 2) as f64;
            }
            for (batch, sums) in batches.iter_mut().zip(&combined[0]) {
                for (total, sum) in batch.separable[draw / 2].iter_mut().zip(sums) {
                    *total += sign * sum;
                }
            }
            if choices > 1 {
                for (total, sum) in steady[draw / 2].iter_mut().zip(of_steady) {
                    *total += sign * sum;
                }
                for (batch, sums) in batches.iter_mut().zip(&combined[1]) {
                    batch.steady.resize(draws / 2, [0.0; TARGETS]);
                    for (total, sum) in batch.steady[draw / 2].iter_mut().zip(sums) {
                        *total += sign * sum;
                    }
                }
                for (total, sums) in drawn_by.iter_mut().zip(by_choice) {
                    for (total, sum) in total.iter_mut().zip(sums) {
                        *total += sign * sum / (draws / 2) as f64;
                    }
                }
            }
        }
    }
    crate::progress::advance(crate::progress::INFERENCE, draws, draws);
    let pairs = separable.len() as f64;
    // The mean of a separable sum over the pairs of draws with its solved part, and the standard error
    // of the mean, from the sums that are `steady` where a pair of draws belongs to a choice.
    let summed =
        |separable: &[[f64; TARGETS]], steady: &[[f64; TARGETS]], solved: &[f64; TARGETS]| {
            let mean_of = |sums: &[[f64; TARGETS]]| -> [f64; TARGETS] {
                core::array::from_fn(|t| sums.iter().map(|x| x[t]).sum::<f64>() / pairs)
            };
            let mean = mean_of(separable);
            let sums = if choices > 1 { steady } else { separable };
            let center = mean_of(sums);
            let error: [f64; TARGETS] = core::array::from_fn(|t| {
                let square: f64 = sums.iter().map(|x| (x[t] - center[t]).powi(2)).sum();
                (square / (pairs - 1.0).max(1.0) / pairs).sqrt()
            });
            let mean: [f64; TARGETS] = core::array::from_fn(|t| mean[t] + solved[t]);
            (mean, error)
        };
    let (mean, error) = summed(&separable, &steady, &solved_part[0][0]);
    // By choice: from the draws S(a_k, a), twice, in place of S(a_k, a_k), up to the squares of the differences.
    let by_choice: Vec<[f64; TARGETS]> = (0..choices)
        .map(|k| {
            core::array::from_fn(|t| {
                let of_all = drawn_by.iter().map(|x| x[t]).sum::<f64>() / choices as f64;
                mean[t] + 2.0 * (drawn_by[k][t] - of_all) + (solved_by[k][t] - solved_part[0][0][t])
            })
        })
        .collect();
    let remainder: [f64; TARGETS] =
        core::array::from_fn(|t| remainder[t] / pairs + solved_part[0][1][t]);
    // Either order of a mover's unit and a stayer's record.
    let beside = stayers.map_or([0.0; TARGETS], |(_, own)| {
        core::array::from_fn(|t| 2.0 * beside[t] + own[t])
    });
    if let Some(blocks) = &mut input.blocks {
        blocks.pairs = beside;
    }
    let solves = started.elapsed().as_secs_f64();
    interrupt.checkpoint("split_panel_evaluate")?;
    let by_choice = if choices > 1 { &by_choice[..] } else { &[] };
    let mut report = panel.report_of_choices(input, mean, error, by_choice)?;
    // The last replacement is a sum of squares over the units, so a variance that is still
    // not positive is zero: every leave-out product vanishes. There is then nothing to
    // estimate a standard error from, and a zero, or what rounding leaves of it, must not be
    // reported as one. The component is withheld, and the others are reported. A negative
    // bound is a failure of the pass, not of the data.
    let mut without = report.without_variance();
    if (0..TARGETS).any(|t| without[t] && report.terms[t].fallback < 0.0) {
        return Err(BackendError::invariant(
            "split_sample_variance",
            "the last-resort bound of a split-sample variance is negative",
        ));
    }
    // A component that the network makes zero, for which the search finds no image but rounding and
    // gives the eigenvalue zero, has no variance either. Projected ratios leave their own noise in its
    // kernel, which looks like one.
    let null: [bool; PRIMITIVE_TARGETS] = core::array::from_fn(|t| {
        let found = leading.as_ref().map(|state| state.direction[t].eigenvalue);
        found == Some(0.0)
    });
    for (without, null) in without.iter_mut().zip(null) {
        *without |= null;
    }
    if without == [true; TARGETS] {
        return Err(BackendError::new(
            ErrorCode::JlaConstraintFailed,
            "split_sample_variance",
            "the variance estimates are zero: the outcome has no variation left after the \
             worker and firm effects",
        ));
    }
    // The further combinations: the evaluation of the sum's rules on their own loads and kernels.
    let of_controls = control
        .zip(left_out.as_ref())
        .map(|(adjustment, left_out)| (adjustment, left_out, left_out.residuals().0));
    for (batch, solved) in batches.iter_mut().zip(&solved_part[1..]) {
        interrupt.checkpoint("split_panel_combinations")?;
        let loads = batch.loads(&influence, of_controls, batch.joint.as_ref())?;
        let (mean, error) = summed(&batch.separable, &batch.steady, &solved[0]);
        let inputs = loads.input(batch, &batch.ratio, input);
        let found = panel.combined(batch.weights, inputs, mean, error)?;
        batch.found = Some(found);
    }
    let (first_error, combined_error, replicate_solves) = split_panel_replicates::first_term_error(
        problem,
        solver,
        units,
        &split_panel_replicates::Inputs {
            panel: &panel,
            report: &report,
            batches: &batches,
            input,
            influence: &influence,
            target_diagonal,
            residual,
            center: centered.then_some(mass),
            control: control
                .zip(left_out.as_ref())
                .map(|(adjustment, left_out)| split_panel_replicates::Controls {
                    adjustment,
                    left_out,
                    joint: joint.as_ref(),
                    own: flagged_own.as_ref(),
                }),
        },
        of_groups.map(|fits| (changed, fits)),
        (&mut receipts, &mut deferred),
        interrupt,
    )?;
    report.add_first_term_error(first_error);
    for (batch, error) in batches.iter_mut().zip(combined_error) {
        if let Some(found) = &mut batch.found {
            found.add_first_term_error(error);
        }
    }
    let split_combinations = combinations::results(&quantities, &batches, &report, null)?;
    drop(batches);
    let split_sensitivity = match prepared.combinations.sensitivity {
        0 => None,
        least => {
            interrupt.checkpoint("split_panel_sensitivity")?;
            let plan = match_units(units)?;
            let of_controls = match (control, &factor, &left_out) {
                (Some(control), Some(factor), Some(left_out)) => {
                    Some(split_panel_sensitivity::Controls {
                        inputs: Inputs {
                            panel: &panel,
                            plan,
                            control,
                            factor,
                            centered,
                            records: problem.physical_total as f64,
                        },
                        coefficients: control_coefficients.as_ref(),
                        left_out,
                        ratios: &all_ratios,
                    })
                }
                _ => None,
            };
            let mut found = split_panel_sensitivity::diagnostics(
                problem,
                &panel,
                (plan, movers),
                (input, &report),
                (net, point),
                of_controls,
                least,
            )?;
            for t in (0..TARGETS).filter(|&t| without[t]) {
                found.variance[t] = ImputedVariance {
                    status: SensitivityStatus::NoFirstTerm,
                    ..ImputedVariance::default()
                };
            }
            Some(found)
        }
    };
    report.replicate_solves = replicate_solves;
    report.seconds.solves = solves;
    report.stayer_solves = stayer_solves;
    report.flagged_solves = flagged_solves;
    report.score_solves = joint_score.as_ref().map_or(0, |x| x.solves);
    report.control_share = left_out.as_ref().map_or(0.0, |x| x.share);
    let split_leading = match leading {
        Some(state) => {
            let inputs = (residual, maker_inverse, proxy);
            let (of_movers, all) = match (&joint_score, &deviation) {
                (Some(score), Some(_)) => (score.variance.movers, score.variance.all),
                (Some(score), None) => (score.variance.all, score.variance.all),
                (None, blocks) => {
                    let all = score_leave_out(&state, control, inputs, None, interrupt)?;
                    let of_movers = match blocks {
                        Some(_) => {
                            score_leave_out(&state, control, inputs, Some(movers), interrupt)?
                        }
                        None => all,
                    };
                    (of_movers, all)
                }
            };
            let weights = mode_loads
                .as_ref()
                .map_or(state.modes(), |x| slices(&x.unit));
            let largest = split_panel_score::largest_unit_weight(
                problem,
                &panel,
                (match_units(units)?, movers, deviation.is_some()),
                control.map(|control| (columns, control)),
                (state.modes(), weights),
            )?;
            let (found, score) = finish_leading(
                (of_movers, all),
                prepared,
                &panel,
                PanelOutcome {
                    outcome: working_y,
                    load: slices(&all_loads),
                    ratio: slices(&all_ratios),
                    left_out: deleted_adjusted,
                    maker_inverse,
                    records: problem.physical_total as f64,
                    controls: None,
                    blocks: input.blocks.map(|blocks| StayerBlocks {
                        controls: stayer_controls.as_ref().map(slices),
                        ..blocks
                    }),
                    leading: None,
                },
                &state,
                control.zip(left_out.as_ref()).zip(mode_loads.as_ref()),
                joint_score.as_ref(),
                controls.as_ref().map(|x| x.1.as_slice()),
                own_square.as_deref(),
                (without, largest),
                between.as_ref(),
                (remainder, core::array::from_fn(|t| mean[t] + beside[t])),
                draws as u32,
            )?;
            report.share_score = score;
            Some(found)
        }
        None => None,
    };
    report.withhold(without);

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
    // Observation units report no mover and stayer units and no match diagnostics, as under
    // the model-based pass: the unit receipt of observation deletion holds records only. The
    // report counts the movers' records; the stayers' records are the remaining units.
    let matches = prepared.inference_unit == ComponentInferenceUnit::Match;
    result.mixed_units = prepared
        .mixed_units
        .filter(|_| matches)
        .map(|(movers, stayers)| (movers as u64, stayers as u64));
    residual_noise_attachment::match_diagnostics(
        &mut result,
        mass.filter(|_| matches),
        movers,
        leverage,
        maker_inverse,
    )?;
    result.variance_source = prepared.variance_source;
    // Every component has a variance of its own, and no covariance of two is estimated: there is no matrix
    // to post.
    result.covariance = report.covariance;
    result.joint_status = ComponentJointStatus::Indefinite;
    for (target, status) in result.q0_status.iter_mut().enumerate() {
        *status = if report.covariance[target * REPORTED_TARGETS + target] > 0.0 {
            ComponentQ0Status::Computed
        } else {
            ComponentQ0Status::NonpositiveVariance
        };
    }
    report.solves = PanelSolves {
        deferred_columns: deferred.columns,
        deferred_residual: deferred.direct,
        accurate_residual: deferred.accurate,
        ..report.solves
    };
    result.split_panel = Some(report);
    result.split_leading = split_leading;
    result.split_combinations = split_combinations;
    result.split_sensitivity = split_sensitivity;
    Ok(result)
}

/// Statistical work on `items` in calls of at most `admitted` items, as many as the solver takes
/// at once. `operation` gets the position of an item among all of them; every item is built on
/// its own, so the calls do not change the results.
fn admitted_work<I: Send>(
    solver: &PreparedModelSolver<'_>,
    admitted: usize,
    items: impl Iterator<Item = I>,
    phase: &'static str,
    operation: impl Fn(usize, I, &mut dyn InterruptCheck) -> Result<()> + Sync,
    interrupt: &mut dyn InterruptCheck,
) -> Result<()> {
    let mut items: Vec<I> = items.collect();
    let mut first = 0;
    while !items.is_empty() {
        let rest = items.split_off(admitted.min(items.len()));
        let count = items.len();
        solver.statistical_work(
            items.into_iter(),
            phase,
            |column, item, interrupt| operation(first + column, item, interrupt),
            interrupt,
        )?;
        (items, first) = (rest, first + count);
    }
    Ok(())
}

/// `admitted_work` with the capacity of the solver.
pub(super) fn side_by_side<I: Send>(
    solver: &PreparedModelSolver<'_>,
    items: impl Iterator<Item = I>,
    phase: &'static str,
    operation: impl Fn(usize, I, &mut dyn InterruptCheck) -> Result<()> + Sync,
    interrupt: &mut dyn InterruptCheck,
) -> Result<()> {
    let admitted = solver.owned_batch_capacity()?.unwrap_or(usize::MAX).max(1);
    admitted_work(solver, admitted, items, phase, operation, interrupt)
}

/// The units with most of the noise of the sum over the draws, by a rough measure: the square of
/// the leave-out product times that of the leave-out ratio times the leverage, which stands for the
/// squared kernel entries of a unit. With long-tailed outcomes a few units carry much of it.
///
/// Among the movers' units only. A stayer's record has kernel entries with the records of its own
/// worker alone, so it adds little noise, and it does not enter the firm effects, so the reduced
/// system of its row has a right-hand side of zero that no solver can certify.
fn extreme_units(
    product: &[Vec<f64>; 2],
    ratios: &[Vec<f64>; PRIMITIVE_TARGETS],
    leverage: &[f64],
    movers: usize,
) -> Vec<u32> {
    let score = |u: usize| {
        let ratio = ratios[0][u].abs() + ratios[1][u].abs();
        let product = product[0][u].abs().max(product[1][u].abs());
        (product * ratio).powi(2) * leverage[u].max(0.0)
    };
    let mut order: Vec<(f64, u32)> = (0..movers.min(leverage.len()))
        .into_par_iter()
        .map(|u| (score(u), u as u32))
        .filter(|x| x.0 > 0.0)
        .collect();
    let first = |a: &(f64, u32), b: &(f64, u32)| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1));
    if order.len() > EXTREME_UNITS {
        order.select_nth_unstable_by(EXTREME_UNITS - 1, first);
        order.truncate(EXTREME_UNITS);
    }
    order.sort_unstable_by(first);
    order.into_iter().map(|x| x.1).collect()
}

/// The leave-out products of the units in the draws, which estimate the mean over the choices of the
/// prediction sets of the separable pair sums S(a_k, a_k), S(a, b) = sum_{u,v} C_uv^2 a_u b_v, from the
/// solves for one choice: see `mixing`.
struct Drawn {
    /// Of every choice k: a_k, for the levels and for the firm variance.
    own: Vec<[Vec<f64>; 2]>,
    /// By pair of draws the weights of the choices in the vector b that is drawn for it.
    weight: Vec<Vec<f64>>,
}

/// What one draw adds to the separable sums.
#[derive(Clone)]
struct DrawSums {
    /// Of the kernels, of the remainder kernels, and of the kernels over the stayers' records.
    of: [[f64; TARGETS]; 3],
    /// Of the kernels of every batch of further combinations, and the same with `Drawn::steady`.
    combined: [Vec<[f64; TARGETS]>; 2],
    steady: [f64; TARGETS],
    /// With the products of every choice in place of the vector that is drawn.
    by_choice: Vec<[f64; TARGETS]>,
}

impl DrawSums {
    fn new(batches: usize) -> Self {
        Self {
            of: [[0.0; TARGETS]; 3],
            combined: [0, 1].map(|_| vec![[0.0; TARGETS]; batches]),
            steady: [0.0; TARGETS],
            by_choice: Vec::new(),
        }
    }
}

impl Drawn {
    fn new(own: Vec<[Vec<f64>; 2]>, pairs: usize, seed: u64) -> Self {
        let weight = mixing(pairs, own.len(), seed);
        Self { own, weight }
    }

    fn sum(&self, weight: impl Fn(usize) -> f64) -> [Vec<f64>; 2] {
        [0, 1].map(|which| {
            let mut out = vec![0.0; self.own[0][which].len()];
            for (k, own) in self.own.iter().enumerate() {
                let weight = weight(k);
                for (out, a) in out.iter_mut().zip(&own[which]) {
                    *out += weight * a;
                }
            }
            out
        })
    }

    /// The vector b of a pair of draws.
    fn vector(&self, pair: usize) -> Cow<'_, [Vec<f64>; 2]> {
        match &self.own[..] {
            [only] => Cow::Borrowed(only),
            _ => Cow::Owned(self.sum(|k| self.weight[pair][k])),
        }
    }

    /// The products w for which the draws of all pairs estimate the same number but for the squares of the
    /// differences between the choices: 2 a - b with a the mean of the a_k. With d = b - a the mean of a draw
    /// is S(a, a) - S(d, d), where that with b itself has 2 S(a, d) besides, so the spread
    /// over the pairs shows the noise of the draws and not the choice that a pair has.
    fn steady(&self, pair: usize) -> Option<[Vec<f64>; 2]> {
        let share = 2.0 / self.own.len() as f64;
        (self.own.len() > 1).then(|| self.sum(|k| share - self.weight[pair][k]))
    }
}

/// What the centering of the outcomes adds to a row of the kernel. With s the roots of the masses,
/// N their squared length and J = I - s s' / N, the estimate is a form in J y, so its kernel is
/// J C J, and J C J e_h = J (C e_h - (s_h / N) C s). The targets are centered, so B s = 0, and
/// P s = s, so that C s = -(r s - P (r s)) / 2: one solve for each vector of ratios. A remainder
/// kernel has its direction besides.
struct Center {
    root: Vec<f64>,
    total: f64,
    /// C s of the four kernels and of their remainders.
    image: [[Vec<f32>; TARGETS]; 2],
    /// C s of the kernels of further combinations of the components.
    combined: Vec<[Vec<f32>; TARGETS]>,
}

impl Center {
    #[allow(clippy::too_many_arguments)]
    fn new(
        problem: &CompressedProblem,
        solver: &PreparedModelSolver<'_>,
        units: ComponentInferenceRows<'_>,
        panel: &mut SplitPanel,
        (ratios, leading, mass): (&[Vec<f64>; TARGETS], Option<&LeadingState>, Option<&[f64]>),
        batches: &[Batch],
        width: usize,
        (receipts, deferred): (&mut Vec<ComponentInferenceSolveReceipt>, &mut Deferred),
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<Self> {
        let ComponentInferenceRows::Match { plan, .. } = units else {
            return Err(BackendError::invariant(
                "split_panel_exact",
                "the split pass needs deletion matches",
            ));
        };
        let rows = ratios[0].len();
        let root: Vec<f64> = (0..rows)
            .map(|u| mass.map_or(1.0, |mass| mass[u].sqrt()))
            .collect();
        let total: f64 = root.iter().map(|x| x * x).sum();
        // The ratios of the three primitive targets, and of the four remainders.
        let mut vectors: Vec<&[f64]> = ratios[..PRIMITIVE_TARGETS]
            .iter()
            .map(Vec::as_slice)
            .collect();
        if let Some(state) = leading {
            vectors.extend(state.ratio.iter().map(Vec::as_slice));
        }
        interrupt.checkpoint("split_panel_exact")?;
        let columns = vectors.len();
        let rhs = right_hand_sides(
            problem,
            solver,
            columns,
            |column, worker, firm, interrupt| {
                let ratio = vectors[column];
                let value = |u: usize| ratio[u] * root[u];
                let rhs = settled_transpose_rhs(problem, solver, units, value, interrupt)?;
                worker.copy_from_slice(&rhs.0);
                firm.copy_from_slice(&rhs.1);
                Ok(())
            },
            interrupt,
        )?;
        let (solved, failed) = solve_certified(solver, (&rhs, columns), width, deferred, interrupt);
        for (column, solution) in solved.iter().enumerate() {
            receipts.push(component_solve_receipt(
                ComponentInferenceSolvePhase::Influence,
                column as u32,
                solution,
            ));
        }
        panel.count_exact_solves(solved.len() as u64);
        failed?;
        let fitted = unit_value(problem, plan, |k| &solved[k].coefficients);
        let of = |k: usize, v: usize| -0.5 * (vectors[k][v] * root[v] - fitted(k, v));
        Self::from_images(panel, (root.clone(), total), leading, batches, of)
    }

    /// From -(r s - P (r s)) / 2 at unit v, `of(k, v)`, for the k-th vector r of ratios: those of the
    /// three primitive targets, and then of the four remainders.
    fn from_images(
        panel: &SplitPanel,
        (root, total): (Vec<f64>, f64),
        leading: Option<&LeadingState>,
        batches: &[Batch],
        of: impl Fn(usize, usize) -> f64 + Sync,
    ) -> Result<Self> {
        let rows = root.len();
        let combination = |weights: Weights| -> Vec<f32> {
            panel.install(|| {
                (0..rows)
                    .into_par_iter()
                    .map(|v| combine(&weights, [of(0, v), of(1, v), of(2, v)]) as f32)
                    .collect()
            })
        };
        let combined = batches.iter().map(|x| x.weights.map(combination)).collect();
        let primitive = |t: usize| -> Vec<f32> {
            panel.install(|| {
                (0..rows)
                    .into_par_iter()
                    .map(|v| {
                        let x = if t < PRIMITIVE_TARGETS {
                            of(t, v)
                        } else {
                            of(0, v) + of(1, v) + 2.0 * of(2, v)
                        };
                        x as f32
                    })
                    .collect()
            })
        };
        let remainder = |t: usize| -> Result<Vec<f32>> {
            let Some(state) = leading else {
                return Ok(Vec::new());
            };
            let direction = &state.direction[t];
            let score = direction.eigenvalue * component_prediction_inner(&direction.mode, &root)?;
            Ok(panel.install(|| {
                (0..rows)
                    .into_par_iter()
                    .map(|v| (of(PRIMITIVE_TARGETS + t, v) - score * direction.mode[v]) as f32)
                    .collect()
            }))
        };
        let image = [
            core::array::from_fn(primitive),
            [remainder(0)?, remainder(1)?, remainder(2)?, remainder(3)?],
        ];
        Ok(Self {
            root,
            total,
            image,
            combined,
        })
    }
}

/// Right-hand sides side by side, each written by `build(column, worker, firm)`.
pub(super) fn right_hand_sides(
    problem: &CompressedProblem,
    solver: &PreparedModelSolver<'_>,
    columns: usize,
    build: impl Fn(usize, &mut [f64], &mut [f64], &mut dyn InterruptCheck) -> Result<()> + Sync,
    interrupt: &mut dyn InterruptCheck,
) -> Result<(Vec<f64>, Vec<f64>)> {
    let (workers, firms) = (problem.workers(), problem.firms());
    let mut worker = vec![0.0; workers * columns];
    let mut firm = vec![0.0; firms * columns];
    side_by_side(
        solver,
        worker.chunks_mut(workers).zip(firm.chunks_mut(firms)),
        "split_panel_rhs",
        |column, (worker, firm), interrupt| build(column, worker, firm, interrupt),
        interrupt,
    )?;
    Ok((worker, firm))
}

/// Solves `columns` right-hand sides as in calls of at most `width` columns and returns the solutions
/// of the columns before the first that fails, with its error. The solver certifies or rejects a call as
/// a whole, and a column can fail in a wider call that it passes alone, so the columns of a call that
/// fails as `uncertified` describes are solved again one at a time: the columns kept are then the
/// same for every width. Where the solver takes more columns at once (`Deferred::wide`) one call
/// holds several of these, and they are made one by one only if it fails.
///
/// An accepted call is on the solver's own count of its work and a failed one is not: the direct
/// solver puts its count back, and on the other routes a call is one physical batch, since
/// `width` is at most the planned width of the pass and `wide` the capacity of the pool. The solutions
/// therefore are those of every accepted call, also when a later one fails, and their number agrees
/// with the solver's count.
pub(super) fn solve_certified(
    solver: &PreparedModelSolver<'_>,
    ((worker, firm), columns): (&(Vec<f64>, Vec<f64>), usize),
    width: usize,
    deferred: &mut Deferred,
    interrupt: &mut dyn InterruptCheck,
) -> (Vec<ModelSolve>, Result<()>) {
    let (workers, firms) = (worker.len() / columns, firm.len() / columns);
    let width = width.max(1);
    let wide = deferred.wide.max(width);
    let mut out = Vec::with_capacity(columns);
    let mut call = |first: usize, end: usize, interrupt: &mut dyn InterruptCheck| -> Result<()> {
        let worker = &worker[first * workers..end * workers];
        let firm = &firm[first * firms..end * firms];
        let found = interrupt
            .checkpoint("split_panel_exact")
            .and_then(|()| deferred.solve(solver, worker, firm, end - first, width, interrupt))?;
        out.extend(found.solution);
        Ok(())
    };
    // From the widest call to the single columns: a call that fails is made again in narrower ones.
    let widths = [wide - wide % width, width, 1];
    let mut waiting = vec![(0, columns, 0)];
    while let Some((first, end, level)) = waiting.pop() {
        let step = widths[level];
        if end - first > step {
            waiting.push((first + step, end, level));
        }
        let own = (first, end.min(first + step));
        match call(own.0, own.1, interrupt) {
            Ok(()) => {}
            Err(error) if uncertified(&error) => {
                match (level + 1..widths.len()).find(|&k| widths[k] < own.1 - own.0) {
                    Some(level) => waiting.push((own.0, own.1, level)),
                    None => return (out, Err(error)),
                }
            }
            Err(error) => return (out, Err(error)),
        }
    }
    (out, Ok(()))
}

/// The terms C_hv^2 a_h a_v of the row of unit h, for the four targets and for their remainder
/// kernels: twice their sum over the units v not in `wanted`, and each term of a unit of `wanted`,
/// in its order.
#[derive(Clone)]
struct ExactRow {
    /// The terms of the four targets with the stayers' records, where these are in blocks.
    stayers: [f64; TARGETS],
    rest: [[f64; TARGETS]; 2],
    wanted: Vec<[[f64; TARGETS]; 2]>,
}

/// The kernels C of the four targets and of their remainders, and the leave-out products that their
/// squares are summed with.
#[derive(Clone, Copy)]
struct Kernels<'a> {
    /// For every choice of the prediction sets: those of the levels and those of the firm variance.
    products: &'a [[Vec<f64>; 2]],
    ratios: &'a [Vec<f64>; TARGETS],
    leading: Option<&'a LeadingState>,
    /// Leave-out products of the stayers' records, the last units, that `products` leave out.
    stayers: Option<&'a [Vec<f64>; 2]>,
    center: Option<&'a Center>,
    /// The targets as combinations of the primitive ones, and the place of the batch that they are,
    /// none for the four reported ones.
    weights: &'a [Weights; TARGETS],
    batch: Option<usize>,
    /// What the entries of the joint estimate have besides, with exact entries.
    joint: Option<Joint<'a>>,
}

#[derive(Clone, Copy)]
struct Joint<'a> {
    pairs: &'a JointPairs,
    /// `JointPairs::change` of two units.
    change: &'a (dyn Fn(usize, usize) -> [f64; 4] + Sync),
    /// The vectors of the joint fit in the place of the modes.
    between: Option<&'a [Vec<f64>; TARGETS]>,
}

impl<'a> Kernels<'a> {
    /// These kernels of the four targets, and those of the further combinations: without leading
    /// directions, and with the products of wage levels alone.
    fn with(self, batches: &'a [Batch]) -> Vec<Self> {
        let combined = batches.iter().enumerate().map(|(k, batch)| Self {
            products: self.products,
            ratios: &batch.ratio,
            leading: None,
            stayers: None,
            center: self.center,
            weights: &batch.weights,
            batch: Some(k),
            joint: self.joint,
        });
        core::iter::once(self).chain(combined).collect()
    }

    /// (C (e_h - s s_h / N))_v of the four kernels and of their remainders, from P and the entries
    /// of B for units h and v; C_hv without centering.
    fn entry(&self, h: usize, v: usize, [p, w, f, c]: [f64; 4]) -> [[f64; TARGETS]; 2] {
        let b = match self.batch {
            None => [w, f, c, w + f + 2.0 * c],
            Some(_) => self.weights.each_ref().map(|x| combine(x, [w, f, c])),
        };
        let entry = |t: usize, ratio: &[f64]| {
            if h == v {
                b[t] - (1.0 - p) * ratio[h]
            } else {
                b[t] + 0.5 * p * (ratio[h] + ratio[v])
            }
        };
        let mut out = [
            core::array::from_fn(|t| entry(t, &self.ratios[t])),
            self.leading.map_or([0.0; TARGETS], |state| {
                core::array::from_fn(|t| {
                    let direction = &state.direction[t];
                    entry(t, &state.ratio[t])
                        - direction.eigenvalue * direction.mode[h] * direction.mode[v]
                })
            }),
        ];
        if let Some(center) = self.center {
            let share = center.root[h] / center.total;
            let images = match self.batch {
                None => &center.image[..],
                Some(k) => &center.combined[k..=k],
            };
            for (out, image) in out.iter_mut().zip(images) {
                for (out, image) in out.iter_mut().zip(image) {
                    if let Some(&image) = image.get(v) {
                        *out -= share * f64::from(image);
                    }
                }
            }
        }
        out
    }

    /// What the joint estimate adds to the centred entries of `entry`.
    fn joint(&self, h: usize, v: usize) -> Option<[[f64; TARGETS]; 2]> {
        let joint = self.joint.filter(|x| x.pairs.applies(h, v))?;
        let [w, f, c, on_contrasts] = (joint.change)(h, v);
        let own = match self.batch {
            None => [w, on_contrasts, c, w + f + 2.0 * c],
            Some(_) => self.weights.each_ref().map(|x| combine(x, [w, f, c])),
        };
        let remainder = match (self.leading, joint.between) {
            (Some(state), Some(vector)) => core::array::from_fn(|t| {
                let direction = &state.direction[t];
                let products = vector[t][h] * vector[t][v] - direction.mode[h] * direction.mode[v];
                own[t] - direction.eigenvalue * products
            }),
            _ => [0.0; TARGETS],
        };
        Some([own, remainder])
    }

    /// The products a of choice `choice` that go with target `t`.
    fn product(&self, choice: usize, t: usize) -> &[f64] {
        &self.products[choice][usize::from(t == FIRM && self.batch.is_none())]
    }

    /// The row of unit `h` for the products of every choice, with `value(v)` P and the entries of B for h
    /// and v.
    fn row(
        &self,
        panel: &SplitPanel,
        h: usize,
        value: &(dyn Fn(usize) -> [f64; 4] + Sync),
        wanted: &[u32],
    ) -> Vec<ExactRow> {
        type Terms = [[f64; TARGETS]; 2];
        const NO_TERMS: Terms = [[0.0; TARGETS]; 2];
        const BLOCK: usize = 1 << 14;
        let (choices, center) = (self.products.len(), self.center);
        let rows = self.products[0][0].len();
        let blocks = rows.div_ceil(BLOCK);
        let add = |a: &mut Terms, b: &Terms| {
            for (a, b) in a.iter_mut().flatten().zip(b.iter().flatten()) {
                *a += b;
            }
        };
        let kernel = |v: usize| self.entry(h, v, value(v));
        // Sums over the units v of `width` sets of terms, which `term` adds for v.
        let over = |width: usize, term: &(dyn Fn(usize, &mut [Terms]) + Sync)| -> Vec<Terms> {
            let parts: Vec<Vec<Terms>> = panel.install(|| {
                (0..blocks)
                    .into_par_iter()
                    .map(|block| {
                        let mut sums = vec![NO_TERMS; width];
                        for v in block * BLOCK..((block + 1) * BLOCK).min(rows) {
                            term(v, &mut sums);
                        }
                        sums
                    })
                    .collect()
            });
            let mut sums = vec![NO_TERMS; width];
            for part in &parts {
                sums.iter_mut().zip(part).for_each(|(sum, x)| add(sum, x));
            }
            sums
        };
        // J on the left: the row less its mean along s.
        let shift = center.map(|center| {
            let mean = |c: [f64; TARGETS], v: usize| c.map(|c| c * center.root[v] / center.total);
            over(1, &|v, sums| {
                add(&mut sums[0], &kernel(v).map(|c| mean(c, v)));
            })[0]
        });
        let centered = |v: usize| {
            let mut c = kernel(v);
            if let (Some(shift), Some(center)) = (&shift, center) {
                for (c, shift) in c.iter_mut().flatten().zip(shift.iter().flatten()) {
                    *c -= shift * center.root[v];
                }
            }
            if let Some(joint) = self.joint(h, v) {
                add(&mut c, &joint);
            }
            c
        };
        let own: Vec<[&[f64]; TARGETS]> = (0..choices)
            .map(|k| core::array::from_fn(|t| self.product(k, t)))
            .collect();
        let add_terms = |v: usize, times: f64, sums: &mut [Terms]| {
            let c = centered(v);
            for (sums, own) in sums.iter_mut().zip(&own) {
                for (sums, c) in sums.iter_mut().zip(&c) {
                    for t in 0..TARGETS {
                        let a = own[t];
                        sums[t] += times * a[h] * a[v] * c[t] * c[t];
                    }
                }
            }
        };
        let elsewhere = |v: usize| f64::from(!wanted.contains(&(v as u32))) * 2.0;
        let rest = over(choices, &|v, sums| {
            // A unit without products, as a stayer's record in a block, adds zeros.
            if own.iter().any(|a| a[0][v] != 0.0 || a[FIRM][v] != 0.0) {
                add_terms(v, elsewhere(v), sums);
            }
        });
        let beside = self.stayers.map(|stayers| {
            let first = rows - stayers[0].len();
            over(choices, &|v, sums| {
                if v < first {
                    return;
                }
                let c = centered(v)[0];
                for (sums, own) in sums.iter_mut().zip(&own) {
                    for t in 0..TARGETS {
                        let stayer = stayers[usize::from(t == FIRM)][v - first];
                        sums[0][t] += own[t][h] * stayer * c[t] * c[t];
                    }
                }
            })
        });
        let mut out: Vec<ExactRow> = rest
            .into_iter()
            .enumerate()
            .map(|(k, rest)| ExactRow {
                stayers: beside.as_ref().map_or([0.0; TARGETS], |x| x[k][0]),
                rest,
                wanted: Vec::with_capacity(wanted.len()),
            })
            .collect();
        for &v in wanted {
            let mut terms = vec![NO_TERMS; choices];
            add_terms(v as usize, 1.0, &mut terms);
            for (row, terms) in out.iter_mut().zip(terms) {
                row.wanted.push(terms);
            }
        }
        out
    }
}

/// The units of the pass, all of them matches or single records.
fn match_units(units: ComponentInferenceRows<'_>) -> Result<&MatchPlan> {
    match units {
        ComponentInferenceRows::Match { plan, .. } => Ok(plan),
        ComponentInferenceRows::Observation { .. } => Err(BackendError::invariant(
            "split_panel",
            "the split pass needs deletion matches",
        )),
    }
}

/// sum_{u,v} C_uv^2 a_u a_v over all ordered pairs of units from exact entries, for the four targets
/// and for their remainders. And the same over the pairs of a mover's unit and a stayer's record,
/// one order of each, where the products leave the stayers out. For the kernels of the four targets
/// and then for those of every batch of combinations.
#[allow(clippy::type_complexity)]
fn exact_sums(
    (problem, plan, exact, panel): (&CompressedProblem, &MatchPlan, &Exact, &SplitPanel),
    (kernels, batches): (Kernels<'_>, &[Batch]),
    // The masses for the centering of the outcomes, or none without it.
    centered: Option<Option<&[f64]>>,
    interrupt: &mut dyn InterruptCheck,
) -> Result<Vec<([[f64; TARGETS]; 2], [f64; TARGETS])>> {
    let rows = plan.rows.len();
    let center = centered
        .map(|mass| -> Result<Center> {
            let root: Vec<f64> = (0..rows)
                .map(|u| mass.map_or(1.0, |mass| mass[u].sqrt()))
                .collect();
            let total: f64 = root.iter().map(|x| x * x).sum();
            let remainders = kernels.leading.iter().flat_map(|x| &x.ratio);
            // M_0 (r s) for every vector r of ratios.
            let images: Vec<Vec<f64>> = kernels.ratios[..PRIMITIVE_TARGETS]
                .iter()
                .chain(remainders)
                .map(|ratio| {
                    let x: Vec<f64> = ratio.iter().zip(&root).map(|(r, s)| r * s).collect();
                    exact.residual(problem, plan, &x)
                })
                .collect();
            let of = |k: usize, v: usize| -0.5 * images[k][v];
            Center::from_images(panel, (root, total), kernels.leading, batches, of)
        })
        .transpose()?;
    // Without wanted units a row holds twice its terms, for either order of its two units.
    const CHUNK: usize = 1_024;
    let of_kernels = |kernels: Kernels<'_>, interrupt: &mut dyn InterruptCheck| -> Result<_> {
        let mut sums = vec![([[0.0; TARGETS]; 2], [0.0; TARGETS]); kernels.products.len()];
        for first in (0..rows).step_by(CHUNK) {
            interrupt.checkpoint("split_panel_exact_sum")?;
            let found: Vec<Vec<ExactRow>> = panel.install(|| {
                (first..(first + CHUNK).min(rows))
                    .into_par_iter()
                    // A stayer's record in a block, or a flagged unit, has no product.
                    .filter(|&h| {
                        let any = |x: &[Vec<f64>; 2]| {
                            x[0][h] != 0.0 || (kernels.batch.is_none() && x[1][h] != 0.0)
                        };
                        kernels.products.iter().any(any)
                    })
                    .map(|h| kernels.row(panel, h, &|v| exact.pair(problem, plan, h, v), &[]))
                    .collect()
            });
            for row in &found {
                for ((sums, beside), row) in sums.iter_mut().zip(row) {
                    for (sum, x) in sums.iter_mut().flatten().zip(row.rest.iter().flatten()) {
                        *sum += 0.5 * x;
                    }
                    for (sum, x) in beside.iter_mut().zip(&row.stayers) {
                        *sum += x;
                    }
                }
            }
        }
        Ok(sums)
    };
    let center = center.as_ref();
    let found: Vec<Vec<_>> = Kernels { center, ..kernels }
        .with(batches)
        .into_iter()
        .map(|kernels| of_kernels(kernels, interrupt))
        .collect::<Result<_>>()?;
    Ok(by_choice(&found))
}

/// The numbers of every choice in turn, given those of every kernel for each choice.
fn by_choice<T: Clone>(found: &[Vec<T>]) -> Vec<T> {
    (0..found[0].len())
        .flat_map(|k| found.iter().map(move |of_kernel| of_kernel[k].clone()))
        .collect()
}

/// The rows of P and B of the units `some`, a chunk of `wanted`, by the solves of `waiting` for them. They
/// replace the projected entries of the panel, and give the terms of sum_{u,v} C_uv^2 a_u a_v in
/// the rows of these units.
///
/// Returns the number of units of `some`, from the first, that have their rows, and their rows for
/// each of the `kernels`.
/// It is below the length of `some` when a solve failed as `uncertified` describes: the unit of
/// the column that failed and those after it are left as they were.
fn exact_rows(
    (problem, plan): (&CompressedProblem, &MatchPlan),
    panel: &mut SplitPanel,
    (some, wanted): (&[u32], &[u32]),
    waiting: &mut Waiting<'_, '_>,
    kernels: &[Kernels<'_>],
    width: usize,
    (receipts, deferred): (&mut Vec<ComponentInferenceSolveReceipt>, &mut Deferred),
    interrupt: &mut dyn InterruptCheck,
) -> Result<(usize, Vec<Vec<ExactRow>>)> {
    let done = waiting.finish_rows(deferred, interrupt)?;
    let own = waiting.receipts_of_rows();
    panel.count_exact_solves(own.len() as u64);
    receipts.extend(own);
    if done == 0 {
        return Ok((0, Vec::new()));
    }
    let waiting = &*waiting;
    let some = &some[..done];
    // `unit_value` of the row of P and of its three images.
    let value = |k: usize, v: usize| {
        let cell = plan.cell[v] as usize;
        let worker = problem.cell_worker[cell] as usize;
        let firm = problem.cell_firm[cell] as usize;
        let root = (plan.physical_count[v] as f64).sqrt();
        let of = |x: &ModelCoefficients| root * (x.worker[worker] + x.firm[firm]);
        let b = |target: usize| of(waiting.image(k * PRIMITIVE_TARGETS + target));
        [of(waiting.row(k)), b(0), b(1), b(2)]
    };
    panel.set_exact_units(some, width, value);

    let mut out = Vec::with_capacity(some.len());
    for (k, &h) in some.iter().enumerate() {
        // A label of its own: `split_panel_exact` marks the solver calls for these rows.
        interrupt.checkpoint("split_panel_exact_sum")?;
        let row = |kernels: &Kernels<'_>| kernels.row(panel, h as usize, &|v| value(k, v), wanted);
        out.push(by_choice(&kernels.iter().map(row).collect::<Vec<_>>()));
    }
    Ok((done, out))
}

/// The q = 1 decomposition of every target: theta = value (score^2 - its leave-out variance) +
/// remainder, with the covariance of the score and the remainder from the split-sample terms.
/// When that estimate is not positive definite, the bound with one squared residual per unit
/// takes its place.
///
/// The leave-out variances of the scores come as the movers' part, to which the squared changes
/// of the scores at the centres of stayers in blocks are added, and over all units. The two are the
/// same without blocks. The second enters the lead shares, for which the function returns the
/// variances of the scores with independent records, where positive.
fn finish_leading(
    (score_leave_out, score_records): ([f64; TARGETS], [f64; TARGETS]),
    prepared: &ComponentExecution<'_>,
    panel: &SplitPanel,
    input: PanelOutcome<'_>,
    state: &LeadingState,
    // With controls also the loads of the leading scores.
    control: Option<((&ControlAdjustment, &LeftOut), &ControlLoads)>,
    // The remainder is the estimate less the recentred leading square, a form in the outcome net
    // of the fitted controls: the joint fit adds to its loads what it adds to the estimate's, and what
    // the leave-out variance of the joint fit changes in the square.
    joint: Option<&JointScore>,
    flagged: Option<&[bool]>,
    own_square: Option<&[Option<f64>]>,
    // The components without a variance estimate, which have no q = 1 interval either, and the
    // largest squared weight of an independent unit in each leading score.
    (without, largest): ([bool; TARGETS], [f64; TARGETS]),
    // The directions of the joint fit in the entries between two units (`JointPairs::between`), where the
    // pair sums have the kernel of the joint estimate.
    between: Option<&[Vec<f64>; TARGETS]>,
    (separable, full): ([f64; TARGETS], [f64; TARGETS]),
    draws: u32,
) -> Result<(crate::residual_noise::RepeatLeading, [f64; TARGETS])> {
    let modes = state.modes();
    let adjusted = control
        .map(|((control, left_out), modes)| -> Result<_> {
            let influence = slices(&state.influence);
            let shift = joint.map(|x| &x.shift);
            let loads = control_loads(control, left_out.residuals(), influence, shift)?;
            Ok((loads, modes))
        })
        .transpose()?;
    #[cfg(test)]
    TAKEN.with_borrow_mut(|x| x.loads.extend(adjusted.iter().map(|x| x.0.clone())));
    let value = core::array::from_fn(|t| state.direction[t].eigenvalue);
    let weight = adjusted.as_ref().map_or(modes, |x| slices(&x.1.unit));
    let covariance = panel.leading_covariance(
        PanelOutcome {
            load: slices(adjusted.as_ref().map_or(&state.influence, |x| &x.0.unit)),
            ratio: slices(&state.ratio),
            controls: adjusted.as_ref().zip(flagged.zip(control)).map(
                |((loads, _), (flagged, ((_, left_out), _)))| ControlOutcome {
                    within: slices(&loads.within),
                    varies: &left_out.varies,
                    flagged,
                    bound: slices(&loads.bound),
                    own_square,
                    left_out: left_out.joint.as_ref().map(|_| left_out.sum.as_slice()),
                },
            ),
            leading: Some(Leading {
                value,
                mode: modes,
                between: between.map(slices),
                weight,
                within: adjusted.as_ref().map(|x| slices(&x.1.within)),
                bound: adjusted.as_ref().map(|x| slices(&x.1.bound)),
            }),
            ..input
        },
        separable,
    )?;
    let mut spectrum = [ComponentSpectrumDiagnostics::default(); REPORTED_TARGETS];
    let mut q1 = [ComponentQ1TargetResult::default(); REPORTED_TARGETS];
    let mut fitted = [0.0; REPORTED_TARGETS];
    let mut share_score = [0.0; TARGETS];
    for t in 0..TARGETS {
        let found = &state.direction[t];
        let x = &covariance[t];
        let selected = leading_covariance(x, score_leave_out[t], prepared.options.psd_tolerance);
        fitted[t] = selected.fitted;
        let chosen = selected.covariance;
        // A search that did not converge has a status of its own.
        let confirmed = state.confirmation[t].confirmed || !found.converged;
        let status = match selected.status {
            _ if without[t] => ComponentQ1Status::NonpositiveVariance,
            ComponentQ1Status::Computed if !confirmed => ComponentQ1Status::ModeNotLeading,
            status => status,
        };
        let [leading, cross, remaining] = chosen;
        // The variance chosen for the interval with the stayers' own leave-out part in place of
        // their squares.
        share_score[t] = if input.blocks.is_none() {
            leading
        } else {
            let own = if leading == score_leave_out[t] + x.stayers[0] {
                score_records[t]
            } else {
                leading - x.stayers[0] + (score_records[t] - score_leave_out[t])
            };
            if own > 0.0 {
                own
            } else {
                leading
            }
        };
        let determinant = standardized_determinant(chosen);
        let score = state.leading_score[t];
        let (leave_out, change) = joint.map_or((state.leading_leave_out[t], 0.0), |x| {
            (x.variance.all[t], x.change[t])
        });
        let recentered = found.eigenvalue * (score * score - leave_out);
        let remainder = state.point_estimate[t] - recentered;
        let error = (remainder - (state.direct_remainder[t] + change)).abs();
        let scale = identity_scale(
            [state.point_estimate[t], remainder],
            input.outcome,
            &state.influence[t],
        );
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
                leading_variance_correction: leave_out,
                leading_variance: leading,
                leading_recentered_component: recentered,
                remainder_estimate: remainder,
                remainder_identity_error: error,
                leading_remainder_covariance: cross,
                remainder_variance: remaining,
                standardized_determinant: determinant,
                remainder_influence_variance: x.first,
                remainder_trace_variance: x.pair,
                curvature: if status == ComponentQ1Status::Computed {
                    2.0 * found.eigenvalue.abs() * leading / (remaining * determinant).sqrt()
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
        // A pair sum with the two-way kernel holds beside controls the direction's own square with the
        // variance of w'y at known coefficients, which gives way to that of the score. With the kernel of the
        // joint estimate it holds the score's.
        let square = |variance: f64| (found.eigenvalue * variance).powi(2);
        // A pair sum that is not positive is noise and gives no share.
        let trace = match control {
            Some(_) if full[t] > 0.0 && between.is_none() => {
                full[t] - square(state.leading_leave_out[t]) + square(share_score[t])
            }
            _ => full[t],
        };
        spectrum[t] = ComponentSpectrumDiagnostics {
            certified: found.converged,
            leading_eigenvalue: found.eigenvalue,
            second_eigenvalue: found.second_eigenvalue,
            trace_square_raw: full[t],
            trace_square: trace,
            leading_share: if trace > 0.0 {
                square(share_score[t]) / trace
            } else {
                f64::NAN
            },
            maximum_mode_weight_squared: largest[t],
            leading_residual: found.residual,
            second_residual: f64::NAN,
            probes: draws,
            iterations: found.steps + state.confirmation[t].steps,
            ..ComponentSpectrumDiagnostics::default()
        };
    }
    let out = crate::residual_noise::RepeatLeading {
        spectrum,
        q1,
        leading_variance_fitted: fitted,
        remainder_pair_term: covariance.map(|x| x.pair),
        stayer_products: covariance.map(|x| x.stayers),
        direction_solves: state.direction_solves,
        influence_solves: REPORTED_TARGETS as u32,
        kernel_solves: draws * REPORTED_TARGETS as u32,
        critical_simulations: prepared.options.critical_simulations,
    };
    Ok((out, share_score))
}

/// What an error in the two routes to a remainder is measured against. A solve is accurate relative
/// to its solution, so the direct value `y'u` of the remainder carries an error relative to the sum of
/// the absolute products, not to what is left when they cancel. On a weakly connected network a
/// component of 1 can be left of products that add up to thousands. The outcome is taken from its
/// mean, on which the remainder does not depend where the estimate is centred.
fn identity_scale(values: [f64; 2], outcome: &[f64], influence: &[f64]) -> f64 {
    let mean = outcome.iter().sum::<f64>() / outcome.len().max(1) as f64;
    let products = outcome.iter().zip(influence);
    let gross: f64 = products.map(|(y, u)| ((y - mean) * u).abs()).sum();
    values.iter().fold(gross.max(1.0), |a, x| a.max(x.abs()))
}

/// For `count` solves whose results nothing rests on: they are on the solver's count, and so on that of
/// the `receipts`, without a residual.
fn spare_receipts(
    receipts: &[ComponentInferenceSolveReceipt],
    count: usize,
) -> Vec<ComponentInferenceSolveReceipt> {
    let Some(first) = receipts.first() else {
        return Vec::new();
    };
    let spare = ComponentInferenceSolveReceipt {
        phase: ComponentInferenceSolvePhase::Unused,
        target_or_probe: 0,
        iterations: 0,
        reduced_residual: 0.0,
        complete_residual: 0.0,
        full_residual_tolerance: first.full_residual_tolerance,
    };
    vec![spare; count]
}

/// Looks for larger eigenvalues than those of the directions found. For the variance of the sum the
/// eigenvalues are known: all are equal without controls, and `Operative::sum` has the largest beside
/// them. A solve that fails leaves the directions unconfirmed; the standard errors do not need them.
fn confirm_directions(
    state: &mut LeadingState,
    (found, operative, tolerance): (Option<Confirmed>, Option<&Operative<'_>>, f64),
    receipts: &mut Vec<ComponentInferenceSolveReceipt>,
) {
    const SUM: usize = TARGETS - 1;
    if let Some(found) = found {
        for (own, found) in state.confirmation.iter_mut().zip(found.confirmation) {
            *own = found;
        }
        receipts.extend(found.receipts);
        receipts.extend(spare_receipts(receipts, found.spare));
    }
    if let Some(x) = operative {
        let gap = (state.direction[SUM].eigenvalue - x.sum.1).abs();
        state.confirmation[SUM].confirmed = gap <= tolerance * x.sum.1;
    }
    state.direction_solves += state.confirmation.iter().map(|x| x.steps).sum::<u32>();
}

/// On a panel with exact geometry a certificate says whether a primitive target has an eigenvalue that is larger
/// than the one found by more than the tolerance. It takes the place of the finding of the second search, which
/// can miss such a one and can fail to settle beside a direction that is the leading one.
fn certify_directions(state: &mut LeadingState, certificate: &Certificate, tolerance: f64) {
    for t in 0..PRIMITIVE_TARGETS {
        let value = state.direction[t].eigenvalue.abs();
        // A target without variation has no direction, and other rules for it.
        if value > 0.0 {
            state.confirmation[t].confirmed = certificate.bounds(t, value * (1.0 + tolerance));
        }
    }
}

/// With the controls fitted jointly: the leave-out variance of the leading scores, the shift of the
/// remainders' loads and the change of the remainders that recentring with it brings, and the solves.
struct JointScore {
    variance: split_panel_score::ScoreVariance,
    shift: JointShift,
    change: [f64; TARGETS],
    solves: u32,
}

/// The leave-out estimate of the variance of every leading score without controls and under
/// `nuisance(fixedoffset)`; for the joint fit see `split_panel_score`. With fitted controls the score
/// is `mode'(y - Z delta)`, whose first-order variance has the control-adjusted direction and
/// its within-unit part, as on the repeat-measurement route; the leave-out variance with `mode`
/// itself still recentres the leading square. With `movers` the sum runs over the first so many
/// units, the movers': the leave-out product of a stayer's record needs independent records.
fn score_leave_out(
    state: &LeadingState,
    control: Option<&ControlAdjustment>,
    (residual, maker_inverse, proxy): (&[f64], &[f64], &[f64]),
    movers: Option<usize>,
    interrupt: &mut dyn InterruptCheck,
) -> Result<[f64; TARGETS]> {
    let mut kept = Vec::new();
    let proxy = match movers {
        Some(movers) => {
            kept.extend_from_slice(proxy);
            kept[movers..].fill(0.0);
            kept.as_slice()
        }
        None => proxy,
    };
    let Some(control) = control else {
        if movers.is_none() {
            return Ok(state.leading_leave_out);
        }
        return Ok(core::array::from_fn(|t| {
            let mut sum = StableAccumulator::default();
            for (w, a) in state.direction[t].mode.iter().zip(proxy) {
                sum.add(w * w * a);
            }
            sum.finish()
        }));
    };
    let parts = RepeatControl::new(control, residual, maker_inverse, interrupt)?;
    let mut out = [0.0; TARGETS];
    for (t, out) in out.iter_mut().enumerate() {
        *out = parts.score_leave_out_variance(&state.direction[t].mode, proxy)?;
    }
    Ok(out)
}

fn standardized_determinant([a, b, c]: [f64; 3]) -> f64 {
    1.0 - b * b / (a * c)
}

/// The covariance of the leading score and the remainder that the q = 1 interval uses.
struct LeadingSelection {
    status: ComponentQ1Status,
    /// Variance of the score, covariance with the remainder, variance of the remainder.
    covariance: [f64; 3],
    /// The pass's own estimate of the variance of the score.
    fitted: f64,
}

/// The variance of the leading score is KSS's leave-out estimate (the 11 entry of the covariance
/// estimate of their Section 6.2, which without controls also recentres the leading square;
/// see `score_leave_out`) wherever it is
/// positive and, with the split-sample estimate's covariance and remainder variance, gives a
/// positive definite matrix. Where it does not, the matrix is the split-sample estimate when
/// that is positive definite, else its bound, with the variance of the score raised to the
/// leave-out estimate where that is larger (`f64::max`, so a leave-out value that is not a
/// number is ignored). Both estimates of the score's variance rest on the few units that carry
/// the direction, the split-sample one on products of two of their residuals; on the designs
/// with known truth the leave-out one alone covers at the nominal level with the shorter
/// interval (docs/DECISIONS.md, December 20, 2026). `fitted` stays the pass's own value: the 11
/// entry of the estimate, or of the bound where the estimate is not positive definite.
///
/// With the stayers as blocks `leave_out` is the movers' part, and which matrix is usable is
/// judged for the movers' part alone, as for the variance of a component: the stayers' outer products,
/// which are part of the estimate and of the bound, are positive semidefinite and would hide a
/// movers' part that is not. They are added to `leave_out` afterwards.
fn leading_covariance(
    x: &crate::split_panel::LeadingCovariance,
    leave_out: f64,
    tolerance: f64,
) -> LeadingSelection {
    let definite =
        |x: [f64; 3]| x[0] > 0.0 && x[2] > 0.0 && standardized_determinant(x) > tolerance;
    let movers: [f64; 3] = core::array::from_fn(|k| x.estimate[k] - x.stayers[k]);
    let [fitted, cross, remaining] = if definite(movers) {
        x.estimate
    } else {
        x.bound
    };
    let score = leave_out + x.stayers[0];
    let covariance = if definite([leave_out, movers[1], movers[2]]) {
        [score, x.estimate[1], x.estimate[2]]
    } else {
        [fitted.max(score), cross, remaining]
    };
    let [leading, _, remaining] = covariance;
    let status = if leading.is_nan() || leading <= 0.0 || remaining.is_nan() || remaining <= 0.0 {
        ComponentQ1Status::NonpositiveVariance
    } else if !definite(covariance) {
        ComponentQ1Status::SingularCovariance
    } else {
        ComponentQ1Status::Computed
    };
    LeadingSelection {
        status,
        covariance,
        fitted,
    }
}

#[cfg(test)]
mod tests {
    use super::super::split_panel_blocks::{BlockActions, BlockInputs};
    use super::*;
    use crate::full_cmg::weak_link::weak_link;
    use crate::model_operator::CanonicalModelData;
    use crate::model_solver::{ModelRoutingOptions, ModelSolverRoute};

    /// Two routes to a remainder of 2, as on a ring of firms: the products that make it up cancel, and
    /// loads that are right to 2e-9 of their size leave an error of 1e-6, which is above 1e-7 of the
    /// remainder and far below 1e-7 of the products. The level of the outcomes does not loosen
    /// the check, and a direct value that is wrong by a hundredth fails it.
    #[test]
    fn the_error_of_a_remainder_is_measured_against_what_cancels_in_it() {
        let y = [2.0, -2.0, 1.0, -1.0];
        let influence = [125.5, 125.0, -124.5, -125.5];
        let value: f64 = y.iter().zip(&influence).map(|(y, u)| y * u).sum();
        assert_eq!(value, 2.0);
        let wrong: f64 = (0..4)
            .map(|k| y[k] * influence[k] * (1.0 + [2e-9, -2e-9, 0.0, 0.0][k]))
            .sum();
        let (error, tolerance) = ((wrong - value).abs(), 1e-7);
        assert!(error > tolerance * value.max(1.0), "{error}");
        let scale = identity_scale([1.0, value], &y, &influence);
        assert_eq!(scale, 751.0);
        assert!(error < tolerance * scale && 0.01 * value > tolerance * scale);
        let raised = y.map(|y| y + 1024.0);
        assert_eq!(identity_scale([1.0, value], &raised, &influence), scale);
        // Never below what it was.
        assert_eq!(identity_scale([-900.0, value], &y, &influence), 900.0);
        assert_eq!(identity_scale([0.1, 0.2], &y, &[0.0; 4]), 1.0);
    }

    /// The leave-out estimate is the variance of the leading score wherever it is positive and
    /// gives a positive definite matrix with the estimate's other two entries, below the
    /// estimate as well as above it. Where it does not, the triple is the estimate, or its bound
    /// for an indefinite estimate, raised to the leave-out value where that is larger; a value
    /// that is not positive or not a number changes nothing.
    #[test]
    fn the_leave_out_variance_is_the_leading_variance_where_it_is_usable() {
        let tolerance = 1e-9;
        let of = |estimate: [f64; 3], bound: [f64; 3]| crate::split_panel::LeadingCovariance {
            estimate,
            bound,
            first: 0.0,
            pair: 0.0,
            stayers: [0.0; 3],
        };
        let bits = |x: [f64; 3]| x.map(f64::to_bits);
        // Below the estimate: taken, and the pass's own value is still reported.
        let x = of([0.5, 0.2, 0.4], [0.9, 0.1, 0.8]);
        let low = leading_covariance(&x, 0.3, tolerance);
        assert_eq!(low.status, ComponentQ1Status::Computed);
        assert_eq!(bits(low.covariance), bits([0.3, 0.2, 0.4]));
        assert_eq!(low.fitted.to_bits(), 0.5_f64.to_bits());
        // Above the estimate: taken, and the determinant grows.
        let x = of([0.1, 0.19, 0.4], [0.9, 0.1, 0.8]);
        let raised = leading_covariance(&x, 0.2, tolerance);
        assert_eq!(raised.status, ComponentQ1Status::Computed);
        assert_eq!(bits(raised.covariance), bits([0.2, 0.19, 0.4]));
        assert_eq!(raised.fitted, 0.1);
        assert!(standardized_determinant(raised.covariance) > standardized_determinant(x.estimate));
        // Below the estimate but indefinite with its other entries: the estimate stays.
        let x = of([0.5, 0.4, 0.4], [0.9, 0.1, 0.8]);
        let kept = leading_covariance(&x, 0.3, tolerance);
        assert_eq!(kept.status, ComponentQ1Status::Computed);
        assert_eq!(bits(kept.covariance), bits(x.estimate));
        // An estimate whose own variance of the score is not positive keeps its covariance and
        // its remainder variance with a usable leave-out value; the bound is not needed.
        let x = of([-0.1, 0.0, 0.4], [-0.05, 0.0, 0.8]);
        let rescued = leading_covariance(&x, 0.2, tolerance);
        assert_eq!(rescued.status, ComponentQ1Status::Computed);
        assert_eq!(bits(rescued.covariance), bits([0.2, 0.0, 0.4]));
        assert_eq!(rescued.fitted, -0.05);
        assert_eq!(
            leading_covariance(&x, -0.2, tolerance).status,
            ComponentQ1Status::NonpositiveVariance
        );
        // An estimate that stays indefinite with the leave-out value gives way to the bound,
        // which is then raised.
        let x = of([0.1, 0.5, 0.4], [0.3, 0.1, 0.8]);
        let bound = leading_covariance(&x, 0.6, tolerance);
        assert_eq!(bound.status, ComponentQ1Status::Computed);
        assert_eq!(bits(bound.covariance), bits([0.6, 0.1, 0.8]));
        assert_eq!(bound.fitted, 0.3);
        // So does one whose remainder variance is not positive.
        let x = of([0.5, 0.0, -0.1], [0.3, 0.1, 0.8]);
        let bound = leading_covariance(&x, 0.2, tolerance);
        assert_eq!(bits(bound.covariance), bits([0.3, 0.1, 0.8]));
        assert_eq!(bound.fitted, 0.3);
        // With the stayers' outer products in both matrices the movers' part decides. Here the
        // estimate as a whole is positive definite and its movers' part is not: the bound is taken,
        // and the movers' leave-out value enters beside the stayers' square.
        let mut x = of([0.5, 0.3, 0.4], [0.9, 0.3, 1.2]);
        x.stayers = [0.3, 0.3, 0.5];
        let masked = leading_covariance(&x, 0.1, tolerance);
        assert_eq!(bits(masked.covariance), bits(x.bound));
        assert_eq!(masked.fitted, 0.9);
        x.stayers = [0.3, 0.3, 0.2];
        let kept = leading_covariance(&x, 0.1, tolerance);
        assert_eq!(bits(kept.covariance), bits([0.4, 0.3, 0.4]));
        assert_eq!(kept.fitted, 0.5);
        // A leave-out value that is not positive or not a number changes nothing.
        let x = of([0.5, 0.2, 0.4], [0.9, 0.1, 0.8]);
        for unusable in [f64::NAN, 0.0, -0.3] {
            let ignored = leading_covariance(&x, unusable, tolerance);
            assert_eq!(bits(ignored.covariance), bits(x.estimate));
            assert_eq!(ignored.status, ComponentQ1Status::Computed);
        }
    }

    /// The tally holds the columns that the direct solver's own check would refuse and the
    /// model operator certifies, with the largest residual of either kind, and nothing for a
    /// column that both accept. The fixture is the direct solver's: stayers with a power of two
    /// of records put about 2e-7 of rounding into that solver's check of an accurate solution.
    #[test]
    fn tally_holds_the_columns_with_a_deferred_verdict() {
        let x = weak_link(|k| (1_u64 << 27) << (k % 3));
        let weights: Vec<f64> = x.problem.frequency.iter().map(|&v| v as f64).collect();
        let mut plan = FullCmgPlanOptions::production(1, 1e-10, Some(1e-10));
        plan.memory_budget = crate::memory::MemoryBudget::Unspecified;
        plan.maximum_batch_rhs = 2;
        let mut solver = PreparedModelSolver::prepare_generic_jla_direct_fe(
            &x.problem,
            CanonicalModelData {
                workers: x.problem.workers(),
                firms: x.problem.firms(),
                row_worker: &x.problem.row_worker,
                row_firm: &x.problem.row_firm,
                weight: &weights,
                controls: &[],
            },
            ModelRoutingOptions {
                route: ModelSolverRoute::Cmg,
                ..Default::default()
            },
            plan,
            0,
            &mut NeverInterrupt,
        )
        .unwrap();
        solver.configure_full_cmg_capacity(2).unwrap();
        solver.allocate_full_cmg_pools().unwrap();
        // The second column is zero: its solution is zero and no check refuses it.
        let (workers, firms) = (x.problem.workers(), x.problem.firms());
        let mut worker = x.worker_rhs.clone();
        let mut firm = x.firm_rhs.clone();
        worker.resize(2 * workers, 0.0);
        firm.resize(2 * firms, 0.0);
        let mut tally = Deferred::default();
        let solved = tally
            .solve(&solver, &worker, &firm, 2, 2, &mut NeverInterrupt)
            .unwrap();
        let accurate = solved.solution[0].receipt.full_residual;
        let gate = solved.solution[0].receipt.full_residual_tolerance;
        assert_eq!(tally.columns, 1);
        assert!(
            tally.direct > 1.0e-7 && tally.direct < 1.0e-6,
            "{:e}",
            tally.direct
        );
        assert!(accurate > 0.0 && accurate <= 1.0e-12 && gate == 1.0e-9);
        assert_eq!(tally.accurate, accurate);
        assert_eq!(solved.solution[1].receipt.full_residual, 0.0);
        let first = tally;
        tally
            .solve(&solver, &worker, &firm, 2, 2, &mut NeverInterrupt)
            .unwrap();
        assert_eq!(tally.columns, 2);
        assert_eq!(
            (tally.direct, tally.accurate),
            (first.direct, first.accurate)
        );
        // A call without such a column adds nothing.
        tally
            .solve(
                &solver,
                &worker[workers..],
                &firm[firms..],
                1,
                1,
                &mut NeverInterrupt,
            )
            .unwrap();
        assert_eq!(tally.columns, 2);
    }

    /// M_0 x for the unit design of `worker`, `firm` and `mass`: x less its least-squares fit on
    /// the scaled worker and firm dummies, with the last firm's effect set to zero.
    fn two_way_residual(worker: &[usize], firm: &[usize], mass: &[f64], x: &[f64]) -> Vec<f64> {
        let w = worker.iter().max().unwrap() + 1;
        let p = w + firm.iter().max().unwrap();
        let column = |u: usize| [Some(worker[u]), (firm[u] + w < p).then(|| firm[u] + w)];
        let mut a = vec![vec![0.0; p + 1]; p];
        for u in 0..x.len() {
            for i in column(u).into_iter().flatten() {
                for j in column(u).into_iter().flatten() {
                    a[i][j] += mass[u];
                }
                a[i][p] += mass[u].sqrt() * x[u];
            }
        }
        for k in 0..p {
            let pivot = (k..p)
                .max_by(|&i, &j| a[i][k].abs().total_cmp(&a[j][k].abs()))
                .unwrap();
            a.swap(k, pivot);
            for i in (0..p).filter(|&i| i != k) {
                let factor = a[i][k] / a[k][k];
                for j in k..=p {
                    a[i][j] -= factor * a[k][j];
                }
            }
        }
        let beta: Vec<f64> = (0..p).map(|k| a[k][p] / a[k][k]).collect();
        (0..x.len())
            .map(|u| {
                let fit: f64 = column(u).into_iter().flatten().map(|i| beta[i]).sum();
                x[u] - mass[u].sqrt() * fit
            })
            .collect()
    }

    /// The coefficients of the controls without the worker of a contrast with one prediction, and
    /// the choice of its square at them, against the dense reference, which refits the panel
    /// without the worker (`single_contrast.txt`, from `make_panel_fixtures.py`): a sparse panel
    /// with year dummies and a control drawn per record. The worker's own outcomes do not move
    /// either.
    #[test]
    fn a_contrasts_square_is_chosen_at_the_coefficients_without_its_worker() {
        use crate::split_inference::SplitPaths;
        use crate::split_panel::Network;
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/split_panel/single_contrast.txt"
        ))
        .unwrap();
        let mut lines = text.lines();
        let mut row = || -> Vec<f64> {
            let line = lines.next().unwrap();
            line.split(' ').map(|x| x.parse().unwrap()).collect()
        };
        let head: Vec<usize> = row().iter().map(|&x| x as usize).collect();
        let [n, movers, edges, workers, firms, q, count] = head[..] else {
            panic!("header")
        };
        let units: Vec<Vec<f64>> = (0..n).map(|_| row()).collect();
        let worker: Vec<u32> = units.iter().map(|x| x[0] as u32).collect();
        let firm: Vec<u32> = units.iter().map(|x| x[1] as u32).collect();
        let mass: Vec<f64> = units.iter().map(|x| x[2]).collect();
        let mut support = || -> Vec<(u32, f64)> {
            let pairs = row();
            pairs[1..].chunks(2).map(|x| (x[0] as u32, x[1])).collect()
        };
        let rows: Vec<[Vec<(u32, f64)>; 2]> = (0..edges).map(|_| [support(), support()]).collect();
        let units = PanelUnits {
            worker: &worker,
            firm: &firm,
            mass: &mass,
            outcome: &[],
            movers,
            workers,
            firms,
        };
        let network = Network::new(units).unwrap();
        let paths = SplitPaths::from_weighted_rows(rows, network.edges()).unwrap();
        let panel =
            SplitPanel::with_predictions(units, network, paths, PanelOptions::default()).unwrap();
        let single = panel.single_contrasts();
        assert_eq!(single.len(), count);
        let mut control = ControlAdjustment {
            controls: q,
            collapsed: Vec::new(),
            residualized: Vec::new(),
            within: Vec::new(),
            precision: Vec::new(),
        };
        for _ in 0..q {
            control.collapsed.extend(row());
            control.residualized.extend(row());
        }
        control.precision = row();
        let maker_inverse = row();
        let deviations: Vec<Vec<f64>> = (0..count).map(|_| row()).collect();
        let factor = precision_factor(&control.precision, q).unwrap();
        let collapsed = control.collapsed.clone();
        let columns: Vec<&[f64]> = collapsed.chunks(n).collect();
        let (mut own, mut not) = (0, 0);
        for draw in 0..row()[0] as usize {
            let (outcome, residual) = (row(), row());
            control.within = (0..q).flat_map(|_| row()).collect();
            let (expected, choice, value) = (row(), row(), row());
            let of = |control: &ControlAdjustment, residual: &[f64]| {
                let inputs = (residual, maker_inverse.as_slice());
                coefficients_without_workers(&panel, control, &factor, &deviations, inputs).unwrap()
            };
            let moved = of(&control, &residual);
            for (moved, expected) in moved.iter().zip(expected.chunks(q)) {
                for (x, y) in moved.as_ref().unwrap().iter().zip(expected) {
                    assert!((x - y).abs() < 1e-9, "draw {draw}: {x} against {y}");
                }
            }
            let found = panel
                .own_squares(&outcome, &columns, &maker_inverse, &moved)
                .unwrap();
            for ((&e, &want), value) in single.iter().zip(&choice).zip(&value) {
                assert_eq!(found[e].is_some(), want > 0.5, "draw {draw} contrast {e}");
                if let Some(found) = found[e] {
                    let gap = (found - value).abs();
                    assert!(gap < 1e-9, "draw {draw} contrast {e}: {found} {value}");
                    own += 1;
                } else {
                    not += 1;
                }
            }
            // No coefficients without the worker: the leave-out residual.
            let none = vec![None; count];
            let found = panel
                .own_squares(&outcome, &columns, &maker_inverse, &none)
                .unwrap();
            assert!(found.iter().all(Option::is_none));
        }
        assert!(own > 0 && not > 0, "{own} {not}");
        assert!(lines.next().is_none());
    }

    /// Deviations by stored row stand for the records behind it: with frequencies their products
    /// are those of the expanded records.
    #[test]
    fn deviations_within_a_match_count_every_record() {
        let columns = crate::types::InputColumns {
            worker: vec![1, 1, 1, 2, 2, 1, 2],
            firm: vec![1, 1, 1, 1, 1, 2, 2],
            deletion: vec![1, 1, 1, 2, 2, 3, 4],
            outcome: vec![1.0, 2.0, 0.5, 0.0, 3.0, 1.5, 2.5],
            controls: vec![
                vec![1.0, 4.0, -2.0, 0.0, 5.0, 3.0, 1.0],
                vec![0.5, 0.0, 1.0, 2.0, -1.0, 1.0, 2.0],
            ],
            frequency: vec![2, 1, 3, 1, 1, 1, 1],
            target_weight: vec![1.0; 7],
        };
        let problem = crate::problem::CanonicalInput::from_validated(columns.validate().unwrap())
            .unwrap()
            .compress(&[true; 7])
            .unwrap();
        let rows: Vec<usize> = (0..problem.outcome.len())
            .filter(|&r| [1.0, 2.0, 0.5].contains(&problem.outcome[r]))
            .collect();
        assert_eq!(rows.len(), 3);
        let found = match_deviations(&rows, &problem, &problem.controls);
        let records = [(2.0, [1.0, 0.5]), (1.0, [4.0, 0.0]), (3.0, [-2.0, 1.0])];
        let mean = [0, 1].map(|k| records.iter().map(|(n, x)| n * x[k]).sum::<f64>() / 6.0);
        for (i, j) in [(0, 0), (0, 1), (1, 1)] {
            let want: f64 = records
                .iter()
                .map(|(n, x)| n * (x[i] - mean[i]) * (x[j] - mean[j]))
                .sum();
            let got: f64 = found.chunks(2).map(|x| x[i] * x[j]).sum();
            assert!((got - want).abs() < 1e-12, "{i} {j}: {got} {want}");
        }
        assert!(match_deviations(&rows[..1], &problem, &problem.controls).is_empty());
    }

    /// The loads of the fixed-offset and of the joint estimate against the dense reference
    /// (`joint_loads.txt`, from `make_panel_fixtures.py`): the outside review's case of finding 3,
    /// where every unit is one record, and a panel whose year dummies and tenure vary across a
    /// match's records, both with and without centring. The joint loads are those of the joint kernel.
    #[test]
    fn the_loads_with_controls_are_those_of_the_dense_reference() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/split_panel/joint_loads.txt"
        ))
        .unwrap();
        let mut lines = text.lines();
        let mut row = || -> Vec<f64> {
            lines
                .next()
                .unwrap()
                .split_whitespace()
                .map(|x| x.parse().unwrap())
                .collect()
        };
        let cases = row()[0] as usize;
        for case in 0..cases {
            let head = row();
            let (n, q, centered) = (head[0] as usize, head[1] as usize, head[2] == 1.0);
            let mass = row();
            let worker: Vec<usize> = row().iter().map(|&x| x as usize).collect();
            let firm: Vec<usize> = row().iter().map(|&x| x as usize).collect();
            let mut control = ControlAdjustment {
                controls: q,
                collapsed: Vec::new(),
                residualized: Vec::new(),
                within: Vec::new(),
                precision: Vec::new(),
            };
            let mut left_within = Vec::new();
            for _ in 0..q {
                control.collapsed.extend(row());
                control.residualized.extend(row());
                control.within.extend(row());
                left_within.extend(row());
            }
            control.precision = row();
            let left_out = LeftOut {
                sum: row(),
                within: left_within,
                deviations: vec![0.0; n],
                varies: vec![false; n],
                single: Vec::new(),
                share: 0.0,
                joint: None,
            };
            let (outcome, joint_outcome, residual) = (row(), row(), row());
            let mut influence: [Vec<f64>; PRIMITIVE_TARGETS] = core::array::from_fn(|_| Vec::new());
            let mut ratio = influence.clone();
            let mut joint_ratio = influence.clone();
            for t in 0..PRIMITIVE_TARGETS {
                (influence[t], ratio[t], joint_ratio[t]) = (row(), row(), row());
            }
            // The units within which a control varies: their joint correction is a matrix, given by its
            // actions, and they have no ratio.
            let (mut leverage, mut maker_inverse) = (vec![f64::NAN; n], vec![f64::NAN; n]);
            let (mut varying, mut start) = (Vec::new(), vec![0]);
            let mut columns = vec![Vec::new(); q];
            let (mut net, mut vector, mut sum) = (Vec::new(), Vec::new(), Vec::new());
            for _ in 0..row()[0] as usize {
                let head = row();
                let unit = head[0] as usize;
                varying.push(unit as u32);
                (leverage[unit], maker_inverse[unit]) = (head[2], head[3]);
                for ratio in &mut joint_ratio {
                    ratio[unit] = 0.0;
                }
                for _ in 0..head[1] as usize {
                    let x = row();
                    for (column, x) in columns.iter_mut().zip(&x) {
                        column.push(*x);
                    }
                    let x = &x[q..];
                    net.push(x[1]);
                    vector.push([x[0], x[2], 1.0]);
                    let of = |t: usize, v: usize| x[3 + 3 * t + v];
                    sum.push(core::array::from_fn(|t| core::array::from_fn(|v| of(t, v))));
                }
                start.push(net.len());
            }
            assert_eq!(varying.is_empty(), case < 2);
            let blocks = (!varying.is_empty()).then(|| {
                BlockActions::with_actions(varying, start, vector, sum)
                    .finish(&BlockInputs {
                        controls: &columns,
                        control: &control,
                        leverage: &leverage,
                        maker_inverse: &maker_inverse,
                        net: &net,
                    })
                    .unwrap()
            });
            let all = with_sum(&influence);
            let fit = JointFit {
                outcome: joint_outcome,
                diagonal: joint_ratio.clone(),
                maker_inverse: vec![1.0; n],
                ratio: joint_ratio,
                blocks,
            };
            let parts = joint_parts(
                &fit,
                &ratio,
                (&outcome, &residual),
                centered.then_some(Some(mass.as_slice())),
                &mut crate::interrupt::NeverInterrupt,
            )
            .unwrap();
            let solved = parts
                .solve
                .each_ref()
                .map(|s| two_way_residual(&worker, &firm, &mass, s));
            let shift = joint_shift(&control, &parts, fit.blocks.as_ref(), &solved).unwrap();
            for joint in [None, Some(&shift)] {
                let residuals = left_out.residuals();
                let loads = control_loads(&control, residuals, slices(&all), joint).unwrap();
                for t in 0..TARGETS {
                    for (name, found) in [
                        ("unit", &loads.unit[t]),
                        ("within", &loads.within[t]),
                        ("bound", &loads.bound[t]),
                    ] {
                        let expected = row();
                        let scale = expected.iter().fold(1e-300, |a: f64, x| a.max(x.abs()));
                        let gap = found
                            .iter()
                            .zip(&expected)
                            .fold(0.0, |a: f64, (x, y)| a.max((x - y).abs()));
                        assert!(
                            gap <= 1e-8 * scale,
                            "case {case}, joint {}, target {t}, {name}: {gap:e} of {scale:e}",
                            joint.is_some()
                        );
                    }
                }
            }
        }
        assert!(lines.next().is_none());
    }
}
