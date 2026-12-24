// SPDX-License-Identifier: MIT

//! Several choices of the prediction sets.
//!
//! Where two paths of the network are equally short, or parallel edges are more than a set takes, the
//! planner goes by the numbers of the edges and nodes, which come from the identifiers of workers and
//! firms. Every numbering gives a valid variance estimate, and they differ. The first choice is the plan on
//! the numbers as they are. Every further one is the same planner on the network with workers and firms
//! renumbered by permutations drawn from the Counter generator at the seed of the choices and the
//! number of the choice. The numbers decide in these places and in no other, and the renumbered network
//! reaches all of them:
//!
//! - the order in which a search meets the edges of a node (`MoverGraph::neighbours`), here and in the
//!   residual-flow search;
//! - where in this order a search of a focal edge starts (its number modulo the edges of the node);
//! - which parallel edge stands for a step of a path and which ones widen it (cyclic order from
//!   the focal edge or the step);
//! - from which end of a focal edge the shared surroundings are grown, and which focal edges share them;
//! - the same for a prediction made for a pair of edges (`Scratch::reroute`);
//! - which of two two-match workers gives the product of a pair where either can (`before`).
//!
//! The choices depend on the network and their seed alone: not on the outcomes, the seeds of the estimate or
//! the number of threads.

use rayon::prelude::*;

use super::network::Network;
use super::predictions::{predictions_after, PredictionOptions, Scratch};
use crate::error::Result;
use crate::rng::{CounterRng, ProbeDomain};
use crate::split_inference::{MoverGraph, SplitPaths};

/// The most choices of one call.
pub const MOST_CHOICES: usize = 16;

/// Sets the draws of the choices apart from all others with the same seed.
const KEY: u64 = 0x5052_4544_5345_5453;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChoiceOptions {
    /// Number of choices over which the variance estimates are averaged, the first one included. Zero for
    /// that of `automatic`, or fewer where the plan of the first choice is so large that all of them
    /// together would come near the limits on the planning work (`SPARE`).
    pub count: usize,
    pub seed: u64,
    /// The panel has exact leave-out ratios and entries, on which the automatic number depends.
    pub exact: bool,
}

impl Default for ChoiceOptions {
    fn default() -> Self {
        Self {
            count: 1,
            seed: 1,
            exact: false,
        }
    }
}

/// Edges up to which two choices are averaged where the ratios are projected. They take 5 to 10 per cent
/// of the time of a call, on larger networks as well, but larger ones keep the time and memory of one.
const SMALL: usize = 5_000;

/// The number of choices where none is given, for a network with so many `edges`: a match of a worker with
/// three or more, or a worker with two matches. See the table in `fevc/docs/SPLIT_INFERENCE.md`, "The numbering
/// of workers and firms".
pub fn automatic(edges: usize, exact: bool) -> usize {
    if exact {
        8
    } else if edges <= SMALL {
        2
    } else {
        1
    }
}

/// An automatic number of choices may take this part of each limit, by the size of the first one.
const SPARE: u64 = 10;

impl ChoiceOptions {
    /// The number of choices for a network with so many edges, given the steps and the listed pairs of the
    /// first one and their limits.
    pub(super) fn number(&self, edges: usize, spent: [u64; 2], limits: [u64; 2]) -> usize {
        if self.count > 0 {
            return self.count.min(MOST_CHOICES);
        }
        let of = |k: usize| limits[k] / SPARE / spent[k].max(1);
        (of(0).min(of(1)).max(1) as usize).min(automatic(edges, self.exact))
    }
}

