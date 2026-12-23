// SPDX-License-Identifier: MIT

//! The two fits with controls in both, on the records.
//!
//! With Z the controls and P_0 the fit without them a joint fit is P = P_0 + A A', where A spans
//! Z - P_0 Z with orthonormal columns: one solve per control and model. A deletion unit g is a
//! match of a mover, whose block of P_0 is a multiple of the matrix of ones, or a whole stayer, on whom
//! P_0 is the mean. Q_gg and M_gg = I - P_gg therefore have low rank beside the identity, and the
//! correction by blocks D_gg = (Q_gg / r) M_gg^{-1} needs no matrix over the records of a unit. It
//! gives the kernel K = Q / r - (D M + M D') / 2 zero blocks on the units, so the statistic has mean zero
//! under the hypothesis whatever the coefficients of the controls and whatever the dependence of the
//! errors within a unit.
//!
//! No other unit says anything about the level of a stayer. It drops out of both fits: the block of M
//! is I - J - A_g A_g' with J the mean, Q_gg vanishes on the constant, and the inverse is the one on the
//! deviations from the mean.
//!
//! The variance takes the predictions of the network on the outcomes net of the fitted controls,
//! whose coefficients count as known in it: a prediction that is unbiased with fitted controls uses
//! every unit, and no pair of units would have an unbiased product.

use rayon::prelude::*;

use super::model::{Model, Ratios};
use super::sample::Sample;
use super::variance::{sums, LowRank, Outcome};
use crate::error::{BackendError, ErrorCode, Result};
use crate::split_inference::q1::jacobi_eigen;
use crate::split_panel::network::NONE;

/// Shares of a direction of the controls that the worker and firm effects leave: none up to the first,
/// some from the second. In between the rank of the restrictions is not determined.
const ABSORBED: f64 = 1e-12;
const IDENTIFIED: f64 = 1e-7;
/// Smallest pivot of M_gg for a prediction of the unit from the others.
const MARGIN: f64 = 1e-9;
const NO_PREDICTION: &str = "with the controls a match has no prediction from the others";

/// The controls of the retained records in the order of the sample.
#[derive(Debug)]
pub(super) struct Joint {
    /// First record of every deletion unit, the movers' and then the stayers', and their end.
    units: Vec<usize>,
    movers: usize,
    /// Record by record: the centred controls of unit length, and A of the unrestricted and of the
    /// restricted fit.
    controls: Vec<f64>,
    width: usize,
    basis: [Vec<f64>; 2],
    pub widths: [usize; 2],
    /// Coefficients of the controls from A'y of the unrestricted fit, control by control.
    coefficient: Vec<f64>,
    /// Rank of the restrictions in the joint fits.
    pub rank: usize,
}

