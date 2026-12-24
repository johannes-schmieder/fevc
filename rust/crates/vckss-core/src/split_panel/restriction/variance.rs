// SPDX-License-Identifier: MIT

//! KSS's split-sample variance for the kernel of the restriction test.
//!
//! The units are the edges of `Network`: the contrast of a two-match worker, or a match of a worker
//! with more. With z the scaled values of the edges, e_1 and e_2 the residuals of their two
//! predictions, g the loads and C the hollow kernel the estimate is
//!
//!   4 sum_e (g_e e_1e + w_e) (g_e e_2e + w_e) - 2 sum_{e != l} C~_el pi_el,
//!   C~_el = C_el^2 + 2 sum_m (C_me P1_me C_ml P2_ml + C_me P2_me C_ml P1_ml),
//!
//! w the deviations within a match that only controls bring and pi_el a product whose mean is that of
//! the two error variances. Rule B makes products for pairs whose predictions use each other; rule A
//! keeps to those of KSS's supplement: such a pair has no product where C~ is positive, and one
//! with centred squares where it is negative. These are the rules of the firm variance in
//! `estimator.rs`, on edges in place of match units: C has one number per pair of edges here, and
//! with controls the two matches of a worker have no common multiple of it.

use std::sync::Mutex;

use rayon::prelude::*;

use super::model::{Model, Projections};
use crate::error::{BackendError, ErrorCode, Result};
use crate::split_inference::{MoverGraph, SplitPaths};
use crate::split_panel::choices::{seed_of, Renumbered};
use crate::split_panel::entries::zeroed;
use crate::split_panel::pairs::{
    exceptional_pairs, inverted, EdgePair, FrameSize, Sizes, Supports,
};
use crate::split_panel::predictions::{
    most_rerouted, predictions, rerouted_steps, too_much, PredictionOptions, Scratch, Steps,
};

/// Everything that depends on the network alone.
#[derive(Debug)]
pub(super) struct Plan {
    graph: MoverGraph,
    contrasts: usize,
    root: Vec<f64>,
    paths: SplitPaths,
    /// Prediction weights on the scaled values.
    weights: [Vec<f64>; 2],
    pub frame: Vec<EdgePair>,
    pub frame_size: FrameSize,
    /// Slot of every pair of the frame. The slots of the pairs that a prediction uses are the
    /// positions in the first and then the second sets.
    frame_slot: Vec<u32>,
    listed: usize,
    /// Edges with two predictions that use an edge: (edge, position and side).
    users: (Vec<usize>, Vec<(u32, u32)>),
    /// Projected entries of the kernel by slot, none where they are exact.
    pub entries: Vec<[[f32; 2]; 2]>,
    /// The network with other numbers that a further choice of the predictions is from.
    renumbered: Option<Renumbered>,
    options: PredictionOptions,
    /// Steps of the plan and of those of earlier choices, with those of the fits that the sums over pairs
    /// can ask for.
    planned: u64,
    /// The reference's predictions of one unit that avoid another, in place of a search.
    #[cfg(test)]
    pub made: Option<std::collections::HashMap<(u32, u32), Vec<(u32, f64)>>>,
}

/// Options of the plan, those of the split-sample pass.
#[derive(Clone, Copy, Debug)]
pub(super) struct PlanOptions {
    pub predictions: PredictionOptions,
    pub pairs: usize,
    pub listed: [u64; 2],
    pub seed: u64,
    /// Products made for pairs (rule B).
    pub reroute: bool,
    /// Steps and listed pairs of the choices before this one, which count towards the limits.
    pub spent: [u64; 2],
}

