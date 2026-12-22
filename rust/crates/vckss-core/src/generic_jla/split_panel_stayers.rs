// SPDX-License-Identifier: MIT

//! Stayers as blocks beside fitted controls.
//!
//! The change of the estimate at a stayer's centre bounds the stayer's part of the variance when
//! the centre is free of all of its outcomes and the change is that of the reported estimate. Two
//! things follow with fitted controls: the centre takes the coefficients of the fit without the
//! stayer, and d'C_gg d takes the kernel that the reported loads belong to, not the two-way one.
//!
//! Both have closed forms. The two-way fit takes from a stayer its own effect only. So with M_0 the
//! two-way residual maker, the stayer's rows of M_0 Z are its controls net of their means, no other
//! row depends on it, and the coefficients without it are a downdate of Z'M_0 Z by its rows. And
//! the two-way coefficients of an indicator on the stayer's records are the stayer's own effect
//! alone, so B_0 Z at its records follows from the two-way coefficients of the controls. The only
//! solves are those for these coefficients, one per control.

use rayon::prelude::*;

use super::residual_noise_attachment::LeadingState;
use super::split_panel_attachment::Deferred;
use super::*;
use crate::residual_noise::ControlAdjustment;
use crate::split_panel::{combine, Weights, TARGETS};

/// The smallest pivot of I - Z_g (Z'M_0 Z)^-1 Z_g' for which the records other than the stayer's
/// identify the coefficients.
pub(super) const RANK_TOLERANCE: f64 = 1.0e-8;

/// The relative excess of an eigenvalue of the sum's matrix over the others below which they are taken
/// as equal.
const FLAT: f64 = 1.0e-8;

/// What the closed forms need of the panel.
pub(super) struct Inputs<'a> {
    pub(super) panel: &'a SplitPanel,
    pub(super) plan: &'a MatchPlan,
    pub(super) control: &'a ControlAdjustment,
    /// L with L L' the inverse of Z'M_0 Z.
    pub(super) factor: &'a [f64],
    pub(super) centered: bool,
    pub(super) records: f64,
}

/// Two-way coefficients gamma of the controls, each effect centred over the records, control by
/// control: one solve for each.
pub(super) struct Coefficients {
    pub(super) worker: Vec<f64>,
    pub(super) firm: Vec<f64>,
    /// gamma'A gamma by primitive target.
    moment: [Vec<f64>; PRIMITIVE_TARGETS],
}

/// The stayers' deviations from their centres and what the fitted controls add to d'C_gg d.
pub(super) struct Stayers<'a> {
    /// By unit, zero for the movers' units.
    pub(super) deviation: Vec<f64>,
    coefficients: &'a Coefficients,
    /// u_g = (Z'M_0 Z)^-1 (M_0 Z)_g'd_g by stayer.
    fitted: Vec<f64>,
}

/// Sums over the units for a vector of ratios r with the correction's matrix D: 1'D M_0 Z, and
/// Z'D M_0 Z where the controls stand on both sides.
struct Moments {
    level: Vec<f64>,
    square: Option<Vec<f64>>,
}

impl Inputs<'_> {
    fn controls(&self) -> usize {
        self.control.controls
    }

    fn units(&self) -> usize {
        self.plan.rows.len()
    }

    /// Row of the residualized controls of a stayer's record.
    fn row(&self, u: u32) -> impl Iterator<Item = f64> + '_ {
        let units = self.units();
        (0..self.controls()).map(move |k| self.control.residualized[k * units + u as usize])
    }

    fn moments(&self, ratio: &[f64], square: bool) -> Moments {
        let (q, units) = (self.controls(), self.units());
        let column = |x: &[f64], k: usize, weight: &dyn Fn(usize) -> f64| -> f64 {
            let mut sum = StableAccumulator::default();
            for (u, x) in x[k * units..(k + 1) * units].iter().enumerate() {
                sum.add(weight(u) * x);
            }
            sum.finish()
        };
        let root = |u: usize| (self.plan.physical_count[u] as f64).sqrt();
        self.panel.install(|| Moments {
            level: (0..q)
                .into_par_iter()
                .map(|k| column(&self.control.residualized, k, &|u| ratio[u] * root(u)))
                .collect(),
            square: square.then(|| {
                (0..q * q)
                    .into_par_iter()
                    .map(|x| {
                        let left = &self.control.collapsed[x / q * units..];
                        column(&self.control.residualized, x % q, &|u| ratio[u] * left[u])
                    })
                    .collect()
            }),
        })
    }
}