/// What an evaluation needs of a deletion unit: the leverage of its scaled mean, the entry of Q there,
/// both without controls, and the Cholesky factor of I - C'C for M_gg = I - C C'.
pub(super) struct Block {
    leverage: f64,
    gain: f64,
    factor: Vec<f64>,
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

pub(super) fn norm(a: &[f64]) -> f64 {
    dot(a, a).sqrt()
}

fn nonestimable(message: &str) -> BackendError {
    BackendError::new(
        ErrorCode::NonestimableDeletion,
        "restriction_controls",
        message,
    )
}

/// Record-level fits without controls.
pub(super) fn record_fits(
    model: &Model,
    sample: &Sample,
    x: &[Vec<f64>],
    restricted: bool,
) -> Result<Vec<[Vec<f64>; 2]>> {
    let means: Vec<Vec<f64>> = x.iter().map(|x| unit_sums(sample, x)).collect();
    let values: Vec<Vec<f64>> = means.iter().map(|x| model.edge_values(x)).collect();
    let fitted: Vec<[Vec<f64>; 2]> = if restricted {
        let mut found = model.images(&values)?;
        for [p, q] in &mut found {
            for (q, p) in q.iter_mut().zip(p.iter()) {
                *q = p - *q;
            }
        }
        found
    } else {
        let found = model.unrestricted(&values)?;
        found.into_iter().map(|x| [x, Vec::new()]).collect()
    };
    let out = fitted.into_par_iter().enumerate().map(|(k, fitted)| {
        fitted.map(|edges| {
            if edges.is_empty() {
                return Vec::new();
            }
            let mut unit = vec![0.0; sample.worker.len()];
            for (e, &[a, b]) in model.network.edge_units.iter().enumerate() {
                let (a, part) = (a as usize, model.part[e]);
                unit[a] = part[0] * edges[e];
                if b != NONE {
                    // The mean of a two-match worker is fitted exactly.
                    let b = b as usize;
                    let level = -part[1] * means[k][a] + part[0] * means[k][b];
                    unit[a] -= part[1] * level;
                    unit[b] = part[1] * edges[e] + part[0] * level;
                }
            }
            let mut out = vec![0.0; x[k].len()];
            for (u, value) in unit.iter().enumerate() {
                let range = sample.start[u]..sample.start[u + 1];
                out[range].fill(value / sample.mass[u].sqrt());
            }
            for w in sample.stayer.windows(2) {
                let own = &x[k][w[0]..w[1]];
                let mean = own.iter().sum::<f64>() / own.len() as f64;
                out[w[0]..w[1]].fill(mean);
            }
            out
        })
    });
    Ok(out.collect())
}

/// Sums over the records of the movers' units over the root of their number.
pub(super) fn unit_sums(sample: &Sample, x: &[f64]) -> Vec<f64> {
    (0..sample.worker.len())
        .map(|u| {
            let own = &x[sample.start[u]..sample.start[u + 1]];
            own.iter().sum::<f64>() / sample.mass[u].sqrt()
        })
        .collect()
}

impl Joint {
    /// `columns` holds the controls by input record.
    pub(super) fn new(model: &Model, sample: &Sample, columns: &[&[f64]]) -> Result<Self> {
        let n = sample.order.len();
        let q = columns.len();
        let scaled: Vec<Vec<f64>> = columns
            .iter()
            .map(|column| {
                let mut x: Vec<f64> = sample.order.iter().map(|&i| column[i]).collect();
                let size = x.iter().fold(0.0_f64, |a, x| a.max(x.abs()));
                let mean = x.iter().sum::<f64>() / n as f64;
                x.iter_mut().for_each(|x| *x -= mean);
                let length = dot(&x, &x).sqrt();
                // A constant has no variation; centring leaves rounding only.
                let some = length > 1e-12 * (n as f64).sqrt() * size;
                x.iter_mut()
                    .for_each(|x| *x = if some { *x / length } else { 0.0 });
                x
            })
            .collect();
        let fits = record_fits(model, sample, &scaled, true)?;
        let mut coefficient = Vec::new();
        let mut basis = [Vec::new(), Vec::new()];
        let mut widths = [0; 2];
        for m in 0..2 {
            let rest: Vec<Vec<f64>> = scaled
                .iter()
                .zip(&fits)
                .map(|(z, fit)| z.iter().zip(&fit[m]).map(|(z, p)| z - p).collect())
                .collect();
            let mut product = vec![0.0; q * q];
            for i in 0..q {
                for j in 0..=i {
                    let x = dot(&rest[i], &rest[j]);
                    (product[i * q + j], product[j * q + i]) = (x, x);
                }
            }
            let (values, vectors) = jacobi_eigen(&product, q);
            if values.iter().any(|&x| !(x <= ABSORBED || x >= IDENTIFIED)) {
                return Err(BackendError::new(
                    ErrorCode::AmbiguousControlBasis,
                    "restriction_controls",
                    "the rank with controls is not determined: a control is nearly a combination of \
                     the others and the worker and firm effects",
                ));
            }
            let kept: Vec<usize> = (0..q).filter(|&k| values[k] >= IDENTIFIED).collect();
            widths[m] = kept.len();
            // Column k of A is sum_i rest_i v_ik / sqrt(value_k).
            let weight: Vec<f64> = (0..q)
                .flat_map(|i| kept.iter().map(move |&k| (i, k)))
                .map(|(i, k)| vectors[i * q + k] / values[k].sqrt())
                .collect();
            let width = kept.len();
            let mut rows = vec![0.0; n * width];
            if width > 0 {
                rows.par_chunks_mut(width).enumerate().for_each(|(r, row)| {
                    for (i, rest) in rest.iter().enumerate() {
                        for (x, w) in row.iter_mut().zip(&weight[i * width..]) {
                            *x += w * rest[r];
                        }
                    }
                });
            }
            basis[m] = rows;
            if m == 0 {
                coefficient = weight;
            }
        }
        if (model.rank + widths[0]).saturating_sub(widths[1]) < 1 {
            return Err(BackendError::new(
                ErrorCode::SingularInformation,
                "restriction_controls",
                "the hypothesis restricts nothing in this sample once the controls are in both models",
            ));
        }
        let mut units = sample.start.clone();
        units.extend_from_slice(&sample.stayer[1..]);
        Ok(Self {
            units,
            movers: sample.worker.len(),
            controls: (0..n)
                .flat_map(|r| scaled.iter().map(move |x| x[r]))
                .collect(),
            width: q,
            basis,
            widths,
            coefficient,
            rank: model.rank + widths[0] - widths[1],
        })
    }