impl Plan {
    pub(super) fn new(
        model: &Model,
        given: Option<SplitPaths>,
        // Values of the edges, for the probabilities with which pairs are drawn; empty for equal sizes.
        value: &[f64],
        options: PlanOptions,
    ) -> Result<Self> {
        let graph = model.network.graph.clone();
        let edges = graph.n_edges();
        let paths = match given {
            Some(paths) => paths,
            None => predictions(&graph, options.predictions)?,
        };
        if paths.rows() != edges {
            return Err(BackendError::invalid(
                "restriction_plan",
                "the predictions do not match the network",
            ));
        }
        if paths.edges.iter().any(|x| x.len() > 1 << 30) {
            return Err(BackendError::new(
                ErrorCode::ResourceLimit,
                "restriction_plan",
                "too many support positions",
            ));
        }
        // As for the components: the fits of further predictions that the evaluation can ask for.
        let steps = Steps::new(
            options.predictions.steps,
            edges,
            paths
                .telemetry
                .total_scanned
                .saturating_add(options.spent[0]),
        );
        let mut searches = 0_u64;
        for e in 0..edges {
            let [first, second] = [0, 1].map(|s| paths.offsets[s][e + 1] - paths.offsets[s][e]);
            if options.reroute && second > 0 {
                let fits = rerouted_steps(&options.predictions, [first, second]);
                searches = searches.saturating_add(fits);
            }
        }
        steps.add(searches)?;
        let planned = steps.spent();
        let root = model.root.clone();
        let weights = [0, 1].map(|s| {
            let mut out = Vec::with_capacity(paths.edges[s].len());
            for e in 0..edges {
                for k in paths.offsets[s][e]..paths.offsets[s][e + 1] {
                    out.push(paths.weights[s][k] * root[e] / root[paths.edges[s][k] as usize]);
                }
            }
            out
        });
        let mut plan = Self {
            graph,
            contrasts: model.network.contrasts,
            root,
            weights,
            paths,
            frame: Vec::new(),
            frame_size: FrameSize::default(),
            frame_slot: Vec::new(),
            listed: 0,
            users: Default::default(),
            entries: Vec::new(),
            renumbered: None,
            options: options.predictions,
            planned,
            #[cfg(test)]
            made: None,
        };
        let size = plan.sizes(value);
        let mass: Vec<f64> = plan.root.iter().map(|x| x * x).collect();
        let sizes = Sizes {
            product: &size,
            mass: &mass,
        };
        (plan.frame, plan.frame_size) =
            exceptional_pairs(plan.supports(), sizes, options.pairs, options.seed)?;
        let mut at = plan.paths.edges[0].len() + plan.paths.edges[1].len();
        let mut slots = Vec::with_capacity(plan.frame.len());
        for pair in &plan.frame {
            let (e, l) = (pair.i as usize, pair.l as usize);
            slots.push(match plan.supports().position(0, e, l) {
                Some(position) => position as u32,
                None => {
                    at += 1;
                    (at - 1) as u32
                }
            });
        }
        let [fixed, by_edge] = options.listed;
        let most = fixed.saturating_add(by_edge.saturating_mul(edges as u64));
        let most = most.min(u64::from(u32::MAX) - 1);
        if (at as u64).saturating_add(options.spent[1]) > most {
            return Err(too_much(&format!(
                "lists more than {most} pairs of units on this network"
            )));
        }
        (plan.frame_slot, plan.listed) = (slots, at);
        plan.users = plan.find_users();
        Ok(plan)
    }

    /// Further choice `choice` of the predictions, after those of `spent`: the planner's on the same
    /// network with other numbers (`choices`), with a sample of pairs of its own.
    pub(super) fn further(
        model: &Model,
        value: &[f64],
        options: PlanOptions,
        (choice, seed): (usize, u64),
    ) -> Result<Self> {
        let renumbered = Renumbered::new(&model.network, seed, choice)?;
        let paths = renumbered.predictions(options.predictions, options.spent[0])?;
        let options = PlanOptions {
            seed: seed_of(options.seed, choice),
            ..options
        };
        let mut plan = Self::new(model, Some(paths), value, options)?;
        plan.renumbered = Some(renumbered);
        Ok(plan)
    }

    /// Steps so far, with those of the choices before, and the listed pairs of this one.
    pub(super) fn spent(&self) -> [u64; 2] {
        [self.planned, self.listed as u64]
    }

    /// Steps of the searches that the evaluation makes for pairs, for all choices together.
    pub(super) fn steps(&self) -> Steps {
        Steps::new(self.options.steps, self.edges(), self.planned)
    }

    pub(super) fn edges(&self) -> usize {
        self.root.len()
    }