fn product(matrix: &[f64], left: &[f64], right: &[f64]) -> f64 {
    let q = right.len();
    left.iter()
        .enumerate()
        .map(|(k, x)| x * inner(&matrix[k * q..(k + 1) * q], right))
        .sum()
}

fn inner(left: &[f64], right: &[f64]) -> f64 {
    left.iter().zip(right).map(|(x, y)| x * y).sum()
}

/// Cholesky solution of (I - F F') x = y for the rows F of length `width` and every column of y, in
/// place of y. False when a pivot below `tolerance` shows that the matrix is singular.
pub(super) fn solve_complement(rows: &[f64], width: usize, tolerance: f64, y: &mut [f64]) -> bool {
    let n = rows.len() / width;
    let mut l = vec![0.0; n * n];
    for i in 0..n {
        for j in 0..=i {
            let own = inner(
                &rows[i * width..(i + 1) * width],
                &rows[j * width..(j + 1) * width],
            );
            let rest = f64::from(i == j) - own - inner(&l[i * n..i * n + j], &l[j * n..j * n + j]);
            l[i * n + j] = if i == j {
                if rest.is_nan() || rest < tolerance {
                    return false;
                }
                rest.sqrt()
            } else {
                rest / l[j * n + j]
            };
        }
    }
    for y in y.chunks_mut(n) {
        for i in 0..n {
            y[i] = (y[i] - inner(&l[i * n..i * n + i], &y[..i])) / l[i * n + i];
        }
        for i in (0..n).rev() {
            let below: f64 = (i + 1..n).map(|k| l[k * n + i] * y[k]).sum();
            y[i] = (y[i] - below) / l[i * n + i];
        }
    }
    true
}

