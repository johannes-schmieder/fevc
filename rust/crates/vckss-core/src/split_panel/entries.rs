// SPDX-License-Identifier: MIT

//! Kernel entries between movers' units on a list of pairs fixed by the network.
//!
//! The leverage and target projections of the point estimate give, for a probe q, the values
//! p = sqrt(f) (a_w + b_j) of every unit, with E[p_u p_v] = P_uv and, for the worker and firm
//! sides of a target probe, the entries of B of the three primitive targets. The products are
//! accumulated on the listed pairs while the probes are solved. The two halves of the probes
//! are kept apart, so a product of two entries with one factor from each half is unbiased.

use core::ops::Range;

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

/// Projections are summed in blocks of this many consecutive ones, counted from the first of
/// each half, and the blocks of a pair are added to its entries in their order. The sums then
/// follow one tree whatever the widths of the batches in which the projections arrive, and so
/// do not depend on the number of threads or on the memory budget that set those widths. Eight
/// fills the lanes of `dot`.
pub(super) const PROBE_BLOCK: usize = 8;

/// The projections of a block that a batch left incomplete, kept for the next batch.
#[derive(Debug, Default)]
pub(super) struct Carry {
    /// First projection of the next batch.
    next: usize,
    width: usize,
    /// Values on the mover units, unit by unit, for each side of the projections.
    values: Vec<Vec<f32>>,
}

impl Carry {
    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.width == 0
    }
}

/// The complete blocks of the columns from projection `start` on, as (half, columns) with the
/// blocks of a half joined, and the number of columns that they cover. The blocks of a range
/// are its chunks of `PROBE_BLOCK`: it starts at a block, and only the last block of a half is
/// shorter.
fn blocks(
    start: usize,
    width: usize,
    probes: usize,
) -> Result<(Vec<(usize, Range<usize>)>, usize)> {
    let middle = probes / 2;
    let (mut out, mut at): (Vec<(usize, Range<usize>)>, usize) = (Vec::new(), start);
    while at < start + width {
        let (h, from, end) = if at < middle {
            (0, 0, middle)
        } else {
            (1, middle, probes)
        };
        if (at - from) % PROBE_BLOCK != 0 {
            return Err(BackendError::invariant(
                "split_panel",
                "the projections of the pass came out of order",
            ));
        }
        let next = (at + PROBE_BLOCK).min(end);
        if next > start + width {
            break;
        }
        match out.last_mut() {
            Some((last, columns)) if *last == h => columns.end = next - start,
            _ => out.push((h, at - start..next - start)),
        }
        at = next;
    }
    Ok((out, at - start))
}

/// A batch of projections with the carry before it: the values of every side, unit by unit,
/// the number of columns of a unit and the complete blocks. The incomplete block at the end
/// becomes the carry.
struct Joined {
    rows: Vec<Vec<f32>>,
    width: usize,
    blocks: Vec<(usize, Range<usize>)>,
}

/// `value(side, column, unit)` gives the values of the batch.
fn join(
    units: usize,
    (first, width, probes): (usize, usize, usize),
    carry: &mut Carry,
    (sides, value): (usize, impl Fn(usize, usize, usize) -> f64 + Sync),
) -> Result<Joined> {
    let held = carry.width;
    if first != carry.next || first + width > probes {
        return Err(BackendError::invariant(
            "split_panel",
            "the projections of the pass came out of order",
        ));
    }
    let (start, total) = (first - held, held + width);
    let (blocks, done) = blocks(start, total, probes)?;
    let old = std::mem::take(carry);
    let mut rows = Vec::with_capacity(sides);
    for s in 0..sides {
        let kept = old.values.get(s).map_or(&[][..], Vec::as_slice);
        let mut out = reserved(units * total, "probe values of the mover units")?;
        out.par_extend(
            (0..units * total)
                .into_par_iter()
                .with_min_len((total * BLOCK).max(1))
                .map(|k| {
                    let (j, u) = (k % total, k / total);
                    if j < held {
                        kept[u * held + j]
                    } else {
                        value(s, j - held, u) as f32
                    }
                }),
        );
        rows.push(out);
    }
    drop(old);
    let left = total - done;
    let mut values = Vec::new();
    if left > 0 {
        for x in &rows {
            let mut out = reserved(units * left, "probe values of the mover units")?;
            out.par_extend(
                (0..units * left)
                    .into_par_iter()
                    .with_min_len((left * BLOCK).max(1))
                    .map(|k| x[(k / left) * total + done + k % left]),
            );
            values.push(out);
        }
    }
    *carry = Carry {
        next: first + width,
        width: left,
        values,
    };
    Ok(Joined {
        rows,
        width: total,
        blocks,
    })
}

