// SPDX-License-Identifier: MIT

//! Kernel entries between movers' units on a list of pairs fixed by the network.
//!
//! The leverage and target projections of the point estimate give, for a probe q, the values
//! p = sqrt(f) (a_w + b_j) of every unit, with E[p_u p_v] = P_uv and, for the worker and firm
//! sides of a target probe, the entries of B of the three primitive targets. The products are
//! accumulated on the listed pairs while the probes are solved. The two halves of the probes
//! are kept apart, so a product of two entries with one factor from each half is unbiased.

use rayon::prelude::*;

/// P and the worker, firm and covariance entries of B, for each half of the probes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Entry {
    pub p: [f32; 2],
    pub b: [[f32; 2]; 3],
}

const BLOCK: usize = 2_048;

/// Values of one batch of probes, unit by unit.
fn batch(units: usize, width: usize, value: impl Fn(usize, usize) -> f64 + Sync) -> Vec<f32> {
    let mut rows = vec![0.0_f32; units * width];
    rows.par_chunks_mut(width * BLOCK)
        .enumerate()
        .for_each(|(block, rows)| {
            for (local, row) in rows.chunks_mut(width).enumerate() {
                for (column, x) in row.iter_mut().enumerate() {
                    *x = value(column, block * BLOCK + local) as f32;
                }
            }
        });
    rows
}

#[inline]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sum = [0.0_f32; 8];
    let (x, y) = (a.chunks_exact(8), b.chunks_exact(8));
    let tail: f32 = x
        .remainder()
        .iter()
        .zip(y.remainder())
        .map(|(p, q)| p * q)
        .sum();
    for (p, q) in x.zip(y) {
        for k in 0..8 {
            sum[k] += p[k] * q[k];
        }
    }
    sum.iter().sum::<f32>() + tail
}

/// Columns of a batch that starts at `first` in each half of `probes`.
fn halves(first: usize, width: usize, probes: usize) -> [core::ops::Range<usize>; 2] {
    let cut = (probes / 2).clamp(first, first + width) - first;
    [0..cut, cut..width]
}

/// Adds one batch of leverage probes; `value(column, unit)` is sqrt(f) times the prediction.
pub(super) fn add_leverage(
    entries: &mut [Entry],
    pair: impl Fn(usize) -> (u32, u32) + Sync,
    units: usize,
    (first, width, probes): (usize, usize, usize),
    value: impl Fn(usize, usize) -> f64 + Sync,
) {
    let rows = batch(units, width, value);
    let half = halves(first, width, probes);
    entries
        .par_chunks_mut(BLOCK)
        .enumerate()
        .for_each(|(block, entries)| {
            for (local, entry) in entries.iter_mut().enumerate() {
                let (u, v) = pair(block * BLOCK + local);
                let (u, v) = (u as usize * width, v as usize * width);
                for h in 0..2 {
                    let (x, y) = (&rows[u..u + width], &rows[v..v + width]);
                    entry.p[h] += dot(&x[half[h].clone()], &y[half[h].clone()]);
                }
            }
        });
}

/// Adds one batch of target probes with the worker-side and firm-side values.
pub(super) fn add_target(
    entries: &mut [Entry],
    pair: impl Fn(usize) -> (u32, u32) + Sync,
    units: usize,
    (first, width, probes): (usize, usize, usize),
    worker: impl Fn(usize, usize) -> f64 + Sync,
    firm: impl Fn(usize, usize) -> f64 + Sync,
) {
    let (w, f) = (batch(units, width, worker), batch(units, width, firm));
    let half = halves(first, width, probes);
    entries
        .par_chunks_mut(BLOCK)
        .enumerate()
        .for_each(|(block, entries)| {
            for (local, entry) in entries.iter_mut().enumerate() {
                let (u, v) = pair(block * BLOCK + local);
                let (u, v) = (u as usize * width, v as usize * width);
                let (wu, wv) = (&w[u..u + width], &w[v..v + width]);
                let (fu, fv) = (&f[u..u + width], &f[v..v + width]);
                for h in 0..2 {
                    let c = half[h].clone();
                    entry.b[0][h] += dot(&wu[c.clone()], &wv[c.clone()]);
                    entry.b[1][h] += dot(&fu[c.clone()], &fv[c.clone()]);
                    entry.b[2][h] +=
                        0.5 * (dot(&wu[c.clone()], &fv[c.clone()]) + dot(&fu[c.clone()], &wv[c]));
                }
            }
        });
}
