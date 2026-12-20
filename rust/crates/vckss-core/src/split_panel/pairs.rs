// SPDX-License-Identifier: MIT

//! Pairs of units whose leave-out products are not independent.
//!
//! The pair term of KSS's Lemma 5 is a separable sum over all pairs plus corrections on the
//! exceptional ones: pairs where one unit is in the other's first prediction (class A), and
//! pairs whose first predictions share an edge (class B). All units of an edge share its
//! predictions, so the pairs are pairs of edges. Their number grows with the square of the use
//! of an edge and reaches hundreds of millions on large panels. Each class is sampled to a
//! budget, every pair by itself and with a known probability; the corrections divided by their
//! probabilities are unbiased for the full sums. The probability of a pair is in proportion to a
//! rough guess of its correction: the sizes of the two units' leave-out products, which come
//! from the outcomes and have long tails, and the weights with which the predictions tie the
//! units together, which stand for the kernel entry. With equal probabilities one sampled pair
//! of two extreme outcomes could make up most of the sum.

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
    /// Factor of the correction: the inverse of the probability, over the number of shared edges
    /// through which the pair could be drawn.
    pub weight: f32,
    /// One minus the probability; the weighted mean of these for a pair drawn more than once.
    pub missed: f32,
}

/// What the probabilities use besides the predictions, by edge.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sizes<'a> {
    /// Size of the leave-out products of an edge.
    pub product: &'a [f64],
    /// Mass of an edge: records of a match, half the harmonic mean for a contrast of two.
    pub mass: &'a [f64],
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

/// Uniform number in (0, 1].
fn uniform(z: u64) -> f64 {
    ((z >> 11) + 1) as f64 / (1_u64 << 53) as f64
}

/// Factor for which the expected number of pairs, increasing in it, meets the budget to about
/// one per cent; infinite where all pairs fit.
fn factor(budget: f64, expected: impl Fn(f64) -> f64) -> f64 {
    if expected(f64::INFINITY) <= budget {
        return f64::INFINITY;
    }
    let (mut low, mut high) = (-300.0_f64, 300.0_f64);
    while high - low > 0.01 {
        let middle = 0.5 * (low + high);
        if expected(middle.exp()) <= budget {
            low = middle;
        } else {
            high = middle;
        }
    }
    low.exp()
}

/// Sum of `term` over `0..count` in blocks of a fixed size, added in their order. A parallel sum
/// splits where the pool size says, and its rounding could move the bisection of `factor` and
/// with it the sample.
fn fixed_sum(count: usize, term: impl Fn(usize) -> f64 + Sync) -> f64 {
    const BLOCK: usize = 4_096;
    let blocks: Vec<f64> = (0..count.div_ceil(BLOCK))
        .into_par_iter()
        .map(|block| {
            (block * BLOCK..((block + 1) * BLOCK).min(count))
                .map(&term)
                .sum()
        })
        .collect();
    blocks.iter().sum()
}

fn probability(scale: f64, x: f64) -> f64 {
    if scale * x < 1.0 {
        scale * x
    } else {
        1.0
    }
}

/// Expected number of pairs of a list sorted from the largest value, with probability
/// min(1, scale x y) for the pair of x and y.
fn expected_pairs(list: &[(f32, u32)], scale: f64) -> f64 {
    let d = list.len();
    if scale.is_infinite() {
        return (d * d.saturating_sub(1)) as f64 / 2.0;
    }
    let total: f64 = list.iter().map(|x| f64::from(x.0)).sum();
    // The first `sure` values have probability one with x; their number falls with x. `inside`
    // is their sum, `prefix` that of the values up to x.
    let (mut sum, mut prefix, mut sure, mut inside) = (0.0, 0.0, d, total);
    for (k, x) in list.iter().enumerate() {
        let x = f64::from(x.0);
        while sure > 0 && scale * x * f64::from(list[sure - 1].0) < 1.0 {
            sure -= 1;
            inside -= f64::from(list[sure].0);
        }
        prefix += x;
        sum += if sure > k + 1 {
            (sure - k - 1) as f64 + scale * x * (total - inside).max(0.0)
        } else {
            scale * x * (total - prefix).max(0.0)
        };
    }
    sum
}

