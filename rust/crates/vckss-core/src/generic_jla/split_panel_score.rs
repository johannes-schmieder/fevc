// SPDX-License-Identifier: MIT

//! The leave-out variance of the leading scores with the controls fitted jointly.
//!
//! The score of a direction w is w'(y - Z delta), with delta the fitted coefficients, so its
//! variance is that of a'y with a = R'w, R = I - Z S^-1 Z'M_0 and S = Z'M_0 Z. By the units g it is the
//! sum of a_g' Omega_g a_g, and the fit without the unit estimates it by
//!     V = sum_g p_g q_g,   q_g = a_g'r_g,   p_g = a_g'(y_g - Z_g delta_(-g)),
//! with r_g = T_g (M_J y)_g the unit's leave-out residuals of the joint fit, T_g = (M_J)_gg^-1, and
//! delta_(-g) = delta - S^-1 (M_0 Z)_g'r_g the coefficients without it. The outcomes net of the
//! controls take the place of the raw ones, whose level would be noise; p_g then holds the error of
//! delta_(-g), which r_g holds too, so the mean of V is the variance plus a small term of second order.
//! No solve is needed.
//!
//! The leading square is recentred with the same number, lambda (score^2 - V), and what is left of the
//! estimate is the remainder. V is a quadratic form in the outcomes and takes the place there of
//! V_0 = sum_u w_u^2 u_u (M_0 u)_u / (M_0)_uu, the two-way form in the outcomes u = R y. With c the
//! centring of the outcomes, h_g = (M_0 Z)_g S^-1 Z_g'a_g and M_J = M_0 R the derivatives are
//!     (1/2) dV   = (1/2) R'c(a q) + (1/2) M_J T (a p + h q),
//!     (1/2) dV_0 = (1/2) R'[c(w^2 (M_0 u) / M_0) + M_0 (w^2 u / M_0)],
//! so the remainder's loads change by lambda times their difference, at one solve for each direction.
//!
//! The records of a unit enter as x = c x_0 + D b, with c the unit vector along the roots of their
//! frequencies and D the deviations of their controls from the unit's mean: a_g, h_g and T_g of either
//! are of that form.

use rayon::prelude::*;

use super::split_panel_attachment::{ControlLoads, JointFit, LeftOut};
use super::split_panel_blocks::UnitGeometry;
use super::*;
use crate::residual_noise::{center_units, ControlAdjustment};
use crate::split_panel::TARGETS;

/// Units whose terms are formed on one thread and added in their order.
const STRETCH: usize = 1_024;

pub(super) struct Inputs<'a> {
    pub(super) problem: &'a CompressedProblem,
    pub(super) panel: &'a SplitPanel,
    pub(super) plan: &'a MatchPlan,
    pub(super) movers: usize,
    /// The controls by stored row.
    pub(super) columns: &'a [Vec<f64>],
    pub(super) control: &'a ControlAdjustment,
    /// L with L L' = S^-1.
    pub(super) factor: &'a [f64],
    pub(super) left_out: &'a LeftOut,
    pub(super) fit: &'a JointFit,
    /// The directions w, and their products a = R'w with the units' sums, with the deviations of
    /// the outcomes net of the controls, and with the leave-out residuals.
    pub(super) mode: [&'a [f64]; TARGETS],
    pub(super) adjusted: &'a ControlLoads,
    /// The outcomes net of the controls, their two-way leave-out residuals and factors.
    pub(super) outcome: &'a [f64],
    pub(super) two_way: (&'a [f64], &'a [f64]),
    /// Whether the outcome of the correction is centred, and the blocks of stayers are wanted.
    pub(super) centered: bool,
    pub(super) blocks: bool,
}

pub(super) struct ScoreVariance {
    /// V over all units, and over the movers' units.
    pub(super) all: [f64; TARGETS],
    pub(super) movers: [f64; TARGETS],
    /// c(a q) - c(w^2 (M_0 u) / M_0) along the unit sums, and T (a p + h q) - w^2 u / M_0.
    pub(super) own: [Vec<f64>; TARGETS],
    pub(super) solve: [Vec<f64>; TARGETS],
    /// The products of the first with Z and of the second with M_0 Z, over the records.
    pub(super) score: [Vec<f64>; TARGETS],
    /// By unit within which a control varies: the products of the rest of the two vectors, which
    /// is orthogonal to the unit sum, with the outcomes net of the controls and with the
    /// leave-out residuals.
    pub(super) within: Vec<(usize, [f64; TARGETS], [f64; TARGETS])>,
    /// For stayers in blocks: over the units, the sums of (Z_g'a_g + (M_0 Z)_g'T_g h_g) k_g' and of
    /// (a_g'1) k_g with k_g = (M_0 Z)_g'T_g a_g.
    square: [Vec<f64>; TARGETS],
    level: [Vec<f64>; TARGETS],
}