    fn row(&self, m: usize, r: usize) -> &[f64] {
        let width = self.widths[m];
        &self.basis[m][r * width..(r + 1) * width]
    }

    /// A'x over a range of records.
    fn project(&self, m: usize, from: usize, x: &[f64]) -> Vec<f64> {
        let mut out = vec![0.0; self.widths[m]];
        for (r, x) in x.iter().enumerate() {
            for (out, a) in out.iter_mut().zip(self.row(m, from + r)) {
                *out += a * x;
            }
        }
        out
    }

    /// Adds A c on a range of records.
    fn add(&self, m: usize, from: usize, c: &[f64], scale: f64, out: &mut [f64]) {
        for (r, out) in out.iter_mut().enumerate() {
            *out += scale * dot(self.row(m, from + r), c);
        }
    }

    /// The deletion units with their leverages, or the refusal where the others do not predict one.
    /// `ratio` and `inverse` are those of the edges without controls.
    pub(super) fn blocks(
        &self,
        model: &Model,
        ratio: &[f64],
        inverse: &[f64],
    ) -> Result<Vec<Block>> {
        let mut own = vec![[0.0; 2]; self.units.len() - 1];
        for (e, &[a, b]) in model.network.edge_units.iter().enumerate() {
            let maker = 1.0 / inverse[e];
            let gain = ratio[e] * model.rank as f64 * maker;
            let part = model.part[e];
            if b == NONE {
                own[a as usize] = [1.0 - maker, gain];
            } else {
                // The mean of the worker has leverage one.
                own[a as usize] = [1.0 - part[0] * part[0] * maker, part[0] * part[0] * gain];
                own[b as usize] = [1.0 - part[1] * part[1] * maker, part[1] * part[1] * gain];
            }
        }
        // Those of the stayers stay at zero: their mean is no part of either block.
        let size = 1 + self.widths[0];
        own.into_par_iter()
            .enumerate()
            .map(|(g, [leverage, gain])| {
                let range = self.units[g]..self.units[g + 1];
                let first = (leverage.max(0.0) / range.len() as f64).sqrt();
                let mut factor = vec![0.0; size * size];
                for r in range {
                    let row: Vec<f64> = core::iter::once(first)
                        .chain(self.row(0, r).iter().copied())
                        .collect();
                    for i in 0..size {
                        for j in 0..=i {
                            factor[i * size + j] -= row[i] * row[j];
                        }
                    }
                }
                for i in 0..size {
                    factor[i * size + i] += 1.0;
                }
                for i in 0..size {
                    for j in 0..=i {
                        let (a, b) = (
                            &factor[i * size..i * size + j],
                            &factor[j * size..j * size + j],
                        );
                        let rest = factor[i * size + j] - dot(a, b);
                        factor[i * size + j] = if i == j {
                            if rest.is_nan() || rest <= MARGIN {
                                return Err(nonestimable(if g < self.movers {
                                    NO_PREDICTION
                                } else {
                                    "a control, or a combination of the controls, rests on one \
                                     worker who never changes firm, and cannot be estimated without \
                                     that worker"
                                }));
                            }
                            rest.sqrt()
                        } else {
                            rest / factor[j * size + j]
                        };
                    }
                }
                Ok(Block {
                    leverage: leverage.max(0.0),
                    gain,
                    factor,
                })
            })
            .collect()
    }

