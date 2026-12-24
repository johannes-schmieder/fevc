// SPDX-License-Identifier: MIT

//! What the fitted coefficients of the controls take from the variance estimate.
//!
//! The predictions of the variance work on the outcomes net of the fitted controls and count the
//! coefficients as known. The loads and both residuals of a unit then share the errors of the
//! coefficients, and the estimate can be too small on average where a control rests on few movers. No
//! estimate without this error is within reach. Its size in the design at hand is: with independent
//! standard normal outcomes the coefficients are known, they are zero, and the mean of the estimate with
//! fitted ones over that with known ones is the ratio found here by simulation. The variance is divided
//! by it where it is below one. This is exact for errors that are normal with one variance, under the
//! hypothesis, and a correction of the right size otherwise. It is the ratio of the means of the estimate
//! itself, before one that is not positive is replaced, since the errors of the coefficients take from the
//! estimate and the replacement hides it. With several choices of the predictions it is that of the mean of
//! their estimates.

use rayon::prelude::*;

use super::joint::Joint;
use super::variance::{ExactRows, FirstTerm, PairTerms, Products};
use super::{mean, mixed, RestrictionTest};
use crate::error::Result;
use crate::rng::{CounterRng, ProbeDomain};
use crate::split_panel::choices::mixing;

/// Largest share of a direction of the controls in one worker without a look at the ratio.
pub(super) const SHARE_LIMIT: f64 = 0.1;
/// The draws have a seed of their own, so that the ratio does not move with that of the test.
const SEED: u64 = 0x4445_5349_474E_0001;
/// Outcomes drawn at first. As many as there are follow until the ratio has the standard error `ENOUGH`:
/// on panels with many units the first are enough, where a few units carry the estimate it can take
/// many. All outcomes of a time go through the pairs of units at once, since the predictions made for
/// pairs can take longer than the rest.
const BATCH: usize = 16;
/// Bytes for the products of the outcomes of a time.
const PRODUCTS: usize = 1 << 29;
pub(super) const ENOUGH: f64 = 0.02;

/// Most outcomes drawn on a panel with this many records.
pub(super) fn most(records: usize) -> usize {
    (20_000_000 / records.max(1)).clamp(256, 1_024)
}
/// Draws of signs for the sum over pairs of one outcome.
const SIGNS: usize = 2;

/// Mean variance estimate with fitted over that with known coefficients.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DesignRatio {
    pub ratio: f64,
    /// Its standard error from the outcomes drawn.
    pub error: f64,
    pub draws: usize,
}

impl DesignRatio {
    /// The ratio of the means of the two columns.
    fn new(found: &[[f64; 2]]) -> Self {
        let n = found.len() as f64;
        let mean = [0, 1].map(|k| found.iter().map(|x| x[k]).sum::<f64>() / n);
        let ratio = mean[0] / mean[1];
        let square: f64 = found.iter().map(|x| (x[0] - ratio * x[1]).powi(2)).sum();
        Self {
            ratio,
            error: (square / (n * (n - 1.0))).sqrt() / mean[1].abs(),
            draws: found.len(),
        }
    }

    /// What the variance is divided by, or none where the ratio is not above its own noise.
    pub(super) fn divisor(&self) -> Option<f64> {
        (self.ratio > 3.0 * self.error).then(|| self.ratio.min(1.0))
    }

    /// Linear systems solved for the ratio.
    pub(super) fn solves(&self) -> u64 {
        (self.draws * (2 + 2 + 12 * SIGNS)) as u64
    }
}

impl RestrictionTest {
    pub(super) fn design_ratio(
        &self,
        joint: &Joint,
        enough: f64,
        most: usize,
    ) -> Result<DesignRatio> {
        let (exact, diagonal) = (ExactRows::default(), self.diagonal());
        let kernel = self.on_pairs(&exact, &diagonal);
        // One set of blocks for all draws: with many controls they are large.
        let blocks = joint.blocks(&self.model, &self.ratios.ratio, &self.ratios.inverse)?;
        let n = self.sample.order.len();
        let normals = CounterRng::new(SEED);
        let normal = |draw: usize, i: usize| {
            let uniform = |k| {
                let word = normals.word(ProbeDomain::Diagnostic, draw as u64, i as u64, k);
                ((word >> 11) as f64 + 0.5) / (1_u64 << 53) as f64
            };
            (-2.0 * uniform(0).ln()).sqrt() * (core::f64::consts::TAU * uniform(1)).cos()
        };
        let mut found: Vec<[f64; 2]> = Vec::new();
        loop {
            let from = found.len();
            let choices = 1 + self.further.len();
            let room = PRODUCTS / (2 * choices * Products::BYTES * self.model.edges());
            let next = from.max(BATCH).min(room.max(BATCH)).min(most - from);
            // First term less the separable part of the pair term, with fitted and with known coefficients,
            // on average over the choices of the predictions.
            let drawn: Vec<([Vec<Products>; 2], [f64; 2])> = (from..from + next)
                .into_par_iter()
                .map(|draw| {
                    let mut y: Vec<f64> = (0..n).map(|i| normal(draw, i)).collect();
                    if self.options.center {
                        let mean = y.iter().sum::<f64>() / n as f64;
                        y.iter_mut().for_each(|y| *y -= mean);
                    }
                    let [residual, gain, net] = joint.fits(&self.model, &self.sample, &y)?;
                    let signs = CounterRng::new(SEED + 1 + draw as u64);
                    let weights = mixing(SIGNS, choices, SEED + 1 + draw as u64);
                    let of = |net: Vec<f64>| -> Result<(Vec<Products>, f64)> {
                        let fits = [residual.clone(), gain.clone(), net];
                        let (_, own) =
                            joint.outcome(&self.model, &self.sample, &blocks, &y, &fits)?;
                        let products = self.products(&own.value, &self.ratios.inverse);
                        let a: Vec<&[f64]> = products.iter().map(|x| &x.first[..]).collect();
                        let mut pairs = -mean(a.iter().map(|a| self.itself(a)));
                        // Every draw of signs for a mixture of the choices (`mixing`).
                        for (k, weights) in weights.iter().enumerate() {
                            let a = mixed(&a, weights);
                            let (sum, _) = self.signed(&kernel, &[&a], &a, signs, k)?;
                            pairs += sum[0] / SIGNS as f64;
                        }
                        let first = FirstTerm::mean(&self.first_terms(&products, &own)).total();
                        Ok((products, first - 2.0 * pairs))
                    };
                    let ((a, x), (b, z)) = (of(net)?, of(y.clone())?);
                    Ok(([a, b], [x, z]))
                })
                .collect::<Result<_>>()?;
            let mut parts = Vec::with_capacity(next);
            let mut products: Vec<Vec<Products>> = (0..choices).map(|_| Vec::new()).collect();
            for (own, part) in drawn {
                parts.push(part);
                for own in own {
                    for (products, own) in products.iter_mut().zip(own) {
                        products.push(own);
                    }
                }
            }
            let pairs = self.pair_terms(&kernel, &products)?;
            for (draw, part) in parts.iter().enumerate() {
                found.push([0, 1].map(|k| {
                    let own = |x: &Vec<PairTerms>| {
                        let x = &x[2 * draw + k];
                        x.dependence + x.correction
                    };
                    part[k] - 2.0 * mean(pairs.iter().map(own))
                }));
            }
            let out = DesignRatio::new(&found);
            if out.error <= enough || found.len() >= most {
                return Ok(out);
            }
        }
    }
}
