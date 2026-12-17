// SPDX-License-Identifier: MIT

//! Pairs of units whose leave-out products are not independent.
//!
//! The pair term of KSS's Lemma 5 is a separable sum over all pairs plus corrections on the
//! exceptional ones: pairs where one unit is in the other's first prediction (class A), and
//! pairs whose first predictions share an edge (class B). All units of an edge share its
//! predictions, so the pairs are pairs of edges. Their number grows with the square of the use
//! of an edge and reaches hundreds of millions on large panels. Each class is sampled to a
//! budget with known probabilities; the weighted corrections are unbiased for the full sums.

use rayon::prelude::*;

use crate::error::{BackendError, Result};
use crate::split_inference::SplitPaths;

/// Sorted supports of the two predictions of every edge, and the number of contrast edges.
///
/// The level of one match of a two-match worker is predicted through the contrast and the
/// other match. Both such predictions use the other match, so the unit has no split product,
/// but either of them gives a leave-out product. `alternatives` lets the pair rules take the
/// one that avoids the other unit of the pair; without it they know the first only, as in the
/// supplement's rule for a unit with one prediction.
#[derive(Clone, Copy, Debug)]
pub(super) struct Supports<'a> {
    pub paths: &'a SplitPaths,
    pub contrasts: usize,
    pub alternatives: bool,
}

impl<'a> Supports<'a> {
    /// The same supports with every contrast as one unit with two predictions, as in KSS's
    /// first-difference design.
    pub fn as_units(self) -> Self {
        Self {
            contrasts: 0,
            ..self
        }
    }

