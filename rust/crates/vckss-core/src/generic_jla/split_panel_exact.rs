// SPDX-License-Identifier: MIT

//! Exact geometry for the split-sample pass on a small panel.
//!
//! The pass needs the leverages P_uu of the units, the diagonal entries of the targets' matrices B,
//! and the entries of both for pairs of units. On a small panel all of them follow from two dense
//! matrices over the worker and firm effects, S = (X'X)^-1 with the last firm's effect at zero and
//! H = S A S for every target A: with x_u the row of unit u, P_uv = x_u'S x_v and B_uv = x_u'H x_v,
//! four numbers each. With the controls Z fitted jointly the row of a record is x_r - R w_r in place
//! of x_r, with w_r its controls net of the worker and firm effects in a basis in which they
//! are orthonormal over the records and R = X'Z in that basis.
//!
//! Nothing here is random. The point estimate keeps its own projections, and the pass describes the
//! estimate with the exact ratios.

use rayon::prelude::*;

use super::*;

/// The largest entry of S L - I for the firms' matrix L above which the pass keeps the projections.
const RESIDUAL_LIMIT: f64 = 1.0e-9;

/// Units above which the sums over all pairs of units take longer than the projections.
const UNITS: usize = 10_000;

/// At most `exact_limit` coefficients, the rule of the exact point estimate, and a limit on the units,
/// of which one worker can have many.
pub(super) fn applies(problem: &CompressedProblem, prepared: &ComponentExecution<'_>) -> bool {
    let coefficients = problem.workers() + problem.firms() - 1 + problem.controls.len();
    coefficients <= prepared.exact_limit && prepared.unit_count(problem) <= UNITS
}

/// Bytes of `Exact` and of what the engine keeps of its `Geometry`.
pub(super) fn bytes(problem: &CompressedProblem) -> Result<u64> {
    let size = (problem.workers() + problem.firms()) as u64;
    let q = problem.controls.len() as u64;
    checked_sum(&[
        // Four matrices, and at most three more while they are formed.
        checked_product(&[size, size, 8, 7], "exact split-sample matrices")?,
        checked_product(
            &[problem.outcome.len() as u64, q + 24, 8],
            "exact split-sample rows",
        )?,
        checked_product(&[q, size, 5, 8], "exact split-sample controls")?,
    ])
}

/// A square matrix by row.
struct Matrix {
    size: usize,
    value: Vec<f64>,
}

impl Matrix {
    /// The matrix with the entries `of(i, j)`, on the caller's pool.
    fn from(size: usize, of: impl Fn(usize, usize) -> f64 + Sync) -> Self {
        let mut value = vec![0.0; size * size];
        value
            .par_chunks_mut(size.max(1))
            .enumerate()
            .for_each(|(i, row)| {
                for (j, value) in row.iter_mut().enumerate() {
                    *value = of(i, j);
                }
            });
        Self { size, value }
    }

    fn row(&self, i: usize) -> &[f64] {
        &self.value[i * self.size..(i + 1) * self.size]
    }

    /// x'Mz for the rows of two cells, each a worker and a firm effect.
    fn between(&self, x: [usize; 2], z: [usize; 2]) -> f64 {
        let (a, b) = (self.row(x[0]), self.row(x[1]));
        (a[z[0]] + a[z[1]]) + (b[z[0]] + b[z[1]])
    }
}

/// Sum of the products in a fixed order, eight at a time.
pub(super) fn inner(a: &[f64], b: &[f64]) -> f64 {
    let mut lanes = [0.0; 8];
    let (x, y) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f64 = x
        .remainder()
        .iter()
        .zip(y.remainder())
        .map(|(a, b)| a * b)
        .sum();
    for (x, y) in x.zip(y) {
        for k in 0..8 {
            lanes[k] += x[k] * y[k];
        }
    }
    lanes.iter().sum::<f64>() + rest
}