/// Draws the pairs of one list, each by itself with probability min(1, scale x y).
///
/// The probabilities fall along the sorted list: candidates are drawn at the probability of the
/// last one, by skips of geometric length, and thinned to their own (Miller and Hagberg 2011).
fn draw_pairs(
    list: &[(f32, u32)],
    scale: f64,
    mut random: impl FnMut() -> f64,
    mut push: impl FnMut(u32, u32, f64),
) {
    for (first, &(x, a)) in list.iter().enumerate() {
        let (mut at, mut bound) = (first + 1, 1.0_f64);
        while at < list.len() && bound > 0.0 {
            if bound < 1.0 {
                let skip = (random().ln() / (-bound).ln_1p()).floor();
                if skip >= (list.len() - at) as f64 {
                    break;
                }
                at += skip as usize;
            }
            let (y, b) = list[at];
            let p = probability(scale, f64::from(x) * f64::from(y));
            if p >= bound || random() * bound <= p {
                push(a, b, p);
            }
            (at, bound) = (at + 1, p);
        }
    }
}

/// One entry for every pair that was drawn through several shared edges. The weights add up, and
/// `missed` keeps the estimated variance of the sampling, the sum of missed times weight squared
/// over the draws. Left apart, the draws would count the noise of one kernel entry as that of
/// several independent ones.
fn merged(mut pairs: Vec<EdgePair>) -> Vec<EdgePair> {
    // Stable, so that equal pairs stay in the order of their shared edges.
    pairs.par_sort_by_key(|x| (x.i, x.l));
    let mut kept = 0;
    let mut at = 0;
    while at < pairs.len() {
        let first = pairs[at];
        let (mut weight, mut variance) = (0.0_f64, 0.0_f64);
        while at < pairs.len() && (pairs[at].i, pairs[at].l) == (first.i, first.l) {
            let x = f64::from(pairs[at].weight);
            weight += x;
            variance += f64::from(pairs[at].missed) * x * x;
            at += 1;
        }
        pairs[kept] = EdgePair {
            weight: weight as f32,
            missed: (variance / (weight * weight)) as f32,
            ..first
        };
        kept += 1;
    }
    pairs.truncate(kept);
    pairs
}