    fn supports(&self) -> Supports<'_> {
        // Every edge is a unit with the predictions it has.
        Supports {
            paths: &self.paths,
            contrasts: 0,
            alternatives: true,
        }
    }

    /// Edge `e` has one prediction.
    pub(super) fn one(&self, e: usize) -> bool {
        self.supports().one(e)
    }

    /// Bytes on the heap of the plan and of the projected entries.
    pub(super) fn bytes(&self) -> u64 {
        fn of<T>(x: &[T]) -> u64 {
            size_of_val(x) as u64
        }
        let lists: u64 = [0, 1]
            .map(|s| {
                of(&self.paths.edges[s]) + 2 * of(&self.weights[s]) + of(&self.paths.offsets[s])
            })
            .iter()
            .sum();
        lists
            + of(&self.frame)
            + of(&self.frame_slot)
            + of(&self.users.0)
            + of(&self.users.1)
            + of(&self.entries)
            + self.renumbered.as_ref().map_or(0, Renumbered::bytes)
    }

    /// Size of the leave-out products of every edge: |z| |residual| plus the squared residual.
    fn sizes(&self, value: &[f64]) -> Vec<f64> {
        if value.is_empty() {
            return vec![1.0; self.edges()];
        }
        let residual = [0, 1].map(|s| self.residuals(value, s));
        (0..self.edges())
            .map(|e| {
                let second = if self.one(e) { 0 } else { 1 };
                let r = 0.5 * (residual[0][e].abs() + residual[second][e].abs());
                r * (value[e].abs() + r)
            })
            .collect()
    }

    /// The scaled values less their predictions from set `s`.
    fn residuals(&self, value: &[f64], s: usize) -> Vec<f64> {
        (0..self.edges())
            .into_par_iter()
            .with_min_len(1_024)
            .map(|e| {
                let range = self.paths.offsets[s][e]..self.paths.offsets[s][e + 1];
                let edges = &self.paths.edges[s][range.clone()];
                let own = edges.iter().zip(&self.weights[s][range]);
                value[e] - own.map(|(&l, w)| w * value[l as usize]).sum::<f64>()
            })
            .collect()
    }

    fn find_users(&self) -> (Vec<usize>, Vec<(u32, u32)>) {
        let edges = self.edges();
        let (start, position) = inverted(edges, |add| {
            for s in 0..2 {
                for (k, &l) in self.paths.edges[s].iter().enumerate() {
                    add(l, ((k as u32) << 1) | s as u32);
                }
            }
        });
        let owner = [0, 1].map(|s| {
            let mut owner = vec![0_u32; self.paths.edges[s].len()];
            for e in 0..edges {
                owner[self.paths.offsets[s][e]..self.paths.offsets[s][e + 1]].fill(e as u32);
            }
            owner
        });
        let (mut users_start, mut users) = (vec![0_usize], Vec::new());
        for l in 0..edges {
            for &code in &position[start[l]..start[l + 1]] {
                let m = owner[(code & 1) as usize][(code >> 1) as usize];
                if !self.one(m as usize) {
                    users.push((m, code));
                }
            }
            users[users_start[l]..].sort_unstable();
            users_start.push(users.len());
        }
        users.shrink_to_fit();
        (users_start, users)
    }

    /// Slot of position `k` of the sets `s`.
    fn support_slot(&self, s: usize, k: usize) -> usize {
        k + if s == 0 { 0 } else { self.paths.edges[0].len() }
    }

    /// The entries of the listed pairs from the projections.
    pub(super) fn entries(&self, x: &Projections) -> Result<Vec<[[f32; 2]; 2]>> {
        let mut out = zeroed::<[[f32; 2]; 2]>(self.listed, "kernel entries of the listed pairs")?;
        let (first, rest) = out.split_at_mut(self.paths.edges[0].len());
        let (second, frame) = rest.split_at_mut(self.paths.edges[1].len());
        for (s, entries) in [first, second].into_iter().enumerate() {
            let mut rows = Vec::with_capacity(self.edges());
            let mut left = entries;
            for e in 0..self.edges() {
                let count = self.paths.offsets[s][e + 1] - self.paths.offsets[s][e];
                let (row, tail) = left.split_at_mut(count);
                rows.push(row);
                left = tail;
            }
            rows.into_par_iter().enumerate().for_each(|(e, row)| {
                let own = &self.paths.edges[s][self.paths.offsets[s][e]..];
                for (entry, &l) in row.iter_mut().zip(own) {
                    *entry = x.pair(e, l as usize);
                }
            });
        }
        let from = self.listed - frame.len();
        let mut listed = Vec::with_capacity(frame.len());
        for (pair, &slot) in self.frame.iter().zip(&self.frame_slot) {
            if slot as usize >= from {
                listed.push((pair.i, pair.l));
            }
        }
        frame
            .par_iter_mut()
            .zip(listed)
            .for_each(|(entry, (e, l))| {
                *entry = x.pair(e as usize, l as usize);
            });
        Ok(out)
    }
}

/// Exact rows of P_U and Q of some edges, in place of the projected ones.
#[derive(Debug, Default)]
pub(super) struct ExactRows {
    /// By edge: the number of its row plus one, or zero.
    pub place: Vec<u32>,
    pub rows: Vec<[Vec<f64>; 2]>,
}