/// Inverse of a symmetric positive definite matrix by its Cholesky factor, and the largest entry of
/// its product with the matrix less the identity. None where a pivot is not positive.
fn inverse(matrix: &Matrix) -> Option<(Matrix, f64)> {
    let n = matrix.size;
    let mut factor = matrix.value.clone();
    for k in 0..n {
        let (done, rest) = factor.split_at_mut((k + 1) * n);
        let pivot = &mut done[k * n..];
        let root = (pivot[k] - inner(&pivot[..k], &pivot[..k])).sqrt();
        if !root.is_finite() || root <= 0.0 {
            return None;
        }
        pivot[k] = root;
        let pivot = &*pivot;
        rest.par_chunks_mut(n).with_min_len(32).for_each(|row| {
            row[k] = (row[k] - inner(&row[..k], &pivot[..k])) / root;
        });
    }
    // Row j holds column j of the inverse of the factor, zero before entry j.
    let columns = {
        let mut value = vec![0.0; n * n];
        value
            .par_chunks_mut(n.max(1))
            .enumerate()
            .for_each(|(j, x)| {
                x[j] = 1.0 / factor[j * n + j];
                for i in j + 1..n {
                    x[i] = -inner(&factor[i * n + j..i * n + i], &x[j..i]) / factor[i * n + i];
                }
            });
        Matrix { size: n, value }
    };
    drop(factor);
    let out = Matrix::from(n, |i, j| {
        let from = i.max(j);
        inner(&columns.row(i)[from..], &columns.row(j)[from..])
    });
    let gap =
        |i: usize, j: usize| (inner(out.row(i), matrix.row(j)) - f64::from(u8::from(i == j))).abs();
    let residual = (0..n)
        .into_par_iter()
        .map(|i| (0..n).map(|j| gap(i, j)).fold(0.0, f64::max))
        .reduce(|| 0.0, f64::max);
    Some((out, residual))
}

pub(super) struct Exact {
    workers: usize,
    inverse: Matrix,
    target: [Matrix; PRIMITIVE_TARGETS],
    controls: Option<Controls>,
}

struct Controls {
    count: usize,
    /// w_r by stored row.
    row: Vec<f64>,
    /// R'H by control and effect, and R'H R.
    cross: [Vec<f64>; PRIMITIVE_TARGETS],
    square: [Vec<f64>; PRIMITIVE_TARGETS],
}

/// The exact geometry of one estimate, joint or two-way.
pub(super) struct Geometry {
    /// Leave-out residuals by stored row, scaled as the point estimate's.
    pub(super) deleted: Vec<f64>,
    /// Leverages and leave-out factors, by unit or by stored row.
    pub(super) leverage: Vec<f64>,
    pub(super) maker_inverse: Vec<f64>,
    /// Target diagonals by stored row.
    pub(super) diagonal: [Vec<f64>; PRIMITIVE_TARGETS],
    /// The bias correction of the components with this geometry.
    pub(super) correction: VarianceComponents,
}

/// The matches of one worker: firm, records and target mass.
type Matches = Vec<(usize, f64, f64)>;

impl Exact {
    /// None where the network's matrix cannot be inverted to working precision; the pass then
    /// keeps the projections. `geometry` holds the residualized controls.
    pub(super) fn new(
        problem: &CompressedProblem,
        columns: &[Vec<f64>],
        geometry: &ControlGeometry,
    ) -> Option<Self> {
        let (workers, firms) = (problem.workers(), problem.firms());
        let (size, last) = (workers + firms, firms - 1);
        let mut by_cell = vec![[0.0_f64; 2]; problem.cells()];
        for (row, &cell) in problem.row_cell.iter().enumerate() {
            by_cell[cell as usize][0] += problem.frequency[row] as f64;
            by_cell[cell as usize][1] += problem.target_weight[row];
        }
        let mut matches: Vec<Matches> = vec![Vec::new(); workers];
        for (cell, [records, target]) in by_cell.into_iter().enumerate() {
            let found = (problem.cell_firm[cell] as usize, records, target);
            matches[problem.cell_worker[cell] as usize].push(found);
        }
        let own: Vec<f64> = matches
            .iter()
            .map(|x| x.iter().map(|x| x.1).sum())
            .collect();
        // The firms' matrix net of the worker effects, without the last firm.
        let mut reduced = Matrix {
            size: last,
            value: vec![0.0; last * last],
        };
        for (matches, own) in matches.iter().zip(&own) {
            for &(j, n, _) in matches.iter().filter(|x| x.0 < last) {
                reduced.value[j * last + j] += n;
                for &(k, m, _) in matches.iter().filter(|x| x.0 < last) {
                    reduced.value[j * last + k] -= n * m / own;
                }
            }
        }
        let (firm, residual) = inverse(&reduced)?;
        drop(reduced);
        if residual.is_nan() || residual > RESIDUAL_LIMIT {
            return None;
        }
        let of_firms = |j: usize, k: usize| {
            if j < last && k < last {
                firm.value[j * last + k]
            } else {
                0.0
            }
        };
        // Entry of a worker and a firm, and with these the one of two workers.
        let mixed: Vec<f64> = (0..workers * firms)
            .into_par_iter()
            .map(|at| {
                let (w, k) = (at / firms, at % firms);
                let sum: f64 = matches[w].iter().map(|x| x.1 * of_firms(x.0, k)).sum();
                -sum / own[w]
            })
            .collect();
        let inverse = Matrix::from(size, |a, b| match (a < workers, b < workers) {
            (false, false) => of_firms(a - workers, b - workers),
            (true, false) => mixed[a * firms + b - workers],
            (false, true) => mixed[b * firms + a - workers],
            (true, true) => {
                // The same sum for either order, so that the matrix is symmetric to the bit.
                let (v, w) = (a.min(b), a.max(b));
                let sum: f64 = matches[v]
                    .iter()
                    .map(|x| x.1 * mixed[w * firms + x.0])
                    .sum();
                (f64::from(u8::from(v == w)) - sum) / own[v]
            }
        });
        drop((mixed, firm));
        let mut out = Self {
            workers,
            target: Self::targets(&matches, problem.target_total, &inverse),
            inverse,
            controls: None,
        };
        if !columns.is_empty() {
            out.controls = Some(out.controls(problem, columns, geometry));
        }
        Some(out)
    }

