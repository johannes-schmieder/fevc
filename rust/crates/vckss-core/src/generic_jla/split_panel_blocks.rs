// SPDX-License-Identifier: MIT

//! The correction of the joint estimate on the matches within which a control varies.
//!
//! The point estimate with the controls fitted jointly is the plug-in less the sum over the units g
//! of z_g' B_gg T_g e_g, with z the outcome of the correction and e the joint residuals, record by
//! record and scaled by the root of the record's frequency. B_gg is the mean over the target
//! probes of the products of the two predictions of a probe on the unit's records, and T_g the
//! inverse of the unit's residual maker with the terms for the finite number of leverage probes,
//!     T_g = W + k (W c)(W c)',   W = M_gg^-1,   M_gg = I - h c c' - X_g (Z'M_0 Z)^-1 X_g',
//! with c the unit vector along the records' roots, h the projected two-way leverage, X_g the
//! unit's rows of M_0 Z, and k such that c'T_g c is the point estimate's own leave-out factor.
//!
//! The derivative of this sum with respect to the outcomes is B_gg T_g e_g and M_J T_g B_gg z_g. Where no control varies
//! within a unit, B_gg is a multiple of c c' and one ratio per unit gives both. Where one does,
//! they are vectors over the records. The target probes accumulate B_gg T_g e_g and B_gg z_g with
//! the point estimate's own predictions, and T_g is applied afterwards: no solve is added.

use rayon::prelude::*;

use super::split_panel_attachment::precision_factor;
use super::split_panel_stayers::solve_complement;
use super::*;
use crate::residual_noise::ControlAdjustment;

/// B_gg is applied to the leave-out residuals, the outcome of the correction and the roots.
const VECTORS: usize = 3;

/// The smallest pivot of a unit's residual maker. The point estimate has refused a panel with a
/// smaller eigenvalue than its own tolerance, so a smaller pivot is a failure of the pass.
const PIVOT: f64 = 1.0e-12;

/// Whether a control takes more than one value on these stored rows of a unit.
pub(super) fn varies_within(controls: &[Vec<f64>], rows: &[usize]) -> bool {
    controls
        .iter()
        .any(|x| rows.iter().any(|&r| x[r] != x[rows[0]]))
}

struct Record {
    row: usize,
    root: f64,
    /// Leave-out residual and outcome of the correction, times the root, and the root.
    vector: [f64; VECTORS],
}

/// The units within which a control varies, their records, and the sums over the target probes.
pub(super) struct BlockActions {
    unit: Vec<u32>,
    /// First record of every block, and their number.
    start: Vec<usize>,
    record: Vec<Record>,
    probes: usize,
    /// The sums are those of the exact blocks.
    exact: bool,
    /// B_gg times the vectors, by record, primitive target and vector.
    sum: Vec<[[f64; VECTORS]; PRIMITIVE_TARGETS]>,
}

/// The joint fit beside the sums: the controls by stored row, their unit parts and precision, the
/// projected two-way leverages and the leave-out factors c'T_g c by unit, and the outcome net of the
/// fitted controls by stored row.
pub(super) struct BlockInputs<'a> {
    pub(super) controls: &'a [Vec<f64>],
    pub(super) control: &'a ControlAdjustment,
    pub(super) leverage: &'a [f64],
    pub(super) maker_inverse: &'a [f64],
    pub(super) net: &'a [f64],
}

/// What the blocks add to the loads and to the kernel of the joint estimate.
pub(super) struct BlockParts {
    pub(super) block: Vec<BlockPart>,
    /// By primitive target: the products over the records of the within-unit part of T_g B_gg z_g
    /// with the controls.
    pub(super) score: [Vec<f64>; PRIMITIVE_TARGETS],
    /// By primitive target: the sum over the blocks of 1_g'B_gg T_g X_g.
    pub(super) level: [Vec<f64>; PRIMITIVE_TARGETS],
}