/// The terms of one stretch of units.
struct Part {
    all: [f64; TARGETS],
    movers: [f64; TARGETS],
    own: [Vec<f64>; TARGETS],
    solve: [Vec<f64>; TARGETS],
    score: [Vec<f64>; TARGETS],
    within: Vec<(usize, [f64; TARGETS], [f64; TARGETS])>,
    square: [Vec<f64>; TARGETS],
    level: [Vec<f64>; TARGETS],
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// The matrix of order q by row, times x.
fn times(matrix: &[f64], x: &[f64]) -> Vec<f64> {
    matrix.chunks(x.len()).map(|row| dot(row, x)).collect()
}

fn add(sum: &mut [f64], scale: f64, x: &[f64]) {
    for (sum, x) in sum.iter_mut().zip(x) {
        *sum += scale * x;
    }
}

fn arrays(length: usize) -> [Vec<f64>; TARGETS] {
    core::array::from_fn(|_| vec![0.0; length])
}

/// The fit S^-1 Z'w of every direction.
fn fitted(control: &ControlAdjustment, mode: [&[f64]; TARGETS]) -> Result<[Vec<f64>; TARGETS]> {
    let mut out = arrays(0);
    for (out, mode) in out.iter_mut().zip(mode) {
        let score = control
            .collapsed
            .chunks(mode.len())
            .map(|column| component_prediction_inner(column, mode))
            .collect::<Result<Vec<_>>>()?;
        *out = times(&control.precision, &score);
    }
    Ok(out)
}

/// By target, the largest squared norm that the weights a = R'w of the leading score have on the records of
/// one independent unit: a mover's match, a stayer's record, or with `blocks` all records of a
/// stayer. Over all records the squares sum to one. `weight` holds the weights along the unit sums.
/// Where a control varies within a mover's match the rest of a_g is the deviations of its records' controls
/// from their mean times the fit of `mode` to the controls.
pub(super) fn largest_unit_weight(
    problem: &CompressedProblem,
    panel: &SplitPanel,
    (plan, movers, blocks): (&MatchPlan, usize, bool),
    control: Option<(&[Vec<f64>], &ControlAdjustment)>,
    (mode, weight): ([&[f64]; TARGETS], [&[f64]; TARGETS]),
) -> Result<[f64; TARGETS]> {
    let fits = control
        .map(|(columns, control)| Ok((columns, fitted(control, mode)?)))
        .transpose()?;
    let within = |t: usize, unit: usize| -> f64 {
        let (Some((columns, fitted)), rows) = (&fits, &plan.rows[unit]) else {
            return 0.0;
        };
        let first = rows[0];
        let value = |r: usize| -> f64 {
            let terms = columns.iter().zip(&fitted[t]);
            terms.map(|(z, fit)| (z[r] - z[first]) * fit).sum()
        };
        let (mut mass, mut sum, mut square) = (0.0, 0.0, 0.0);
        for &r in rows {
            let (frequency, x) = (problem.frequency[r] as f64, value(r));
            mass += frequency;
            sum += frequency * x;
            square += frequency * x * x;
        }
        (square - sum * sum / mass).max(0.0)
    };
    let of = |t: usize| -> f64 {
        let own = |unit: usize| weight[t][unit] * weight[t][unit];
        let largest = |x: f64, y: f64| x.max(y);
        let matches = (0..movers).into_par_iter().map(|u| own(u) + within(t, u));
        let matches = matches.reduce(|| 0.0, largest);
        let others = if blocks {
            let whole = |k: usize| panel.stayer(k).iter().map(|&u| own(u as usize)).sum();
            let stayers = (0..panel.stayer_count()).into_par_iter().map(whole);
            stayers.reduce(|| 0.0, largest)
        } else {
            let records = (movers..weight[t].len()).into_par_iter().map(own);
            records.reduce(|| 0.0, largest)
        };
        matches.max(others)
    };
    Ok(panel.install(|| core::array::from_fn(of)))
}

impl Inputs<'_> {
    /// One unit's values of a control-major matrix over the units.
    fn row(&self, matrix: &[f64], unit: usize) -> Vec<f64> {
        let units = self.outcome.len();
        matrix[unit..]
            .iter()
            .step_by(units.max(1))
            .copied()
            .collect()
    }