/// What the controls add to the kernel: C_el gains (z_e'z_l - w_e'w_l) / r + (b_e'z_l + z_e'b_l) / 2.
#[derive(Clone, Debug, Default)]
pub(super) struct LowRank {
    pub widths: [usize; 2],
    /// By edge: z and w, the coordinates of the edge in the controls' parts of P_U and P_R.
    pub free: Vec<f64>,
    pub tied: Vec<f64>,
    /// By edge: b, which the correction by blocks adds.
    pub shift: Vec<f64>,
}

impl LowRank {
    pub(super) fn entry(&self, rank: f64, e: usize, l: usize) -> f64 {
        let of = |a: &[f64], b: &[f64], n: usize| -> f64 {
            let (x, y) = (&a[e * n..(e + 1) * n], &b[l * n..(l + 1) * n]);
            x.iter().zip(y).map(|(x, y)| x * y).sum()
        };
        let [n, m] = self.widths;
        (of(&self.free, &self.free, n) - of(&self.tied, &self.tied, m)) / rank
            + 0.5 * (of(&self.shift, &self.free, n) + of(&self.free, &self.shift, n))
    }
}

/// The kernel on the listed pairs of one choice of the predictions.
#[derive(Clone, Copy)]
pub(super) struct Kernel<'a> {
    pub model: &'a Model,
    pub entries: &'a [[[f32; 2]; 2]],
    pub exact: &'a ExactRows,
    pub ratio: &'a [f64],
    pub rank: f64,
    pub low: Option<&'a LowRank>,
    /// Projected diagonal entries of P_U and Q and the number of projections, for the error of an entry.
    pub diagonal: [&'a [f64]; 2],
    pub probes: f64,
}

impl Kernel<'_> {
    /// P_U and Q between two edges where they are exact.
    fn known(&self, e: usize, l: usize) -> Option<[f64; 2]> {
        if let Some(entry) = self.model.entry(e, l) {
            return Some(entry);
        }
        let place = |e: usize| self.exact.place.get(e).copied().filter(|&x| x > 0);
        let row = |k: u32, l: usize| self.exact.rows[k as usize - 1].each_ref().map(|x| x[l]);
        place(e)
            .map(|k| row(k, l))
            .or_else(|| place(l).map(|k| row(k, e)))
    }

    fn mix(&self, [p, q]: [f64; 2], e: usize, l: usize) -> f64 {
        let low = self.low.map_or(0.0, |x| x.entry(self.rank, e, l));
        q / self.rank + p * 0.5 * (self.ratio[e] + self.ratio[l]) + low
    }

    /// C_el for e != l, exact.
    pub(super) fn exact_entry(&self, e: usize, l: usize) -> Option<f64> {
        self.known(e, l).map(|x| self.mix(x, e, l))
    }

    /// C_el from each half of the projections.
    fn entry(&self, slot: usize, e: usize, l: usize) -> [f64; 2] {
        if let Some(x) = self.exact_entry(e, l) {
            return [x; 2];
        }
        let [p, q] = self.entries[slot];
        [0, 1].map(|h| self.mix([f64::from(p[h]), f64::from(q[h])], e, l))
    }

    /// Standard deviation of the product of the two halves of C_el: with s^2 the variance of either,
    /// that of the product is 2 C^2 s^2 + s^4. A projection gives q_e q_l / r + rho p_e p_l with q = Qz
    /// and p = P_U z, whose covariances are the entries of Q and P_U.
    fn noise(&self, slot: usize, e: usize, l: usize) -> f64 {
        if self.known(e, l).is_some() {
            return 0.0;
        }
        let [p, q] = self.entries[slot].map(|x| 0.5 * f64::from(x[0] + x[1]));
        let [pe, pl] = [e, l].map(|e| self.diagonal[0][e]);
        let [qe, ql] = [e, l].map(|e| self.diagonal[1][e]);
        let (a, b) = (1.0 / self.rank, 0.5 * (self.ratio[e] + self.ratio[l]));
        let single = (a * a + 2.0 * a * b) * (qe * ql + q * q) + b * b * (pe * pl + p * p);
        let variance = single.max(0.0) / (0.5 * self.probes);
        let [x, y] = self.entry(slot, e, l);
        (variance * (2.0 * (x * y).abs() + variance)).sqrt()
    }
}

/// The outcome of an evaluation by edge.
#[derive(Clone, Debug, Default)]
pub(super) struct Outcome {
    /// Scaled values, net of the fitted controls.
    pub value: Vec<f64>,
    /// Loads, and the loads times the deviations from the match means.
    pub load: Vec<f64>,
    pub within: Vec<f64>,
    /// Residual from the fit without the edge.
    pub left_out: Vec<f64>,
    /// Sum of one square per stayer.
    pub stayers: f64,
    /// |D'y|, which carries an error of the residuals into the correction of the statistic.
    pub shifted: f64,
}