/// By primitive target, for one unit.
pub(super) struct BlockPart {
    pub(super) unit: usize,
    /// Its projected two-way leverage, one number for all targets.
    pub(super) leverage: f64,
    /// c'B_gg T_g e_g and c'T_g B_gg z_g.
    pub(super) residual: [f64; PRIMITIVE_TARGETS],
    pub(super) outcome: [f64; PRIMITIVE_TARGETS],
    /// The rest of the two vectors is orthogonal to c. Minus half of their sum is the within-unit part
    /// of the loads: its products with the outcome net of the fitted controls and with the
    /// leave-out residuals.
    pub(super) within: [f64; PRIMITIVE_TARGETS],
    pub(super) bound: [f64; PRIMITIVE_TARGETS],
    /// c'T_g B_gg 1_g, and the product of the rest of T_g B_gg 1_g with the leave-out residuals.
    pub(super) ones: [f64; PRIMITIVE_TARGETS],
    pub(super) ones_bound: [f64; PRIMITIVE_TARGETS],
    /// 1_g'B_gg T_g X_g by primitive target and control where the blocks are exact (`fill`): the unit's part of
    /// `BlockParts::level`, for the entries of the kernel. Empty with projections, which do not form them.
    pub(super) level: [Vec<f64>; PRIMITIVE_TARGETS],
}