/// Weights c_pk of the choices k in the pseudo-noise of every pair p of draws, whose mean over the pairs
/// estimates the mean over the choices of the separable pair sums S(a_k, a_k), with S(a, b) =
/// sum_{u,v} C_uv^2 a_u b_v and a_k the leave-out products of choice k. A pair of draws gives S(w, b)
/// for one vector b and any w, so with b_p = sum_k c_pk a_k the mean of S(b_p, b_p) is the wanted one if
/// the mean of c_pj c_pk is one over the number of choices for j = k and zero otherwise.
///
/// Where the number of pairs is a multiple of that of the choices they are dealt to the choices in turn,
/// and this holds exactly. Otherwise it holds in the mean over random signs s: c_pk is
/// 1/K + (s_k - mean s) / sqrt K, and in the next pair, with the same signs, 1/K less this.
pub(crate) fn mixing(pairs: usize, choices: usize, seed: u64) -> Vec<Vec<f64>> {
    let rng = CounterRng::new(seed ^ KEY);
    let count = choices as f64;
    (0..pairs)
        .map(|p| {
            if pairs % choices == 0 {
                let own = |k: usize| f64::from(u8::from(k == p % choices));
                return (0..choices).map(own).collect();
            }
            let couple = (p / 2) as u64;
            let signs: Vec<f64> = (0..choices as u64)
                .map(|k| f64::from(rng.rademacher(ProbeDomain::Diagnostic, couple, k, 3)))
                .collect();
            let mean = signs.iter().sum::<f64>() / count;
            let side = if p % 2 == 0 { 1.0 } else { -1.0 };
            signs
                .iter()
                .map(|s| 1.0 / count + side * (s - mean) / count.sqrt())
                .collect()
        })
        .collect()
}