/// The exceptional pairs, or a weighted sample of about `budget` pairs of each class.
pub(super) fn exceptional_pairs(
    sup: Supports<'_>,
    sizes: Sizes<'_>,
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
    // Relative to the average size, and a quarter of it added to all: products near zero say
    // little about the other parts of a correction, and the weights stay bounded.
    let average = sizes.product.iter().sum::<f64>() / n.max(1) as f64;
    let size = |i: usize| {
        if average > 0.0 {
            sizes.product[i] / average + 0.25
        } else {
            1.0
        }
    };
    // Weight of edge `k` in the prediction of edge `i`, in units of the scaled outcomes.
    let tie =
        |i: usize, k: usize, weight: f64| weight.abs() * (sizes.mass[i] / sizes.mass[k]).sqrt();
    let (offsets, edges) = (&sup.paths.offsets[0], &sup.paths.edges[0]);
    let mut owner = vec![0_u32; edges.len()];
    for i in 0..n {
        owner[offsets[i]..offsets[i + 1]].fill(i as u32);
    }

    // Class A: the weight of one edge in the prediction of the other stands for the kernel entry.
    // A pair in both first predictions is listed once, and has the guess zero the other time.
    let direct: Vec<f32> = (0..edges.len())
        .into_par_iter()
        .map(|at| {
            let (i, l) = (owner[at] as usize, edges[at] as usize);
            if l < i && sup.has(0, l, i) {
                return 0.0;
            }
            (tie(i, l, sup.paths.weights[0][at]) * size(i) * size(l)).max(1e-30) as f32
        })
        .collect();
    let scale = factor(budget as f64, |scale| {
        fixed_sum(direct.len(), |at| {
            let x = f64::from(direct[at]);
            if x > 0.0 {
                probability(scale, x)
            } else {
                0.0
            }
        })
    });
    let mut pairs: Vec<EdgePair> = direct
        .par_iter()
        .enumerate()
        .filter(|(_, &x)| x > 0.0)
        .filter_map(|(at, &x)| {
            let p = probability(scale, f64::from(x));
            let (i, l) = (owner[at], edges[at]);
            (p >= 1.0 || uniform(mix(seed, u64::from(i), u64::from(l))) <= p).then_some(EdgePair {
                i,
                l,
                weight: (1.0 / p) as f32,
                missed: (1.0 - p) as f32,
            })
        })
        .collect();
    drop(direct);
    let mut count = FrameSize {
        direct: edges.len() as u64,
        sampled_direct: pairs.len() as u64,
        ..FrameSize::default()
    };

    // Class B, shared edge by shared edge: the product of the weights of that edge in the two
    // predictions stands for the kernel entry.
    let (start, position) = inverted(n, |add| {
        for (at, &k) in edges.iter().enumerate() {
            add(k, at as u32);
        }
    });
    let mut users: Vec<(f32, u32)> = position
        .par_iter()
        .map(|&at| {
            let at = at as usize;
            let (i, k) = (owner[at], edges[at] as usize);
            let guess = tie(i as usize, k, sup.paths.weights[0][at]) * size(i as usize);
            (guess.max(1e-15) as f32, i)
        })
        .collect();
    drop((owner, position));
    let mut lists: Vec<&mut [(f32, u32)]> = Vec::with_capacity(n);
    let mut rest = users.as_mut_slice();
    for k in 0..n {
        let (list, tail) = rest.split_at_mut(start[k + 1] - start[k]);
        lists.push(list);
        rest = tail;
    }
    lists
        .par_iter_mut()
        .for_each(|list| list.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1))));
    count.shared = lists
        .iter()
        .map(|x| (x.len() * x.len().saturating_sub(1) / 2) as u64)
        .sum();
    let scale = factor(budget as f64, |scale| {
        fixed_sum(lists.len(), |k| expected_pairs(lists[k], scale))
    });
    let shared: Vec<EdgePair> = lists
        .par_iter()
        .enumerate()
        .flat_map_iter(|(k, list)| {
            let (mut out, mut step) = (Vec::new(), 0_u64);
            let random = || {
                step += 1;
                uniform(mix(seed ^ 0x5348_4152_4544, k as u64, step))
            };
            draw_pairs(list, scale, random, |a, b, p| {
                let (i, l) = (a.min(b), a.max(b));
                let (e, f) = (i as usize, l as usize);
                if sup.has(0, e, f) || sup.has(0, f, e) {
                    return; // class A
                }
                let times = Supports::common(sup.get(0, e), sup.get(0, f));
                out.push(EdgePair {
                    i,
                    l,
                    weight: (1.0 / (p * times as f64)) as f32,
                    missed: (1.0 - p) as f32,
                });
            });
            out
        })
        .collect();
    let shared = merged(shared);
    count.sampled_shared = shared.len() as u64;
    pairs.extend(shared);
    Ok((pairs, count))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(d: u32) -> Vec<(f32, u32)> {
        let mut x: Vec<(f32, u32)> = (0..d)
            .map(|k| ((uniform(mix(5, u64::from(k), 1)).powi(-2) * 0.01) as f32, k))
            .collect();
        x.sort_by(|a, b| b.0.total_cmp(&a.0));
        x
    }

    /// The sums that set the sampling probabilities are the same bits in pools of any size.
    #[test]
    fn fixed_sums_do_not_depend_on_the_threads() {
        let x: Vec<f64> = (0..100_000_u64)
            .map(|k| uniform(mix(9, k, 1)).powi(-2))
            .collect();
        let sums: Vec<u64> = [1, 3, 8]
            .map(|threads| {
                let pool = rayon::ThreadPoolBuilder::new()
                    .num_threads(threads)
                    .build()
                    .unwrap();
                pool.install(|| fixed_sum(x.len(), |k| x[k])).to_bits()
            })
            .into();
        assert!(sums.iter().all(|&s| s == sums[0]));
        let blocked: f64 = x.chunks(4_096).map(|b| b.iter().sum::<f64>()).sum();
        assert_eq!(sums[0], blocked.to_bits());
    }

    #[test]
    fn the_expected_number_of_pairs_is_the_sum_of_the_probabilities() {
        for d in [0, 1, 2, 3, 40] {
            let x = list(d);
            for scale in [1e-3, 0.3, 2.0, 100.0, 1e9, f64::INFINITY] {
                let mut want = 0.0;
                for (a, p) in x.iter().enumerate() {
                    for q in &x[a + 1..] {
                        want += probability(scale, f64::from(p.0) * f64::from(q.0));
                    }
                }
                let found = expected_pairs(&x, scale);
                assert!((found - want).abs() <= 1e-9 * want.max(1.0), "{d} {scale}");
            }
        }
    }

    /// Edges that all predict through a few common edges: 60 rows with three edges each.
    fn paths() -> SplitPaths {
        let rows = (0..60_u32)
            .map(|i| {
                // Three different edges, in order, none of them the row's own.
                let at = (i * 7 % 10).min(i);
                let mut first: Vec<(u32, f64)> = (0..3)
                    .map(|k| ((at + 1 + 4 * k) % 14, 0.2 + 0.3 * f64::from(k)))
                    .filter(|x| x.0 != i)
                    .collect();
                first.sort_unstable_by_key(|x| x.0);
                [first, Vec::new()]
            })
            .collect();
        SplitPaths::from_weighted_rows(rows, 60).unwrap()
    }

    #[test]
    fn the_weighted_sample_is_unbiased_and_meets_its_budget() {
        let paths = paths();
        let sup = Supports {
            paths: &paths,
            contrasts: 0,
            alternatives: false,
        };
        let product = (0..60)
            .map(|i| uniform(mix(3, i, 0)).powi(-1))
            .collect::<Vec<f64>>();
        let mass = (0..60).map(|i| f64::from(1 + i % 4)).collect::<Vec<f64>>();
        let sizes = Sizes {
            product: &product,
            mass: &mass,
        };
        let value =
            |x: &EdgePair| (1.0 + f64::from(x.i * 31 % 17 + x.l * 13 % 19)) * product[x.i as usize];
        let (all, size) = exceptional_pairs(sup, sizes, usize::MAX >> 1, 1).unwrap();
        assert!(all.iter().all(|x| x.missed == 0.0));
        let mut listed: Vec<(u32, u32)> =
            all.iter().map(|x| (x.i.min(x.l), x.i.max(x.l))).collect();
        listed.sort_unstable();
        listed.dedup();
        let total = |pairs: &[EdgePair]| -> (f64, f64) {
            pairs.iter().fold((0.0, 0.0), |sum, x| {
                let v = f64::from(x.weight) * value(x);
                (sum.0 + v, sum.1 + f64::from(x.missed) * v * v)
            })
        };
        let want = total(&all).0;
        let (budget, draws) = (30, 1_500);
        let (mut mean, mut square, mut reported, mut number) = (0.0, 0.0, 0.0, 0.0);
        for seed in 0..draws {
            let (sample, _) = exceptional_pairs(sup, sizes, budget, seed).unwrap();
            let (sum, variance) = total(&sample);
            mean += sum / draws as f64;
            square += (sum - want).powi(2) / draws as f64;
            reported += variance / draws as f64;
            number += sample.len() as f64 / draws as f64;
        }
        assert!(size.shared > 60 && listed.len() > 2 * budget);
        let error = (square / draws as f64).sqrt();
        assert!((mean - want).abs() < 4.5 * error, "{mean} {want} {error}");
        assert!((reported / square - 1.0).abs() < 0.2, "{reported} {square}");
        // Shared draws that turn out to be direct pairs are dropped.
        assert!(
            number > budget as f64 && number < 2.05 * budget as f64,
            "{number}"
        );
    }
}