    /// Exact entries in place of the projected ones for the edges of matches from which the controls
    /// take much of what the effects leave, and their number.
    ///
    /// The least eigenvalue of M_gg is at least the residual share of the match without controls less
    /// the trace of A_g A_g'. Where the trace is small against that share the match has a prediction
    /// without it. Where it is not, the two can cancel, and the error of the projected share decides
    /// about a block that is singular. The share has a relative error of at most sqrt(2 / p) from p
    /// projections: up to one half of it is five of these with 200.
    pub(super) fn exact_ratios(
        &self,
        model: &Model,
        ratios: &mut Ratios,
        probes: usize,
    ) -> Result<usize> {
        const BATCH: usize = 256;
        let most = (1.0 - 5.0 * (2.0 / probes as f64).sqrt()).clamp(0.1, 0.5);
        let taken: Vec<f64> = (0..self.movers)
            .map(|u| {
                let rows = (self.units[u]..self.units[u + 1]).map(|r| self.row(0, r));
                rows.map(|a| dot(a, a)).sum()
            })
            .collect();
        let doubtful = |e: usize| {
            let (units, part) = (model.network.edge_units[e], model.part[e]);
            let left = |k: usize| part[k] * part[k] / ratios.inverse[e];
            taken[units[0] as usize] > most * left(0)
                || (units[1] != NONE && taken[units[1] as usize] > most * left(1))
        };
        let edges: Vec<usize> = (0..model.edges()).filter(|&e| doubtful(e)).collect();
        for some in edges.chunks(BATCH) {
            let ones: Vec<Vec<f64>> = some
                .iter()
                .map(|&e| {
                    let mut x = vec![0.0; model.edges()];
                    x[e] = 1.0;
                    x
                })
                .collect();
            for (&e, [p, q]) in some.iter().zip(model.images(&ones)?) {
                let left = 1.0 - p[e];
                if left.is_nan() || left <= MARGIN {
                    return Err(nonestimable(NO_PREDICTION));
                }
                ratios.replace(e, q[e] / (model.rank as f64 * left), 1.0 / left);
            }
        }
        Ok(edges.len())
    }

    /// M_gg^{-1} x = x + C (I - C'C)^{-1} C'x, of the deviations of x from its mean for a stayer.
    pub(super) fn inverse(&self, block: &Block, from: usize, x: &[f64]) -> Vec<f64> {
        let level = if from < self.units[self.movers] {
            0.0
        } else {
            x.iter().sum::<f64>() / x.len() as f64
        };
        let x: Vec<f64> = x.iter().map(|x| x - level).collect();
        let x = &x[..];
        let size = 1 + self.widths[0];
        let first = (block.leverage / x.len() as f64).sqrt();
        let mut c = vec![first * x.iter().sum::<f64>()];
        c.extend(self.project(0, from, x));
        for i in 0..size {
            c[i] = (c[i] - dot(&block.factor[i * size..i * size + i], &c[..i]))
                / block.factor[i * size + i];
        }
        for i in (0..size).rev() {
            let rest: f64 = (i + 1..size)
                .map(|j| block.factor[j * size + i] * c[j])
                .sum();
            c[i] = (c[i] - rest) / block.factor[i * size + i];
        }
        let mut out: Vec<f64> = x.iter().map(|x| x + first * c[0]).collect();
        self.add(0, from, &c[1..], 1.0, &mut out);
        out
    }

    /// Q_gg x.
    pub(super) fn gain(&self, block: &Block, from: usize, x: &[f64]) -> Vec<f64> {
        let mean = block.gain * x.iter().sum::<f64>() / x.len() as f64;
        let mut out = vec![mean; x.len()];
        for (m, scale) in [(0, 1.0), (1, -1.0)] {
            self.add(m, from, &self.project(m, from, x), scale, &mut out);
        }
        out
    }

    /// Applies `f` to every deletion unit: its number and its records.
    fn by_unit(&self, f: impl Fn(usize, core::ops::Range<usize>) -> Vec<f64> + Sync) -> Vec<f64> {
        let blocks: Vec<Vec<f64>> = (0..self.units.len() - 1)
            .into_par_iter()
            .with_min_len(256)
            .map(|g| f(g, self.units[g]..self.units[g + 1]))
            .collect();
        blocks.concat()
    }