    fn part(&self, units: core::ops::Range<usize>, fitted: &[Vec<f64>; TARGETS]) -> Option<Part> {
        let q = self.control.controls;
        let precision = &self.control.precision;
        let (left_sum, left_within) = self.left_out.residuals();
        let (two_way, two_way_inverse) = self.two_way;
        let moments = if self.blocks { q } else { 0 };
        let mut out = Part {
            all: [0.0; TARGETS],
            movers: [0.0; TARGETS],
            own: arrays(units.len()),
            solve: arrays(units.len()),
            score: arrays(q),
            within: Vec::new(),
            square: arrays(moments * q),
            level: arrays(moments),
        };
        let varying = self.fit.blocks.as_ref().map_or(&[][..], |x| &x.block);
        let mut next = varying.partition_point(|x| x.unit < units.start);
        for u in units.clone() {
            let geometry = match varying.get(next).filter(|x| x.unit == u) {
                Some(x) => {
                    next += 1;
                    let rows = self.plan.rows[u].iter();
                    let records: Vec<(usize, f64)> = rows
                        .map(|&r| (r, (self.problem.frequency[r] as f64).sqrt()))
                        .collect();
                    let factors = (x.leverage, self.fit.maker_inverse[u]);
                    let controls = (self.columns, self.control, self.factor);
                    Some(UnitGeometry::new(&records, u, controls, factors)?)
                }
                None => None,
            };
            let raw = self.row(&self.control.collapsed, u);
            let net = self.row(&self.control.residualized, u);
            // (M_0 Z)_g'r_g, and v_g = S^-1 of it: delta - delta_(-g).
            let mut score = self.row(left_within, u);
            add(&mut score, left_sum[u], &net);
            let moved = times(precision, &score);
            let net_fit = times(precision, &net);
            let root = (self.plan.physical_count[u] as f64).sqrt();
            let (mut within, mut bound) = ([0.0; TARGETS], [0.0; TARGETS]);
            for t in 0..TARGETS {
                let weight = self.adjusted.unit[t][u];
                // Z_g'a_g, with a_g = c weight - D fitted.
                let mut own: Vec<f64> = raw.iter().map(|z| weight * z).collect();
                if let Some(x) = &geometry {
                    add(&mut own, -1.0, &x.square_times(&fitted[t]));
                }
                let q_g = self.adjusted.bound[t][u];
                let p_g = weight * self.outcome[u] + self.adjusted.within[t][u] + dot(&own, &moved);
                out.all[t] += p_g * q_g;
                if u < self.movers {
                    out.movers[t] += p_g * q_g;
                }
                // T_g a_g and T_g h_g, along c and in D.
                let along = dot(&net_fit, &own);
                let (first, second) = match &geometry {
                    None => {
                        let image = |x: f64| (self.fit.maker_inverse[u] * x, Vec::new());
                        (image(weight), image(along))
                    }
                    Some(x) => {
                        let minus: Vec<f64> = fitted[t].iter().map(|x| -x).collect();
                        (
                            x.image(weight, &minus, self.factor)?,
                            x.image(along, &times(precision, &own), self.factor)?,
                        )
                    }
                };
                let square = self.mode[t][u] * self.mode[t][u];
                let k = u - units.start;
                let level = p_g * first.0 + q_g * second.0;
                out.own[t][k] = weight * q_g - square * two_way[u];
                out.solve[t][k] = level - square * two_way_inverse[u] * self.outcome[u];
                add(&mut out.score[t], out.solve[t][k], &net);
                if let Some(x) = &geometry {
                    // The parts in D: of T_g (a_g p_g + h_g q_g), and with that of a_g q_g.
                    let mut rest = vec![0.0; q];
                    add(&mut rest, p_g, &first.1);
                    add(&mut rest, q_g, &second.1);
                    add(&mut rest, -q_g, &fitted[t]);
                    add(&mut out.score[t], 1.0, &x.square_times(&rest));
                    within[t] = dot(&rest, &self.row(&self.control.within, u));
                    bound[t] = dot(&rest, &self.row(left_within, u));
                }
                if self.blocks {
                    // (M_0 Z)_g'x for the two images.
                    let product = |(level, rest): &(f64, Vec<f64>)| {
                        let mut out: Vec<f64> = net.iter().map(|z| level * z).collect();
                        if let Some(x) = &geometry {
                            add(&mut out, 1.0, &x.square_times(rest));
                        }
                        out
                    };
                    let k_g = product(&first);
                    add(&mut own, 1.0, &product(&second));
                    for (row, own) in out.square[t].chunks_mut(q).zip(&own) {
                        add(row, *own, &k_g);
                    }
                    add(&mut out.level[t], weight * root, &k_g);
                }
            }
            if geometry.is_some() {
                out.within.push((u, within, bound));
            }
        }
        Some(out)
    }