    pub fn get(self, s: usize, e: usize) -> &'a [u32] {
        &self.paths.edges[s][self.paths.offsets[s][e]..self.paths.offsets[s][e + 1]]
    }

    pub fn has(self, s: usize, e: usize, l: usize) -> bool {
        self.position(s, e, l).is_some()
    }

    /// Position of edge `l` of set `s` of edge `e` in the list of all sets `s`.
    pub fn position(self, s: usize, e: usize, l: usize) -> Option<usize> {
        let found = self.get(s, e).binary_search(&(l as u32)).ok()?;
        Some(self.paths.offsets[s][e] + found)
    }

    pub fn one(self, e: usize) -> bool {
        self.get(1, e).is_empty()
    }

    /// A second leave-out product is available to the pair rules.
    fn second(self, e: usize) -> bool {
        !self.one(e) && (self.alternatives || e >= self.contrasts)
    }

    fn common(a: &[u32], b: &[u32]) -> usize {
        let (mut x, mut y, mut n) = (0, 0, 0);
        while x < a.len() && y < b.len() {
            match a[x].cmp(&b[y]) {
                core::cmp::Ordering::Less => x += 1,
                core::cmp::Ordering::Greater => y += 1,
                core::cmp::Ordering::Equal => {
                    n += 1;
                    x += 1;
                    y += 1;
                }
            }
        }
        n
    }

    /// The supplement's cases 1 to 6 of the ordered pair (i, l).
    pub fn case(self, i: usize, l: usize) -> u8 {
        let (i1, i2) = (self.has(0, i, l), self.has(1, i, l));
        let (l1, l2) = (self.has(0, l, i), self.has(1, l, i));
        let (no_split_i, no_split_l) = (
            self.one(i) || i < self.contrasts,
            self.one(l) || l < self.contrasts,
        );
        let (qil, qli) = (i1 && !self.second(i), l1 && !self.second(l));
        let shared = !qil
            && !qli
            && Self::common(self.get(usize::from(i1), i), self.get(usize::from(l1), l)) > 0;
        if !shared && !qil && !qli {
            1
        } else if !(i1 || i2 || no_split_i || qli) {
            2
        } else if !(l1 || l2 || no_split_l || qil) {
            3
        } else if !qil {
            4
        } else if !qli {
            5
        } else {
            6
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct EdgePair {
    pub i: u32,
    pub l: u32,
    /// Inverse of the expected number of times the pair is drawn.
    pub weight: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameSize {
    pub direct: u64,
    pub shared: u64,
    pub sampled_direct: u64,
    pub sampled_shared: u64,
}

fn mix(seed: u64, a: u64, b: u64) -> u64 {
    let mut z =
        seed ^ a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xD1B5_4A32_D192_ED03);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Inverted lists: entries `0..edges` with the positions of the rows that use them.
pub(super) fn inverted(
    edges: usize,
    uses: impl Fn(&mut dyn FnMut(u32, u32)),
) -> (Vec<usize>, Vec<u32>) {
    let mut start = vec![0_usize; edges + 1];
    uses(&mut |k, _| start[k as usize + 1] += 1);
    for k in 0..edges {
        start[k + 1] += start[k];
    }
    let mut fill = start.clone();
    let mut list = vec![0_u32; start[edges]];
    uses(&mut |k, value| {
        list[fill[k as usize]] = value;
        fill[k as usize] += 1;
    });
    (start, list)
}

/// The exceptional pairs, or a weighted sample of about `budget` pairs of each class.
pub(super) fn exceptional_pairs(
    sup: Supports<'_>,
    budget: usize,
    seed: u64,
) -> Result<(Vec<EdgePair>, FrameSize)> {
    let n = sup.paths.rows();
    if budget == 0 {
        return Err(BackendError::invalid(
            "split_panel_pairs",
            "the pair budget must be positive",
        ));
    }
    let mut size = FrameSize {
        direct: sup.paths.edges[0].len() as u64,
        ..FrameSize::default()
    };
    let keep = (budget as f64 / size.direct.max(1) as f64).min(1.0);
    let threshold = (keep * u64::MAX as f64) as u64;
    let mut pairs: Vec<EdgePair> = (0..n)
        .into_par_iter()
        .flat_map_iter(|i| {
            sup.get(0, i).iter().filter_map(move |&l| {
                // A pair in both first predictions is listed once.
                if (l as usize) < i && sup.has(0, l as usize, i) {
                    return None;
                }
                (keep >= 1.0 || mix(seed, i as u64, u64::from(l)) < threshold).then_some(EdgePair {
                    i: i as u32,
                    l,
                    weight: (1.0 / keep) as f32,
                })
            })
        })
        .collect();
    size.sampled_direct = pairs.len() as u64;
    let (start, users) = inverted(n, |add| {
        for i in 0..n {
            for &k in sup.get(0, i) {
                add(k, i as u32);
            }
        }
    });
    let count = |k: usize| {
        let d = (start[k + 1] - start[k]) as u64;
        d * d.saturating_sub(1) / 2
    };
    size.shared = (0..n).map(count).sum();
    // Largest number of pairs taken per shared edge that meets the budget.
    let (mut low, mut high) = (1_u64, size.shared.max(1));
    while low < high {
        let cap = low + (high - low).div_ceil(2);
        if (0..n).map(|k| count(k).min(cap)).sum::<u64>() <= budget as u64 {
            low = cap;
        } else {
            high = cap - 1;
        }
    }
    let cap = low;
    let shared: Vec<EdgePair> = (0..n)
        .into_par_iter()
        .flat_map_iter(|k| {
            let list = &users[start[k]..start[k + 1]];
            let (d, total) = (list.len(), count(k));
            let mut out = Vec::new();
            let mut push = |i: u32, l: u32, inverse: f64| {
                let (a, b) = (i as usize, l as usize);
                if sup.has(0, a, b) || sup.has(0, b, a) {
                    return; // class A
                }
                let times = Supports::common(sup.get(0, a), sup.get(0, b)) as f64;
                let (i, l) = if i < l { (i, l) } else { (l, i) };
                out.push(EdgePair {
                    i,
                    l,
                    weight: (inverse / times) as f32,
                });
            };
            if total <= cap {
                for x in 0..d {
                    for y in x + 1..d {
                        push(list[x], list[y], 1.0);
                    }
                }
            } else {
                for draw in 0..cap {
                    let z = mix(seed ^ 0x5348_4152_4544, k as u64, draw);
                    let x = ((z >> 32) as usize * d) >> 32;
                    let y = ((z & 0xffff_ffff) as usize * (d - 1)) >> 32;
                    push(
                        list[x],
                        list[if y >= x { y + 1 } else { y }],
                        total as f64 / cap as f64,
                    );
                }
            }
            out
        })
        .collect();
    size.sampled_shared = shared.len() as u64;
    pairs.extend(shared);
    Ok((pairs, size))
}
