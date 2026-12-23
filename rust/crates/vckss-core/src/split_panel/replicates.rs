// SPDX-License-Identifier: MIT

//! The projected geometry of the movers' units with one group of projections left out.
//!
//! The leave-out ratios and residuals behind the first term come from the point estimate's
//! projections. For the noise that they bring into a variance estimate the leverage and the target
//! projections are cut into the same number of groups of consecutive ones, and the sums behind
//! the diagonal entries of every mover's unit are kept by group, and those of the stayers' records in
//! which the noise of the ratio can matter: it enters a record's own load alone, in proportion to the
//! record's outcome, and is lost in the sum unless that is large. The estimate is then evaluated again
//! without each group, a jackknife over the groups.

use rayon::prelude::*;

use super::entries::zeroed;
use crate::error::Result;

/// Groups of projections, or as many as there are projections. The spread over the eight has seven
/// degrees of freedom; sixteen take twice the solves and are little steadier (development runs in
/// `fevc/docs/SPLIT_INFERENCE.md`).
const GROUPS: usize = 8;

/// Units that one thread takes at a time.
const BLOCK: usize = 1_024;

#[derive(Debug)]
pub(super) struct Groups {
    /// Number of leverage and of target projections.
    probes: [usize; 2],
    /// By unit and group: the sums of the squares of the unit's prediction p and of a - p, with a
    /// the sum of the projection's signs over the records of the unit over the root of their number.
    leverage: Vec<[f32; 2]>,
    /// Likewise the sums of the products of the worker and firm sides of the target projections:
    /// worker with worker, firm with firm, worker with firm.
    target: Vec<[f32; 3]>,
}

/// What leaving out one group changes, by mover unit and then by kept stayer's record.
#[derive(Debug)]
pub struct Without {
    /// The leverage P_uu less the one from all projections.
    pub leverage: Vec<f64>,
    /// The leave-out factor 1 / M_uu over the one from all projections.
    pub maker: Vec<f64>,
    /// The diagonal entries of B of the three primitive targets less those from all projections.
    pub target: [Vec<f64>; 3],
}

fn count(probes: usize) -> usize {
    GROUPS.min(probes)
}

fn group(probe: usize, probes: usize) -> usize {
    probe * count(probes) / probes
}

/// Adds the products `value(column, unit)` of a batch of projections, one projection after the other
/// for every unit, so that the sums do not depend on the widths of the batches.
fn accumulate<const N: usize>(
    sums: &mut [[f32; N]],
    (first, width, probes): (usize, usize, usize),
    value: impl Fn(usize, usize) -> [f64; N] + Sync,
) {
    sums.par_chunks_mut(GROUPS * BLOCK)
        .enumerate()
        .for_each(|(block, sums)| {
            for (k, sums) in sums.chunks_mut(GROUPS).enumerate() {
                for column in 0..width {
                    let sum = &mut sums[group(first + column, probes)];
                    for (sum, x) in sum.iter_mut().zip(value(column, block * BLOCK + k)) {
                        *sum += x as f32;
                    }
                }
            }
        });
}

impl Groups {
    pub(super) fn new(units: usize) -> Result<Self> {
        Ok(Self {
            probes: [0; 2],
            leverage: zeroed(units * GROUPS, "leverage sums of the units")?,
            target: zeroed(units * GROUPS, "target sums of the units")?,
        })
    }

    pub(super) fn bytes(&self) -> u64 {
        (size_of_val(&self.leverage[..]) + size_of_val(&self.target[..])) as u64
    }

    /// `value(column, unit)` is p and a - p.
    pub(super) fn add_leverage(
        &mut self,
        batch: (usize, usize, usize),
        value: impl Fn(usize, usize) -> [f64; 2] + Sync,
    ) {
        self.probes[0] = batch.2;
        accumulate(&mut self.leverage, batch, |c, u| value(c, u).map(|x| x * x));
    }

    /// `value(column, unit)` is the worker and the firm side.
    pub(super) fn add_target(
        &mut self,
        batch: (usize, usize, usize),
        value: impl Fn(usize, usize) -> [f64; 2] + Sync,
    ) {
        self.probes[1] = batch.2;
        accumulate(&mut self.target, batch, |c, u| {
            let [w, f] = value(c, u);
            [w * w, f * f, w * f]
        });
    }