    /// S A S for the worker variance, the firm variance and the covariance, weighted by the target
    /// mass and net of the means.
    fn targets(matches: &[Matches], total: f64, inverse: &Matrix) -> [Matrix; PRIMITIVE_TARGETS] {
        let (size, workers) = (inverse.size, matches.len());
        let firms = size - workers;
        // Shares of the target mass of every worker and firm.
        let mut share = vec![0.0; size];
        for (w, matches) in matches.iter().enumerate() {
            for &(j, _, mass) in matches {
                share[w] += mass / total;
                share[workers + j] += mass / total;
            }
        }
        let sides = [0..workers, workers..size];
        let mean = sides.clone().map(|side| -> Vec<f64> {
            (0..size)
                .map(|i| inner(&inverse.row(i)[side.clone()], &share[side.clone()]))
                .collect()
        });
        let scaled = Matrix::from(size, |i, j| inverse.value[i * size + j] * share[j]);
        // Entries by the smaller index first, so that the matrices are symmetric to the bit.
        let [worker, firm] = [0, 1].map(|s| {
            let side = sides[s].clone();
            Matrix::from(size, |i, j| {
                let (i, j) = (i.min(j), i.max(j));
                inner(&scaled.row(i)[side.clone()], &inverse.row(j)[side.clone()])
                    - mean[s][i] * mean[s][j]
            })
        });
        drop(scaled);
        // The workers' columns of S times the shares of the target mass by worker and firm.
        let mut joined = vec![0.0; size * firms];
        joined
            .par_chunks_mut(firms)
            .enumerate()
            .for_each(|(i, row)| {
                for (matches, entry) in matches.iter().zip(inverse.row(i)) {
                    for &(j, _, mass) in matches {
                        row[j] += mass / total * entry;
                    }
                }
            });
        let covariance = Matrix::from(size, |i, j| {
            let (i, j) = (i.min(j), i.max(j));
            let of = |i: usize, j: usize| {
                let row = &joined[i * firms..(i + 1) * firms];
                inner(row, &inverse.row(j)[workers..]) - mean[0][i] * mean[1][j]
            };
            0.5 * (of(i, j) + of(j, i))
        });
        [worker, firm, covariance]
    }

    fn controls(
        &self,
        problem: &CompressedProblem,
        columns: &[Vec<f64>],
        geometry: &ControlGeometry,
    ) -> Controls {
        let (q, rows, size) = (columns.len(), problem.outcome.len(), self.inverse.size);
        // In the basis of the factor L of the inverse cross product, precision = L L'.
        let basis = |x: &dyn Fn(usize) -> f64| -> Vec<f64> {
            (0..q)
                .map(|j| (j..q).map(|k| x(k) * geometry.factor[k * q + j]).sum())
                .collect()
        };
        let row: Vec<f64> = (0..rows)
            .flat_map(|r| basis(&|k| geometry.residualized[k * rows + r]))
            .collect();
        let mut moment = vec![0.0; q * size];
        for r in 0..rows {
            let z = basis(&|k| columns[k][r]);
            for (k, z) in z.into_iter().enumerate() {
                for at in self.place(problem, problem.row_cell[r]) {
                    moment[k * size + at] += problem.frequency[r] as f64 * z;
                }
            }
        }
        let of = |k: usize| &moment[k * size..(k + 1) * size];
        let cross = self.target.each_ref().map(|target| -> Vec<f64> {
            (0..q * size)
                .into_par_iter()
                .map(|at| inner(of(at / size), target.row(at % size)))
                .collect()
        });
        let square = cross.each_ref().map(|cross| -> Vec<f64> {
            (0..q * q)
                .map(|at| inner(&cross[at / q * size..(at / q + 1) * size], of(at % q)))
                .collect()
        });
        Controls {
            count: q,
            row,
            cross,
            square,
        }
    }