    /// The kernel on the edges with these ratios of the fits without controls: the ratios
    /// E'D E of the edges, the low-rank parts, and for every edge the entry of the kernel with itself,
    /// which is the one between the two matches of a worker.
    pub(super) fn kernel(
        &self,
        model: &Model,
        ratio: &[f64],
        inverse: &[f64],
    ) -> Result<(Vec<f64>, LowRank, Vec<f64>)> {
        let blocks = self.blocks(model, ratio, inverse)?;
        let rank = self.rank as f64;
        let [n, m] = self.widths;
        // Of a unit u: e'D e, the coordinates of e in A and A_R, and A'D'e, e its scaled ones.
        let units: Vec<(f64, [Vec<f64>; 3])> = (0..self.movers)
            .into_par_iter()
            .map(|u| {
                let range = self.units[u]..self.units[u + 1];
                let from = range.start;
                let ones = vec![1.0 / (range.len() as f64).sqrt(); range.len()];
                let shifted = self.gain(&blocks[u], from, &ones);
                let shifted: Vec<f64> = self
                    .inverse(&blocks[u], from, &shifted)
                    .into_iter()
                    .map(|x| x / rank)
                    .collect();
                let coordinates = [
                    self.project(0, from, &ones),
                    self.project(1, from, &ones),
                    self.project(0, from, &shifted),
                ];
                (dot(&ones, &shifted), coordinates)
            })
            .collect();
        let mut low = LowRank {
            widths: self.widths,
            free: Vec::with_capacity(model.edges() * n),
            tied: Vec::with_capacity(model.edges() * m),
            shift: Vec::with_capacity(model.edges() * n),
        };
        let mut own = Vec::with_capacity(model.edges());
        for (e, &[a, b]) in model.network.edge_units.iter().enumerate() {
            let part = model.part[e];
            let (first, other) = (&units[a as usize], units.get(b as usize));
            let second = |x: &dyn Fn(&(f64, [Vec<f64>; 3])) -> f64| other.map_or(0.0, x);
            own.push(part[0] * part[0] * first.0 + part[1] * part[1] * second(&|x| x.0));
            for (k, out) in [&mut low.free, &mut low.tied, &mut low.shift]
                .into_iter()
                .enumerate()
            {
                for j in 0..first.1[k].len() {
                    out.push(part[0] * first.1[k][j] + part[1] * second(&|x| x.1[k][j]));
                }
            }
        }
        let itself = (0..model.edges())
            .map(|e| {
                let maker = 1.0 / inverse[e];
                let gain = ratio[e] * model.rank as f64 * maker;
                gain / rank - own[e] * maker + low.entry(rank, e, e)
            })
            .collect();
        Ok((own, low, itself))
    }

    /// The largest entry of the joint Q on the diagonal, over the edges and the stayers. A stayer counts
    /// with the sum over the records, which is no less than the block's largest eigenvalue, up to one.
    pub(super) fn largest_gain(&self, model: &Model, low: &LowRank, gain: &[f64]) -> f64 {
        let [n, m] = self.widths;
        let square = |x: &[f64]| dot(x, x);
        let edges = (0..model.edges()).map(|e| {
            gain[e] + square(&low.free[e * n..(e + 1) * n]) - square(&low.tied[e * m..(e + 1) * m])
        });
        let stayers = self.units[self.movers..].windows(2).map(|w| {
            let own = (w[0]..w[1]).map(|r| square(self.row(0, r)) - square(self.row(1, r)));
            own.sum::<f64>().min(1.0)
        });
        edges.chain(stayers).fold(0.0, f64::max)
    }

    /// The largest share of one direction of the controls, of what the unrestricted effects leave of
    /// them, that is held by the records of one worker: the largest eigenvalue of A_w'A_w.
    pub(super) fn largest_share(&self, sample: &Sample) -> f64 {
        let width = self.widths[0];
        let mut starts: Vec<usize> = (0..self.movers)
            .filter(|&u| u == 0 || sample.worker[u] != sample.worker[u - 1])
            .map(|u| self.units[u])
            .collect();
        starts.extend_from_slice(&sample.stayer);
        // The trace is no smaller, so the workers after the first one with a smaller trace do not count.
        let mut workers: Vec<(f64, usize)> = starts
            .par_windows(2)
            .enumerate()
            .map(|(k, w)| {
                let rows = &self.basis[0][w[0] * width..w[1] * width];
                (dot(rows, rows), k)
            })
            .collect();
        workers.sort_unstable_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
        let mut most = 0.0_f64;
        for (trace, k) in workers {
            if trace <= most {
                break;
            }
            let rows: Vec<&[f64]> = (starts[k]..starts[k + 1]).map(|r| self.row(0, r)).collect();
            let size = rows.len().min(width);
            let product: Vec<f64> = (0..size * size)
                .map(|k| {
                    let (i, j) = (k / size, k % size);
                    if size == width {
                        rows.iter().map(|a| a[i] * a[j]).sum()
                    } else {
                        dot(rows[i], rows[j])
                    }
                })
                .collect();
            let (values, _) = jacobi_eigen(&product, size);
            most = values.into_iter().fold(most, f64::max);
        }
        most
    }