/// Sum of the products of two units' values over one block, in a fixed tree. A block that
/// ends a half may be shorter; its missing products are zeros.
#[inline]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut p = [0.0_f32; PROBE_BLOCK];
    if let (Ok(a), Ok(b)) = (
        <&[f32; PROBE_BLOCK]>::try_from(a),
        <&[f32; PROBE_BLOCK]>::try_from(b),
    ) {
        for k in 0..PROBE_BLOCK {
            p[k] = a[k] * b[k];
        }
    } else {
        for ((p, a), b) in p.iter_mut().zip(a).zip(b) {
            *p = a * b;
        }
    }
    ((p[0] + p[1]) + (p[2] + p[3])) + ((p[4] + p[5]) + (p[6] + p[7]))
}

/// One batch of leverage probes; `value(column, unit)` is sqrt(f) times the prediction. The
/// result adds the complete blocks of the batch to the entry of a pair of units, and is `None`
/// when the batch completes no block.
pub(super) fn leverage_batch(
    units: usize,
    batch: (usize, usize, usize),
    carry: &mut Carry,
    value: impl Fn(usize, usize) -> f64 + Sync,
) -> Result<Option<impl Fn(&mut Leverage, u32, u32) + Sync>> {
    let Joined {
        rows,
        width,
        blocks,
    } = join(units, batch, carry, (1, |_, c, u| value(c, u)))?;
    if blocks.is_empty() {
        return Ok(None);
    }
    let [rows]: [Vec<f32>; 1] = rows.try_into().expect("one side");
    Ok(Some(move |entry: &mut Leverage, u: u32, v: u32| {
        let (u, v) = (u as usize * width, v as usize * width);
        let (x, y) = (&rows[u..u + width], &rows[v..v + width]);
        for (h, c) in &blocks {
            let (x, y) = (&x[c.clone()], &y[c.clone()]);
            for (a, b) in x.chunks(PROBE_BLOCK).zip(y.chunks(PROBE_BLOCK)) {
                entry[*h] += dot(a, b);
            }
        }
    }))
}

/// One batch of target probes with the worker-side and firm-side values.
pub(super) fn target_batch(
    units: usize,
    batch: (usize, usize, usize),
    carry: &mut Carry,
    worker: impl Fn(usize, usize) -> f64 + Sync,
    firm: impl Fn(usize, usize) -> f64 + Sync,
) -> Result<Option<impl Fn(&mut Target, u32, u32) + Sync>> {
    let Joined {
        rows,
        width,
        blocks,
    } = join(
        units,
        batch,
        carry,
        (2, |s, c, u| if s == 0 { worker(c, u) } else { firm(c, u) }),
    )?;
    if blocks.is_empty() {
        return Ok(None);
    }
    let [w, f]: [Vec<f32>; 2] = rows.try_into().expect("two sides");
    Ok(Some(move |entry: &mut Target, u: u32, v: u32| {
        let (u, v) = (u as usize * width, v as usize * width);
        let (wu, wv) = (&w[u..u + width], &w[v..v + width]);
        let (fu, fv) = (&f[u..u + width], &f[v..v + width]);
        for (h, c) in &blocks {
            let h = *h;
            let [wu, wv, fu, fv] = [wu, wv, fu, fv].map(|x| x[c.clone()].chunks(PROBE_BLOCK));
            for (((wu, wv), fu), fv) in wu.zip(wv).zip(fu).zip(fv) {
                entry[0][h] += dot(wu, wv);
                entry[1][h] += dot(fu, fv);
                entry[2][h] += 0.5 * (dot(wu, fv) + dot(fu, wv));
            }
        }
    }))
}
