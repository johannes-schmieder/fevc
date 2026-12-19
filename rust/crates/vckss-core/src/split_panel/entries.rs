// SPDX-License-Identifier: MIT

//! Kernel entries between movers' units on a list of pairs fixed by the network.
//!
//! The leverage and target projections of the point estimate give, for a probe q, the values
//! p = sqrt(f) (a_w + b_j) of every unit, with E[p_u p_v] = P_uv and, for the worker and firm
//! sides of a target probe, the entries of B of the three primitive targets. The products are
//! accumulated on the listed pairs while the probes are solved. The two halves of the probes
//! are kept apart, so a product of two entries with one factor from each half is unbiased.

use rayon::prelude::*;

use crate::error::{BackendError, ErrorCode, Result};

/// P for each half of the probes.
pub type Leverage = [f32; 2];
/// The worker, firm and covariance entries of B for each half of the probes.
pub type Target = [[f32; 2]; 3];

const BLOCK: usize = 2_048;

/// An empty vector with room for `count` values, or an error where the memory is not to be had:
/// the request can exceed what the machine has, which must not end the calling process.
fn reserved<T>(count: usize, what: &str) -> Result<Vec<T>> {
    let mut out = Vec::new();
    out.try_reserve_exact(count).map_err(|_| {
        BackendError::new(
            ErrorCode::AllocationFailed,
            "split_panel",
            format!("could not allocate {count} {what}"),
        )
    })?;
    Ok(out)
}

/// `count` default values. The threads of the caller write them, as they are the ones that use
/// the memory.
pub(super) fn zeroed<T: Clone + Default + Send>(count: usize, what: &str) -> Result<Vec<T>> {
    let mut out = reserved(count, what)?;
    out.par_extend(rayon::iter::repeat_n(T::default(), count));
    Ok(out)
}

/// Values of one batch of probes, unit by unit.
fn batch(
    units: usize,
    width: usize,
    value: impl Fn(usize, usize) -> f64 + Sync,
) -> Result<Vec<f32>> {
    let mut rows = reserved(units * width, "probe values of the mover units")?;
    rows.par_extend(
        (0..units * width)
            .into_par_iter()
            .with_min_len((width * BLOCK).max(1))
            .map(|k| value(k % width, k / width) as f32),
    );
    Ok(rows)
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

/// One batch of leverage probes; `value(column, unit)` is sqrt(f) times the prediction. The
/// result adds the batch to the entry of a pair of units.
pub(super) fn leverage_batch(
    units: usize,
    (first, width, probes): (usize, usize, usize),
    value: impl Fn(usize, usize) -> f64 + Sync,
) -> Result<impl Fn(&mut Leverage, u32, u32) + Sync> {
    let rows = batch(units, width, value)?;
    let half = halves(first, width, probes);
    Ok(move |entry: &mut Leverage, u: u32, v: u32| {
        let (u, v) = (u as usize * width, v as usize * width);
        for h in 0..2 {
            let (x, y) = (&rows[u..u + width], &rows[v..v + width]);
            entry[h] += dot(&x[half[h].clone()], &y[half[h].clone()]);
        }
    })
}

/// One batch of target probes with the worker-side and firm-side values.
pub(super) fn target_batch(
    units: usize,
    (first, width, probes): (usize, usize, usize),
    worker: impl Fn(usize, usize) -> f64 + Sync,
    firm: impl Fn(usize, usize) -> f64 + Sync,
) -> Result<impl Fn(&mut Target, u32, u32) + Sync> {
    let (w, f) = (batch(units, width, worker)?, batch(units, width, firm)?);
    let half = halves(first, width, probes);
    Ok(move |entry: &mut Target, u: u32, v: u32| {
        let (u, v) = (u as usize * width, v as usize * width);
        let (wu, wv) = (&w[u..u + width], &w[v..v + width]);
        let (fu, fv) = (&f[u..u + width], &f[v..v + width]);
        for h in 0..2 {
            let c = half[h].clone();
            entry[0][h] += dot(&wu[c.clone()], &wv[c.clone()]);
            entry[1][h] += dot(&fu[c.clone()], &fv[c.clone()]);
            entry[2][h] +=
                0.5 * (dot(&wu[c.clone()], &fv[c.clone()]) + dot(&fu[c.clone()], &wv[c]));
        }
    })
}