    /// Fits of the outcome in both models: the residuals of the joint unrestricted fit, Q y, and the
    /// outcome net of the fitted controls.
    pub(super) fn fits(&self, model: &Model, sample: &Sample, y: &[f64]) -> Result<[Vec<f64>; 3]> {
        let found = record_fits(model, sample, &[y.to_vec()], true)?;
        let [free, tied] = &found[0];
        let [a, b] = [0, 1].map(|m| self.project(m, 0, y));
        let mut residual: Vec<f64> = y.iter().zip(free).map(|(y, p)| y - p).collect();
        self.add(0, 0, &a, -1.0, &mut residual);
        let mut gain: Vec<f64> = free.iter().zip(tied).map(|(p, r)| p - r).collect();
        self.add(0, 0, &a, 1.0, &mut gain);
        self.add(1, 0, &b, -1.0, &mut gain);
        let q = self.width;
        let fitted: Vec<f64> = (0..q)
            .map(|i| dot(&self.coefficient[i * a.len()..(i + 1) * a.len()], &a))
            .collect();
        let net = y
            .iter()
            .zip(self.controls.chunks(q))
            .map(|(y, z)| y - dot(z, &fitted))
            .collect();
        Ok([residual, gain, net])
    }

    /// The statistic's correction, and the loads and leave-out residuals of the outcome by edge.
    pub(super) fn outcome(
        &self,
        model: &Model,
        sample: &Sample,
        blocks: &[Block],
        y: &[f64],
        [residual, gain, net]: &[Vec<f64>; 3],
    ) -> Result<(f64, Outcome)> {
        let rank = self.rank as f64;
        let left = self.by_unit(|g, x| self.inverse(&blocks[g], x.start, &residual[x.clone()]));
        // D e and D'y.
        let corrected = self.by_unit(|g, x| self.gain(&blocks[g], x.start, &left[x.clone()]));
        let shifted = self.by_unit(|g, x| {
            let own = self.gain(&blocks[g], x.start, &y[x.clone()]);
            self.inverse(&blocks[g], x.start, &own)
        });
        let [correction] = sums(y.len(), |r| [y[r] * corrected[r] / rank]);
        // K y = Q y / r - (D e + M D'y) / 2.
        let fitted = record_fits(model, sample, &[shifted.clone()], false)?;
        let a = self.project(0, 0, &shifted);
        let mut maker: Vec<f64> = shifted
            .iter()
            .zip(&fitted[0][0])
            .map(|(x, p)| x - p)
            .collect();
        self.add(0, 0, &a, -1.0, &mut maker);
        let load: Vec<f64> = (0..y.len())
            .map(|r| (gain[r] - 0.5 * (corrected[r] + maker[r])) / rank)
            .collect();
        let [units, loads, lefts] = [net, &load, &left].map(|x| unit_sums(sample, x));
        // Loads times the deviations of the outcomes from the match means.
        let within: Vec<f64> = (0..self.movers)
            .map(|u| {
                let mean = units[u] / sample.mass[u].sqrt();
                (sample.start[u]..sample.start[u + 1])
                    .map(|r| load[r] * (net[r] - mean))
                    .sum()
            })
            .collect();
        let mut out = Outcome {
            value: model.edge_values(&units),
            shifted: norm(&shifted) / rank,
            ..Outcome::default()
        };
        for (e, &[a, b]) in model.network.edge_units.iter().enumerate() {
            let (a, part) = (a as usize, model.part[e]);
            let first = loads[a] / part[0];
            if b == NONE {
                out.load.push(first);
                out.within.push(within[a]);
            } else {
                // The two matches have the loads of a contrast only nearly. For a contrast with
                // the variance t, l_a^2 v_a + l_b^2 v_b is at most t max(l_a^2 / k_a^2, l_b^2 / k_b^2).
                let second = loads[b as usize] / part[1];
                out.load.push(if second.abs() > first.abs() {
                    second
                } else {
                    first
                });
                out.within.push(within[a] + within[b as usize]);
            }
            out.left_out
                .push(lefts[a] * model.root[e] / sample.mass[a].sqrt());
        }
        // One square per stayer.
        let stayers = &self.units[self.movers..];
        [out.stayers] = sums(stayers.len() - 1, |k| {
            let own = stayers[k]..stayers[k + 1];
            [(2.0 * dot(&load[own.clone()], &left[own])).powi(2)]
        });
        Ok((correction, out))
    }
}