    /// Places of the worker and the firm effect of a cell.
    fn place(&self, problem: &CompressedProblem, cell: u32) -> [usize; 2] {
        [
            problem.cell_worker[cell as usize] as usize,
            self.workers + problem.cell_firm[cell as usize] as usize,
        ]
    }

    /// (P, B worker, B firm, B covariance) of the two-way fit for two units.
    pub(super) fn pair(
        &self,
        problem: &CompressedProblem,
        plan: &MatchPlan,
        u: usize,
        v: usize,
    ) -> [f64; 4] {
        let scale = (plan.physical_count[u] as f64 * plan.physical_count[v] as f64).sqrt();
        let [x, z] = [u, v].map(|u| self.place(problem, plan.cell[u]));
        let [w, f, c] = self.target.each_ref().map(|t| scale * t.between(x, z));
        [scale * self.inverse.between(x, z), w, f, c]
    }

    /// B between two stored rows of the joint fit, or of the two-way one without `joint`.
    pub(super) fn rows(
        &self,
        problem: &CompressedProblem,
        joint: bool,
        r: usize,
        s: usize,
    ) -> [f64; PRIMITIVE_TARGETS] {
        let [x, z] = [r, s].map(|r| self.place(problem, problem.row_cell[r]));
        core::array::from_fn(|t| {
            let mut out = self.target[t].between(x, z);
            let Some(c) = self.controls.as_ref().filter(|_| joint) else {
                return out;
            };
            let (q, size) = (c.count, self.inverse.size);
            let [a, b] = [r, s].map(|r| &c.row[r * q..(r + 1) * q]);
            for k in 0..q {
                let cross = &c.cross[t][k * size..(k + 1) * size];
                out -= a[k] * (cross[z[0]] + cross[z[1]]) + b[k] * (cross[x[0]] + cross[x[1]]);
                out += a[k] * inner(&c.square[t][k * q..(k + 1) * q], b);
            }
            out
        })
    }

    /// For target `t`, R'H x_r for the row x_r of a cell, and R'H R w for a vector w over the controls in
    /// the basis of `Controls`. None without controls.
    pub(super) fn of_controls(
        &self,
        problem: &CompressedProblem,
        t: usize,
        (cell, w): (u32, &[f64]),
    ) -> Option<[Vec<f64>; 2]> {
        let c = self.controls.as_ref().filter(|c| c.count == w.len())?;
        let (q, size) = (c.count, self.inverse.size);
        let place = self.place(problem, cell);
        let cross = |k: usize| -> f64 { place.iter().map(|at| c.cross[t][k * size + at]).sum() };
        let square = |k: usize| inner(&c.square[t][k * q..(k + 1) * q], w);
        Some([(0..q).map(cross).collect(), (0..q).map(square).collect()])
    }

    /// x less its two-way fit, for a vector over the units.
    pub(super) fn residual(
        &self,
        problem: &CompressedProblem,
        plan: &MatchPlan,
        x: &[f64],
    ) -> Vec<f64> {
        let units = || {
            let cells = plan.cell.iter().zip(&plan.physical_count);
            cells.map(|(&cell, &mass)| (self.place(problem, cell), (mass as f64).sqrt()))
        };
        let mut score = vec![0.0; self.inverse.size];
        for ((place, root), x) in units().zip(x) {
            for at in place {
                score[at] += root * x;
            }
        }
        let fit: Vec<f64> = (0..self.inverse.size)
            .map(|i| inner(self.inverse.row(i), &score))
            .collect();
        units()
            .zip(x)
            .map(|(([w, j], root), x)| x - root * (fit[w] + fit[j]))
            .collect()
    }