/// Residuals of the predictions.
pub(super) struct Products {
    pub value: Vec<f64>,
    residual: [Vec<f64>; 2],
    /// z e_1, the first leave-out products.
    pub first: Vec<f64>,
    /// For an edge with one prediction, what stands for its error in place of the leave-out residual, if
    /// that does not: the deviation of the edge from the worker's other matches.
    pub own: Vec<Option<f64>>,
}

impl Products {
    /// Bytes for every edge.
    pub const BYTES: usize = 4 * size_of::<f64>() + size_of::<Option<f64>>();
}

/// The first term in its parts, and the bound with one square per edge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FirstTerm {
    pub split: f64,
    pub single: f64,
    pub contrast: f64,
    pub stayers: f64,
    pub bound: f64,
}

impl FirstTerm {
    pub fn total(&self) -> f64 {
        self.contrast + self.split + self.single + self.stayers
    }

    /// The mean over the choices of the predictions.
    pub(super) fn mean(own: &[Self]) -> Self {
        let of = |part: fn(&Self) -> f64| super::mean(own.iter().map(part));
        Self {
            split: of(|x| x.split),
            single: of(|x| x.single),
            contrast: of(|x| x.contrast),
            // Common to all choices.
            stayers: own[0].stayers,
            bound: of(|x| x.bound),
        }
    }
}

/// The sum over pairs less its separable part, with the numerical variances of the correction.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct PairTerms {
    pub dependence: f64,
    pub correction: f64,
    pub sampling: f64,
    pub entries: f64,
}

/// Sums of N terms in fixed blocks and a fixed order, so that they do not depend on the threads.
pub(super) fn sums<const N: usize>(
    count: usize,
    term: impl Fn(usize) -> [f64; N] + Sync,
) -> [f64; N] {
    const BLOCK: usize = 1_024;
    let blocks: Vec<[f64; N]> = (0..count.div_ceil(BLOCK))
        .into_par_iter()
        .map(|block| {
            let mut sum = [0.0; N];
            for k in block * BLOCK..((block + 1) * BLOCK).min(count) {
                for (sum, x) in sum.iter_mut().zip(term(k)) {
                    *sum += x;
                }
            }
            sum
        })
        .collect();
    let mut total = [0.0; N];
    for block in blocks {
        for (total, x) in total.iter_mut().zip(block) {
            *total += x;
        }
    }
    total
}

impl Plan {
    /// The residuals of the two predictions of every edge. `inverse` holds the leave-out factors of the
    /// fit without controls.
    pub(super) fn products(&self, value: &[f64], inverse: &[f64]) -> Products {
        let first = self.residuals(value, 0);
        let mut second = self.residuals(value, 1);
        for e in (0..self.edges()).filter(|&e| self.one(e)) {
            second[e] = first[e];
        }
        let residual = [first, second];
        Products {
            value: value.to_vec(),
            first: value.iter().zip(&residual[0]).map(|(z, e)| z * e).collect(),
            own: self.own(value, &residual, inverse),
            residual,
        }
    }

    /// The edges of the worker of edge `e`, a match of a worker with three or more.
    fn of_worker(&self, e: usize) -> core::ops::Range<usize> {
        let node = |k: &usize| self.graph.tail()[*k] == self.graph.tail()[e];
        let first = (self.contrasts..e).rev().take_while(node).last();
        let last = (e + 1..self.edges()).take_while(node).last();
        first.unwrap_or(e)..last.unwrap_or(e) + 1
    }

    /// The outcome of every edge without the worker effect: a contrast, or the scaled difference between
    /// the mean of a match and that of the worker's other records.
    fn deviations(&self, value: &[f64]) -> Vec<f64> {
        let mut out = value.to_vec();
        let mut from = self.contrasts;
        while from < self.edges() {
            let range = self.of_worker(from);
            let (mut sum, mut mass) = (0.0, 0.0);
            for k in range.clone() {
                sum += self.root[k] * value[k];
                mass += self.root[k] * self.root[k];
            }
            for k in range.clone() {
                let root = self.root[k];
                out[k] -= root * (sum - root * value[k]) / (mass - root * root);
            }
            from = range.end;
        }
        out
    }