/// The seed with which choice `choice` draws its own sample of pairs, for that of the estimate.
pub(super) fn seed_of(seed: u64, choice: usize) -> u64 {
    seed.wrapping_add((choice as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
}

/// A network with workers and firms renumbered.
#[derive(Debug)]
pub(super) struct Renumbered {
    graph: MoverGraph,
    /// The edge of `graph` that stands for every edge of the network, and the reverse.
    to: Vec<u32>,
    from: Vec<u32>,
    /// By edge of the network: its two firms changed places, and its value the sign.
    turned: Vec<bool>,
}

/// New numbers of `count` items: a random order.
fn numbers(count: usize, seed: u64, choice: usize, kind: u64) -> Vec<u32> {
    let rng = CounterRng::new(seed ^ KEY);
    let mut order: Vec<(u64, u32)> = (0..count)
        .into_par_iter()
        .map(|i| {
            let word = rng.word(ProbeDomain::Diagnostic, choice as u64, i as u64, kind);
            (word, i as u32)
        })
        .collect();
    order.par_sort_unstable();
    let mut out = vec![0; count];
    for (number, (_, i)) in order.into_iter().enumerate() {
        out[i as usize] = number as u32;
    }
    out
}

impl Renumbered {
    /// The network as `Network::new` has it for units with the identifiers of choice `choice`: contrasts first,
    /// workers in the order of their numbers, the matches of a worker in that of the firms.
    pub(super) fn new(network: &Network, seed: u64, choice: usize) -> Result<Self> {
        let (graph, contrasts, edges) = (&network.graph, network.contrasts, network.edges());
        let (tail, head) = (graph.tail(), graph.head());
        let nodes = graph.n_firms();
        // The nodes of the workers follow the firms.
        let firms = tail.get(contrasts).map_or(nodes, |&x| x as usize);
        let firm = numbers(firms, seed, choice, 0);
        let pair = numbers(contrasts, seed, choice, 1);
        let worker = numbers(nodes - firms, seed, choice, 2);
        let node = |x: u32| match (x as usize).checked_sub(firms) {
            None => firm[x as usize],
            Some(w) => firms as u32 + worker[w],
        };
        let mut from: Vec<u32> = (0..edges as u32).collect();
        from.par_sort_unstable_by_key(|&e| {
            let k = e as usize;
            if k < contrasts {
                (0, pair[k], 0)
            } else {
                (1, node(tail[k]), firm[head[k] as usize])
            }
        });
        let turned: Vec<bool> = (0..edges)
            .map(|e| e < contrasts && firm[tail[e] as usize] < firm[head[e] as usize])
            .collect();
        let mut to = vec![0; edges];
        let (mut tails, mut heads) = (Vec::with_capacity(edges), Vec::with_capacity(edges));
        for (number, &e) in from.iter().enumerate() {
            let k = e as usize;
            to[k] = number as u32;
            let (a, b) = (node(tail[k]), node(head[k]));
            tails.push(if turned[k] { b } else { a });
            heads.push(if turned[k] { a } else { b });
        }
        Ok(Self {
            graph: MoverGraph::new(nodes, tails, heads)?,
            to,
            from,
            turned,
        })
    }

    /// The weight on the value of edge `l` in a prediction of edge `e`, both of the network, from that
    /// between their renumbered ones.
    fn weight(&self, e: u32, l: u32, w: f64) -> f64 {
        if self.turned[e as usize] == self.turned[l as usize] {
            w
        } else {
            -w
        }
    }

    /// The predictions of every edge of the network from the planner's sets on the renumbered one, with the
    /// steps of earlier plans counted in.
    pub(super) fn predictions(&self, options: PredictionOptions, spent: u64) -> Result<SplitPaths> {
        let found = predictions_after(&self.graph, options, spent)?;
        let edges = self.to.len();
        let mut out = SplitPaths {
            offsets: [0, 1].map(|_| Vec::with_capacity(edges + 1)),
            edges: [0, 1].map(|s| Vec::with_capacity(found.edges[s].len())),
            signs: [0, 1].map(|s| Vec::with_capacity(found.edges[s].len())),
            weights: [0, 1].map(|s| Vec::with_capacity(found.edges[s].len())),
            status: (0..edges)
                .map(|e| found.status[self.to[e] as usize])
                .collect(),
            telemetry: found.telemetry.clone(),
        };
        let mut row = Vec::new();
        for s in 0..2 {
            out.offsets[s].push(0);
            for e in 0..edges {
                let own = self.to[e] as usize;
                let set = &found.edges[s][found.offsets[s][own]..found.offsets[s][own + 1]];
                row.clear();
                row.extend(set.iter().zip(found.weights_of(s, own)).map(|(&l, &w)| {
                    let l = self.from[l as usize];
                    (l, self.weight(e as u32, l, w))
                }));
                row.sort_unstable_by_key(|x| x.0);
                for &(l, w) in &row {
                    out.edges[s].push(l);
                    out.weights[s].push(w);
                    out.signs[s].push(if w > 0.0 { 1 } else { -1 });
                }
                out.offsets[s].push(out.edges[s].len());
            }
        }
        Ok(out)
    }

    /// `Scratch::reroute` for edges of the network.
    pub(super) fn reroute(
        &self,
        scratch: &mut Scratch,
        (e, avoid): (u32, u32),
        taken: &[u32],
        limits: (usize, usize),
    ) -> Result<(Option<Vec<(u32, f64)>>, u64)> {
        let of = |x: u32| self.to[x as usize];
        let taken: Vec<u32> = taken.iter().map(|&x| of(x)).collect();
        let (weights, visits) = scratch.reroute(&self.graph, (of(e), of(avoid)), &taken, limits)?;
        let weights = weights.map(|weights| {
            let back = weights.into_iter().map(|(l, w)| {
                let l = self.from[l as usize];
                (l, self.weight(e, l, w))
            });
            back.collect()
        });
        Ok((weights, visits))
    }

    /// Whether edge `e` of the network has a smaller number than edge `l`.
    pub(super) fn before(&self, e: usize, l: usize) -> bool {
        self.to[e] < self.to[l]
    }

    /// Bytes on the heap.
    pub(super) fn bytes(&self) -> u64 {
        // Tail and head of every edge and its incidence at both ends, and offsets by node.
        let (edges, nodes) = (self.graph.n_edges() as u64, self.graph.n_firms() as u64);
        (24 + 4 + 4 + 1) * edges + 8 * (nodes + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::super::estimator::{PanelOptions, PanelOutcome, SplitPanel, TARGETS};
    use super::super::network::{PanelUnits, NONE};
    use super::super::predictions::predictions;
    use super::*;

    /// Movers' units: workers with two to four matches at `firms` firms.
    struct Units {
        worker: Vec<u32>,
        firm: Vec<u32>,
        mass: Vec<f64>,
        workers: usize,
        firms: usize,
    }

    fn uniform(k: u64, i: u64) -> f64 {
        let word = CounterRng::new(7).word(ProbeDomain::SelfTest, k, i, 0);
        (word >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn units(workers: u32, firms: u32) -> Units {
        let mut out = Units {
            worker: Vec::new(),
            firm: Vec::new(),
            mass: Vec::new(),
            workers: workers as usize,
            firms: firms as usize,
        };
        for w in 0..workers {
            let first = (uniform(0, u64::from(w)) * f64::from(firms)) as u32;
            let step = 1 + w % (firms / 2);
            for k in 0..2 + w % 5 / 2 {
                out.worker.push(w);
                out.firm.push((first + k * step) % firms);
                out.mass.push(1.0 + f64::from((w + k) % 3));
            }
        }
        out
    }

    impl Units {
        fn of(&self) -> PanelUnits<'_> {
            PanelUnits {
                worker: &self.worker,
                firm: &self.firm,
                mass: &self.mass,
                outcome: &[],
                movers: self.worker.len(),
                workers: self.workers,
                firms: self.firms,
            }
        }

        /// The same units with the identifiers of `of`, sorted by worker and firm as the engine has them, and
        /// the former place of each.
        fn renumbered(&self, network: &Network, of: &Renumbered) -> (Self, Vec<u32>) {
            let mut firm = vec![0; self.firms];
            for (e, own) in network.edge_units.iter().enumerate() {
                let head = network.graph.head()[e] as usize;
                let at = of.to[e] as usize;
                firm[head] = if of.turned[e] {
                    of.graph.tail()[at]
                } else {
                    of.graph.head()[at]
                };
                if own[1] != NONE {
                    let tail = network.graph.tail()[e] as usize;
                    firm[tail] = if of.turned[e] {
                        of.graph.head()[at]
                    } else {
                        of.graph.tail()[at]
                    };
                }
            }
            let (mut place, mut worker) = (Vec::new(), Vec::new());
            let mut last = None;
            for &e in &of.from {
                // The worker of an edge: its own for a contrast, the node at its tail for a match.
                let e = e as usize;
                let own = if e < network.contrasts {
                    (0, e as u32)
                } else {
                    (1, network.graph.tail()[e])
                };
                if last != Some(own) {
                    last = Some(own);
                    worker.push(0);
                }
                let mut units = network.edge_units[e];
                if of.turned[e] {
                    units.swap(0, 1);
                }
                for u in units.into_iter().filter(|&u| u != NONE) {
                    place.push((worker.len() as u32 - 1, u));
                }
            }
            let out = Self {
                worker: place.iter().map(|x| x.0).collect(),
                firm: place
                    .iter()
                    .map(|x| firm[self.firm[x.1 as usize] as usize])
                    .collect(),
                mass: place.iter().map(|x| self.mass[x.1 as usize]).collect(),
                ..*self
            };
            (out, place.into_iter().map(|x| x.1).collect())
        }
    }

    /// A choice is what the planner and the estimate make of the same panel with other identifiers: the
    /// network, the sets and their weights, and the mean of the complete estimates over the choices, the
    /// predictions made for pairs included.
    #[test]
    fn a_choice_is_the_panel_with_other_identifiers() {
        const CHOICES: usize = 4;
        let x = units(90, 12);
        let network = Network::new(x.of()).unwrap();
        let first = predictions(&network.graph, PredictionOptions::default()).unwrap();
        let options = |count: usize| PanelOptions {
            pairs: usize::MAX >> 1,
            choices: ChoiceOptions {
                count,
                ..ChoiceOptions::default()
            },
            ..PanelOptions::default()
        };
        let n = x.worker.len();
        let value = |k: u64| -> Vec<f64> { (0..n as u64).map(|i| uniform(k, i) - 0.3).collect() };
        let (outcome, mut left_out) = (value(1), value(2));
        // The leave-out residuals of the two matches of a two-match worker are one contrast.
        for &[a, b] in &network.edge_units[..network.contrasts] {
            let (a, b) = (a as usize, b as usize);
            left_out[b] = -left_out[a] * (x.mass[b] / x.mass[a]).sqrt();
        }
        let maker: Vec<f64> = (0..n).map(|i| 1.1 + uniform(3, i as u64)).collect();
        let load = [4, 5, 6, 7].map(value);
        let mut ratio = [8, 9, 10, 11].map(value);
        ratio[1] = vec![0.0; n];
        // Any symmetric entries: a renumbering moves their places alone. But for the firm variance, whose
        // kernel sees a two-match worker as one unit and has entries in proportion to the signs and
        // the inverse roots of the masses of its two matches; its ratios are zero here.
        let entry = |u: usize, v: usize| -> [f64; 4] {
            let pair = |u: usize, v: usize| (u.min(v) * n + u.max(v)) as u64;
            let mut out = [12, 13, 14, 15].map(|k| 0.2 * uniform(k, pair(u, v)) - 0.1);
            let edge = |u: usize| network.unit_edge[u] as usize;
            let sign = |u: usize| {
                let second = network.edge_units[edge(u)][1] == u as u32;
                x.mass[u].sqrt().recip() * f64::from(1 - 2 * i8::from(second))
            };
            let of_edges = 0.2 * uniform(14, pair(edge(u), edge(v))) - 0.1;
            out[2] = sign(u) * sign(v) * of_edges;
            out
        };
        // The variances of the panel whose unit u stands at the place u of `at`.
        let report = |x: &Units, at: &[u32], count: usize| {
            let moved = |a: &Vec<f64>| -> Vec<f64> { at.iter().map(|&u| a[u as usize]).collect() };
            let mut panel = SplitPanel::plan(x.of(), options(count)).unwrap();
            assert_eq!(panel.choices(), count);
            panel.set_exact(|u, v| entry(at[u] as usize, at[v] as usize));
            let (load, ratio) = (load.each_ref().map(moved), ratio.each_ref().map(moved));
            let input = PanelOutcome {
                outcome: &moved(&outcome),
                load: load.each_ref().map(Vec::as_slice),
                ratio: ratio.each_ref().map(Vec::as_slice),
                left_out: &moved(&left_out),
                maker_inverse: &moved(&maker),
                records: 400.0,
                controls: None,
                blocks: None,
                leading: None,
            };
            panel.report(input, [0.0; TARGETS], [0.0; TARGETS]).unwrap()
        };
        let own: Vec<u32> = (0..n as u32).collect();
        let mut reports = vec![report(&x, &own, 1)];
        for choice in 1..CHOICES {
            let of = Renumbered::new(&network, 1, choice).unwrap();
            let (y, place) = x.renumbered(&network, &of);
            let literal = Network::new(y.of()).unwrap();
            assert_eq!(literal.graph.tail(), of.graph.tail());
            assert_eq!(literal.graph.head(), of.graph.head());
            let there = predictions(&literal.graph, PredictionOptions::default()).unwrap();
            let here = of.predictions(PredictionOptions::default(), 0).unwrap();
            for e in 0..network.edges() {
                for s in 0..2 {
                    let at = of.to[e] as usize;
                    let set = &here.edges[s][here.offsets[s][e]..here.offsets[s][e + 1]];
                    let mut want: Vec<(u32, f64)> = there.edges[s]
                        [there.offsets[s][at]..there.offsets[s][at + 1]]
                        .iter()
                        .zip(there.weights_of(s, at))
                        .map(|(&l, &w)| {
                            let l = of.from[l as usize];
                            let turned = of.turned[l as usize] != of.turned[e];
                            (l, if turned { -w } else { w })
                        })
                        .collect();
                    want.sort_unstable_by_key(|x| x.0);
                    let found: Vec<(u32, f64)> = set
                        .iter()
                        .copied()
                        .zip(here.weights_of(s, e).iter().copied())
                        .collect();
                    assert_eq!(found, want);
                }
            }
            crate::split_inference::certify_paths(&network.graph, &here).unwrap();
            assert_ne!(here.edges, first.edges, "choice {choice} is the first one");
            reports.push(report(&y, &place, 1));
        }
        let mean = report(&x, &own, CHOICES);
        assert_eq!((mean.choices, mean.choice_seed), (CHOICES as u32, 1));
        for t in 0..TARGETS {
            let of = |f: &dyn Fn(&super::super::PanelReport) -> f64| {
                reports.iter().map(f).sum::<f64>() / CHOICES as f64
            };
            let scale = mean.terms[t].fallback.abs() + mean.terms[t].pair.abs();
            let variance = of(&|x| x.terms[t].variance);
            let spread = (reports
                .iter()
                .map(|x| (x.terms[t].variance - variance).powi(2))
                .sum::<f64>()
                / (CHOICES as f64 - 1.0))
                .sqrt();
            for (a, b) in [
                (mean.terms[t].variance, variance),
                (mean.terms[t].first(), of(&|x| x.terms[t].first())),
                (mean.terms[t].fallback, of(&|x| x.terms[t].fallback)),
                (mean.terms[t].records[0], of(&|x| x.terms[t].records[0])),
                (mean.choice_spread[t], spread),
            ] {
                assert!((a - b).abs() <= 1e-10 * scale, "target {t}: {a:e} {b:e}");
            }
            assert!(spread > 1e-3 * scale, "target {t}: the choices agree");
        }
        let pairs: u64 = reports.iter().map(|x| x.listed_pairs).sum();
        assert_eq!(mean.listed_pairs, pairs);
    }

    /// The choices follow from the network and their seed: no number of threads changes them, another seed
    /// does, and the limits on the planning work count all of them.
    #[test]
    fn the_choices_depend_on_their_seed_alone_and_count_towards_the_limits() {
        let x = units(300, 25);
        let network = Network::new(x.of()).unwrap();
        let sets = |seed: u64, choice: usize, threads: usize| {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap();
            pool.install(|| {
                let of = Renumbered::new(&network, seed, choice).unwrap();
                let found = of.predictions(PredictionOptions::default(), 0).unwrap();
                (found.edges, found.weights, found.telemetry.total_scanned)
            })
        };
        assert_eq!(sets(1, 1, 1), sets(1, 1, 7));
        assert_ne!(sets(1, 1, 3).0, sets(1, 2, 3).0);
        assert_ne!(sets(1, 1, 3).0, sets(2, 1, 3).0);

        let plan = |choices: ChoiceOptions, steps: [u64; 2], listed: [u64; 2]| {
            let options = PanelOptions {
                choices,
                listed,
                predictions: PredictionOptions {
                    steps,
                    ..PredictionOptions::default()
                },
                ..PanelOptions::default()
            };
            SplitPanel::plan(x.of(), options)
        };
        let named = |count: usize| ChoiceOptions {
            count,
            ..ChoiceOptions::default()
        };
        let free = [u64::MAX, 0];
        let pairs = |count: usize| plan(named(count), free, free).unwrap().listed_pairs() as u64;
        let (one, three) = (pairs(1), pairs(3));
        assert!(three > 2 * one && three < 4 * one, "{one} {three}");
        assert_eq!(
            plan(named(3), free, [three, 0]).unwrap().listed_pairs() as u64,
            three
        );
        let refused = plan(named(3), free, [three - 1, 0]).unwrap_err();
        assert_eq!(refused.code, crate::error::ErrorCode::ResourceLimit);
        let steps = predictions(&network.graph, PredictionOptions::default())
            .unwrap()
            .telemetry
            .total_scanned;
        let mut limit = 1;
        while plan(named(1), [limit, 0], free).is_err() {
            limit *= 2;
        }
        assert!(limit >= steps && plan(named(8), [limit, 0], free).is_err());
        assert!(plan(named(8), [16 * limit, 0], free).is_ok());

        // The automatic number is smaller where the first plan is large against either limit.
        let automatic = ChoiceOptions {
            count: 0,
            seed: 1,
            exact: true,
        };
        let number = |listed: u64| {
            let found = plan(automatic, free, [listed, 0]).unwrap();
            found.choices()
        };
        assert_eq!(
            number(u64::MAX),
            automatic.number(300, [1; 2], [u64::MAX; 2])
        );
        assert_eq!(number(30 * one), 3);
        assert_eq!(number(one), 1);
        let by_size = [(300, true), (5_000, false), (5_001, false)];
        let found = by_size.map(|(edges, exact)| super::automatic(edges, exact));
        assert_eq!(found, [8, 2, 1]);
    }

    /// The mean of the squares of the weights over the pairs of draws is one over the number of choices, that
    /// of the products of two choices zero: exactly where the pairs are dealt in turn, and in the mean of
    /// the signs otherwise; and the weights of the mean of all choices sum to one in every pair.
    #[test]
    fn the_mixtures_of_the_choices_estimate_the_mean_of_their_squares() {
        for (pairs, choices, error) in [(4, 1, 0.0), (4, 2, 0.0), (8, 8, 0.0), (40_000, 3, 0.02)] {
            let weight = mixing(pairs, choices, 5);
            let pairs = pairs as f64;
            for j in 0..choices {
                for k in 0..choices {
                    let product = weight.iter().map(|c| c[j] * c[k]).sum::<f64>() / pairs;
                    let want = if j == k { 1.0 / choices as f64 } else { 0.0 };
                    assert!(
                        (product - want).abs() <= error,
                        "{choices} {j} {k} {product}"
                    );
                }
            }
            for c in &weight {
                assert!((c.iter().sum::<f64>() - 1.0).abs() < 1e-12);
            }
            let first = |c: &[Vec<f64>]| c.iter().map(|c| c[0]).sum::<f64>() / c.len() as f64;
            assert!((first(&weight) - 1.0 / choices as f64).abs() < 1e-5);
        }
        assert_eq!(
            mixing(4, 2, 5),
            [[1.0, 0.0], [0.0, 1.0], [1.0, 0.0], [0.0, 1.0]]
        );
    }
}