impl<'a> Stayers<'a> {
    /// `deviation` holds the deviations from the centres of the two-way fit of the outcome net of
    /// the controls' full-sample fit, and `residual` that fit's residuals. `raw` is the outcome
    /// itself by unit, for the stayers: where the controls are not identified without a stayer
    /// the centre is the mean outcome of all other records.
    pub(super) fn new(
        problem: &CompressedProblem,
        inputs: &Inputs<'_>,
        coefficients: &'a Coefficients,
        mut deviation: Vec<f64>,
        (residual, raw): (&[f64], &[f64]),
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<Self> {
        let (q, records) = (inputs.controls(), inputs.records);
        interrupt.checkpoint("split_panel_stayers")?;
        let mut total = StableAccumulator::default();
        for (outcome, &frequency) in problem.outcome.iter().zip(&problem.frequency) {
            total.add(frequency as f64 * outcome);
        }
        let total = total.finish();
        let workers = problem.workers();
        let panel = inputs.panel;
        // By stayer: the deviations of its records and u_g.
        let found: Vec<(Vec<f64>, Vec<f64>)> = panel.install(|| {
            (0..panel.stayer_count())
                .into_par_iter()
                .map(|g| {
                    let group = panel.stayer(g);
                    let (n, size) = (group.len(), group.len() as f64);
                    let rows: Vec<f64> = group.iter().flat_map(|&u| inputs.row(u)).collect();
                    // Rows times L, in which the controls are orthonormal.
                    let mut basis = vec![0.0; n * q];
                    for i in 0..n {
                        for j in 0..q {
                            basis[i * q + j] = (j..q)
                                .map(|k| rows[i * q + k] * inputs.factor[k * q + j])
                                .sum();
                        }
                    }
                    let error: Vec<f64> = group.iter().map(|&u| residual[u as usize]).collect();
                    let transposed = |x: &[f64]| -> Vec<f64> {
                        (0..q)
                            .map(|j| (0..n).map(|i| basis[i * q + j] * x[i]).sum())
                            .collect()
                    };
                    // F'(I - F F')^-1 e = (I - F'F)^-1 F'e, F the rows of the basis.
                    let moved = if n <= q {
                        let mut x = error;
                        solve_complement(&basis, q, RANK_TOLERANCE, &mut x).then(|| transposed(&x))
                    } else {
                        let columns: Vec<f64> = (0..q)
                            .flat_map(|j| (0..n).map(move |i| (i, j)))
                            .map(|(i, j)| basis[i * q + j])
                            .collect();
                        let mut x = transposed(&error);
                        solve_complement(&columns, n, RANK_TOLERANCE, &mut x).then_some(x)
                    };
                    let d: Vec<f64> = match moved {
                        Some(x) => {
                            // delta - delta_g, the coefficients less those without the stayer.
                            let moved: Vec<f64> = (0..q)
                                .map(|k| (0..=k).map(|j| inputs.factor[k * q + j] * x[j]).sum())
                                .collect();
                            // The stayer's effect less the others' mean, for each control.
                            let worker = problem.cell_worker
                                [inputs.plan.cell[group[0] as usize] as usize]
                                as usize;
                            let level: f64 = (0..q)
                                .map(|k| moved[k] * coefficients.worker[k * workers + worker])
                                .sum::<f64>()
                                * records
                                / (records - size);
                            (0..n)
                                .map(|i| {
                                    deviation[group[i] as usize]
                                        + level
                                        + inner(&rows[i * q..(i + 1) * q], &moved)
                                })
                                .collect()
                        }
                        None => {
                            let own: f64 = group.iter().map(|&u| raw[u as usize]).sum();
                            let center = (total - own) / (records - size);
                            group.iter().map(|&u| raw[u as usize] - center).collect()
                        }
                    };
                    let score: Vec<f64> = (0..q)
                        .map(|k| (0..n).map(|i| rows[i * q + k] * d[i]).sum())
                        .collect();
                    let fitted = (0..q)
                        .map(|k| inner(&inputs.control.precision[k * q..(k + 1) * q], &score))
                        .collect();
                    (d, fitted)
                })
                .collect()
        });
        let mut fitted = Vec::with_capacity(found.len() * q);
        for (g, (d, u)) in found.into_iter().enumerate() {
            for (&unit, d) in panel.stayer(g).iter().zip(d) {
                deviation[unit as usize] = d;
            }
            fitted.extend(u);
        }
        if deviation.iter().chain(&fitted).any(|x| !x.is_finite()) {
            return Err(nonfinite("a stayer's centre with controls is nonfinite"));
        }
        Ok(Self {
            deviation,
            coefficients,
            fitted,
        })
    }

    /// The same quantities for another vector by unit in place of the deviations from the centres.
    pub(super) fn of_vector(
        inputs: &Inputs<'_>,
        coefficients: &'a Coefficients,
        vector: Vec<f64>,
    ) -> Self {
        let q = inputs.controls();
        let of = |g: usize| -> Vec<f64> {
            let mut score = vec![0.0; q];
            for &u in inputs.panel.stayer(g) {
                for (score, z) in score.iter_mut().zip(inputs.row(u)) {
                    *score += z * vector[u as usize];
                }
            }
            (0..q)
                .map(|k| inner(&inputs.control.precision[k * q..(k + 1) * q], &score))
                .collect()
        };
        let stayers = inputs.panel.stayer_count();
        let fitted: Vec<Vec<f64>> = inputs
            .panel
            .install(|| (0..stayers).into_par_iter().map(of).collect());
        Self {
            fitted: fitted.concat(),
            deviation: vector,
            coefficients,
        }
    }

    /// d'C_gg d of the estimate less that of the two-way kernel with the ratios `own`. With `joint`,
    /// the ratios of the joint estimate, the kernel is that of the joint estimate,
    ///     C = R'B_0 R - (1/2)(K D_J M_J + M_J D_J'K),
    /// and otherwise that of the two-way estimate of the outcome net of the fitted controls,
    ///     C = R'(B_0 - (1/2)(K D M_0 + M_0 D K))R,
    /// with R = I - Z (Z'M_0 Z)^-1 Z'M_0, M_J = M_0 R, D the ratios on the unit sums and K the
    /// centring of the correction's outcome. The ratios of the movers' units within which a control
    /// varies are zero in `joint`: D_J is a matrix there, and beside the ratios stands
    /// what these units add to 1'D_J M_0 Z. The targets are the combinations `weights` of the primitive
    /// ones, and the ratios theirs.
    pub(super) fn estimate(
        &self,
        problem: &CompressedProblem,
        inputs: &Inputs<'_>,
        weights: &[Weights; TARGETS],
        own: &[Vec<f64>; TARGETS],
        joint: Option<(&[Vec<f64>; TARGETS], Option<&[Vec<f64>; TARGETS]>)>,
    ) -> Result<[Vec<f64>; TARGETS]> {
        let (joint, blocks) = (joint.map(|x| x.0), joint.and_then(|x| x.1));
        self.collect(inputs, |t| {
            let mut moments = inputs.moments(&joint.unwrap_or(own)[t], joint.is_none());
            if let Some(blocks) = blocks {
                for (level, add) in moments.level.iter_mut().zip(&blocks[t]) {
                    *level += add;
                }
            }
            let level = self.level(inputs);
            move |g: usize| {
                let kernel = self.kernel(problem, inputs, &weights[t], g);
                let correction = match joint {
                    Some(joint) => self.joint(inputs, &joint[t], &moments, g),
                    None => self.offset(inputs, &own[t], &moments, &level, g),
                };
                kernel - correction + self.two_way(inputs, &own[t], g)
            }
        })
    }

    /// The same for the remainder of the estimate net of its leading direction. The remainder's
    /// kernel is the estimate's less that of the recentred leading square, a form in the outcome
    /// net of the fitted controls: B_0 loses value w w', and the ratios change with it. `weight`
    /// holds the weights w net of the controls' fit, R'w. With `score` the leave-out variance of the
    /// joint fit recentres the square in place of the two-way form that the change of the ratios stands for.
    pub(super) fn remainder(
        &self,
        inputs: &Inputs<'_>,
        estimate: &[Vec<f64>; TARGETS],
        own: &[Vec<f64>; TARGETS],
        state: &LeadingState,
        weight: [&[f64]; TARGETS],
        score: Option<(
            &split_panel_score::Inputs<'_>,
            &split_panel_score::ScoreVariance,
        )>,
    ) -> Result<[Vec<f64>; TARGETS]> {
        self.collect(inputs, |t| {
            let change: Vec<f64> = state.ratio[t]
                .iter()
                .zip(&own[t])
                .map(|(a, b)| a - b)
                .collect();
            let moments = inputs.moments(&change, true);
            let level = self.level(inputs);
            let direction = &state.direction[t];
            move |g: usize| {
                let group = inputs.panel.stayer(g);
                let sum = |w: &[f64]| -> f64 {
                    group
                        .iter()
                        .map(|&u| w[u as usize] * self.deviation[u as usize])
                        .sum()
                };
                let square = sum(&direction.mode).powi(2) - sum(weight[t]).powi(2);
                let recentring = match score {
                    None => -self.offset(inputs, &change, &moments, &level, g),
                    Some((score, variance)) => {
                        let fitted = self.fitted(inputs, g);
                        let total: f64 = group.iter().map(|&u| self.deviation[u as usize]).sum();
                        let mean = self.share(inputs, total - inner(&level, fitted));
                        let stayer = (group, self.deviation.as_slice());
                        direction.eigenvalue * score.of_stayer(variance, t, stayer, (fitted, mean))
                    }
                };
                estimate[t][g]
                    + direction.eigenvalue * square
                    + recentring
                    + self.two_way(inputs, &change, g)
            }
        })
    }

    /// One number per target and stayer.
    fn collect<F: Fn(usize) -> f64 + Sync>(
        &self,
        inputs: &Inputs<'_>,
        of: impl Fn(usize) -> F,
    ) -> Result<[Vec<f64>; TARGETS]> {
        let stayers = inputs.panel.stayer_count();
        let out: [Vec<f64>; TARGETS] = core::array::from_fn(|t| {
            let value = of(t);
            inputs
                .panel
                .install(|| (0..stayers).into_par_iter().map(&value).collect())
        });
        if out.iter().flatten().any(|x| !x.is_finite()) {
            return Err(nonfinite("a stayer's kernel with controls is nonfinite"));
        }
        Ok(out)
    }

    fn fitted(&self, inputs: &Inputs<'_>, g: usize) -> &[f64] {
        let q = inputs.controls();
        &self.fitted[g * q..(g + 1) * q]
    }

    /// 1'Z.
    fn level(&self, inputs: &Inputs<'_>) -> Vec<f64> {
        let units = inputs.units();
        inputs
            .control
            .collapsed
            .chunks(units)
            .map(|x| {
                let mut sum = StableAccumulator::default();
                for (x, &mass) in x.iter().zip(&inputs.plan.physical_count) {
                    sum.add((mass as f64).sqrt() * x);
                }
                sum.finish()
            })
            .collect()
    }

    /// d'(R'B_0 R - B_0)d = -2 (1'd) (B_0 Z)_g u + u'Z'B_0 Z u. The row of B_0 Z at the stayer is that of
    /// A gamma at its effect over its number of records: the controls' coefficient on its
    /// effect in the worker variance and half that on its firm's in the covariance, both
    /// centred and over all records.
    fn kernel(
        &self,
        problem: &CompressedProblem,
        inputs: &Inputs<'_>,
        weights: &Weights,
        g: usize,
    ) -> f64 {
        let u = self.fitted(inputs, g);
        let group = inputs.panel.stayer(g);
        let sum: f64 = group.iter().map(|&u| self.deviation[u as usize]).sum();
        let cell = inputs.plan.cell[group[0] as usize] as usize;
        let of = |x: &[f64], entities: usize, entity: u32| -> f64 {
            u.iter()
                .zip(x.chunks(entities))
                .map(|(u, x)| u * x[entity as usize])
                .sum()
        };
        let worker = of(
            &self.coefficients.worker,
            problem.workers(),
            problem.cell_worker[cell],
        );
        let firm = of(
            &self.coefficients.firm,
            problem.firms(),
            problem.cell_firm[cell],
        );
        let row = combine(weights, [worker, 0.0, 0.5 * firm]) / inputs.records;
        let square = core::array::from_fn(|t| {
            if weights[t] == 0.0 {
                0.0
            } else {
                product(&self.coefficients.moment[t], u, u)
            }
        });
        combine(weights, square) - 2.0 * sum * row
    }

    /// (K d)'D M_0 d.
    fn two_way(&self, inputs: &Inputs<'_>, ratio: &[f64], g: usize) -> f64 {
        let [_, sum, square, level] = self.sums(inputs, ratio, g, None);
        square - self.share(inputs, sum) * level
    }

    /// (K d)'D M_J d. M_J d is d less its mean and (M_0 Z)u on the stayer's records and -(M_0 Z)u
    /// on all others.
    fn joint(&self, inputs: &Inputs<'_>, ratio: &[f64], moments: &Moments, g: usize) -> f64 {
        let u = self.fitted(inputs, g);
        let [_, sum, square, level] = self.sums(inputs, ratio, g, Some(u));
        square - self.share(inputs, sum) * (level - inner(&moments.level, u))
    }

    /// (K v)'D M_0 v for v = R d = d - Z u.
    fn offset(
        &self,
        inputs: &Inputs<'_>,
        ratio: &[f64],
        moments: &Moments,
        controls: &[f64],
        g: usize,
    ) -> f64 {
        let u = self.fitted(inputs, g);
        let [cross, sum, square, level] = self.sums(inputs, ratio, g, Some(u));
        let both = moments.square.as_ref().map_or(0.0, |x| product(x, u, u));
        square - cross + both
            - self.share(inputs, sum - inner(controls, u)) * (level - inner(&moments.level, u))
    }

    fn share(&self, inputs: &Inputs<'_>, sum: f64) -> f64 {
        if inputs.centered {
            sum / inputs.records
        } else {
            0.0
        }
    }

    /// Over the stayer's records, with e = d less its mean: (Z u)'D e, 1'd, d'D(e - (M_0 Z)u), 1'D e.
    fn sums(&self, inputs: &Inputs<'_>, ratio: &[f64], g: usize, u: Option<&[f64]>) -> [f64; 4] {
        let group = inputs.panel.stayer(g);
        let units = inputs.units();
        let sum: f64 = group.iter().map(|&x| self.deviation[x as usize]).sum();
        let mean = sum / group.len() as f64;
        let mut out = [0.0, sum, 0.0, 0.0];
        for &x in group {
            let (d, r) = (self.deviation[x as usize], ratio[x as usize]);
            let e = d - mean;
            let mut rest = e;
            if let Some(u) = u {
                rest -= u.iter().zip(inputs.row(x)).map(|(u, z)| u * z).sum::<f64>();
                let raw: f64 = u
                    .iter()
                    .zip(inputs.control.collapsed.chunks(units))
                    .map(|(u, z)| u * z[x as usize])
                    .sum();
                out[0] += raw * r * e;
            }
            out[2] += r * d * rest;
            out[3] += r * e;
        }
        out
    }
}

/// Two-way coefficients of the controls in calls of at most `width` columns.
pub(super) fn coefficients(
    problem: &CompressedProblem,
    solver: &PreparedModelSolver<'_>,
    units: ComponentInferenceRows<'_>,
    inputs: &Inputs<'_>,
    width: usize,
    (receipts, deferred): (&mut Vec<ComponentInferenceSolveReceipt>, &mut Deferred),
    interrupt: &mut dyn InterruptCheck,
) -> Result<Coefficients> {
    let (q, rows) = (inputs.controls(), inputs.units());
    let (workers, firms) = (problem.workers(), problem.firms());
    let mut out = Coefficients {
        worker: Vec::with_capacity(q * workers),
        firm: Vec::with_capacity(q * firms),
        moment: core::array::from_fn(|_| Vec::new()),
    };
    for first in (0..q).step_by(width) {
        let columns = width.min(q - first);
        let mut worker = Vec::with_capacity(columns * workers);
        let mut firm = Vec::with_capacity(columns * firms);
        for k in first..first + columns {
            let control = &inputs.control.collapsed[k * rows..(k + 1) * rows];
            let value = |unit: usize| control[unit];
            let rhs = settled_transpose_rhs(problem, solver, units, value, interrupt)?;
            worker.extend(rhs.0);
            firm.extend(rhs.1);
        }
        let solved = deferred.solve(solver, &worker, &firm, columns, columns, interrupt)?;
        for (column, solution) in solved.solution.iter().enumerate() {
            receipts.push(component_solve_receipt(
                ComponentInferenceSolvePhase::Influence,
                (first + column) as u32,
                solution,
            ));
            for (found, cell_entity, out) in [
                (
                    &solution.coefficients.worker,
                    &problem.cell_worker,
                    &mut out.worker,
                ),
                (
                    &solution.coefficients.firm,
                    &problem.cell_firm,
                    &mut out.firm,
                ),
            ] {
                let mut sum = StableAccumulator::default();
                for (&cell, &mass) in inputs.plan.cell.iter().zip(&inputs.plan.physical_count) {
                    sum.add(mass as f64 * found[cell_entity[cell as usize] as usize]);
                }
                let mean = sum.finish() / inputs.records;
                out.extend(found.iter().map(|x| x - mean));
            }
        }
    }
    out.moment = out.moments(problem, inputs, inputs.records);
    Ok(out)
}

impl Coefficients {
    /// The leading direction of the variance of the sum beside the fitted controls: its coefficients and
    /// the eigenvalue, from q x q matrices.
    ///
    /// Without controls the matrix of the sum is the centred projection on the worker and firm effects
    /// over the N records, whose nonzero eigenvalues are all 1/N. With C = P_c Z the part of the controls
    /// that the effects take and S = Z'M_0 Z the rest, N times the matrix with controls is that projection
    /// with the span of C taken out and (U - H G)(U - H G)' put in its place, C = U G and H = M_0 Z S^-1,
    /// whose eigenvalues are 1 plus those of S^-1 C'C: for one control the total variation over the
    /// residual one, 1 / (1 - R^2). The direction is C e with e the eigenvector. No coefficients where the
    /// effects take nothing of the controls: all eigenvalues are then equal.
    pub(super) fn sum_direction(
        &self,
        factor: &[f64],
        records: f64,
    ) -> (Option<ModelCoefficients>, f64) {
        let q = (0..).take_while(|q| q * q < factor.len()).count();
        let [w, f, c] = &self.moment;
        // L'(C'C)L for S^-1 = L L'.
        let column = |j: usize| -> Vec<f64> { (0..q).map(|k| factor[k * q + j]).collect() };
        let columns: Vec<Vec<f64>> = (0..q).map(column).collect();
        let taken: Vec<f64> = (0..q * q).map(|x| w[x] + f[x] + 2.0 * c[x]).collect();
        let matrix: Vec<f64> = (0..q * q)
            .map(|x| records * product(&taken, &columns[x / q], &columns[x % q]))
            .collect();
        let (values, vectors) = leading_direction::symmetric_eigen(q, &matrix);
        let lead = (0..q)
            .max_by(|&a, &b| values[a].total_cmp(&values[b]))
            .unwrap_or(0);
        let extra = values[lead].max(0.0);
        let weight: Vec<f64> = (0..q)
            .map(|k| (0..q).map(|j| columns[j][k] * vectors[j * q + lead]).sum())
            .collect();
        let of = |x: &[f64]| -> Vec<f64> {
            let entities = x.len() / q;
            (0..entities)
                .map(|i| (0..q).map(|k| weight[k] * x[k * entities + i]).sum())
                .collect()
        };
        let direction = (extra > FLAT).then(|| ModelCoefficients {
            worker: of(&self.worker),
            firm: of(&self.firm),
            control: Vec::new(),
        });
        (direction, (1.0 + extra) / records)
    }