    /// What stands for the error of an edge with one prediction, where it is not the leave-out residual.
    ///
    /// The load g_e of an edge does not depend on its own error, since the kernel is hollow. So for any c
    /// that does not depend on it either the mean of g_e^2 (z_e - c)^2 is E g_e^2 s_e, the edge's part of the
    /// variance, plus E g_e^2 (m_e - c)^2, whether or not the hypothesis holds: every such square is large
    /// enough. In the leave-out residual c is the prediction from the others, whose errors are in g_e too and
    /// bring their fourth moments. In `deviations` it is the mean of the worker's other matches, which has
    /// their firm effects in it. Neither is the smaller one in every panel, so the choice is made in KSS's
    /// manner (`SplitPanel::alone`): from the edges of the same kind with two predictions that do not depend
    /// on the outcome of e, by the expected squares. It does not depend on the error of e and keeps the mean
    /// large enough.
    fn own(&self, value: &[f64], residual: &[Vec<f64>; 2], inverse: &[f64]) -> Vec<Option<f64>> {
        let deviation = self.deviations(value);
        // Error variance and square of the deviation, with the mass of the edge.
        let pooled = |e: usize| {
            let split = residual[0][e] * residual[1][e];
            [split, deviation[e].powi(2), self.root[e].powi(2), 1.0]
        };
        let (start, users) = &self.users;
        let mut out = vec![None; self.edges()];
        for kind in [0..self.contrasts, self.contrasts..self.edges()] {
            let mut total = [0.0; 4];
            for e in kind.clone().filter(|&e| !self.one(e)) {
                total = core::array::from_fn(|k| total[k] + pooled(e)[k]);
            }
            for e in kind.clone().filter(|&e| self.one(e)) {
                // Those that a prediction or, for a match, the deviation ties to the outcome of e.
                let predicted = users[start[e]..start[e + 1]].iter().map(|x| x.0 as usize);
                let mut tied: Vec<usize> = predicted.filter(|m| kind.contains(m)).collect();
                if e >= self.contrasts {
                    tied.extend(self.of_worker(e).filter(|&m| !self.one(m)));
                    tied.sort_unstable();
                }
                tied.dedup();
                let mut sums = total;
                for m in tied {
                    let x = pooled(m);
                    sums = core::array::from_fn(|k| sums[k] - x[k]);
                }
                let [error, square, scale, count] = sums;
                if count > 0.5 && error > 0.0 {
                    let signal = (square - error) / scale.max(f64::MIN_POSITIVE);
                    let prediction = error / count * (inverse[e] - 1.0);
                    let chosen = self.root[e].powi(2) * signal < prediction;
                    out[e] = chosen.then(|| deviation[e]);
                }
            }
        }
        out
    }

    pub(super) fn first_term(&self, x: &Products, y: &Outcome) -> FirstTerm {
        let [split, single, contrast, bound] = sums(self.edges(), |e| {
            let alone = x.own[e].unwrap_or(y.left_out[e]);
            let part = |r: f64| y.load[e] * r + y.within[e];
            let bound = 4.0 * part(alone) * part(alone);
            let first = if self.one(e) {
                bound
            } else {
                4.0 * part(x.residual[0][e]) * part(x.residual[1][e])
            };
            if e < self.contrasts {
                [0.0, 0.0, first, bound]
            } else if self.one(e) {
                [0.0, first, 0.0, bound]
            } else {
                [first, 0.0, 0.0, bound]
            }
        });
        FirstTerm {
            split,
            single,
            contrast,
            stayers: y.stayers,
            bound: bound + y.stayers,
        }
    }