    pub(super) fn variance(&self, interrupt: &mut dyn InterruptCheck) -> Result<ScoreVariance> {
        interrupt.checkpoint("split_panel_score")?;
        let units = self.outcome.len();
        let q = self.control.controls;
        let fitted = fitted(self.control, self.mode)?;
        let found: Vec<Option<Part>> = self.panel.install(|| {
            (0..units.div_ceil(STRETCH))
                .into_par_iter()
                .map(|k| self.part(k * STRETCH..((k + 1) * STRETCH).min(units), &fitted))
                .collect()
        });
        let moments = if self.blocks { q } else { 0 };
        let mut out = ScoreVariance {
            all: [0.0; TARGETS],
            movers: [0.0; TARGETS],
            own: core::array::from_fn(|_| Vec::with_capacity(units)),
            solve: core::array::from_fn(|_| Vec::with_capacity(units)),
            score: arrays(q),
            within: Vec::new(),
            square: arrays(moments * q),
            level: arrays(moments),
        };
        for part in found {
            let Some(part) = part else {
                return Err(BackendError::new(
                    ErrorCode::BlockInverseFailed,
                    "split_panel_score",
                    "a match's residual maker is singular in the split pass",
                ));
            };
            for t in 0..TARGETS {
                out.all[t] += part.all[t];
                out.movers[t] += part.movers[t];
                out.own[t].extend(&part.own[t]);
                out.solve[t].extend(&part.solve[t]);
                add(&mut out.score[t], 1.0, &part.score[t]);
                add(&mut out.square[t], 1.0, &part.square[t]);
                add(&mut out.level[t], 1.0, &part.level[t]);
            }
            out.within.extend(part.within);
        }
        for t in 0..TARGETS {
            if self.centered {
                center_units(&mut out.own[t], Some(self.panel.mass()), interrupt)?;
            }
            let columns = self.control.collapsed.chunks(units);
            for (score, column) in out.score[t].iter_mut().zip(columns) {
                *score += component_prediction_inner(column, &out.own[t])?;
            }
        }
        let vectors = out.own.iter().chain(&out.solve).chain(&out.score);
        let moments = out.square.iter().chain(&out.level);
        let mut values = vectors.chain(moments).flatten();
        if out.all.iter().any(|x| !x.is_finite()) || values.any(|x| !x.is_finite()) {
            return Err(nonfinite(
                "the leave-out variance of a leading score is nonfinite",
            ));
        }
        Ok(out)
    }

    /// V of the outcomes that are d on the records of one stayer and zero elsewhere: `fitted` is
    /// S^-1 (M_0 Z)'d and `mean` the mean over all records of these outcomes net of their fit to the
    /// controls, or zero without centring.
    pub(super) fn of_stayer(
        &self,
        variance: &ScoreVariance,
        t: usize,
        (group, deviation): (&[u32], &[f64]),
        (fitted, mean): (&[f64], f64),
    ) -> f64 {
        // All units as if d were zero on theirs: p = -(Z_g'a_g + (M_0 Z)_g'T_g h_g)'fitted - mean a_g'1 and
        // q = -k_g'fitted.
        let mut out = dot(fitted, &times(&variance.square[t], fitted))
            + mean * dot(&variance.level[t], fitted);
        let total: f64 = group.iter().map(|&u| deviation[u as usize]).sum();
        let own_mean = total / group.len() as f64;
        for &u in group {
            let u = u as usize;
            let (weight, inverse) = (self.adjusted.unit[t][u], self.fit.maker_inverse[u]);
            let raw = self.row(&self.control.collapsed, u);
            let net = self.row(&self.control.residualized, u);
            let along = weight * dot(&times(&self.control.precision, &net), &raw);
            let residual = dot(&net, fitted);
            let p = -weight * (dot(&raw, fitted) + mean) - along * inverse * residual;
            let q = -weight * inverse * residual;
            let error = inverse * (deviation[u] - own_mean);
            let (p_own, q_own) = (weight * deviation[u] + along * error, weight * error);
            out += (p + p_own) * (q + q_own) - p * q;
        }
        out
    }
}