    /// Number of groups: none without projections of either kind.
    pub(super) fn len(&self) -> usize {
        let [leverage, target] = self.probes.map(count);
        leverage.min(target)
    }

    pub(super) fn without(&self, g: usize) -> Without {
        // The leverage estimate is the share of the squares of p in those of p and of a - p.
        let share = |sums: &[[f32; 2]], keep: &dyn Fn(usize) -> bool| -> f64 {
            let mut sum = [0.0_f64; 2];
            for (_, x) in sums.iter().enumerate().filter(|x| keep(x.0)) {
                sum = [sum[0] + f64::from(x[0]), sum[1] + f64::from(x[1])];
            }
            sum[0] / (sum[0] + sum[1])
        };
        let found: Vec<[f64; 2]> = self
            .leverage
            .par_chunks(GROUPS)
            .map(|sums| {
                let (all, rest) = (share(sums, &|_| true), share(sums, &|k| k != g));
                let factor = (1.0 - all) / (1.0 - rest);
                if factor.is_finite() && factor > 0.0 {
                    [rest - all, factor]
                } else {
                    [0.0, 1.0]
                }
            })
            .collect();
        let probes = self.probes[1];
        let own = (0..probes).filter(|&k| group(k, probes) == g).count();
        let (total, left) = (probes as f64, (probes - own) as f64);
        let target = [0, 1, 2].map(|t| {
            self.target
                .par_chunks(GROUPS)
                .map(|sums| {
                    let all: f64 = sums.iter().map(|x| f64::from(x[t])).sum();
                    (all - f64::from(sums[g][t])) / left - all / total
                })
                .collect()
        });
        Without {
            leverage: found.iter().map(|x| x[0]).collect(),
            maker: found.iter().map(|x| x[1]).collect(),
            target,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sums by group give the estimates from the projections that are left, whatever the
    /// widths of the batches, down to the last bit.
    #[test]
    fn a_group_left_out_leaves_the_estimates_of_the_other_projections() {
        const UNITS: usize = 5;
        for probes in [4, 21, 200] {
            let x = |j: usize, u: usize, s: usize| ((7 * j + 13 * u + 29 * s) as f64).sin();
            let fill = |width: usize| {
                let mut out = Groups::new(UNITS).unwrap();
                for first in (0..probes).step_by(width) {
                    let batch = (first, width.min(probes - first), probes);
                    out.add_leverage(batch, |c, u| [0, 1].map(|s| x(first + c, u, s)));
                    out.add_target(batch, |c, u| [2, 3].map(|s| x(first + c, u, s)));
                }
                out
            };
            let groups = fill(probes);
            assert_eq!(groups.len(), probes.min(8));
            for g in 0..groups.len() {
                let found = groups.without(g);
                let other = fill(3).without(g);
                assert_eq!(found.leverage, other.leverage);
                assert_eq!(found.maker, other.maker);
                assert_eq!(found.target, other.target);
                for u in 0..UNITS {
                    let mean = |keep: &dyn Fn(usize) -> bool, a: usize, b: usize| {
                        let kept: Vec<usize> = (0..probes).filter(|&j| keep(j)).collect();
                        kept.iter().map(|&j| x(j, u, a) * x(j, u, b)).sum::<f64>()
                            / kept.len() as f64
                    };
                    let all = |_: usize| true;
                    let rest = |j: usize| j * groups.len() / probes != g;
                    let leverage = |keep: &dyn Fn(usize) -> bool| {
                        let (p, m) = (mean(keep, 0, 0), mean(keep, 1, 1));
                        p / (p + m)
                    };
                    let (p, q) = (leverage(&all), leverage(&rest));
                    assert!((found.leverage[u] - (q - p)).abs() < 1e-5);
                    assert!((found.maker[u] - (1.0 - p) / (1.0 - q)).abs() < 1e-4);
                    for (t, (a, b)) in [(2, 2), (3, 3), (2, 3)].into_iter().enumerate() {
                        let expected = mean(&rest, a, b) - mean(&all, a, b);
                        assert!((found.target[t][u] - expected).abs() < 1e-5);
                    }
                }
            }
        }
    }
}