    pub(super) fn residuals<const N: usize>(
        &self,
        problem: &CompressedProblem,
        plan: &MatchPlan,
        vectors: &[Vec<f64>; N],
    ) -> [Vec<f64>; N] {
        vectors.each_ref().map(|x| self.residual(problem, plan, x))
    }

    /// The leave-out geometry of the units of `plan`, of which the first `matches` are deleted as
    /// blocks of records and the others as single records. `control` holds the fitted controls of
    /// the joint fit; without it the geometry is the two-way one. `by_row` gives the leverages and
    /// factors by stored row, where every unit is one stored row.
    pub(super) fn geometry(
        &self,
        problem: &CompressedProblem,
        (plan, matches, by_row): (&MatchPlan, usize, bool),
        (outcome, residual): (&[f64], &[f64]),
        control: Option<&ControlGeometry>,
        options: GenericJlaOptions,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<Geometry> {
        let leverage_of = |u: usize| self.pair(problem, plan, u, u)[0];
        let mut movers = plan.clone();
        movers.rows.truncate(matches);
        movers.cell.truncate(matches);
        movers.physical_count.truncate(matches);
        movers.entity.truncate(matches);
        // One projection whose squares are the leverage and the rest, without the fourth moments
        // that correct for the noise of projections.
        let moments: Vec<FiveMoments> = (0..matches)
            .map(|u| {
                let p = leverage_of(u);
                FiveMoments::from_totals(p, 1.0 - p, 0.0, 0.0, 0.0)
            })
            .collect();
        let exact = GenericJlaOptions {
            probes: 1,
            ..options
        };
        let found = match_deleted_adjustment(
            problem, &movers, &moments, residual, control, exact, true, None, interrupt,
        )?;
        let missing =
            || BackendError::invariant("split_panel_exact", "the exact geometry lost its factors");
        let mut deleted = found.values;
        let mut leverage = found.inference_leverage.ok_or_else(missing)?;
        let mut maker_inverse = found.inference_maker_inverse.ok_or_else(missing)?;
        for (u, rows) in plan.rows.iter().enumerate().skip(matches) {
            let own = leverage_of(u) + control.map_or(0.0, |x| x.leverage[rows[0]]);
            if own.is_nan() || 1.0 - own <= options.block_tolerance {
                return Err(BackendError::new(
                    ErrorCode::NonestimableDeletion,
                    "split_panel_exact",
                    format!("the leverage of record {} is one", rows[0]),
                ));
            }
            leverage.push(own);
            maker_inverse.push(1.0 / (1.0 - own));
            deleted[rows[0]] = residual[rows[0]] / (1.0 - own);
        }
        let joint = control.is_some();
        let entries: Vec<[f64; PRIMITIVE_TARGETS]> = (0..problem.outcome.len())
            .map(|r| self.rows(problem, joint, r, r))
            .collect();
        let mut sum = [StableAccumulator::default(); PRIMITIVE_TARGETS];
        for (u, rows) in plan.rows.iter().enumerate() {
            // A stored row with copies is as many units where records are deleted one by one.
            let weight = |r: usize| {
                if u < matches {
                    problem.frequency[r] as f64
                } else {
                    1.0
                }
            };
            let y: f64 = rows.iter().map(|&r| weight(r) * outcome[r]).sum();
            let d: f64 = rows.iter().map(|&r| weight(r).sqrt() * deleted[r]).sum();
            for (t, sum) in sum.iter_mut().enumerate() {
                let b: f64 = rows.iter().map(|&r| weight(r) * entries[r][t]).sum();
                sum.add(y * d * b / plan.physical_count[u] as f64);
            }
        }
        let [worker, firm, covariance] = sum.map(|x| x.finish());
        if by_row {
            let by_stored_row = |values: &[f64]| {
                let mut out = vec![0.0; values.len()];
                for (rows, &value) in plan.rows.iter().zip(values) {
                    out[rows[0]] = value;
                }
                out
            };
            (leverage, maker_inverse) = (by_stored_row(&leverage), by_stored_row(&maker_inverse));
        }
        Ok(Geometry {
            deleted,
            leverage,
            maker_inverse,
            diagonal: core::array::from_fn(|t| entries.iter().map(|x| x[t]).collect()),
            correction: VarianceComponents {
                worker,
                firm,
                covariance,
                total: worker + firm + 2.0 * covariance,
            },
        })
    }
}