    /// The sum over pairs without its separable part sum_{e != l} C_el^2 a_e a_l, for several outcomes:
    /// the entries of the kernel and the predictions made for pairs belong to the network and serve all.
    pub(super) fn pair_terms(
        &self,
        kernel: &Kernel<'_>,
        outcomes: &[Products],
        reroute: bool,
        steps: &Steps,
    ) -> Result<Vec<PairTerms>> {
        const BLOCK: usize = 1_024;
        let mut out = vec![PairTerms::default(); outcomes.len()];
        // 4 sum_m (sum_e C_me P1_me a_e) (sum_l C_ml P2_ml a_l).
        let blocks: Vec<Vec<f64>> = (0..self.edges().div_ceil(BLOCK))
            .into_par_iter()
            .map(|block| {
                let mut total = vec![0.0; outcomes.len()];
                for m in block * BLOCK..((block + 1) * BLOCK).min(self.edges()) {
                    if self.one(m) {
                        continue;
                    }
                    let side = [0, 1].map(|s| {
                        let mut sums = vec![[0.0; 2]; outcomes.len()];
                        for k in self.paths.offsets[s][m]..self.paths.offsets[s][m + 1] {
                            let l = self.paths.edges[s][k] as usize;
                            let c = kernel.entry(self.support_slot(s, k), m, l);
                            for (sum, x) in sums.iter_mut().zip(outcomes) {
                                let scale = self.weights[s][k] * x.first[l];
                                *sum = [sum[0] + c[0] * scale, sum[1] + c[1] * scale];
                            }
                        }
                        sums
                    });
                    for (total, (a, b)) in total.iter_mut().zip(side[0].iter().zip(&side[1])) {
                        *total += 4.0 * cross(*a, *b);
                    }
                }
                total
            })
            .collect();
        for block in blocks {
            for (out, x) in out.iter_mut().zip(block) {
                out.dependence += x;
            }
        }
        // Every pair is searched for once, so the total does not depend on the threads.
        let spare: Mutex<Vec<Scratch>> = Mutex::default();
        let blocks: Vec<Vec<[f64; 3]>> = (0..self.frame.len().div_ceil(BLOCK))
            .into_par_iter()
            .map(|block| {
                let found = spare.lock().ok().and_then(|mut x| x.pop());
                let mut scratch = found
                    .unwrap_or_else(|| Scratch::new(self.graph.n_firms(), self.graph.n_edges()));
                let mut sums = vec![[0.0; 3]; outcomes.len()];
                for k in block * BLOCK..((block + 1) * BLOCK).min(self.frame.len()) {
                    let search = reroute.then_some((&mut scratch, steps));
                    let missed = f64::from(self.frame[k].missed);
                    self.correction(kernel, outcomes, k, search, |j, [value, noise]| {
                        sums[j][0] += value;
                        sums[j][1] += missed * value * value;
                        sums[j][2] += noise * noise;
                    })?;
                }
                if let Ok(mut spare) = spare.lock() {
                    spare.push(scratch);
                }
                Ok(sums)
            })
            .collect::<Result<_>>()?;
        for block in blocks {
            for (out, x) in out.iter_mut().zip(block) {
                out.correction += x[0];
                out.sampling += x[1];
                out.entries += x[2];
            }
        }
        Ok(out)
    }

    /// C~_el for pair `index` of the frame, and the same with the mean of the halves in every factor,
    /// which decides about the sign: the product of the halves is unbiased but often negative where C~
    /// is small.
    pub(super) fn coefficient(&self, kernel: &Kernel<'_>, index: usize) -> [f64; 2] {
        let pair = self.frame[index];
        let (e, l) = (pair.i as usize, pair.l as usize);
        let own = kernel.entry(self.frame_slot[index] as usize, e, l);
        let (mut coefficient, mut sign) = (own[0] * own[1], mean(own) * mean(own));
        let (start, users) = &self.users;
        let (mine, theirs) = (
            &users[start[e]..start[e + 1]],
            &users[start[l]..start[l + 1]],
        );
        let (mut i, mut j) = (0, 0);
        while i < mine.len() && j < theirs.len() {
            match mine[i].0.cmp(&theirs[j].0) {
                core::cmp::Ordering::Less => i += 1,
                core::cmp::Ordering::Greater => j += 1,
                core::cmp::Ordering::Equal => {
                    let (m, p, q) = (mine[i].0 as usize, mine[i].1, theirs[j].1);
                    if p & 1 != q & 1 {
                        let [a, b] = [(p, e), (q, l)].map(|(code, unit)| {
                            let (s, k) = ((code & 1) as usize, (code >> 1) as usize);
                            let weight = self.weights[s][k];
                            kernel
                                .entry(self.support_slot(s, k), m, unit)
                                .map(|c| c * weight)
                        });
                        coefficient += 2.0 * cross(a, b);
                        sign += 2.0 * mean(a) * mean(b);
                    }
                    i += 1;
                    j += 1;
                }
            }
        }
        [coefficient, sign]
    }