impl BlockActions {
    /// The blocks of the units of `plan`, or none when no control varies within a unit.
    /// `outcome` is the outcome of the correction and `left_out` the leave-out residuals, already
    /// times the root of the frequency, both of the joint fit and by stored row.
    pub(super) fn new(
        problem: &CompressedProblem,
        plan: &MatchPlan,
        controls: &[Vec<f64>],
        outcome: &[f64],
        left_out: &[f64],
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<Option<Self>> {
        let mut unit = Vec::new();
        let mut start = vec![0];
        for (u, rows) in plan.rows.iter().enumerate() {
            checkpoint_chunk(interrupt, u, "split_panel_blocks")?;
            if varies_within(controls, rows) {
                unit.push(u as u32);
                start.push(start[start.len() - 1] + rows.len());
            }
        }
        if unit.is_empty() {
            return Ok(None);
        }
        let count = start[start.len() - 1];
        let mut record = Vec::new();
        reserve_exact(&mut record, count, "records of the joint correction")?;
        for &u in &unit {
            for &row in &plan.rows[u as usize] {
                let root = (problem.frequency[row] as f64).sqrt();
                record.push(Record {
                    row,
                    root,
                    vector: [left_out[row], root * outcome[row], root],
                });
            }
        }
        let mut sum = Vec::new();
        reserve_exact(&mut sum, count, "block actions of the joint correction")?;
        sum.resize(count, [[0.0; VECTORS]; PRIMITIVE_TARGETS]);
        Ok(Some(Self {
            unit,
            start,
            record,
            probes: 0,
            exact: false,
            sum,
        }))
    }

    /// Blocks whose records are the stored rows in their order, with the actions of B_gg given.
    #[cfg(test)]
    pub(super) fn with_actions(
        unit: Vec<u32>,
        start: Vec<usize>,
        vector: Vec<[f64; VECTORS]>,
        sum: Vec<[[f64; VECTORS]; PRIMITIVE_TARGETS]>,
    ) -> Self {
        let record = vector.into_iter().enumerate().map(|(row, vector)| Record {
            row,
            root: 1.0,
            vector,
        });
        Self {
            unit,
            start,
            record: record.collect(),
            probes: 1,
            exact: true,
            sum,
        }
    }

    /// Adds the target probes of one batch: `solved` holds the worker and the firm solve of every
    /// probe. Every record adds its probes in their order, so the sums do not depend on the width
    /// of the batches or on the number of threads.
    pub(super) fn record(
        &mut self,
        solver: &PreparedModelSolver<'_>,
        solved: &[ModelSolve],
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<()> {
        let probes = solved.len() / 2;
        self.probes += probes;
        let jobs = solver.owned_batch_workers()?.min(probes).max(1);
        let share = self.record.len().div_ceil(jobs).max(1);
        // Stretches of whole blocks of about equal numbers of records.
        let mut stretches = Vec::with_capacity(jobs);
        let mut rest = self.sum.as_mut_slice();
        let mut first = 0;
        while first < self.unit.len() {
            let from = self.start[first];
            let end = self
                .start
                .partition_point(|&x| x < from + share)
                .clamp(first + 1, self.unit.len());
            let (own, other) = std::mem::take(&mut rest).split_at_mut(self.start[end] - from);
            stretches.push((first..end, own));
            (rest, first) = (other, end);
        }
        let (start, records) = (&self.start, &self.record);
        solver.statistical_work(
            stretches.into_iter(),
            "split_panel_blocks",
            |_, (blocks, sums), interrupt| {
                let from = start[blocks.start];
                let mut prediction: Vec<[f64; 2]> = Vec::new();
                for (k, block) in blocks.enumerate() {
                    checkpoint_chunk(interrupt, k, "split_panel_blocks")?;
                    let range = start[block]..start[block + 1];
                    let own = &records[range.clone()];
                    let sums = &mut sums[range.start - from..range.end - from];
                    for pair in solved.chunks_exact(2) {
                        prediction.clear();
                        let mut inner = [[0.0; VECTORS]; 2];
                        for record in own {
                            let mut p = [0.0; 2];
                            for (side, solution) in pair.iter().enumerate() {
                                let x = &solution.coefficients;
                                p[side] = record.root
                                    * solver.operator().prediction_at(
                                        &x.worker, &x.firm, &x.control, record.row,
                                    )?;
                                for (inner, x) in inner[side].iter_mut().zip(&record.vector) {
                                    *inner += p[side] * x;
                                }
                            }
                            prediction.push(p);
                        }
                        for (sum, [w, f]) in sums.iter_mut().zip(&prediction) {
                            for v in 0..VECTORS {
                                sum[0][v] += w * inner[0][v];
                                sum[1][v] += f * inner[1][v];
                                sum[2][v] += 0.5 * (w * inner[1][v] + f * inner[0][v]);
                            }
                        }
                    }
                }
                Ok(())
            },
            interrupt,
        )
    }

    /// The actions of the exact blocks in place of those that the target probes add up to: `between`
    /// gives the entries of B of the primitive targets for two stored rows.
    pub(super) fn fill(
        &mut self,
        between: impl Fn(usize, usize) -> [f64; PRIMITIVE_TARGETS] + Sync,
    ) {
        (self.probes, self.exact) = (1, true);
        for block in 0..self.unit.len() {
            let range = self.start[block]..self.start[block + 1];
            for i in range.clone() {
                let mut sum = [[0.0; VECTORS]; PRIMITIVE_TARGETS];
                for other in &self.record[range.clone()] {
                    let entry = between(self.record[i].row, other.row);
                    for (sum, entry) in sum.iter_mut().zip(entry) {
                        for (sum, x) in sum.iter_mut().zip(&other.vector) {
                            *sum += self.record[i].root * other.root * entry * x;
                        }
                    }
                }
                self.sum[i] = sum;
            }
        }
    }

    /// Applies T_g and splits the actions into the part along the unit sum and the rest, on the
    /// threads of the caller's pool.
    pub(super) fn finish(&self, inputs: &BlockInputs<'_>) -> Result<BlockParts> {
        let q = inputs.control.controls;
        if self.probes == 0 || inputs.controls.len() != q {
            return Err(BackendError::invariant(
                "split_panel_blocks",
                "the joint correction of the split pass is incomplete",
            ));
        }
        let factor = precision_factor(&inputs.control.precision, q)?;
        // Sums over stretches of fixed length, added in their order.
        const STRETCH: usize = 1_024;
        type Sums = [Vec<f64>; PRIMITIVE_TARGETS];
        let empty = || -> Sums { core::array::from_fn(|_| vec![0.0; q]) };
        let found: Vec<Option<(Vec<BlockPart>, Sums, Sums)>> =
            (0..self.unit.len().div_ceil(STRETCH))
                .into_par_iter()
                .map(|k| {
                    let blocks = k * STRETCH..((k + 1) * STRETCH).min(self.unit.len());
                    let (mut score, mut level) = (empty(), empty());
                    let parts = blocks
                        .map(|b| self.part(b, inputs, &factor, &mut score, &mut level))
                        .collect::<Option<Vec<_>>>()?;
                    Some((parts, score, level))
                })
                .collect();
        let mut out = BlockParts {
            block: Vec::with_capacity(self.unit.len()),
            score: empty(),
            level: empty(),
        };
        for found in found {
            let Some((parts, score, level)) = found else {
                return Err(BackendError::new(
                    ErrorCode::BlockInverseFailed,
                    "split_panel_blocks",
                    "a match's residual maker is singular in the split pass",
                ));
            };
            out.block.extend(parts);
            for (sum, add) in [(&mut out.score, &score), (&mut out.level, &level)] {
                for (sum, add) in sum.iter_mut().flatten().zip(add.iter().flatten()) {
                    *sum += add;
                }
            }
        }
        let finite = |x: &BlockPart| {
            let loads = [&x.residual, &x.outcome, &x.within, &x.bound];
            let ones = [&x.ones, &x.ones_bound];
            loads
                .into_iter()
                .chain(ones)
                .flatten()
                .all(|x| x.is_finite())
        };
        let sums = out.score.iter().chain(&out.level).flatten();
        if !out.block.iter().all(finite) || sums.into_iter().any(|x| !x.is_finite()) {
            return Err(nonfinite("the joint correction of a match is nonfinite"));
        }
        Ok(out)
    }

    /// One unit; `factor` is L with L L' the inverse of Z'M_0 Z. None where its residual maker is
    /// singular.
    fn part(
        &self,
        block: usize,
        inputs: &BlockInputs<'_>,
        factor: &[f64],
        score: &mut [Vec<f64>; PRIMITIVE_TARGETS],
        level: &mut [Vec<f64>; PRIMITIVE_TARGETS],
    ) -> Option<BlockPart> {
        let (q, unit) = (inputs.control.controls, self.unit[block] as usize);
        let range = self.start[block]..self.start[block + 1];
        let (records, sums) = (&self.record[range.clone()], &self.sum[range]);
        let n = records.len();
        let roots: Vec<(usize, f64)> = records.iter().map(|x| (x.row, x.root)).collect();
        let leverage = inputs.leverage[unit];
        let controls = (inputs.controls, inputs.control, factor);
        let factors = (leverage, inputs.maker_inverse[unit]);
        let geometry = UnitGeometry::new(&roots, unit, controls, factors)?;
        let (common, within, rows) = (&geometry.common, &geometry.within, &geometry.rows);
        // M_gg^-1 on B_gg z_g and B_gg 1_g of every target, by column.
        let column = |t: usize, v: usize| sums.iter().map(move |x| x[t][v] / self.probes as f64);
        let mut images = Vec::with_capacity(2 * PRIMITIVE_TARGETS * n);
        for t in 0..PRIMITIVE_TARGETS {
            images.extend(column(t, 1));
            images.extend(column(t, 2));
        }
        apply_inverse(&geometry.low, q + 1, n, &mut images)?;
        let mut out = BlockPart {
            unit,
            leverage,
            residual: [0.0; PRIMITIVE_TARGETS],
            outcome: [0.0; PRIMITIVE_TARGETS],
            within: [0.0; PRIMITIVE_TARGETS],
            bound: [0.0; PRIMITIVE_TARGETS],
            ones: [0.0; PRIMITIVE_TARGETS],
            ones_bound: [0.0; PRIMITIVE_TARGETS],
            level: core::array::from_fn(|_| if self.exact { vec![0.0; q] } else { Vec::new() }),
        };
        for t in 0..PRIMITIVE_TARGETS {
            // T_g on the two images: c'M_gg^-1 x is the common part of M_gg^-1 x.
            let [outcome, ones] = [0, 1].map(|v| -> Vec<f64> {
                let image = &images[(2 * t + v) * n..(2 * t + v + 1) * n];
                let shift = geometry.extra * dot(common, image);
                let terms = image.iter().zip(&geometry.inverse_common);
                terms.map(|(x, w)| x + shift * w).collect()
            });
            let residual: Vec<f64> = column(t, 0).collect();
            out.residual[t] = dot(common, &residual);
            out.outcome[t] = dot(common, &outcome);
            out.ones[t] = dot(common, &ones);
            for i in 0..n {
                out.ones_bound[t] += (ones[i] - common[i] * out.ones[t]) * records[i].vector[0];
                let rest = outcome[i] - common[i] * out.outcome[t];
                let load = -0.5 * (residual[i] - common[i] * out.residual[t] + rest);
                out.within[t] += load * records[i].root * inputs.net[records[i].row];
                out.bound[t] += load * records[i].vector[0];
                for k in 0..q {
                    score[t][k] += rest * within[i * q + k];
                    level[t][k] += ones[i] * rows[i * q + k];
                }
                for (own, x) in out.level[t].iter_mut().zip(&rows[i * q..]) {
                    *own += ones[i] * x;
                }
            }
        }
        Some(out)
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// The records of a unit within which a control varies, and T_g on them.
pub(super) struct UnitGeometry {
    /// The unit vector c along the records' roots.
    common: Vec<f64>,
    /// The records' controls less their mean, D, and with the unit's part of M_0 Z the rows of M_0 Z:
    /// the two-way fit is the same for all records of a unit.
    within: Vec<f64>,
    rows: Vec<f64>,
    /// F with M_gg = I - F F': the root of the leverage times c, and the rows of M_0 Z times L.
    low: Vec<f64>,
    /// M_gg^-1 c, and the k of T_g.
    inverse_common: Vec<f64>,
    extra: f64,
}

impl UnitGeometry {
    /// `records` holds the stored row and the root of the frequency of every record, `factor` is L with
    /// L L' the inverse of Z'M_0 Z, and the last argument the unit's projected two-way leverage and its
    /// leave-out factor c'T_g c. None where the residual maker is singular.
    pub(super) fn new(
        records: &[(usize, f64)],
        unit: usize,
        (controls, control, factor): (&[Vec<f64>], &ControlAdjustment, &[f64]),
        (leverage, effective): (f64, f64),
    ) -> Option<Self> {
        let (q, n) = (control.controls, records.len());
        let units = control.residualized.len() / q;
        let mass: f64 = records.iter().map(|x| x.1 * x.1).sum();
        let common: Vec<f64> = records.iter().map(|x| x.1 / mass.sqrt()).collect();
        let mut within = vec![0.0; n * q];
        let mut rows = vec![0.0; n * q];
        for (k, x) in controls.iter().enumerate() {
            let sum: f64 = records.iter().map(|&(r, root)| root * root * x[r]).sum();
            let own = control.residualized[k * units + unit];
            for (i, &(r, root)) in records.iter().enumerate() {
                within[i * q + k] = root * (x[r] - sum / mass);
                rows[i * q + k] = common[i] * own + within[i * q + k];
            }
        }
        let width = q + 1;
        let mut low = vec![0.0; n * width];
        for i in 0..n {
            low[i * width] = leverage.max(0.0).sqrt() * common[i];
            for j in 0..q {
                low[i * width + 1 + j] = (j..q).map(|k| rows[i * q + k] * factor[k * q + j]).sum();
            }
        }
        let mut inverse_common = common.clone();
        apply_inverse(&low, width, n, &mut inverse_common)?;
        let own = dot(&common, &inverse_common);
        let extra = (effective - own) / (own * own);
        Some(Self {
            common,
            within,
            rows,
            low,
            inverse_common,
            extra,
        })
    }

    /// D'D x.
    pub(super) fn square_times(&self, x: &[f64]) -> Vec<f64> {
        let mut out = vec![0.0; x.len()];
        for row in self.within.chunks(x.len()) {
            let value = dot(row, x);
            for (out, z) in out.iter_mut().zip(row) {
                *out += value * z;
            }
        }
        out
    }

    /// T_g (c level + D rest) as such a sum. With y = M_gg^-1 x, y = x + F F'y, whose part in D is that
    /// of x plus L times the entries of F'y that belong to the controls. None where the residual maker
    /// is singular.
    pub(super) fn image(
        &self,
        level: f64,
        rest: &[f64],
        factor: &[f64],
    ) -> Option<(f64, Vec<f64>)> {
        let (q, n) = (rest.len(), self.common.len());
        let mut y: Vec<f64> = (0..n)
            .map(|i| level * self.common[i] + dot(&self.within[i * q..(i + 1) * q], rest))
            .collect();
        apply_inverse(&self.low, q + 1, n, &mut y)?;
        // T_g x = M_gg^-1 (x + k (c'M_gg^-1 x) c).
        let shift = self.extra * dot(&self.common, &y);
        for (y, w) in y.iter_mut().zip(&self.inverse_common) {
            *y += shift * w;
        }
        let mut product = vec![0.0; q];
        for (y, row) in y.iter().zip(self.low.chunks(q + 1)) {
            for (product, f) in product.iter_mut().zip(&row[1..]) {
                *product += y * f;
            }
        }
        let rest = rest
            .iter()
            .enumerate()
            .map(|(k, x)| x + dot(&factor[k * q..k * q + k + 1], &product))
            .collect();
        Some((dot(&self.common, &y), rest))
    }
}

/// (I - F F')^-1 on the columns of `x`, for the n rows F of length `width`; none where a pivot is
/// not positive.
fn apply_inverse(rows: &[f64], width: usize, n: usize, x: &mut [f64]) -> Option<()> {
    if n <= width {
        return solve_complement(rows, width, PIVOT, x).then_some(());
    }
    // I + F (I - F'F)^-1 F'.
    let transposed: Vec<f64> = (0..width)
        .flat_map(|j| (0..n).map(move |i| rows[i * width + j]))
        .collect();
    let mut inner: Vec<f64> = x
        .chunks(n)
        .flat_map(|x| {
            transposed
                .chunks(n)
                .map(move |f| f.iter().zip(x).map(|(f, x)| f * x).sum())
        })
        .collect();
    if !solve_complement(&transposed, n, PIVOT, &mut inner) {
        return None;
    }
    for (x, inner) in x.chunks_mut(n).zip(inner.chunks(width)) {
        for (x, row) in x.iter_mut().zip(rows.chunks(width)) {
            *x += row.iter().zip(inner).map(|(a, b)| a * b).sum::<f64>();
        }
    }
    Some(())
}