    /// gamma'A gamma for the three primitive targets.
    fn moments(
        &self,
        problem: &CompressedProblem,
        inputs: &Inputs<'_>,
        records: f64,
    ) -> [Vec<f64>; PRIMITIVE_TARGETS] {
        let q = inputs.controls();
        let (workers, firms) = (problem.workers(), problem.firms());
        let found: Vec<[f64; PRIMITIVE_TARGETS]> = inputs.panel.install(|| {
            (0..q * q)
                .into_par_iter()
                .map(|x| {
                    let of = |k: usize| {
                        (
                            &self.worker[k * workers..(k + 1) * workers],
                            &self.firm[k * firms..(k + 1) * firms],
                        )
                    };
                    let ((aw, af), (bw, bf)) = (of(x / q), of(x % q));
                    let mut sum = [StableAccumulator::default(); PRIMITIVE_TARGETS];
                    for (&cell, &mass) in inputs.plan.cell.iter().zip(&inputs.plan.physical_count) {
                        let worker = problem.cell_worker[cell as usize] as usize;
                        let firm = problem.cell_firm[cell as usize] as usize;
                        let mass = mass as f64;
                        sum[0].add(mass * aw[worker] * bw[worker]);
                        sum[1].add(mass * af[firm] * bf[firm]);
                        sum[2].add(0.5 * mass * (aw[worker] * bf[firm] + af[firm] * bw[worker]));
                    }
                    sum.map(|x| x.finish() / records)
                })
                .collect()
        });
        core::array::from_fn(|t| found.iter().map(|x| x[t]).collect())
    }
}