    /// What the pair rules add for one pair, both orders, and its standard deviation from the
    /// projected entry: given to `add` with the number of the outcome.
    fn correction(
        &self,
        kernel: &Kernel<'_>,
        outcomes: &[Products],
        index: usize,
        // For products made for the pair; none without them.
        search: Option<(&mut Scratch, &Steps)>,
        mut add: impl FnMut(usize, [f64; 2]),
    ) -> Result<()> {
        let pair = self.frame[index];
        let (e, l) = (pair.i as usize, pair.l as usize);
        let slot = self.frame_slot[index] as usize;
        let [coefficient, sign] = self.coefficient(kernel, index);
        let noise = kernel.noise(slot, e, l);
        let sup = self.supports();
        let (forward, backward) = (sup.case(e, l), sup.case(l, e));
        // Of a unit and the other one: the residuals whose product is made for the pair, and the residual
        // of the other.
        let mut made = Vec::new();
        if let Some((scratch, steps)) = search.filter(|_| forward >= 4 && backward >= 4) {
            for (p, q) in [(e, l), (l, e)] {
                let Some(other) = self.avoiding(q, p) else {
                    continue;
                };
                if let Some(square) = self.split_avoiding((scratch, steps), p, q)? {
                    made.push((p, q, square, other));
                }
            }
        }
        for (j, x) in outcomes.iter().enumerate() {
            let default = x.first[e] * x.first[l];
            let excess = if made.is_empty() {
                let bound = usize::from(sign < 0.0);
                self.product(x, forward, e, l)[bound] + self.product(x, backward, l, e)[bound]
                    - 2.0 * default
            } else {
                let mut sum = 0.0;
                for &(p, q, ref square, other) in &made {
                    sum += self.square(x, p, square) * x.value[q] * x.residual[other][q];
                }
                2.0 * (sum / made.len() as f64 - default)
            };
            let excess = f64::from(pair.weight) * excess;
            add(j, [coefficient * excess, noise * excess]);
        }
        Ok(())
    }

    /// KSS's products for the ordered pair (e, l), for a nonnegative and for a negative coefficient.
    fn product(&self, x: &Products, case: u8, e: usize, l: usize) -> [f64; 2] {
        let sup = self.supports();
        let single =
            |e: usize, other: usize| x.value[e] * x.residual[usize::from(sup.has(0, e, other))][e];
        let split = |e: usize| x.residual[0][e] * x.residual[1][e];
        let square = |e: usize| x.value[e] * x.value[e];
        match case {
            1 => [single(e, l) * single(l, e); 2],
            2 => [split(e) * single(l, e); 2],
            3 => [single(e, l) * split(l); 2],
            4 => [0.0, single(e, l) * square(l)],
            5 => [0.0, square(e) * single(l, e)],
            _ => [0.0, square(e) * square(l)],
        }
    }

    /// The prediction of edge `e` that avoids edge `l`.
    fn avoiding(&self, e: usize, l: usize) -> Option<usize> {
        let sup = self.supports();
        if !sup.has(0, e, l) {
            Some(0)
        } else if sup.one(e) {
            None
        } else {
            Some(1)
        }
    }

    /// The product of the two residuals of edge `e`.
    fn square(&self, x: &Products, e: usize, square: &Square) -> f64 {
        let (kept, weights) = match square {
            None => return x.residual[0][e] * x.residual[1][e],
            Some(square) => square,
        };
        let scaled = |&(k, w): &(u32, f64)| w / self.root[k as usize] * x.value[k as usize];
        let prediction = self.root[e] * weights.iter().map(scaled).sum::<f64>();
        x.residual[*kept][e] * (x.value[e] - prediction)
    }

    /// Two disjoint predictions of edge `e` that avoid edge `l`.
    fn split_avoiding(
        &self,
        (scratch, steps): (&mut Scratch, &Steps),
        e: usize,
        l: usize,
    ) -> Result<Option<Square>> {
        let sup = self.supports();
        if sup.one(e) {
            return Ok(None);
        }
        let kept = match (sup.has(0, e, l), sup.has(1, e, l)) {
            (false, false) => return Ok(Some(None)),
            (true, _) => 1,
            (_, true) => 0,
        };
        let pair = (e as u32, l as u32);
        let most = most_rerouted(&self.options, [0, 1].map(|s| sup.get(s, e).len()));
        let taken = sup.get(kept, e);
        let (weights, visits) = match &self.renumbered {
            Some(of) => of.reroute(scratch, pair, taken, (2, most))?,
            None => scratch.reroute(&self.graph, pair, taken, (2, most))?,
        };
        steps.add(visits)?;
        #[cfg(test)]
        let weights = match &self.made {
            Some(made) => made.get(&pair).cloned(),
            None => weights,
        };
        Ok(weights.map(|weights| Some((kept, weights))))
    }
}

/// Predictions for the product of two residuals of an edge: its own two, or the number of the one that
/// is kept and the weights of one that is made.
type Square = Option<(usize, Vec<(u32, f64)>)>;

fn mean(a: [f64; 2]) -> f64 {
    0.5 * (a[0] + a[1])
}

/// Mean over the two assignments of the halves to the factors.
fn cross(a: [f64; 2], b: [f64; 2]) -> f64 {
    0.5 * (a[0] * b[1] + a[1] * b[0])
}
