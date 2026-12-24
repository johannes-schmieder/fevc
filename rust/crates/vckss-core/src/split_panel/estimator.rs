// SPDX-License-Identifier: MIT

//! The variance estimate of a component from its loads, leave-out products and kernel entries.
//!
//! Notation of the note: y the scaled unit outcomes net of their mean, g = Cy the loads, f the
//! unit mass, r = B_uu / M_uu the leave-out ratios, so that C_uv = B_uv + P_uv (r_u + r_v) / 2
//! for u != v. An edge e has the value d (a match mean or the contrast of two) and residuals
//! R_s = d - prediction s. All formulas are in unit means, where the two matches of a
//! two-match worker have loads sqrt(f) g and the contrast variance is estimated by R_1 R_2.
//!
//! Entries from projections come in two independent halves. Every product of two entries takes
//! one factor from each, and so do the corrections for the noise of the leave-out ratios: the
//! kernel that the point estimate uses has the small diagonal B_uu - M_uu r_u.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use rayon::prelude::*;

use super::choices::{seed_of, ChoiceOptions, Renumbered};
use super::entries::{leverage_batch, target_batch, zeroed, Carry, Leverage, Target, PROBE_BLOCK};
use super::network::{Network, PanelUnits, NONE};
use super::pairs::{exceptional_pairs, inverted, EdgePair, FrameSize, Sizes, Supports};
use super::predictions::{
    most_rerouted, predictions, rerouted_steps, too_much, PredictionOptions, Scratch, Steps,
};
use super::replicates::{Groups, Without};
use crate::error::{BackendError, ErrorCode, Result};
use crate::split_inference::SplitPaths;

pub mod sensitivity;

/// Worker variance, firm variance, covariance, variance of the sum.
pub const TARGETS: usize = 4;

/// Weights of a linear combination of the worker variance, the firm variance and the covariance.
/// Its estimate is one quadratic form in the outcomes, whose kernel, loads and leave-out ratios are
/// the same combination of theirs.
pub type Weights = [f64; 3];

/// The four targets as such combinations.
pub const REPORTED: [Weights; TARGETS] = [
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [1.0, 1.0, 2.0],
];

/// The combination of three numbers. For the weights (1, 1, 2) it is the sum's w + f + 2 c bit for
/// bit, and with one weight of one and zeros the number itself.
pub fn combine(weights: &Weights, [w, f, c]: [f64; 3]) -> f64 {
    weights[0] * w + weights[1] * f + weights[2] * c
}

/// Exact kernel entries are solved for until the noise of the others is below this share of the
/// first term for every target, which is one per cent of the standard error ...
const ENTRY_NOISE: f64 = 0.02;
/// ... and for at most this many edges.
const EXACT_EDGES: usize = 16;
/// Pairs with noise below this share are left out of the search for these edges.
const PAIR_NOISE: f64 = 1e-4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelOptions {
    pub predictions: PredictionOptions,
    /// Sampled pairs of each exceptional class.
    pub pairs: usize,
    /// Pairs of units whose kernel entries the projections may fill, and those allowed besides for
    /// every edge of the network. Panels of the usual shape have 45 to 130 per edge.
    pub listed: [u64; 2],
    pub seed: u64,
    /// Pair rules may use either leave-out product of a match of a two-match worker.
    pub alternatives: bool,
    /// Pairs of matches that use each other in their predictions get predictions of their own.
    pub reroute: bool,
    /// Where the kernel joins the two matches of a two-match worker, or the two independent records
    /// of a stayer, each of the two enters the first term with the square of its own change of the
    /// estimate, or the two with the larger square alone (`kept_squares`), which needs no
    /// condition on the errors' third and fourth moments. False: the two
    /// share the product of two residuals of their contrast, whose bound needs errors with zero
    /// third moments and a fourth moment of at least three times the squared variance, as normal
    /// errors have.
    pub two_match_squares: bool,
    /// The choices of the prediction sets over which the estimates are averaged.
    pub choices: ChoiceOptions,
    /// Worker threads; zero uses the caller's pool.
    pub threads: usize,
}

impl Default for PanelOptions {
    fn default() -> Self {
        Self {
            predictions: PredictionOptions::default(),
            pairs: 2_000_000,
            listed: [20_000_000, 500],
            seed: 8_675_309,
            alternatives: true,
            reroute: true,
            two_match_squares: false,
            choices: ChoiceOptions::default(),
            threads: 0,
        }
    }
}

#[derive(Debug)]
enum Values {
    /// The entries of B are allocated with the first target probes: the leverage probes are the
    /// point where the memory of the command peaks.
    Projected(Vec<Leverage>, Vec<Target>),
    /// P and the three primitive entries of B, and that of the firm variance for the products of wage
    /// changes, which sees two matches of one worker through their contrast.
    Exact(Vec<[f64; 5]>),
}

/// Where the entries of the listed pairs are.
///
/// The list holds, in this order: every mover unit with itself; the two matches of every
/// two-match worker; for every edge, and for its first and then its second support, the units of
/// the edge with those of every edge of the support; and for every exceptional pair that no
/// first support lists, the units of its first edge with those of its second. The block of two
/// edges runs over the units of the first edge and, within them, over those of the second.
#[derive(Debug)]
struct Layout {
    /// Number of listed pairs.
    listed: usize,
    /// First slot of the block of an edge with every edge of its supports.
    support_slot: [Vec<u32>; 2],
    /// First slot of the block of every exceptional pair.
    frame_slot: Vec<u32>,
    /// Stretches of the list that one thread takes at a time.
    runs: Vec<Run>,
}

/// The first pair of a stretch of the list: its slot and its item, which is a mover unit, a
/// two-match worker, an edge with its supports or an exceptional pair.
#[derive(Clone, Copy, Debug)]
struct Run {
    slot: usize,
    part: Part,
    item: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Diagonal,
    Within,
    Support,
    Frame,
}

/// A stretch ends at the first item that starts this many pairs after its first, or more.
const RUN: usize = 2_048;

/// A listed pair: the position of its entries and its two units.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Listed {
    slot: usize,
    u: u32,
    v: u32,
}

/// The listed pairs without their entries.
#[derive(Clone, Copy, Debug)]
struct Listing<'a> {
    network: &'a Network,
    paths: &'a SplitPaths,
    frame: &'a [EdgePair],
    layout: &'a Layout,
}

impl<'a> Listing<'a> {
    fn units(self, e: usize) -> &'a [u32] {
        let x = &self.network.edge_units[e];
        &x[..if x[1] == NONE { 1 } else { 2 }]
    }

    /// A mover unit with itself.
    fn diagonal(u: usize) -> Listed {
        Listed {
            slot: u,
            u: u as u32,
            v: u as u32,
        }
    }

    /// The two matches of two-match worker `e`.
    fn within(self, e: usize) -> Listed {
        let [u, v] = self.network.edge_units[e];
        Listed {
            slot: self.network.unit_edge.len() + e,
            u,
            v,
        }
    }

    /// Unit `a` of edge `e` with unit `b` of edge `l`, in the block of the two edges that starts
    /// at `first`.
    fn block(self, first: u32, (e, a): (usize, usize), (l, b): (usize, usize)) -> Listed {
        let (us, vs) = (self.units(e), self.units(l));
        Listed {
            slot: first as usize + a * vs.len() + b,
            u: us[a],
            v: vs[b],
        }
    }

    /// The block of edges `e` and `l`.
    fn pairs(self, e: usize, l: usize, visit: &mut impl FnMut(u32, u32)) {
        for &u in self.units(e) {
            for &v in self.units(l) {
                visit(u, v);
            }
        }
    }

    /// Calls `visit` with the two units of every pair of stretch `run`, in the order of the list.
    fn walk(self, run: usize, mut visit: impl FnMut(u32, u32)) {
        let (network, runs) = (self.network, &self.layout.runs);
        let Run { slot, part, item } = runs[run];
        let next = runs.get(run + 1).filter(|next| next.part == part);
        let items = |all: usize| item as usize..next.map_or(all, |next| next.item as usize);
        match part {
            Part::Diagonal => {
                for u in items(network.unit_edge.len()) {
                    visit(u as u32, u as u32);
                }
            }
            Part::Within => {
                for [u, v] in &network.edge_units[items(network.contrasts)] {
                    visit(*u, *v);
                }
            }
            Part::Support => {
                for e in items(network.edges()) {
                    for s in 0..2 {
                        let (first, end) = (self.paths.offsets[s][e], self.paths.offsets[s][e + 1]);
                        for &l in &self.paths.edges[s][first..end] {
                            self.pairs(e, l as usize, &mut visit);
                        }
                    }
                }
            }
            Part::Frame => {
                for k in items(self.frame.len()) {
                    // A pair that a first support lists has its entries there, before `slot`.
                    if self.layout.frame_slot[k] as usize >= slot {
                        let pair = self.frame[k];
                        self.pairs(pair.i as usize, pair.l as usize, &mut visit);
                    }
                }
            }
        }
    }

    /// The entries of the listed pairs, cut at the stretches of the list.
    fn pieces<T>(self, mut entries: &mut [T]) -> Vec<&mut [T]> {
        let runs = &self.layout.runs;
        (0..runs.len())
            .map(|run| {
                let end = runs
                    .get(run + 1)
                    .map_or(self.layout.listed, |next| next.slot);
                let (piece, rest) = std::mem::take(&mut entries).split_at_mut(end - runs[run].slot);
                entries = rest;
                piece
            })
            .collect()
    }

    /// Calls `f` with the entry and the two units of every listed pair.
    fn for_each<T: Send>(self, entries: &mut [T], f: impl Fn(&mut T, u32, u32) + Sync) {
        // The units of a stretch are looked up before its entries are touched: the loop over
        // the entries, which reads rows far apart, then has none of the branches of the walk.
        self.pieces(entries)
            .into_par_iter()
            .enumerate()
            .for_each_init(Vec::new, |pairs, (run, piece)| {
                pairs.clear();
                self.walk(run, |u, v| pairs.push((u, v)));
                debug_assert_eq!(pairs.len(), piece.len());
                for (entry, &(u, v)) in piece.iter_mut().zip(pairs.iter()) {
                    f(entry, u, v);
                }
            });
    }
}

/// As many default entries as there are listed pairs. Slots are kept in 32 bits, so more pairs
/// are refused before any memory is asked for.
fn entries<T: Clone + Default + Send>(listed: usize) -> Result<Vec<T>> {
    if listed >= u32::MAX as usize {
        return Err(BackendError::new(
            ErrorCode::ResourceLimit,
            "split_panel",
            "too many listed pairs",
        ));
    }
    zeroed(listed, "kernel entries of the listed pairs")
}

/// Support positions of one side, which `users` packs with the side into 32 bits. More are
/// refused before any memory is asked for.
fn support_positions(lengths: [usize; 2]) -> Result<()> {
    if lengths.iter().any(|&n| n > 1 << 31) {
        return Err(BackendError::new(
            ErrorCode::ResourceLimit,
            "split_panel",
            "too many support positions",
        ));
    }
    Ok(())
}

/// Everything that depends on the network only, and the kernel entries collected for it.
///
/// With several choices of the prediction sets (`choices`) this is the first one, and `further` holds the
/// others as panels of their own: each has its sets, its list of pairs with their entries and its sample
/// of pairs. The projections, the exact rows and the stayers are common. An estimate is then made
/// complete for every choice, and the estimates, their first terms and their bounds are averaged before
/// anything is replaced.
#[derive(Debug)]
pub struct SplitPanel {
    movers: usize,
    options: PanelOptions,
    mass: Vec<f64>,
    network: Network,
    paths: SplitPaths,
    frame: Vec<EdgePair>,
    frame_size: FrameSize,
    /// Units of every stayer, as (first, end) in `stayer_units`.
    stayers: Vec<(u32, u32)>,
    stayer_units: Vec<u32>,
    /// The listed pairs of units, for which kernel entries are collected.
    layout: Layout,
    /// Three-plus-match units with two predictions that use an edge: (edge, side and position).
    /// Made by the first evaluation.
    users: OnceLock<(Vec<usize>, Vec<(u32, u32)>)>,
    /// `Supports::case` of either order of every exceptional pair, and with the contrasts as units.
    /// Made by the first evaluation: they follow from the predictions, and take a good part of
    /// the time of an evaluation.
    cases: OnceLock<Vec<[u8; 4]>>,
    values: Values,
    /// Units whose listed entries are exact although the others are projected.
    exact: Vec<u32>,
    /// Solves spent on exact rows of the kernel.
    exact_solves: u64,
    /// Steps of the plan, with those of the fits that an evaluation can ask for.
    planned: u64,
    /// The network of the planner where it is a renumbered one.
    renumbered: Option<Renumbered>,
    further: Vec<SplitPanel>,
    /// For a further choice with controls: its flags and own squares in place of those of the first.
    own_controls: OnceLock<OwnControls>,
    /// Path searches of the last outcome.
    searches: Mutex<Option<Arc<Searches>>>,
    /// The steps of the evaluations of the last outcome, one count for all choices.
    counted: Arc<Mutex<Option<(u64, Arc<Steps>)>>>,
    /// By two-match worker, what the replicates take from the last report.
    corrections: Mutex<Arc<Vec<OnceLock<Corrections>>>>,
    /// Inverse number of leverage and of target probes in each half.
    scale: [[f64; 2]; 2],
    pool: Option<Arc<rayon::ThreadPool>>,
    seconds: Seconds,
    /// The incomplete last block of the leverage and of the target probes recorded so far.
    carry: [Carry; 2],
    /// The diagonal entries of the movers' units, and then of the units `kept`, by group of projections.
    groups: Groups,
    kept: Arc<[StayerRecord]>,
}

/// By unit the flags, and by two-match worker the own squares, of `ControlOutcome` for one choice.
#[derive(Debug)]
pub struct OwnControls {
    pub flagged: Vec<bool>,
    pub own_square: Option<Vec<Option<f64>>>,
}

/// A stayer's record whose diagonal entries are kept by group of projections.
#[derive(Clone, Copy, Debug)]
pub struct StayerRecord {
    pub unit: u32,
    /// Its worker-firm cell and stored row, and which of the row's copies it is.
    pub cell: u32,
    pub row: u32,
    pub copy: u32,
}

/// Predictions from path searches for pairs of edges that use each other, kept from one
/// evaluation to the next: the estimate and its leading-direction form need the same ones.
#[derive(Debug)]
struct Searches {
    outcome: u64,
    /// The steps of the plan and the edges that these searches visited, those of the other choices included.
    steps: Arc<Steps>,
    shards: Vec<Mutex<HashMap<(u32, u32), Option<f64>>>>,
}

impl Searches {
    const SHARDS: usize = 256;

    fn of(outcome: &[f64]) -> u64 {
        outcome.iter().fold(outcome.len() as u64, |hash, y| {
            (hash.rotate_left(5) ^ y.to_bits()).wrapping_mul(0x517c_c1b7_2722_0a95)
        })
    }

    fn new(outcome: u64, steps: Arc<Steps>) -> Self {
        Self {
            outcome,
            steps,
            shards: (0..Self::SHARDS).map(|_| Mutex::default()).collect(),
        }
    }

    /// `search` gives the prediction and the number of edges visited for it. Two threads can search for the
    /// same pair at once; the steps are counted for the one whose result is kept, so that their total,
    /// and with it a refusal, does not depend on the threads.
    fn get(
        &self,
        (e, l): (u32, u32),
        search: impl FnOnce() -> Result<(Option<f64>, u64)>,
    ) -> Result<Option<f64>> {
        let shard = &self.shards[(e ^ l.rotate_left(16)) as usize % Self::SHARDS];
        if let Some(found) = shard.lock().ok().and_then(|x| x.get(&(e, l)).copied()) {
            return Ok(found);
        }
        let (found, visits) = search()?;
        let first = shard
            .lock()
            .is_ok_and(|mut shard| shard.insert((e, l), found).is_none());
        if first {
            self.steps.add(visits)?;
        }
        Ok(found)
    }
}

/// Bytes on the heap that a panel holds, by the time for which it holds them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PanelBytes {
    /// From the plan to the report: the network, the predictions, the exceptional pairs, the
    /// positions of the listed pairs, their entries of P and the sums of `Groups`.
    pub plan: u64,
    /// From the first target probes to the report: the entries of B.
    pub targets: u64,
    /// For every probe of a batch while it is recorded: its values on the mover units. A batch
    /// of target probes holds two such sets.
    pub column: u64,
    /// The values of the probes of an incomplete block, fewer than a block, which are kept from
    /// one batch to the next; while a batch is recorded the old and the new carry are held. A
    /// batch of target probes holds two such sets.
    pub carry: u64,
    /// At most, during an evaluation: the users of every edge, the noise and the path searches
    /// of the exceptional pairs, the search state of every thread, and the vectors of a replicate of
    /// the first term.
    pub evaluation: u64,
}

impl PanelBytes {
    /// The most that is held at one time when the probes come in batches of these widths.
    pub fn peak(self, leverage: usize, target: usize) -> u64 {
        let rows = |width: usize| self.column * width as u64 + 2 * self.carry;
        self.plan
            + rows(leverage)
                .max(self.targets + 2 * rows(target))
                .max(self.targets + self.evaluation)
    }
}

/// Wall time of the parts of the pass.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seconds {
    pub plan: f64,
    pub leverage: f64,
    pub target: f64,
    pub solves: f64,
    pub evaluate: f64,
}

/// The exact rows of the kernel, and the solver columns of the whole pass that were accepted on
/// the complete residual of the model operator alone.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PanelSolves {
    /// Units whose rows of the kernel are solved for.
    pub exact_units: u64,
    /// Columns for which the direct solver's own check of the residual stood above the gate
    /// while the model operator's residual, formed row by row, met it.
    pub deferred_columns: u64,
    /// Largest residual of the direct solver's check among these columns.
    pub deferred_residual: f64,
    /// Largest residual of the model operator among them; within the gate.
    pub accurate_residual: f64,
}

/// What the pass reports for the four components.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelReport {
    /// The reported variances of the components, on the diagonal of a row-major matrix. The other entries
    /// are zero: no covariance of two components is estimated. The two matches of a two-match worker have a
    /// product of two residuals with independent prediction errors for the sum of their error variances
    /// alone, and the variances are bounds of their own for each component. A combination of components
    /// has a variance of its own (`Combined`).
    pub covariance: [f64; TARGETS * TARGETS],
    pub terms: [TargetVariance; TARGETS],
    /// sum_{u,v} C_uv^2 a_u a_v over all pairs of units, the diagonal included, with a the first
    /// leave-out products (zero for a flagged unit): the separable part of the pair terms before
    /// its corrections.
    pub separable: [f64; TARGETS],
    /// Every stayer is one block (`PanelOutcome::blocks`).
    pub stayer_blocks: bool,
    /// Solves for the two-way coefficients of the controls, one per control, which the blocks and the
    /// leading directions take; filled in by the pass that makes them.
    pub stayer_solves: u32,
    /// Solves for the bounds of flagged units, one per primitive target where the controls are fitted
    /// jointly and the outcome of the correction is centred, filled in likewise.
    pub flagged_solves: u32,
    /// Solves for the loads of the remainders, one per component where the controls are fitted jointly
    /// and leading directions are taken out, filled in likewise.
    pub score_solves: u32,
    /// With fitted controls: over all directions of the controls, the largest share of a
    /// direction's variation net of the worker and firm effects that one mover's match or one stayer
    /// holds, filled in likewise. Zero without controls.
    pub control_share: f64,
    /// The rule of `PanelOptions::two_match_squares`.
    pub two_match_squares: bool,
    /// 0: the estimate; 1: not positive, replaced by its first term; 2: by the fallback. With the
    /// stayers as blocks these say it of the movers' part, beside the stayers' squares.
    pub replaced: [u8; TARGETS],
    /// The variances with independent records of the stayers and the contrast rule for two-match
    /// workers, and what replaced them, as in `covariance` and `replaced`. The lead shares, and
    /// with them the choice of the interval, rest on these, so they do not depend on the treatment
    /// of the stayers or on the rule for two matches.
    pub share_variance: [f64; TARGETS],
    pub share_replaced: [u8; TARGETS],
    /// The variances of the leading scores for the lead shares, likewise with independent records,
    /// filled in by the pass that owns the directions; zero without them.
    pub share_score: [f64; TARGETS],
    /// Largest share of one unit in the squared influences.
    pub concentration: [f64; TARGETS],
    /// Numerical standard error of the reported variance: from the pair sum where the report has it
    /// (`pair_error`), and from the projected leave-out ratios and factors in the first term, which
    /// the pass that owns the solver adds (`add_first_term_error`).
    pub numerical_error: [f64; TARGETS],
    /// Numerical standard error of the pair sum, which `TargetVariance::variance` holds and what
    /// replaces it does not: from its draws, the sampled pairs and the projected kernel entries of
    /// these pairs.
    pub pair_error: [f64; TARGETS],
    /// Solves for the numerical error of the first term, filled in likewise.
    pub replicate_solves: u32,
    /// The kernel entries are exact; the engine then takes exact leave-out ratios as well.
    pub exact: bool,
    /// The number of choices of the prediction sets, the seed of those after the first, and by component
    /// the standard deviation of the variance estimates over the choices, before any replacement. The
    /// noise that the choice leaves in the reported variance is about this over the root of their number,
    /// and `numerical_error` does not hold it. With projected entries the part of the separable
    /// pair sum that is quadratic in the differences between the choices is left out of the spread.
    ///
    /// Every estimate of the report is the mean over the choices, `terms`, `separable`, `concentration` and
    /// `share_variance` among them, and the replacements are made once, on the means. The numbers of pairs
    /// are totals over the choices. The units and those with one prediction are the same for all.
    pub choices: u32,
    pub choice_seed: u64,
    pub choice_spread: [f64; TARGETS],
    pub frame: FrameSize,
    pub listed_pairs: u64,
    /// Mover units, two-match workers, edges with one prediction, stayers, and the solves for
    /// exact rows of the kernel.
    pub counts: [u64; 5],
    /// The deferred columns are filled in by the pass that owns the solver.
    pub solves: PanelSolves,
    pub seconds: Seconds,
}

/// A variance of at most this share of the largest of the four components' is what rounding leaves of
/// zero: its standard error is below 1e-12 of the largest.
const ROUNDING_SHARE: f64 = 1e-24;

impl PanelReport {
    /// Whether the variance of a combination of the components with weights of this total size is zero up
    /// to rounding beside those of the components.
    pub fn no_variance(&self, variance: f64, size: f64) -> bool {
        let of = |t: usize| self.covariance[t * (TARGETS + 1)];
        let largest = (0..TARGETS).fold(0.0_f64, |a, t| a.max(of(t)));
        variance <= ROUNDING_SHARE * largest * size * size
    }

    /// The components that have no standard error, because the network or the outcome leaves nothing in
    /// their variance estimate but rounding: the covariance where every worker is at the same firms,
    /// or the firm variance where all movers' wages change alike.
    pub fn without_variance(&self) -> [bool; TARGETS] {
        core::array::from_fn(|t| self.no_variance(self.covariance[t * (TARGETS + 1)], 1.0))
    }

    /// Leaves zeros for these components in place of the rounding.
    pub fn withhold(&mut self, without: [bool; TARGETS]) {
        for t in (0..TARGETS).filter(|&t| without[t]) {
            self.covariance[t * (TARGETS + 1)] = 0.0;
            self.terms[t] = TargetVariance::default();
            (self.replaced[t], self.share_replaced[t]) = (0, 0);
            self.share_variance[t] = 0.0;
            self.choice_spread[t] = 0.0;
            self.numerical_error[t] = 0.0;
            self.pair_error[t] = 0.0;
        }
    }

    /// Adds the numerical standard error of the first term, or of what replaced the estimate.
    pub fn add_first_term_error(&mut self, error: [f64; TARGETS]) {
        for (total, error) in self.numerical_error.iter_mut().zip(error) {
            *total = total.hypot(error);
        }
    }
}

/// The variances of further linear combinations of the components, as many at a time as there are
/// targets: `SplitPanel::combined`.
#[derive(Debug)]
pub struct Combined {
    pub weights: [Weights; TARGETS],
    /// The variances with the replacements of `PanelReport::replaced`, and what replaced them.
    pub variance: [f64; TARGETS],
    pub replaced: [u8; TARGETS],
    /// Numerical standard error of the variances: of the pair sum where they hold it, and with that
    /// of the first term once the pass has added it.
    pub numerical_error: [f64; TARGETS],
    pub terms: [TargetVariance; TARGETS],
    /// As `SplitPanel::corrections`, for the replicates, by choice of the prediction sets.
    corrections: Vec<Vec<OnceLock<Corrections>>>,
}

impl Combined {
    pub fn add_first_term_error(&mut self, error: [f64; TARGETS]) {
        for (total, error) in self.numerical_error.iter_mut().zip(error) {
            *total = total.hypot(error);
        }
    }
}

fn inverse_halves(probes: usize) -> [f64; 2] {
    [probes / 2, probes - probes / 2].map(|n| 1.0 / n as f64)
}

fn within<T: Send>(pool: &Option<Arc<rayon::ThreadPool>>, f: impl FnOnce() -> T + Send) -> T {
    match pool {
        Some(pool) => pool.install(f),
        None => f(),
    }
}

/// Inputs of one evaluation, all in unit order and scaled as the point estimate's units.
#[derive(Clone, Copy, Debug)]
pub struct PanelOutcome<'a> {
    pub outcome: &'a [f64],
    /// Loads Cy of the worker variance, the firm variance, the covariance and the sum.
    pub load: [&'a [f64]; TARGETS],
    /// Leave-out ratios B_uu / M_uu of the same targets.
    pub ratio: [&'a [f64]; TARGETS],
    /// Residuals of the units from the fit without them, and their leave-out factors 1 / M_uu.
    pub left_out: &'a [f64],
    pub maker_inverse: &'a [f64],
    /// Number of records N.
    pub records: f64,
    pub controls: Option<ControlOutcome<'a>>,
    /// Every stayer is one block, whose records may depend on each other. The records then have
    /// no products, and one square per stayer covers what they add to the variance. Without it
    /// the records of a stayer are independent units.
    pub blocks: Option<StayerBlocks<'a>>,
    /// Leading directions taken out of the targets: the loads and ratios are then those of the
    /// remainders.
    pub leading: Option<Leading<'a>>,
}

impl PanelOutcome<'_> {
    /// Rough ratio of the standard deviations of the leading score and the remainder, which
    /// puts the two on one scale. One without leading directions.
    fn metric(&self, products: &Products) -> Each {
        core::array::from_fn(|t| {
            let Some(leading) = self.leading else {
                return 1.0;
            };
            let size = |x: &[f64]| -> f64 {
                x.iter()
                    .zip(&products.single[0])
                    .map(|(x, a)| x * x * a.abs())
                    .sum()
            };
            let (score, remainder) = (size(leading.weight[t]), 4.0 * size(self.load[t]));
            if score > 0.0 && remainder > 0.0 {
                (score / remainder).sqrt()
            } else {
                1.0
            }
        })
    }
}

/// The stayers as blocks.
#[derive(Clone, Copy, Debug)]
pub struct StayerBlocks<'a> {
    /// Deviations of the stayers' records from their centres (`SplitPanel::stayer_deviations`),
    /// by unit.
    pub deviation: &'a [f64],
    /// What the separable pair sum leaves out: the sum of C_uv^2 a_u a_v over the ordered pairs
    /// with a stayer's record, the records with themselves included. It serves only the estimate
    /// with independent records (`TargetVariance::records`), from which the lead shares are formed.
    pub pairs: [f64; TARGETS],
    /// Whether the estimate centres the outcome of its correction, which adds terms of order 1/N
    /// to the kernel within a stayer.
    pub centered: bool,
    /// With fitted controls: by target and stayer, what they add to d'C_gg d for the kernel C of
    /// the estimate, or of the remainder, whose loads and ratios stand beside it.
    pub controls: Option<[&'a [f64]; TARGETS]>,
}

/// A leading direction of every target: B = value mode mode' + remainder.
#[derive(Clone, Copy, Debug)]
pub struct Leading<'a> {
    pub value: [f64; TARGETS],
    pub mode: [&'a [f64]; TARGETS],
    /// The vectors that stand for the modes in the entries between the units of two edges, where
    /// these are those of the joint fit of the controls; none where they are the modes.
    pub between: Option<[&'a [f64]; TARGETS]>,
    /// Weights of the units in the score mode'y, net of the fit of the controls; with controls
    /// also the weighted deviations from the unit means and the weighted leave-out residuals.
    pub weight: [&'a [f64]; TARGETS],
    pub within: Option<[&'a [f64]; TARGETS]>,
    pub bound: Option<[&'a [f64]; TARGETS]>,
}

/// Covariance of the leading score and the remainder of one target: entries 11, 12 and 22 of
/// the estimate, and of the bound with one squared residual per unit, which is positive
/// semidefinite.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LeadingCovariance {
    pub estimate: [f64; 3],
    pub bound: [f64; 3],
    /// Linear and pair parts of the remainder variance in the estimate.
    pub first: f64,
    pub pair: f64,
    /// What the stayers add to entries 11, 12 and 22 of both matrices when every stayer is one
    /// block: the outer products of the changes of the score and of the remainder.
    pub stayers: [f64; 3],
}

/// What a model with controls adds. The loads are then those of the joint estimate, summed over
/// the records of a unit.
#[derive(Clone, Copy, Debug)]
pub struct ControlOutcome<'a> {
    /// Load-weighted deviations of the records of a unit from their mean.
    pub within: [&'a [f64]; TARGETS],
    /// Units within which a control varies: their records have loads of their own.
    pub varies: &'a [bool],
    /// Units on whose products the fitted controls have too much leverage, and the load-weighted
    /// leave-out residual whose square replaces the part of such a unit; it has no pair products.
    pub flagged: &'a [bool],
    pub bound: [&'a [f64]; TARGETS],
    /// By two-match worker: the value of a contrast with one prediction that takes its own square, none
    /// where it takes the leave-out residual (`SplitPanel::own_squares`); choice and value rest on
    /// coefficients of the controls without the worker's outcomes. `None` compares the averages of the
    /// outcomes as they are, which hold every outcome through the fitted controls, and squares the
    /// contrast of these.
    pub own_square: Option<&'a [Option<f64>]>,
    /// Residuals of the units from the joint fit without them, scaled as `PanelOutcome::left_out`, for
    /// the units of workers with three or more matches. `None` takes those of the two-way fit, net of
    /// the controls at the coefficients of the full sample.
    pub left_out: Option<&'a [f64]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TargetVariance {
    pub variance: f64,
    pub first_split: f64,
    pub first_single: f64,
    pub first_contrast: f64,
    pub pair: f64,
    /// Standard error of `pair` from the sampling of exceptional pairs.
    pub sampling_error: f64,
    /// Standard error of `pair` from the projected kernel entries of these pairs and of the two
    /// matches of one worker, as if the entries of different pairs were independent.
    pub entry_error: f64,
    /// The bound 4 sum (load times one leave-out residual)^2 on every unit.
    pub fallback: f64,
    /// With the stayers as blocks: the sum over the stayers of the squared change of the estimate
    /// when a stayer's outcomes are replaced by their centres. It is part of `variance`, of
    /// `fallback` and of the first term, and in none of the first term's three parts.
    pub stayers: f64,
    /// The movers' first term with the contrast rule for two-match workers, whichever way they are
    /// treated. The sensitivity diagnostics start from it.
    pub movers: f64,
    /// `variance`, its first term and `fallback` with independent records of the stayers and
    /// the contrast rule for two-match workers, whichever way either is treated.
    pub records: [f64; 3],
    /// With a leading direction: what the two-match workers add to the variance of the score and
    /// to its covariance with the remainder, those with two contrast predictions and, where each
    /// match enters with its own square, all of them.
    pub score: [f64; 2],
}

impl TargetVariance {
    /// The estimate without its pair term.
    pub fn first(&self) -> f64 {
        self.first_split + self.first_single + self.first_contrast + self.stayers
    }
}

fn mean(a: [f64; 2]) -> f64 {
    0.5 * (a[0] + a[1])
}

/// Versions of a product of two projected entries: either assignment of the two halves to the
/// factors, and the mean of both.
const VERSIONS: usize = 3;

/// The version that makes the choices for each version: which bound of a two-match worker is the
/// larger one, which product a coefficient takes, which of two coefficients is the smaller one.
///
/// The larger of two noisy numbers is too large on average. One assignment at the choice of the
/// other has no such excess, but falls short of the true maximum where it picks the wrong one.
/// The mean over the three versions is used: its average over the projections is close to the
/// estimate with exact entries and not below it (`projection_noise_leaves_little_bias`).
const CHOOSES: [usize; VERSIONS] = [1, 0, 2];

fn versions(a: [f64; 2], b: [f64; 2]) -> [f64; VERSIONS] {
    [a[0] * b[1], a[1] * b[0], cross(a, b)]
}

/// Mean over the two assignments of halves to the factors.
fn cross(a: [f64; 2], b: [f64; 2]) -> f64 {
    0.5 * (a[0] * b[1] + a[1] * b[0])
}

/// Outcome-dependent products of all units.
struct Products {
    /// Outcome of every edge: a match mean, or the contrast of two.
    value: Vec<f64>,
    /// R_1, R_2 of every edge (R_2 = R_1 for an edge with one prediction).
    residual: [Vec<f64>; 2],
    /// Leave-out products y (y - prediction) with either prediction.
    single: [Vec<f64>; 2],
    /// The scaled residual y - prediction of every unit with its first prediction.
    first_residual: Vec<f64>,
    /// One residual of every edge whose square bounds the error variance: for the edges with one
    /// prediction, and for the bound on every unit.
    alone: Vec<f64>,
    /// First leave-out products for the firm variance: the product of the contrast of a two-match
    /// worker, value (value - prediction), in equal parts on its two matches.
    firm: Vec<f64>,
}

impl Products {
    /// First leave-out products that the separable pair sum of target `t` uses.
    fn first(&self, t: usize) -> &[f64] {
        if t == FIRM {
            &self.firm
        } else {
            &self.single[0]
        }
    }
}

/// Size of the leave-out products of every edge and the mass of the edge. The size adds, over
/// the units of the edge, the outcome times the residual and the squared residual.
fn sizes(units: PanelUnits<'_>, network: &Network, sup: Supports<'_>) -> (Vec<f64>, Vec<f64>) {
    let edges = network.edges();
    let of = |e: usize| {
        let x = &network.edge_units[e];
        &x[..if x[1] == NONE { 1 } else { 2 }]
    };
    let mass = (0..edges)
        .map(|e| {
            1.0 / of(e)
                .iter()
                .map(|&u| 1.0 / units.mass[u as usize])
                .sum::<f64>()
        })
        .collect();
    if units.outcome.is_empty() {
        return (vec![1.0; edges], mass);
    }
    let total: f64 = units.mass[..units.movers].iter().sum();
    let center = units.outcome[..units.movers]
        .iter()
        .zip(units.mass)
        .map(|(y, m)| y * m.sqrt())
        .sum::<f64>()
        / total;
    let mean = |u: u32| units.outcome[u as usize] / units.mass[u as usize].sqrt() - center;
    let value: Vec<f64> = (0..edges)
        .map(|e| match *of(e) {
            [a, b] => mean(a) - mean(b),
            _ => mean(of(e)[0]),
        })
        .collect();
    let product = (0..edges)
        .into_par_iter()
        .map(|e| {
            let residual = [0, 1].map(|s| {
                let list = sup.get(s, e);
                let prediction: f64 = list
                    .iter()
                    .zip(sup.paths.weights_of(s, e))
                    .map(|(&l, &w)| w * value[l as usize])
                    .sum();
                (value[e] - if list.is_empty() { 0.0 } else { prediction }).abs()
            });
            let residual = if sup.one(e) {
                residual[0]
            } else {
                0.5 * (residual[0] + residual[1])
            };
            of(e)
                .iter()
                .map(|&u| units.mass[u as usize] * residual * (mean(u).abs() + residual))
                .sum()
        })
        .collect();
    (product, mass)
}

impl SplitPanel {
    pub fn plan(units: PanelUnits<'_>, options: PanelOptions) -> Result<Self> {
        let start = Instant::now();
        let pool = if options.threads > 0 {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(options.threads)
                .build()
                .map_err(|error| BackendError::invalid("split_panel", error.to_string()))?;
            Some(Arc::new(pool))
        } else {
            None
        };
        let mut panel = within(&pool, || {
            let network = Network::new(units)?;
            let paths = predictions(&network.graph, options.predictions)?;
            let mut panel = Self::with_predictions(units, network, paths, options)?;
            let edges = panel.network.edges();
            let limits = [options.predictions.steps, options.listed]
                .map(|[fixed, by_edge]| fixed.saturating_add(by_edge.saturating_mul(edges as u64)));
            let spent = [panel.planned, panel.layout.listed as u64];
            for choice in 1..options.choices.number(edges, spent, limits) {
                let of = Renumbered::new(&panel.network, options.choices.seed, choice)?;
                let paths = of.predictions(options.predictions, panel.planned)?;
                panel.add_choice(units, paths, Some(of))?;
            }
            Ok(panel)
        })?;
        panel.pool = pool;
        panel.seconds.plan = start.elapsed().as_secs_f64();
        Ok(panel)
    }

    /// The plan for given predictions of the edges of `network`.
    pub fn with_predictions(
        units: PanelUnits<'_>,
        network: Network,
        paths: SplitPaths,
        options: PanelOptions,
    ) -> Result<Self> {
        Self::one_choice(units, network, paths, options, [0; 2])
    }

    /// The plan for several given choices of these predictions.
    pub fn with_choices(
        units: PanelUnits<'_>,
        network: Network,
        choices: Vec<SplitPaths>,
        options: PanelOptions,
    ) -> Result<Self> {
        let mut choices = choices.into_iter();
        let first = choices
            .next()
            .ok_or_else(|| BackendError::invalid("split_panel", "a plan needs prediction sets"))?;
        let mut panel = Self::with_predictions(units, network, first, options)?;
        for paths in choices {
            panel.add_choice(units, paths, None)?;
        }
        Ok(panel)
    }

    /// Adds a choice, whose plan counts towards the limits together with those before it.
    fn add_choice(
        &mut self,
        units: PanelUnits<'_>,
        paths: SplitPaths,
        renumbered: Option<Renumbered>,
    ) -> Result<()> {
        let options = PanelOptions {
            // A sample of pairs of its own.
            seed: seed_of(self.options.seed, self.further.len() + 1),
            ..self.options
        };
        let listed = self.listed_pairs() as u64;
        let network = self.network.clone();
        let mut panel = Self::one_choice(units, network, paths, options, [self.planned, listed])?;
        if (0..self.network.edges()).any(|e| self.supports().one(e) != panel.supports().one(e)) {
            return Err(BackendError::invariant(
                "split_panel",
                "two choices of the prediction sets disagree on the units with one prediction",
            ));
        }
        panel.renumbered = renumbered;
        panel.counted = Arc::clone(&self.counted);
        panel.groups = Groups::new(0)?;
        self.planned = panel.planned;
        self.further.push(panel);
        for panel in &mut self.further {
            panel.planned = self.planned;
        }
        Ok(())
    }

    /// All choices, this one first.
    fn each(&self) -> impl Iterator<Item = &Self> {
        core::iter::once(self).chain(&self.further)
    }

    /// Number of choices of the prediction sets.
    pub fn choices(&self) -> usize {
        1 + self.further.len()
    }

    /// The mean over the choices of `of`, given the number and the panel of each, or its value for the
    /// only one.
    fn mean_of<const N: usize>(
        &self,
        of: impl Fn(usize, &Self) -> Result<[Each; N]>,
    ) -> Result<[Each; N]> {
        let mut sum = of(0, self)?;
        if self.further.is_empty() {
            return Ok(sum);
        }
        for (k, panel) in self.further.iter().enumerate() {
            for (sum, own) in sum.iter_mut().zip(of(k + 1, panel)?) {
                *sum = add(*sum, own);
            }
        }
        Ok(sum.map(|x| x.map(|x| x / self.choices() as f64)))
    }

    /// The plan of one choice, given the steps and the listed pairs of those before it.
    fn one_choice(
        units: PanelUnits<'_>,
        network: Network,
        paths: SplitPaths,
        options: PanelOptions,
        spent: [u64; 2],
    ) -> Result<Self> {
        let edges = network.edges();
        if paths.rows() != edges {
            return Err(BackendError::invalid(
                "split_panel",
                "the predictions do not match the network",
            ));
        }
        support_positions(paths.edges.each_ref().map(Vec::len))?;
        // With the steps of the first predictions, those of the fits of further ones that the evaluation can
        // ask for. The evaluation adds the edges that its searches visit.
        let steps = Steps::new(
            options.predictions.steps,
            edges,
            paths.telemetry.total_scanned.saturating_add(spent[0]),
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
        let contrasts = network.contrasts;
        let sup = |paths| Supports {
            paths,
            contrasts,
            alternatives: options.alternatives,
        };
        let (product, edge_mass) = sizes(units, &network, sup(&paths));
        let (frame, frame_size) = exceptional_pairs(
            sup(&paths),
            Sizes {
                product: &product,
                mass: &edge_mass,
            },
            options.pairs,
            options.seed,
        )?;
        drop((product, edge_mass));
        let own = |e: usize| {
            let [a, b] = network.edge_units[e];
            (a, b, if b == NONE { 1_usize } else { 2 })
        };
        let width = |e: usize| own(e).2;
        // A pair with an edge in the other's first set is listed with that set.
        let listed = |pair: &EdgePair| sup(&paths).position(0, pair.i as usize, pair.l as usize);
        let count = units.movers
            + network.contrasts
            + (0..edges)
                .map(|e| {
                    let used = [0, 1].map(|s| {
                        sup(&paths)
                            .get(s, e)
                            .iter()
                            .map(|&l| width(l as usize))
                            .sum::<usize>()
                    });
                    width(e) * (used[0] + used[1])
                })
                .sum::<usize>()
            + frame
                .iter()
                .filter(|pair| listed(pair).is_none())
                .map(|pair| width(pair.i as usize) * width(pair.l as usize))
                .sum::<usize>();
        let [fixed, by_edge] = options.listed;
        let most = fixed.saturating_add(by_edge.saturating_mul(edges as u64));
        if (count as u64).saturating_add(spent[1]) > most {
            return Err(too_much(&format!(
                "lists more than {most} pairs of units on this network"
            )));
        }
        let leverage = entries::<Leverage>(count)?;
        let mut runs: Vec<Run> = (0..units.movers)
            .step_by(RUN)
            .map(|u| (u, Part::Diagonal, u))
            .chain(
                (0..network.contrasts)
                    .step_by(RUN)
                    .map(|e| (units.movers + e, Part::Within, e)),
            )
            .map(|(slot, part, item)| Run {
                slot,
                part,
                item: item as u32,
            })
            .collect();
        let mut open = |part: Part, item: usize, slot: usize| {
            if runs
                .last()
                .is_none_or(|run| run.part != part || slot - run.slot >= RUN)
            {
                runs.push(Run {
                    slot,
                    part,
                    item: item as u32,
                });
            }
        };
        let mut at = units.movers + network.contrasts;
        let mut support_slot = [0, 1].map(|s| Vec::with_capacity(paths.edges[s].len()));
        for e in 0..edges {
            open(Part::Support, e, at);
            for (s, list) in support_slot.iter_mut().enumerate() {
                for &l in sup(&paths).get(s, e) {
                    list.push(at as u32);
                    at += width(e) * width(l as usize);
                }
            }
        }
        let frame_slot = frame
            .iter()
            .enumerate()
            .map(|(k, pair)| match listed(pair) {
                Some(position) => support_slot[0][position],
                None => {
                    open(Part::Frame, k, at);
                    let slot = at as u32;
                    at += width(pair.i as usize) * width(pair.l as usize);
                    slot
                }
            })
            .collect();
        if at != count {
            return Err(BackendError::invariant(
                "split_panel",
                "the listed pairs do not add up",
            ));
        }
        let mut by_worker: Vec<(u32, u32)> = (units.movers..units.worker.len())
            .map(|u| (units.worker[u], u as u32))
            .collect();
        by_worker.par_sort_unstable();
        let mut stayers = Vec::new();
        for (k, x) in by_worker.iter().enumerate() {
            if k == 0 || by_worker[k - 1].0 != x.0 {
                stayers.push((k as u32, k as u32));
            }
            stayers.last_mut().expect("a group was opened").1 = k as u32 + 1;
        }
        if stayers.iter().any(|x| x.1 - x.0 < 2) {
            return Err(BackendError::invalid(
                "split_panel",
                "a stayer has one record",
            ));
        }
        let values = Values::Projected(leverage, Vec::new());
        Ok(Self {
            movers: units.movers,
            options,
            mass: units.mass.to_vec(),
            network,
            paths,
            frame,
            frame_size,
            stayers,
            stayer_units: by_worker.into_iter().map(|x| x.1).collect(),
            layout: Layout {
                listed: count,
                support_slot,
                frame_slot,
                runs,
            },
            users: OnceLock::new(),
            cases: OnceLock::new(),
            values,
            exact: Vec::new(),
            exact_solves: 0,
            planned,
            renumbered: None,
            further: Vec::new(),
            own_controls: OnceLock::new(),
            searches: Mutex::default(),
            counted: Arc::default(),
            corrections: Mutex::default(),
            scale: [[0.0; 2]; 2],
            pool: None,
            seconds: Seconds::default(),
            carry: Default::default(),
            groups: Groups::new(units.movers)?,
            kept: Arc::from([]),
        })
    }

    /// The units that use an edge, edge by edge.
    fn users(&self) -> (Vec<usize>, Vec<(u32, u32)>) {
        let (paths, edges) = (&self.paths, self.network.edges());
        let (start, position) = inverted(edges, |add| {
            for s in 0..2 {
                for (k, &l) in paths.edges[s].iter().enumerate() {
                    add(l, ((k as u32) << 1) | s as u32);
                }
            }
        });
        // Positions back to the edges they belong to; only edges with two predictions
        // enter the H term.
        let mut owner = [
            vec![0_u32; paths.edges[0].len()],
            vec![0_u32; paths.edges[1].len()],
        ];
        for e in 0..edges {
            for s in 0..2 {
                owner[s][paths.offsets[s][e]..paths.offsets[s][e + 1]].fill(e as u32);
            }
        }
        let mut users_start = vec![0_usize];
        let mut users = Vec::new();
        for l in 0..edges {
            for &code in &position[start[l]..start[l + 1]] {
                let m = owner[(code & 1) as usize][(code >> 1) as usize];
                if !self.supports().one(m as usize) {
                    users.push((m, code));
                }
            }
            users[users_start[l]..].sort_unstable();
            users_start.push(users.len());
        }
        users.shrink_to_fit();
        (users_start, users)
    }

    fn cases(&self) -> &[[u8; 4]] {
        self.cases.get_or_init(|| {
            let (sup, units) = (self.supports(), self.supports().as_units());
            let of = |pair: &EdgePair| {
                let (e, l) = (pair.i as usize, pair.l as usize);
                [
                    sup.case(e, l),
                    sup.case(l, e),
                    units.case(e, l),
                    units.case(l, e),
                ]
            };
            self.frame.par_iter().map(of).collect()
        })
    }

    fn listing(&self) -> Listing<'_> {
        Listing {
            network: &self.network,
            paths: &self.paths,
            frame: &self.frame,
            layout: &self.layout,
        }
    }

    fn supports(&self) -> Supports<'_> {
        Supports {
            paths: &self.paths,
            contrasts: self.network.contrasts,
            alternatives: self.options.alternatives,
        }
    }

    /// Units for which the fitted controls have leverage above `limit` on the products that the
    /// unit's part of the estimate uses.
    ///
    /// `control[k]` holds the unit sums, over the root of the mass, of control k net of the
    /// worker and firm effects, in a basis in which these controls are orthonormal over the
    /// records. With v the records of a unit net of those of a prediction, the leverage on the
    /// two residuals is v_1'P v_2, and fitting the controls lowers the expected product of the
    /// two residuals by about this share of the error variance. `deviations[u]` is the trace of the
    /// controls' hat matrix on the deviations of unit u's records from their mean, the sum of
    /// squares of these deviations in the same basis: it bounds the leverage on any combination
    /// of them, which the unit's within-match terms are. A unit is flagged when the larger of
    /// the leverages on its residuals plus that on its deviations, those of both matches for a
    /// two-match worker, exceeds `limit`. The leverages are sums over the controls, so no flag
    /// depends on the basis of the controls.
    pub fn control_leverage(
        &self,
        control: &[Vec<f64>],
        deviations: &[f64],
        limit: f64,
    ) -> Vec<bool> {
        let mut flagged = vec![false; self.mass.len()];
        // v_1'P v_2, v_1'P v_1 and v_2'P v_2.
        let mut total = vec![[0.0_f64; 3]; self.mass.len()];
        for column in control {
            let x = within(&self.pool, || self.products_of(column));
            for (e, units) in self.network.edge_units.iter().enumerate() {
                let (r1, r2) = (x.residual[0][e], x.residual[1][e]);
                let scale = if units[1] == NONE {
                    self.mass[units[0] as usize]
                } else {
                    let [a, b] = units.map(|u| self.mass[u as usize]);
                    a * b / (a + b)
                };
                let sum = &mut total[units[0] as usize];
                sum[0] += scale * r1 * r2;
                sum[1] += scale * r1 * r1;
                sum[2] += scale * r2 * r2;
            }
            for &(first, end) in &self.stayers {
                let group = &self.stayer_units[first as usize..end as usize];
                let (mean, square) = stayer_moments(group, column);
                for &u in group {
                    let (_, q) = stayer_record(group.len(), column[u as usize] - mean, square);
                    total[u as usize][0] += q;
                }
            }
        }
        // A stayer's record uses the product q of its residuals and the residual d; the leverage
        // on either over all splits of the other records is at most the largest one on the
        // record's difference from one of them.
        let stayer_units = &self.stayer_units;
        for &(first, end) in &self.stayers {
            let group = &stayer_units[first as usize..end as usize];
            for &u in group {
                total[u as usize][1] = group
                    .iter()
                    .map(|&v| {
                        control
                            .iter()
                            .map(|x| (x[u as usize] - x[v as usize]).powi(2))
                            .sum::<f64>()
                    })
                    .fold(0.0, f64::max);
            }
        }
        let mut block = deviations.to_vec();
        for units in &self.network.edge_units {
            if units[1] != NONE {
                block[units[0] as usize] += deviations[units[1] as usize];
            }
        }
        for (u, x) in total.iter().enumerate() {
            flagged[u] = x[0].abs().max(x[1]).max(x[2]) + block[u] > limit;
        }
        for units in &self.network.edge_units {
            if units[1] != NONE {
                flagged[units[1] as usize] = flagged[units[0] as usize];
            }
        }
        for &(first, end) in &self.stayers {
            let group = &self.stayer_units[first as usize..end as usize];
            if let [p, q] = *group {
                let either = flagged[p as usize] || flagged[q as usize];
                (flagged[p as usize], flagged[q as usize]) = (either, either);
            }
        }
        flagged
    }

    /// Deviations d of the stayers' records from their centres, by unit and zero for the movers'
    /// units, from the residuals of the full-sample fit and the fitted effect of every unit's
    /// worker.
    ///
    /// The centre of a record is its fitted value with the stayer's own worker effect replaced by
    /// the record-weighted mean of the worker effects of all other workers. The two-way fit takes
    /// the firm effects and the other workers' effects from the other records alone, so the
    /// centre does not depend on the stayer's outcomes. With fitted controls the residuals and
    /// the effects do, and the caller adds what their fit without the stayer changes.
    pub fn stayer_deviations(&self, residual: &[f64], worker_effect: &[f64]) -> Result<Vec<f64>> {
        let units = self.mass.len();
        if residual.len() != units || worker_effect.len() != units {
            return Err(BackendError::invalid(
                "split_panel",
                "stayer deviation lengths disagree",
            ));
        }
        let records: f64 = self.mass.iter().sum();
        let total: f64 = self
            .mass
            .iter()
            .zip(worker_effect)
            .map(|(mass, effect)| mass * effect)
            .sum();
        let mut out = vec![0.0; units];
        for &(first, end) in &self.stayers {
            let group = &self.stayer_units[first as usize..end as usize];
            let (own, size) = (worker_effect[group[0] as usize], group.len() as f64);
            let shift = own - (total - size * own) / (records - size);
            for &u in group {
                out[u as usize] = residual[u as usize] + shift;
            }
        }
        if out.iter().any(|x| !x.is_finite()) {
            return Err(BackendError::invalid(
                "split_panel",
                "nonfinite stayer deviation",
            ));
        }
        Ok(out)
    }

    /// Runs `f` on the threads of the pass.
    pub fn install<T: Send>(&self, f: impl FnOnce() -> T + Send) -> T {
        within(&self.pool, f)
    }

    /// The exceptional pairs, summed over the choices of the prediction sets.
    pub fn frame_size(&self) -> FrameSize {
        self.each().fold(FrameSize::default(), |sum, panel| {
            let own = panel.frame_size;
            FrameSize {
                direct: sum.direct + own.direct,
                shared: sum.shared + own.shared,
                sampled_direct: sum.sampled_direct + own.sampled_direct,
                sampled_shared: sum.sampled_shared + own.sampled_shared,
            }
        })
    }

    /// The listed pairs, summed over the choices of the prediction sets.
    pub fn listed_pairs(&self) -> usize {
        self.each().map(|panel| panel.layout.listed).sum()
    }

    /// What the panel holds on the heap, counted from the sizes of its plan and of those of the further
    /// choices. The choices are recorded from the same projections and evaluated one after the other, but
    /// their searches and corrections are kept.
    pub fn bytes(&self) -> PanelBytes {
        self.further.iter().fold(self.own_bytes(), |sum, panel| {
            let own = panel.own_bytes();
            let renumbered = panel.renumbered.as_ref().map_or(0, Renumbered::bytes);
            PanelBytes {
                plan: sum.plan + own.plan + renumbered,
                targets: sum.targets + own.targets,
                evaluation: sum.evaluation + own.evaluation,
                ..sum
            }
        })
    }

    fn own_bytes(&self) -> PanelBytes {
        fn of<T>(x: &[T]) -> u64 {
            size_of_val(x) as u64
        }
        let (network, paths, layout) = (&self.network, &self.paths, &self.layout);
        let (edges, nodes) = (
            network.graph.n_edges() as u64,
            network.graph.n_firms() as u64,
        );
        let listed = layout.listed as u64;
        // Tail and head of every edge and its incidence at both ends, and offsets by node.
        let graph = 24 * edges + 8 * (nodes + 1);
        let predictions: u64 = (0..2)
            .map(|s| {
                of(&paths.offsets[s])
                    + of(&paths.edges[s])
                    + of(&paths.signs[s])
                    + of(&paths.weights[s])
                    + of(&layout.support_slot[s])
            })
            .sum();
        let threads = match &self.pool {
            Some(pool) => pool.current_num_threads(),
            None => rayon::current_num_threads(),
        } as u64;
        // The threads of the pass keep some bookkeeping of their own.
        let plan = 65_536 * threads
            + of(&self.mass)
            + graph
            + of(&network.edge_units)
            + of(&network.unit_edge)
            + predictions
            + of(&paths.status)
            + (self.frame.capacity() * size_of::<EdgePair>()) as u64
            + of(&layout.frame_slot)
            + of(&layout.runs)
            + of(&self.stayers)
            + of(&self.stayer_units)
            + self.groups.bytes()
            + listed * size_of::<Leverage>() as u64;
        let positions = (paths.edges[0].len() + paths.edges[1].len()) as u64;
        let noisy = (self.frame.len() + network.contrasts) as u64;
        PanelBytes {
            plan,
            targets: listed * size_of::<Target>() as u64,
            column: 4 * self.movers as u64,
            carry: 4 * self.movers as u64 * (PROBE_BLOCK as u64 - 1),
            // The users of an edge are positions of the supports. A pair or a two-match worker
            // keeps at most its predicted noise, 40 bytes, and one search result with the
            // overhead of its table; a search holds 4 bytes for every edge of the graph and 28
            // for every node; and the cases of a pair take 4. And a replicate of the first term
            // holds at most 48 numbers for every unit: its geometry, loads and products, and the
            // corrections of every two-match worker.
            evaluation: 48 * of(&self.mass)
                + (network.contrasts * size_of::<OnceLock<Corrections>>()) as u64
                + 8 * (edges + 1)
                + 8 * positions
                + (40 + 48) * noisy
                + 4 * self.frame.len() as u64
                + threads * (4 * edges + 28 * nodes),
        }
    }

    /// Number of records of every unit.
    pub fn mass(&self) -> &[f64] {
        &self.mass
    }

    pub fn network(&self) -> &Network {
        &self.network
    }

    pub fn predictions(&self) -> &SplitPaths {
        &self.paths
    }

    /// Adds a batch of leverage probes; `value(column, unit)` is the scaled prediction.
    pub fn record_leverage(
        &mut self,
        (first, width, probes): (usize, usize, usize),
        value: impl Fn(usize, usize) -> f64 + Sync,
    ) -> Result<()> {
        let start = Instant::now();
        // Field by field: the entries of the pairs change while their list is read.
        let listing = Listing {
            network: &self.network,
            paths: &self.paths,
            frame: &self.frame,
            layout: &self.layout,
        };
        let (movers, further) = (self.movers, &mut self.further);
        if let Values::Projected(entries, _) = &mut self.values {
            self.scale[0] = inverse_halves(probes);
            within(&self.pool, || -> Result<()> {
                let carry = &mut self.carry[0];
                if let Some(add) = leverage_batch(movers, (first, width, probes), carry, &value)? {
                    listing.for_each(entries, &add);
                    for panel in further {
                        panel.scale[0] = inverse_halves(probes);
                        let listing = Listing {
                            network: &panel.network,
                            paths: &panel.paths,
                            frame: &panel.frame,
                            layout: &panel.layout,
                        };
                        if let Values::Projected(entries, _) = &mut panel.values {
                            listing.for_each(entries, &add);
                        }
                    }
                }
                Ok(())
            })?;
        }
        self.seconds.leverage += start.elapsed().as_secs_f64();
        Ok(())
    }

    /// Keeps the diagonal entries of these stayers' records by group too, before the first projection. The
    /// places of `replicates` are the movers' units and then these.
    pub fn keep_records(&mut self, kept: Vec<StayerRecord>) -> Result<()> {
        self.groups = Groups::new(self.movers + kept.len())?;
        self.kept = kept.into();
        Ok(())
    }

    pub fn kept_records(&self) -> Arc<[StayerRecord]> {
        Arc::clone(&self.kept)
    }

    /// Adds a batch of target probes with their worker-side and firm-side predictions, at the movers' units
    /// and at the places of `kept_records` after them.
    pub fn record_target(
        &mut self,
        (first, width, probes): (usize, usize, usize),
        worker: impl Fn(usize, usize) -> f64 + Sync,
        firm: impl Fn(usize, usize) -> f64 + Sync,
    ) -> Result<()> {
        let start = Instant::now();
        let listing = Listing {
            network: &self.network,
            paths: &self.paths,
            frame: &self.frame,
            layout: &self.layout,
        };
        let (movers, groups, further) = (self.movers, &mut self.groups, &mut self.further);
        if let Values::Projected(_, target) = &mut self.values {
            self.scale[1] = inverse_halves(probes);
            within(&self.pool, || -> Result<()> {
                if target.is_empty() {
                    *target = entries(listing.layout.listed)?;
                }
                let carry = &mut self.carry[1];
                let add = target_batch(movers, (first, width, probes), carry, &worker, &firm)?;
                if let Some(add) = &add {
                    listing.for_each(target, add);
                }
                for panel in further {
                    panel.scale[1] = inverse_halves(probes);
                    let listing = Listing {
                        network: &panel.network,
                        paths: &panel.paths,
                        frame: &panel.frame,
                        layout: &panel.layout,
                    };
                    if let Values::Projected(_, target) = &mut panel.values {
                        if target.is_empty() {
                            *target = entries(listing.layout.listed)?;
                        }
                        if let Some(add) = &add {
                            listing.for_each(target, add);
                        }
                    }
                }
                drop(add);
                groups.add_target((first, width, probes), |c, u| [worker(c, u), firm(c, u)]);
                Ok(())
            })?;
        }
        self.seconds.target += start.elapsed().as_secs_f64();
        Ok(())
    }

    /// Adds a batch of leverage projections to the groups of `replicates`: `value(column, place)` is the
    /// scaled prediction of a mover unit, or of one of `kept_records`, and the rest of the projection's own
    /// scaled sum over the unit.
    pub fn record_groups(
        &mut self,
        batch: (usize, usize, usize),
        value: impl Fn(usize, usize) -> [f64; 2] + Sync,
    ) {
        let start = Instant::now();
        let groups = &mut self.groups;
        within(&self.pool, || groups.add_leverage(batch, &value));
        self.seconds.leverage += start.elapsed().as_secs_f64();
    }

    /// Number of groups of projections for `replicate`, and none with exact entries.
    pub fn replicates(&self) -> usize {
        match &self.values {
            Values::Projected(..) => self.groups.len(),
            Values::Exact(_) => 0,
        }
    }

    /// The geometry of the movers' units and of `kept_records` without group `g` of the projections.
    pub fn without(&self, g: usize) -> Without {
        within(&self.pool, || self.groups.without(g))
    }

    fn corrections(&self) -> std::sync::MutexGuard<'_, Arc<Vec<OnceLock<Corrections>>>> {
        self.corrections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The reported variances of `report`, the last one of this panel, with the first term and the
    /// fallback of `input` in place of the report's own.
    pub fn replicate(&self, input: PanelOutcome<'_>, report: &PanelReport) -> Result<Each> {
        within(&self.pool, || {
            self.check_lengths(&input)?;
            let first = self.mean_of(|_, panel| {
                let input = panel.own_input(input);
                let products = panel.products(&input);
                let mut evaluation = panel.evaluation(input, &products);
                let kept = Arc::clone(&panel.corrections());
                if kept.len() == panel.network.contrasts {
                    evaluation.overlap = Overlap::Take(&kept);
                }
                evaluation.first_term()
            })?;
            Ok(replicated(first, &report.terms))
        })
    }

    /// The same for the variances of `combined`.
    pub fn replicate_combined(
        &self,
        input: PanelOutcome<'_>,
        combined: &Combined,
    ) -> Result<[f64; TARGETS]> {
        within(&self.pool, || {
            self.check_lengths(&input)?;
            let first = self.mean_of(|k, panel| {
                let input = panel.own_input(input);
                let products = panel.products(&input);
                let mut evaluation = panel.evaluation_of(input, &products, &combined.weights);
                evaluation.overlap = Overlap::Take(&combined.corrections[k]);
                evaluation.first_term()
            })?;
            Ok(replicated(first, &combined.terms))
        })
    }

    /// The input of this choice: its own flags and squares beside controls.
    fn own_input<'a>(&'a self, input: PanelOutcome<'a>) -> PanelOutcome<'a> {
        let own = self.own_controls.get().zip(input.controls);
        PanelOutcome {
            controls: own
                .map(|(own, controls)| ControlOutcome {
                    flagged: &own.flagged,
                    own_square: own.own_square.as_deref(),
                    ..controls
                })
                .or(input.controls),
            ..input
        }
    }

    /// The flags of `control_leverage` for every choice of the prediction sets.
    pub fn flags_of_choices(
        &self,
        control: &[Vec<f64>],
        deviations: &[f64],
        limit: f64,
    ) -> Vec<Vec<bool>> {
        within(&self.pool, || {
            self.each()
                .map(|panel| panel.control_leverage(control, deviations, limit))
                .collect()
        })
    }

    /// The squares of `own_squares` for every choice. The units with one prediction are the same for all.
    pub fn squares_of_choices(
        &self,
        outcome: &[f64],
        control: &[&[f64]],
        maker_inverse: &[f64],
        moved: &[Option<Vec<f64>>],
    ) -> Result<Vec<Vec<Option<f64>>>> {
        within(&self.pool, || {
            self.each()
                .map(|panel| panel.own_squares(outcome, control, maker_inverse, moved))
                .collect()
        })
    }

    /// Takes the flags and the own squares of the choices after the first, once: with controls
    /// they rest on the prediction sets. The first choice has those of the inputs.
    pub fn set_choice_controls(&self, own: impl IntoIterator<Item = OwnControls>) {
        for (panel, own) in self.further.iter().zip(own) {
            let _ = panel.own_controls.set(own);
        }
    }

    /// Uses exact entries: `value(u, v)` is (P, B worker, B firm, B covariance).
    pub fn set_exact(&mut self, value: impl Fn(usize, usize) -> [f64; 4]) {
        self.set_exact_kernel(|u, v| {
            let [p, w, f, c] = value(u, v);
            [p, w, f, c, f]
        });
    }

    /// The same for a kernel of which the firm variance has other entries on the contrasts of the
    /// two-match workers, the last number. For the two-way kernel the two are one.
    pub fn set_exact_kernel(&mut self, value: impl Fn(usize, usize) -> [f64; 5]) {
        self.set_exact_values(&value);
        for panel in &mut self.further {
            panel.set_exact_values(&value);
        }
    }

    /// `set_exact_kernel` for one choice.
    fn set_exact_values(&mut self, value: &impl Fn(usize, usize) -> [f64; 5]) {
        let listing = self.listing();
        let mut exact = Vec::with_capacity(listing.layout.listed);
        for run in 0..listing.layout.runs.len() {
            listing.walk(run, |u, v| exact.push(value(u as usize, v as usize)));
        }
        self.values = Values::Exact(exact);
    }

    /// Mover units for which exact kernel entries are worth their solves.
    ///
    /// The noise of the projected entries is spread unevenly over the pairs: it is large where the
    /// network ties two units closely together and where their outcomes are extreme. The edges
    /// whose pairs carry most of it are taken one after the other. Their choice uses the predicted
    /// noise of a pair, not its correction: to make exact what came out large would favor the
    /// entries with positive noise and bias the sum. With several choices of the prediction sets the
    /// pairs of the first one decide: the units are common to all, and the noise is largest at the same
    /// ties and outcomes in each.
    pub fn heavy_units(&self, input: PanelOutcome<'_>) -> Result<Vec<u32>> {
        if matches!(self.values, Values::Exact(_)) {
            return Ok(Vec::new());
        }
        within(&self.pool, || self.find_heavy(input))
    }

    fn find_heavy(&self, input: PanelOutcome<'_>) -> Result<Vec<u32>> {
        let products = self.products(&input);
        // The first term of the movers' units without its corrections, as the scale of the noise.
        let [first] = sum_each(0..self.network.edges(), |e| {
            let product = if self.supports().one(e) {
                products.alone[e].powi(2)
            } else {
                products.residual[0][e] * products.residual[1][e]
            };
            let part = |u: u32| -> Each {
                let u = u as usize;
                input
                    .load
                    .map(|g| 4.0 * self.mass[u] * g[u] * g[u] * product)
            };
            let [a, b] = self.network.edge_units[e];
            [if b == NONE {
                part(a)
            } else {
                let (x, y) = (part(a), part(b));
                core::array::from_fn(|t| x[t].max(y[t]))
            }]
        });
        // Squared noise by target, relative to the first term.
        let square = |noise: Each| -> Each {
            core::array::from_fn(|t| {
                if first[t] > 0.0 {
                    (2.0 * noise[t] / first[t]).powi(2)
                } else {
                    0.0
                }
            })
        };
        let keep = |x: Each| x.iter().any(|&x| x > PAIR_NOISE * PAIR_NOISE);
        let evaluation = self.evaluation(input, &products);
        // The pairs of flagged units are not in the estimate.
        let dropped = |e: u32| evaluation.dropped_edge(e as usize);
        let mut noisy: Vec<(u32, u32, Each)> =
            evaluation.map_search(self.frame.len(), |k, scratch| {
                let pair = self.frame[k];
                if dropped(pair.i) || dropped(pair.l) {
                    return Ok(None);
                }
                let x = square(evaluation.exceptional(k, scratch, true)?[1]);
                Ok(keep(x).then_some((pair.i, pair.l, x)))
            })?;
        noisy.extend(evaluation.map_search(self.network.contrasts, |e, _| {
            if dropped(e as u32) {
                return Ok(None);
            }
            let x = square(evaluation.own(e, Some(1.0))[1]);
            Ok(keep(x).then_some((e as u32, e as u32, x)))
        })?);
        let mut chosen: Vec<u32> = Vec::new();
        while chosen.len() < EXACT_EDGES {
            let left = noisy.iter().fold([0.0; TARGETS], |sum, x| add(sum, x.2));
            let open = left.map(|x| x > ENTRY_NOISE * ENTRY_NOISE);
            let mut total: HashMap<u32, f64> = HashMap::new();
            for (i, l, x) in &noisy {
                let x: f64 = (0..TARGETS).filter(|&t| open[t]).map(|t| x[t]).sum();
                *total.entry(*i).or_default() += x;
                if l != i {
                    *total.entry(*l).or_default() += x;
                }
            }
            let most = total
                .into_iter()
                .filter(|x| x.1 > 0.0)
                .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
            let Some((e, _)) = most else { break };
            chosen.push(e);
            noisy.retain(|x| x.0 != e && x.1 != e);
        }
        Ok(chosen
            .into_iter()
            .flat_map(|e| self.network.edge_units[e as usize])
            .filter(|&u| u != NONE)
            .collect())
    }

    /// Puts exact values in place of the projected entries of `units`: `value(k, v)` is (P, B
    /// worker, B firm, B covariance) of unit `units[k]` and unit `v`. The rows of two units of
    /// `units` agree to the accuracy of their solves; the entry of the pair is from the row of the one
    /// in the later group of `group` successive units, and within a group from that of the first
    /// unit of the pair. So one call for all units leaves the entries of one call for each group.
    pub fn set_exact_units(
        &mut self,
        units: &[u32],
        group: usize,
        value: impl Fn(usize, usize) -> [f64; 4] + Sync,
    ) {
        let scale = self.scale;
        let mut place = vec![NONE; self.mass.len()];
        for (k, &u) in units.iter().enumerate() {
            place[u as usize] = k as u32;
        }
        let of = |u: u32| place[u as usize];
        let row = |u: u32, v: u32| match (of(u), of(v)) {
            (NONE, NONE) => None,
            (NONE, k) => Some((k as usize, u)),
            (first, k) if k != NONE && k as usize / group > first as usize / group => {
                Some((k as usize, u))
            }
            (k, _) => Some((k as usize, v)),
        };
        // Panel by panel for the further choices, with one value for a pair in all of them.
        let replace = |panel: &mut Self, pool: &Option<Arc<rayon::ThreadPool>>| {
            let listing = Listing {
                network: &panel.network,
                paths: &panel.paths,
                frame: &panel.frame,
                layout: &panel.layout,
            };
            let Values::Projected(p, b) = &mut panel.values else {
                return;
            };
            // Without target probes there are no entries of B, and nothing to replace.
            if b.len() == p.len() {
                within(pool, || {
                    listing
                        .pieces(p)
                        .into_par_iter()
                        .zip(listing.pieces(b))
                        .enumerate()
                        .for_each(|(run, (p, b))| {
                            let mut entries = p.iter_mut().zip(b.iter_mut());
                            listing.walk(run, |u, v| {
                                let (p, b) = entries.next().expect("a listed pair has entries");
                                let Some((k, other)) = row(u, v) else { return };
                                let x = value(k, other as usize);
                                for h in 0..2 {
                                    p[h] = (x[0] / scale[0][h]) as f32;
                                    for (b, x) in b.iter_mut().zip(&x[1..]) {
                                        b[h] = (x / scale[1][h]) as f32;
                                    }
                                }
                            });
                        });
                });
            }
        };
        let pool = self.pool.clone();
        replace(self, &pool);
        for panel in &mut self.further {
            replace(panel, &pool);
        }
        self.exact.extend_from_slice(units);
        self.exact.sort_unstable();
        for panel in &mut self.further {
            panel.exact.clone_from(&self.exact);
        }
    }

    /// Adds to the count of solves for exact rows of the kernel.
    pub fn count_exact_solves(&mut self, solves: u64) {
        self.exact_solves += solves;
    }

    /// Number of leverage probes behind the entries, none for exact entries.
    fn leverage_probes(&self) -> Option<f64> {
        match &self.values {
            Values::Exact(_) => None,
            Values::Projected(..) => Some(self.scale[0].iter().map(|x| 1.0 / x).sum()),
        }
    }

    /// P_uv and the entries of B of all targets, in both halves.
    fn raw(&self, slot: usize) -> ([f64; 2], [[f64; 2]; TARGETS]) {
        let (p, b) = self.primitive(slot);
        let firm = match &self.values {
            Values::Exact(x) => [x[slot][4]; 2],
            Values::Projected(..) => b[1],
        };
        (
            p,
            [
                b[0],
                firm,
                b[2],
                [0, 1].map(|h| b[0][h] + b[1][h] + 2.0 * b[2][h]),
            ],
        )
    }

    /// P_uv and the entries of B of the three primitive targets.
    #[inline]
    fn primitive(&self, slot: usize) -> ([f64; 2], [[f64; 2]; 3]) {
        match &self.values {
            Values::Exact(x) => {
                let x = x[slot];
                ([x[0]; 2], [[x[1]; 2], [x[2]; 2], [x[3]; 2]])
            }
            Values::Projected(x, y) => {
                let (x, y) = (&x[slot], &y[slot]);
                let [p, b] = self.scale;
                (
                    [0, 1].map(|h| f64::from(x[h]) * p[h]),
                    y.map(|value| [0, 1].map(|h| f64::from(value[h]) * b[h])),
                )
            }
        }
    }

    /// The residual from the fit without the edge has the error of the edge and that of its
    /// prediction, 1 / M - 1 times the error variance when variances are equal. For a contrast
    /// with one prediction the contrast itself, with its mean, is the alternative (KSS); it is
    /// taken where its expected square is smaller, at the average error variance and the average
    /// squared mean of the contrasts with two predictions.
    ///
    /// The averages for contrast e leave out the contrasts whose predictions use e, so the
    /// choice depends on the outcomes of the other units only. Given those, the leave-out
    /// residual is e's error plus a fixed number and the contrast its error plus its mean:
    /// either square has expectation at least e's error variance, whichever is taken. With fitted
    /// controls the outcomes hold e's own through the coefficients, and `own_squares` has made
    /// the choice and formed the contrast at coefficients that do not; a unit that is a match
    /// has its residual from the joint fit without it.
    fn alone(&self, input: &PanelOutcome<'_>, value: &[f64], residual: &[Vec<f64>; 2]) -> Vec<f64> {
        let (network, sup) = (&self.network, self.supports());
        let chosen = input.controls.and_then(|x| x.own_square);
        let single = input
            .controls
            .and_then(|x| x.left_out)
            .unwrap_or(input.left_out);
        // Split product, square, scale and count of a contrast with two predictions.
        let pooled = |e: usize| {
            let scale = self.contrast_scale(e);
            [
                scale * residual[0][e] * residual[1][e],
                scale * value[e] * value[e],
                scale,
                1.0,
            ]
        };
        let mut total = [0.0; 4];
        for e in (0..network.contrasts).filter(|&e| !sup.one(e)) {
            total = core::array::from_fn(|k| total[k] + pooled(e)[k]);
        }
        let (start, users) = self.users.get_or_init(|| self.users());
        (0..network.edges())
            .map(|e| {
                let units = network.edge_units[e];
                let first = units[0] as usize;
                if !network.is_contrast(e) {
                    return single[first] / self.mass[first].sqrt();
                }
                let left_out = input.left_out[first] / self.mass[first].sqrt();
                if !sup.one(e) {
                    return left_out;
                }
                let own = match chosen {
                    Some(chosen) => return chosen[e].unwrap_or(left_out),
                    None => {
                        let mut sums = total;
                        for m in contrast_users(&users[start[e]..start[e + 1]], network.contrasts) {
                            sums = core::array::from_fn(|k| sums[k] - pooled(m)[k]);
                        }
                        self.own_square_is_smaller(e, sums, input.maker_inverse)
                    }
                };
                if own {
                    value[e]
                } else {
                    left_out
                }
            })
            .collect()
    }

    /// 1 / (1 / f_a + 1 / f_b) for the masses of the two matches of contrast `e`.
    fn contrast_scale(&self, e: usize) -> f64 {
        let [a, b] = self.network.edge_units[e].map(|u| self.mass[u as usize]);
        a * b / (a + b)
    }

    /// Whether the square of contrast `e` itself is expected to be smaller than that of its
    /// leave-out residual, from sums over the contrasts with two predictions that do not use it:
    /// the products of their residuals, their squares, their scales and their number.
    fn own_square_is_smaller(
        &self,
        e: usize,
        [error, square, inverse, count]: [f64; 4],
        maker_inverse: &[f64],
    ) -> bool {
        if !(count > 0.5 && error > 0.0) {
            return false;
        }
        // Average variance of a scaled contrast and average squared mean of a raw one.
        let error_mean = error / count;
        let mean_square = (square - error) / f64::max(inverse, f64::MIN_POSITIVE);
        let maker: f64 = self.network.edge_units[e]
            .iter()
            .map(|&u| 1.0 / maker_inverse[u as usize])
            .sum();
        self.contrast_scale(e) * mean_square < error_mean * (1.0 / maker - 1.0)
    }

    /// The two-match workers whose contrast has one prediction.
    pub fn single_contrasts(&self) -> Vec<usize> {
        let sup = self.supports();
        (0..self.network.contrasts)
            .filter(|&e| sup.one(e))
            .collect()
    }

    /// By two-match worker, the contrast with one prediction where it takes its own square, with
    /// the choice of `alone` made on outcomes net of the controls at the coefficients of the fit
    /// without the worker. The choice then depends on the other workers' outcomes only. The contrast
    /// is net of the controls at the same coefficients: at those of the full sample a control can take up
    /// the worker's own error, and nothing in the square would show it.
    ///
    /// `outcome` is net of the controls at the coefficients of the full sample, `control` holds the
    /// unit sums of every control scaled as the outcome, and `moved[k]` the full-sample
    /// coefficients less those of the fit without the k-th worker of `single_contrasts`: none
    /// where the other records do not identify them, and the leave-out residual is then taken.
    ///
    /// With d the difference of the coefficients, a pooled contrast has the value v + z'd and the
    /// residuals R_s + z_s'd, z and z_s the same of the controls, so the pooled sums are quadratic
    /// forms in d. Their coefficients are summed once, and the contrasts whose predictions use the
    /// worker are taken out one by one.
    pub fn own_squares(
        &self,
        outcome: &[f64],
        control: &[&[f64]],
        maker_inverse: &[f64],
        moved: &[Option<Vec<f64>>],
    ) -> Result<Vec<Option<f64>>> {
        let (single, q) = (self.single_contrasts(), control.len());
        if moved.len() != single.len()
            || moved.iter().flatten().any(|x| x.len() != q)
            || control.iter().any(|x| x.len() != self.mass.len())
            || outcome.len() != self.mass.len()
            || maker_inverse.len() != self.mass.len()
        {
            return Err(BackendError::invalid(
                "split_panel",
                "the lengths for the choice of a square disagree",
            ));
        }
        let mut out = vec![None; self.network.contrasts];
        if single.is_empty() {
            return Ok(out);
        }
        let sup = self.supports();
        let columns: Vec<&[f64]> = core::iter::once(outcome)
            .chain(control.iter().copied())
            .collect();
        // Value and two residuals of a contrast, for the outcome and then for every control.
        let row = |e: usize| -> [Vec<f64>; 3] {
            let value = |x: &[f64], e: usize| {
                let [a, b] = self.network.edge_units[e];
                let mean = |u: u32| x[u as usize] / self.mass[u as usize].sqrt();
                mean(a) - if b == NONE { 0.0 } else { mean(b) }
            };
            let own: Vec<f64> = columns.iter().map(|x| value(x, e)).collect();
            let [first, second] = [0, 1].map(|s| -> Vec<f64> {
                let mut residual = own.clone();
                for (&l, &w) in sup.get(s, e).iter().zip(self.paths.weights_of(s, e)) {
                    for (r, x) in residual.iter_mut().zip(&columns) {
                        *r -= w * value(x, l as usize);
                    }
                }
                residual
            });
            [own, first, second]
        };
        // Coefficients of the products of two entries of (1, d): of the residual product, then of
        // the square, and the scales and number of the contrasts. Fixed blocks in a fixed order.
        const BLOCK: usize = 1_024;
        let width = q + 1;
        let pooled: Vec<usize> = (0..self.network.contrasts)
            .filter(|&e| !sup.one(e))
            .collect();
        within(&self.pool, || {
            let blocks: Vec<([Vec<f64>; 2], f64)> = pooled
                .par_chunks(BLOCK)
                .map(|block| {
                    let mut form = [0; 2].map(|_| vec![0.0; width * width]);
                    let mut inverse = 0.0;
                    for &e in block {
                        let ([value, first, second], scale) = (row(e), self.contrast_scale(e));
                        for i in 0..width {
                            for j in 0..width {
                                form[0][i * width + j] += scale * first[i] * second[j];
                                form[1][i * width + j] += scale * value[i] * value[j];
                            }
                        }
                        inverse += scale;
                    }
                    (form, inverse)
                })
                .collect();
            let mut form = [0; 2].map(|_| vec![0.0; width * width]);
            let mut inverse = 0.0;
            for (block, scale) in blocks {
                for (form, block) in form.iter_mut().flatten().zip(block.iter().flatten()) {
                    *form += block;
                }
                inverse += scale;
            }
            let (start, users) = self.users.get_or_init(|| self.users());
            let chosen: Vec<Option<f64>> = single
                .par_iter()
                .zip(moved)
                .map(|(&e, moved)| {
                    let moved = moved.as_ref()?;
                    let at: Vec<f64> = core::iter::once(1.0).chain(moved.iter().copied()).collect();
                    let of = |x: &[f64]| x.iter().zip(&at).map(|(x, d)| x * d).sum::<f64>();
                    let [error, square] = form.each_ref().map(|form| {
                        form.chunks(width)
                            .zip(&at)
                            .map(|(row, d)| d * of(row))
                            .sum::<f64>()
                    });
                    let mut sums = [error, square, inverse, pooled.len() as f64];
                    for m in contrast_users(&users[start[e]..start[e + 1]], self.network.contrasts)
                    {
                        let ([value, first, second], scale) = (row(m), self.contrast_scale(m));
                        sums[0] -= scale * of(&first) * of(&second);
                        sums[1] -= scale * of(&value).powi(2);
                        sums[2] -= scale;
                        sums[3] -= 1.0;
                    }
                    let taken = self.own_square_is_smaller(e, sums, maker_inverse);
                    taken.then(|| of(&row(e)[0]))
                })
                .collect();
            for (&e, chosen) in single.iter().zip(chosen) {
                out[e] = chosen;
            }
        });
        Ok(out)
    }

    fn products(&self, input: &PanelOutcome<'_>) -> Products {
        let mut out = self.products_of(input.outcome);
        out.alone = self.alone(input, &out.value, &out.residual);
        out
    }

    /// Everything but `alone`, which needs more than the outcome.
    fn products_of(&self, y: &[f64]) -> Products {
        let edges = self.network.edges();
        let value: Vec<f64> = (0..edges)
            .map(|e| {
                let [a, b] = self.network.edge_units[e];
                let mean = |u: u32| y[u as usize] / self.mass[u as usize].sqrt();
                mean(a) - if b == NONE { 0.0 } else { mean(b) }
            })
            .collect();
        let sup = self.supports();
        let mut residual: [Vec<f64>; 2] = [0, 1].map(|s| {
            (0..edges)
                .into_par_iter()
                .map(|e| {
                    let prediction: f64 = sup
                        .get(s, e)
                        .iter()
                        .zip(self.paths.weights_of(s, e))
                        .map(|(&l, &w)| w * value[l as usize])
                        .sum();
                    value[e] - prediction
                })
                .collect()
        });
        for e in 0..edges {
            if sup.one(e) {
                residual[1][e] = residual[0][e];
            }
        }
        let mut single = [vec![0.0; y.len()], vec![0.0; y.len()]];
        let mut first_residual = vec![0.0; y.len()];
        for u in 0..self.movers {
            let e = self.network.unit_edge[u] as usize;
            let sign = self.sign(u);
            for s in 0..2 {
                single[s][u] = y[u] * sign * self.mass[u].sqrt() * residual[s][e];
            }
            first_residual[u] = sign * self.mass[u].sqrt() * residual[0][e];
        }
        for &(first, end) in &self.stayers {
            let group = &self.stayer_units[first as usize..end as usize];
            let (mean, square) = stayer_moments(group, y);
            for &u in group {
                let u = u as usize;
                let (d, _) = stayer_record(group.len(), y[u] - mean, square);
                single[0][u] = y[u] * d;
                single[1][u] = y[u] * d;
                first_residual[u] = d;
            }
        }
        let mut firm = single[0].clone();
        for (e, units) in self.network.edge_units[..self.network.contrasts]
            .iter()
            .enumerate()
        {
            for &u in units {
                firm[u as usize] = 0.5 * self.mass[u as usize] * value[e] * residual[0][e];
            }
        }
        Products {
            alone: Vec::new(),
            value,
            residual,
            single,
            first_residual,
            firm,
        }
    }

    /// Number of the movers' units, which come first.
    pub(crate) fn movers(&self) -> usize {
        self.movers
    }

    pub(crate) fn stayer_count(&self) -> usize {
        self.stayers.len()
    }

    /// The records of stayer `k`.
    pub(crate) fn stayer(&self, k: usize) -> &[u32] {
        let (first, end) = self.stayers[k];
        &self.stayer_units[first as usize..end as usize]
    }

    /// Whether edge `e` has the smaller number of the two in the network of the planner: where either of two
    /// contrasts can give the product of a pair the first one does.
    fn before(&self, e: usize, l: usize) -> bool {
        self.renumbered.as_ref().map_or(e < l, |of| of.before(e, l))
    }

    /// -1 for the second match of a two-match worker.
    fn sign(&self, u: usize) -> f64 {
        let e = self.network.unit_edge[u] as usize;
        if self.network.edge_units[e][1] == u as u32 {
            -1.0
        } else {
            1.0
        }
    }

    /// First leave-out products of all units, the variance products of the separable part of the
    /// pair term: y (y - prediction), and those of the firm variance.
    pub fn leave_out_products(&self, outcome: &[f64]) -> [Vec<f64>; 2] {
        let products = within(&self.pool, || self.products_of(outcome));
        let [first, _] = products.single;
        [first, products.firm]
    }

    /// The same for every choice of the prediction sets.
    pub fn products_of_choices(&self, outcome: &[f64]) -> Vec<[Vec<f64>; 2]> {
        within(&self.pool, || {
            self.each()
                .map(|panel| panel.leave_out_products(outcome))
                .collect()
        })
    }

    /// By stayer, d'C_gg d for the vector d in place of the deviations from the centres and the kernel C
    /// of the estimate.
    pub(crate) fn stayer_quadratics(
        &self,
        input: &PanelOutcome<'_>,
        blocks: &StayerBlocks<'_>,
    ) -> Vec<Each> {
        let of = |k: usize| stayer_parts(input, &WORKER, blocks, (k, self.stayer(k)))[1];
        within(&self.pool, || {
            (0..self.stayers.len()).into_par_iter().map(of).collect()
        })
    }

    /// Sum of C_uv^2 a_u a_v over the ordered pairs of two stayers' records, a record with itself
    /// included, with `product` the leave-out products of `leave_out_products`, zero for a flagged
    /// unit. Records of different stayers have the entry -1/N^2 of the centred worker variance
    /// and of the sum, and none for the other two targets.
    pub fn stayer_pairs(&self, input: &PanelOutcome<'_>, product: &[Vec<f64>; 2]) -> Each {
        let [within, total, square] = sum_each(0..self.stayers.len(), |k| {
            let group = self.stayer(k);
            let kernel = StayerKernel::new(input, &WORKER, group);
            let value = |t: usize, u: u32| product[usize::from(t == FIRM)][u as usize];
            let mut within = [0.0; TARGETS];
            for &u in group {
                for &v in group {
                    let c = if u == v {
                        kernel.diagonal(u)
                    } else {
                        kernel.between(u, v)
                    };
                    for t in 0..TARGETS {
                        within[t] += c[t] * c[t] * value(t, u) * value(t, v);
                    }
                }
            }
            let sum: Each =
                core::array::from_fn(|t| group.iter().map(|&u| value(t, u)).sum::<f64>());
            [within, sum, sum.map(|x| x * x)]
        });
        core::array::from_fn(|t| {
            let between = if LEVEL[t] {
                (total[t] * total[t] - square[t]) / input.records.powi(4)
            } else {
                0.0
            };
            within[t] + between
        })
    }

    /// The estimates with replacements for values that are not positive: the first term, as in
    /// KSS's replication code, and then the bound on every unit. With the stayers as blocks the
    /// movers' part is replaced, and the stayers' squares are added to it.
    ///
    /// With several choices of the prediction sets the estimate, its first term and the bound are the means of
    /// those of every choice (`averaged`), and the replacement is made once, on these. `separable`
    /// is then the mean of the separable pair sums, each with the products of its choice
    /// (`products_of_choices`).
    pub fn report(
        &self,
        input: PanelOutcome<'_>,
        separable: [f64; TARGETS],
        separable_error: [f64; TARGETS],
    ) -> Result<PanelReport> {
        self.report_of_choices(input, separable, separable_error, &[])
    }

    /// The same with the separable pair sums of the choices one by one, where these are known: their mean
    /// is `separable`. They enter the spread over the choices alone.
    pub fn report_of_choices(
        &self,
        input: PanelOutcome<'_>,
        separable: [f64; TARGETS],
        separable_error: [f64; TARGETS],
        by_choice: &[[f64; TARGETS]],
    ) -> Result<PanelReport> {
        let start = Instant::now();
        let mut found = Vec::with_capacity(self.choices());
        let [concentration] = within(&self.pool, || -> Result<_> {
            self.check_lengths(&input)?;
            for panel in self.each() {
                let input = panel.own_input(input);
                let products = panel.products(&input);
                // Their mean for every choice, as in `combined`, so that a combination that is a target has
                // its numbers to the last bit.
                let (terms, kept) =
                    panel.estimated(panel.evaluation(input, &products), separable)?;
                *panel.corrections() = Arc::new(kept);
                found.push((terms, panel.concentration(input, &products)));
            }
            self.mean_of(|k, _| Ok([found[k].1]))
        })?;
        let of_choices: Vec<[TargetVariance; TARGETS]> = found.iter().map(|x| x.0).collect();
        let terms = averaged(&of_choices);
        let mut estimates = of_choices
            .iter()
            .map(|x| x.map(|x| x.variance))
            .collect::<Vec<Each>>();
        for (estimate, own) in estimates.iter_mut().zip(by_choice) {
            *estimate = core::array::from_fn(|t| estimate[t] - 2.0 * (own[t] - separable[t]));
        }
        let (variance, replaced) = usable(&terms);
        let share = terms.map(|x| positive(x.records, 0.0));
        let mut covariance = [0.0; TARGETS * TARGETS];
        for (t, variance) in variance.iter().enumerate() {
            covariance[t * (TARGETS + 1)] = *variance;
        }
        let edges = self.network.edges();
        let one = (0..edges).filter(|&e| self.supports().one(e)).count();
        let pair_error = pair_error(&terms, &separable_error);
        let mut seconds = self.seconds;
        seconds.evaluate = start.elapsed().as_secs_f64();
        Ok(PanelReport {
            covariance,
            terms,
            separable,
            stayer_blocks: input.blocks.is_some(),
            stayer_solves: 0,
            flagged_solves: 0,
            score_solves: 0,
            control_share: 0.0,
            two_match_squares: self.options.two_match_squares,
            replaced,
            share_variance: share.map(|x| x.0),
            share_replaced: share.map(|x| x.1),
            share_score: [0.0; TARGETS],
            concentration,
            numerical_error: reported_error(&pair_error, &replaced),
            pair_error,
            replicate_solves: 0,
            exact: matches!(self.values, Values::Exact(_)),
            choices: self.choices() as u32,
            choice_seed: self.options.choices.seed,
            choice_spread: spread(&estimates),
            frame: self.frame_size(),
            listed_pairs: self.listed_pairs() as u64,
            counts: [
                self.movers as u64,
                self.network.contrasts as u64,
                one as u64,
                self.stayers.len() as u64,
                self.exact_solves,
            ],
            solves: PanelSolves {
                exact_units: self.exact.len() as u64,
                ..PanelSolves::default()
            },
            seconds,
        })
    }

    /// The variances of the linear combinations `weights` of the components. `input` holds the loads,
    /// ratios and control terms of the combinations in place of those of the targets, and `separable`
    /// their separable pair sums with the first of `leave_out_products` in every place; neither has a
    /// leading direction, and `StayerBlocks::pairs` is not used.
    ///
    /// A combination takes the rules of the sum where it has a weight on the worker variance, and
    /// otherwise those of the covariance: its kernel then has no entry between the two matches of a
    /// two-match worker, or between the records of a stayer. A combination of the firm variance
    /// alone is a multiple of it, whose variance is known already; here it takes the products of the
    /// covariance, which hold for it as well.
    pub fn combined(
        &self,
        weights: [Weights; TARGETS],
        input: PanelOutcome<'_>,
        separable: [f64; TARGETS],
        separable_error: [f64; TARGETS],
    ) -> Result<Combined> {
        if input.leading.is_some() || weights.iter().flatten().any(|x| !x.is_finite()) {
            return Err(BackendError::invalid(
                "split_panel",
                "a combination of the components needs finite weights and no leading direction",
            ));
        }
        let found: Vec<_> = within(&self.pool, || {
            self.check_lengths(&input)?;
            let of = |panel: &Self| {
                let input = panel.own_input(input);
                let products = panel.products(&input);
                panel.estimated(panel.evaluation_of(input, &products, &weights), separable)
            };
            self.each().map(of).collect::<Result<_>>()
        })?;
        let (terms, corrections): (Vec<_>, Vec<_>) = found.into_iter().unzip();
        let terms = averaged(&terms);
        let (variance, replaced) = usable(&terms);
        Ok(Combined {
            weights,
            variance,
            replaced,
            numerical_error: reported_error(&pair_error(&terms, &separable_error), &replaced),
            terms,
            corrections,
        })
    }

    /// The terms of an evaluation, with the corrections of the two-match workers for its replicates.
    #[allow(clippy::type_complexity)]
    fn estimated(
        &self,
        evaluation: Evaluation<'_>,
        separable: Each,
    ) -> Result<([TargetVariance; TARGETS], Vec<OnceLock<Corrections>>)> {
        let kept: Vec<_> = (0..self.network.contrasts)
            .map(|_| OnceLock::new())
            .collect();
        let evaluation = Evaluation {
            overlap: Overlap::Keep(&kept),
            ..evaluation
        };
        let terms = Self::finite(evaluation.run(separable)?)?;
        drop(evaluation);
        Ok((terms, kept))
    }

    /// Covariances of the leading scores with the remainders. `input` holds the remainders and
    /// `separable` their separable pair sums. With several choices of the prediction sets, which share
    /// the directions, all entries are the means over the choices.
    pub fn leading_covariance(
        &self,
        input: PanelOutcome<'_>,
        separable: [f64; TARGETS],
    ) -> Result<[LeadingCovariance; TARGETS]> {
        let found: Vec<[LeadingCovariance; TARGETS]> = within(&self.pool, || {
            self.check_lengths(&input)?;
            self.each()
                .map(|panel| panel.leading_of_choice(panel.own_input(input), separable))
                .collect::<Result<_>>()
        })?;
        if let [only] = found[..] {
            return Ok(only);
        }
        let count = found.len() as f64;
        Ok(core::array::from_fn(|t| {
            let mean = |of: &dyn Fn(&LeadingCovariance) -> f64| {
                found.iter().map(|x| of(&x[t])).sum::<f64>() / count
            };
            LeadingCovariance {
                estimate: [0, 1, 2].map(|k| mean(&|x| x.estimate[k])),
                bound: [0, 1, 2].map(|k| mean(&|x| x.bound[k])),
                first: mean(&|x| x.first),
                pair: mean(&|x| x.pair),
                stayers: found[0][t].stayers,
            }
        }))
    }

    /// The same for one choice.
    fn leading_of_choice(
        &self,
        input: PanelOutcome<'_>,
        separable: [f64; TARGETS],
    ) -> Result<[LeadingCovariance; TARGETS]> {
        within(&self.pool, || {
            let products = self.products(&input);
            // The numerical error of these pair sums is not reported.
            let evaluation = Evaluation {
                noise: false,
                ..self.evaluation(input, &products)
            };
            let terms = Self::finite(evaluation.run(separable)?)?;
            drop(evaluation);
            let sums = LeadingSums {
                panel: self,
                input,
                products: &products,
            }
            .run()?;
            Ok(core::array::from_fn(|t| {
                let (x, y) = (&terms[t], &sums[t]);
                let first = x.first() + y.excess;
                LeadingCovariance {
                    estimate: [
                        y.estimate[0] + x.score[0],
                        y.estimate[1] + x.score[1],
                        first - x.pair,
                    ],
                    bound: y.bound,
                    first,
                    pair: x.pair,
                    stayers: y.stayers,
                }
            }))
        })
    }

    /// The largest share of one unit in the sum over the units of the squared products of load and leave-out
    /// residual, for each target. A stayer that is one block is one unit here too, with half the change of
    /// the estimate at its centre.
    fn concentration(&self, input: PanelOutcome<'_>, products: &Products) -> Each {
        let (mut total, mut largest) = ([0.0; TARGETS], [0.0_f64; TARGETS]);
        let mut take = |score: Each| {
            for t in 0..TARGETS {
                let square = score[t] * score[t];
                total[t] += square;
                largest[t] = largest[t].max(square);
            }
        };
        let single = input.blocks.map_or(self.mass.len(), |_| self.movers);
        for u in 0..single {
            let residual = products.first_residual[u];
            take(core::array::from_fn(|t| input.load[t][u] * residual));
        }
        if let Some(blocks) = input.blocks {
            for k in 0..self.stayers.len() {
                let change = stayer_change(&input, &WORKER, &blocks, (k, self.stayer(k)));
                take(change.map(|x| 0.5 * x));
            }
        }
        core::array::from_fn(|t| {
            if total[t] > 0.0 {
                largest[t] / total[t]
            } else {
                0.0
            }
        })
    }

    /// The variance estimates. `separable[t]` is sum_{u,v} C_uv^2 a_u a_v over all pairs, the
    /// diagonal included, with a the products of `leave_out_products` and zero for the units
    /// that `controls` flags. With several choices of the prediction sets both are means over them.
    pub fn evaluate(
        &self,
        input: PanelOutcome<'_>,
        separable: [f64; TARGETS],
    ) -> Result<[TargetVariance; TARGETS]> {
        self.check_lengths(&input)?;
        let of = |panel: &Self| {
            let input = panel.own_input(input);
            let products = panel.products(&input);
            Self::finite(panel.evaluation(input, &products).run(separable)?)
        };
        let found = self.each().map(of).collect::<Result<Vec<_>>>()?;
        Ok(averaged(&found))
    }

    fn check_lengths(&self, input: &PanelOutcome<'_>) -> Result<()> {
        let n = self.mass.len();
        if input.outcome.len() != n
            || input.load.iter().chain(&input.ratio).any(|x| x.len() != n)
            || input.left_out.len() != n
            || input.maker_inverse.len() != n
            || input.blocks.is_some_and(|x| x.deviation.len() != n)
            || input.controls.is_some_and(|c| {
                c.flagged.len() != n
                    || c.varies.len() != n
                    || c.left_out.is_some_and(|x| x.len() != n)
                    || c.own_square
                        .is_some_and(|x| x.len() != self.network.contrasts)
                    || c.within.iter().chain(&c.bound).any(|x| x.len() != n)
            })
        {
            return Err(BackendError::invalid(
                "split_panel",
                "evaluation lengths disagree",
            ));
        }
        Ok(())
    }

    fn finite(out: [TargetVariance; TARGETS]) -> Result<[TargetVariance; TARGETS]> {
        if out
            .iter()
            .any(|x| !x.variance.is_finite() || !x.fallback.is_finite())
        {
            return Err(BackendError::invalid(
                "split_panel",
                "nonfinite variance estimate",
            ));
        }
        Ok(out)
    }

    fn evaluation<'a>(&'a self, input: PanelOutcome<'a>, products: &'a Products) -> Evaluation<'a> {
        self.users.get_or_init(|| self.users());
        self.cases();
        let outcome = Searches::of(input.outcome);
        let mut kept = self
            .searches
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let searches = match &*kept {
            Some(x) if x.outcome == outcome => Arc::clone(x),
            _ => {
                // One count for all choices.
                let mut counted = self
                    .counted
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let steps = match &*counted {
                    Some((of, steps)) if *of == outcome => Arc::clone(steps),
                    _ => {
                        let limit = self.options.predictions.steps;
                        let steps = Steps::new(limit, self.network.edges(), self.planned);
                        Arc::clone(&counted.insert((outcome, Arc::new(steps))).1)
                    }
                };
                Arc::clone(kept.insert(Arc::new(Searches::new(outcome, steps))))
            }
        };
        drop(kept);
        Evaluation {
            panel: self,
            input,
            products,
            ratio: (0..self.movers)
                .into_par_iter()
                .map(|u| input.ratio.map(|x| x[u]))
                .collect(),
            scratch: Mutex::default(),
            searches,
            level: input.leading.map_or(LEVEL, |_| LEADING_LEVEL),
            metric: input.metric(products),
            overlap: Overlap::Compute,
            weights: None,
            worker: WORKER,
            noise: true,
        }
    }

    /// The evaluation of the linear combinations `weights` of the components.
    fn evaluation_of<'a>(
        &'a self,
        input: PanelOutcome<'a>,
        products: &'a Products,
        weights: &'a [Weights; TARGETS],
    ) -> Evaluation<'a> {
        Evaluation {
            level: weights.map(|x| x[0] != 0.0),
            weights: Some(weights),
            worker: weights.map(|x| x[0]),
            ..self.evaluation(input, products)
        }
    }
}

/// The reported variances of these terms, and what replaced the estimates.
fn usable(terms: &[TargetVariance; TARGETS]) -> (Each, [u8; TARGETS]) {
    let chosen = terms.map(|x| positive([x.variance, x.first(), x.fallback], x.stayers));
    (chosen.map(|x| x.0), chosen.map(|x| x.1))
}

/// Numerical standard error of the pair sums.
fn pair_error(terms: &[TargetVariance; TARGETS], separable_error: &Each) -> Each {
    core::array::from_fn(|t| {
        (2.0 * separable_error[t])
            .hypot(terms[t].sampling_error)
            .hypot(terms[t].entry_error)
    })
}

/// That of the reported variances: one that was replaced holds no pair sum.
fn reported_error(pair_error: &Each, replaced: &[u8; TARGETS]) -> Each {
    core::array::from_fn(|t| if replaced[t] == 0 { pair_error[t] } else { 0.0 })
}

/// The first of the variance, its first term and its fallback whose movers' part is positive, and
/// which one. All three hold the squares of the stayers in blocks. The rule looks at the movers' part
/// alone: that is an estimate of the variance given the stayers, about which the squares say
/// nothing, and they would hide a value that is not positive.
fn positive([variance, first, fallback]: [f64; 3], stayers: f64) -> (f64, u8) {
    if variance > stayers {
        (variance, 0)
    } else if first > stayers {
        (first, 1)
    } else {
        (fallback, 2)
    }
}

/// The reported variances with the pair sums of `terms` and these first terms and fallbacks, given with the
/// squares of the stayers in blocks (`Evaluation::first_term`).
fn replicated([first, fallback, stayers]: [Each; 3], terms: &[TargetVariance; TARGETS]) -> Each {
    core::array::from_fn(|t| {
        positive(
            [first[t] - terms[t].pair, first[t], fallback[t]],
            stayers[t],
        )
        .0
    })
}

/// The terms of an estimate from those of every choice of the prediction sets: the means, before anything is
/// replaced. The samples of pairs are independent. The projected entries are common to all choices, and
/// the errors that they bring are added up as if they were one.
fn averaged(terms: &[[TargetVariance; TARGETS]]) -> [TargetVariance; TARGETS] {
    if let [only] = terms {
        return *only;
    }
    let count = terms.len() as f64;
    core::array::from_fn(|t| {
        let mean = |of: &dyn Fn(&TargetVariance) -> f64| {
            terms.iter().map(|x| of(&x[t])).sum::<f64>() / count
        };
        let square = |of: &dyn Fn(&TargetVariance) -> f64| {
            terms.iter().map(|x| of(&x[t]).powi(2)).sum::<f64>().sqrt() / count
        };
        TargetVariance {
            variance: mean(&|x| x.variance),
            first_split: mean(&|x| x.first_split),
            first_single: mean(&|x| x.first_single),
            first_contrast: mean(&|x| x.first_contrast),
            pair: mean(&|x| x.pair),
            sampling_error: square(&|x| x.sampling_error),
            entry_error: mean(&|x| x.entry_error),
            fallback: mean(&|x| x.fallback),
            // The same for every choice.
            stayers: terms[0][t].stayers,
            movers: mean(&|x| x.movers),
            records: [0, 1, 2].map(|k| mean(&|x| x.records[k])),
            score: [0, 1].map(|k| mean(&|x| x.score[k])),
        }
    })
}

/// Standard deviation of the variance estimates over the choices of the prediction sets; zero for one.
fn spread(estimates: &[Each]) -> Each {
    let count = estimates.len() as f64;
    core::array::from_fn(|t| {
        if estimates.len() < 2 {
            return 0.0;
        }
        let mean = estimates.iter().map(|x| x[t]).sum::<f64>() / count;
        let square: f64 = estimates.iter().map(|x| (x[t] - mean).powi(2)).sum();
        (square / (count - 1.0)).sqrt()
    })
}

/// The two-match workers among the users of an edge, each once: the users are sorted by edge, and
/// the first `contrasts` edges are those of two-match workers.
fn contrast_users(users: &[(u32, u32)], contrasts: usize) -> impl Iterator<Item = usize> + '_ {
    let mut last = None;
    users
        .iter()
        .map(|&(m, _)| m as usize)
        .filter(move |&m| m < contrasts && last.replace(m) != Some(m))
}

/// Mean and centred sum of squares of the records of a stayer.
fn stayer_moments(group: &[u32], y: &[f64]) -> (f64, f64) {
    let mean = group.iter().map(|&v| y[v as usize]).sum::<f64>() / group.len() as f64;
    let square = group.iter().map(|&v| (y[v as usize] - mean).powi(2)).sum();
    (mean, square)
}

/// Residual d and residual product q of a record of a stayer with `size` records, from the
/// record's deviation `z` from the stayer mean and the stayer's centred sum of squares.
///
/// With m = size - 1 other records of mean x and centred sum of squares S, d = y - x and
/// q = d^2 - S / (m (m - 1)) = sum over ordered pairs j != j' of the others of
/// (y - y_j)(y - y_j') / (m (m - 1)). q is the mean of the product of the residuals from the
/// means of two disjoint groups over every split of the others into groups of ceil(m/2) and
/// floor(m/2) records, and d the mean of either residual. Neither depends on the order of the
/// records, and q is unbiased for the record's error variance when the records are independent
/// with a common mean. q needs three records; with two, d is the difference of the two.
fn stayer_record(size: usize, z: f64, square: f64) -> (f64, f64) {
    let (n, m) = (size as f64, (size - 1) as f64);
    let d = z * n / m;
    if size < 3 {
        return (d, d * d);
    }
    let others = (square - z * z * n / m).max(0.0);
    (d, d * d - others / (m * (m - 1.0)))
}

/// Product for records i and l of a stayer with at least four records whose expectation is the
/// product of their error variances, for independent records with a common mean and any
/// skewness: with R the other r = size - 2 records, of mean x and centred sum of squares S,
/// ((y_i - x)^2 - S / (r (r - 1))) y_l (y_l - x). The first factor is the estimate q of the
/// variance of i from R alone; it holds no square of an error of R, and none of its products
/// of two errors of R has a mean other than zero against the second factor. Arguments are
/// the deviation of i from the stayer mean, the outcome and the deviation of l, and the
/// stayer's centred sum of squares.
fn stayer_product(size: usize, zi: f64, (yl, zl): (f64, f64), square: f64) -> f64 {
    let r = (size - 2) as f64;
    // The stayer mean less the mean of R.
    let shift = (zi + zl) / r;
    let rest = (square - zi * zi - zl * zl - (zi + zl) * shift).max(0.0);
    let a = zi + shift;
    (a * a - rest / (r * (r - 1.0))) * yl * (zl + shift)
}

/// Entries of B between the records of one stayer, all equal, for the full estimate or for a
/// remainder. They are known: a record has leverage 1/T, and only the targets with the worker
/// effect have entries between the records of one worker, in proportion to their weight `worker` on
/// the worker variance.
fn stayer_entry(input: &PanelOutcome<'_>, worker: &Each, group: &[u32]) -> Each {
    let t = group.len() as f64;
    let n = input.records;
    let b = 1.0 / (n * t) - 1.0 / (n * n);
    core::array::from_fn(|k| {
        let direction = input.leading.map_or(0.0, |x| {
            let w = x.mode[k][group[0] as usize];
            x.value[k] * w * w
        });
        worker[k] * b - direction
    })
}

/// Kernel entries between the records of one stayer, with e the entry of B, t the number of
/// records and r_u their leave-out ratios: C_uv = e + (r_u + r_v) / (2 t) for two records and
/// C_uu = e - (1 - 1 / t) r_u. Exact ratios are equal and give C_uu = 0; the projected ones of
/// the point estimate differ between the records.
struct StayerKernel<'a> {
    ratio: [&'a [f64]; TARGETS],
    entry: Each,
    size: f64,
}

impl<'a> StayerKernel<'a> {
    fn new(input: &PanelOutcome<'a>, worker: &Each, group: &[u32]) -> Self {
        Self {
            ratio: input.ratio,
            entry: stayer_entry(input, worker, group),
            size: group.len() as f64,
        }
    }

    fn diagonal(&self, u: u32) -> Each {
        core::array::from_fn(|k| {
            self.entry[k] - (1.0 - 1.0 / self.size) * self.ratio[k][u as usize]
        })
    }

    /// C_uv = part_u + part_v for two different records.
    fn part(&self, u: u32) -> Each {
        core::array::from_fn(|k| 0.5 * (self.entry[k] + self.ratio[k][u as usize] / self.size))
    }

    fn between(&self, u: u32, v: u32) -> Each {
        add(self.part(u), self.part(v))
    }
}

/// The change of the estimate, or of a remainder, when the outcomes of stayer `k` are replaced
/// by their centres: 2 d'(Cy)_g - d'C_gg d with d the deviations from the centres. By the
/// Efron-Stein inequality the sum over the stayers of its square is, in mean, at least what
/// they add to the variance, whatever the dependence of the records of one stayer. That needs
/// the kernel of the reported estimate in both terms.
///
/// With the entries of `StayerKernel`, d'C_gg d = e (sum d)^2 + (sum d)(sum r d) / t - sum r d^2.
/// Centring the outcome of the correction over the N records adds
/// (sum d / N)(sum r d - (sum d)(sum r) / t), and fitted controls add their own part.
fn stayer_change(
    input: &PanelOutcome<'_>,
    worker: &Each,
    blocks: &StayerBlocks<'_>,
    stayer: (usize, &[u32]),
) -> Each {
    let [linear, quadratic] = stayer_parts(input, worker, blocks, stayer);
    core::array::from_fn(|t| 2.0 * linear[t] - quadratic[t])
}

/// d'(Cy)_g and d'C_gg d.
fn stayer_parts(
    input: &PanelOutcome<'_>,
    worker: &Each,
    blocks: &StayerBlocks<'_>,
    (k, group): (usize, &[u32]),
) -> [Each; 2] {
    let entry = stayer_entry(input, worker, group);
    let mut sum = 0.0;
    let [mut linear, mut ratio, mut square, mut total] = [[0.0; TARGETS]; 4];
    for &u in group {
        let u = u as usize;
        let d = blocks.deviation[u];
        sum += d;
        for t in 0..TARGETS {
            let r = input.ratio[t][u];
            linear[t] += d * input.load[t][u];
            ratio[t] += r * d;
            square[t] += r * d * d;
            total[t] += r;
        }
    }
    let size = group.len() as f64;
    let share = if blocks.centered {
        sum / input.records
    } else {
        0.0
    };
    let quadratic = core::array::from_fn(|t| {
        entry[t] * sum * sum + sum * ratio[t] / size - square[t]
            + share * (ratio[t] - sum * total[t] / size)
            + blocks.controls.map_or(0.0, |x| x[t][k])
    });
    [linear, quadratic]
}

/// The changes of the estimate, or of a remainder, when either record of a stayer with two
/// independent records is replaced by the other: 2 d (Cy)_u - C_uu d^2 with d its difference from
/// the other record, `difference` for the first.
fn record_changes(
    input: &PanelOutcome<'_>,
    worker: &Each,
    [p, q]: [u32; 2],
    difference: f64,
) -> [Each; 2] {
    let kernel = StayerKernel::new(input, worker, &[p, q]);
    [(p, difference), (q, -difference)].map(|(u, d)| {
        let own = kernel.diagonal(u);
        core::array::from_fn(|t| 2.0 * d * input.load[t][u as usize] - own[t] * d * d)
    })
}

/// What two units that the kernel joins add to the first term, from the changes of the estimate when
/// either is replaced by its prediction from the fit without it: the sum of the squares, or the
/// larger one alone where the changes have opposite signs.
///
/// With d the residual of the contrast the changes are 2 g d and -2 h d, g and h the loads of the
/// two means, so their signs differ where g h > 0. Then the smaller square can go: given all other
/// outcomes g = A + c V and h = B + c U with the errors U, V of the two means and one c, and the mean of
/// min(g^2, h^2) 1{g h > 0} U V is not negative, because U and V move the two loads the same way. The
/// note has the proof. It needs one residual for both units and loads without a part within the units.
fn kept_squares([a, b]: [f64; 2]) -> f64 {
    let (p, q) = (a * a, b * b);
    if a * b < 0.0 {
        p.max(q)
    } else {
        p + q
    }
}

/// The firm variance. Its kernel sees a two-match worker only through the contrast of the two
/// matches, so this target takes the contrast as one unit with the rules of KSS: their
/// first-difference design. Products of wage levels would carry the worker effect.
pub const FIRM: usize = 1;

/// Targets with the worker effect: the two matches of a two-match worker, and the records of a
/// stayer, have a nonzero kernel entry (A_ww > 0).
const LEVEL: [bool; TARGETS] = [true, false, false, true];
/// Their weights on the worker variance, to which that entry is in proportion.
const WORKER: [f64; TARGETS] = [1.0, 0.0, 0.0, 1.0];
/// `LEVEL` once a leading direction is taken out. The direction of the firm variance is
/// proportional to the contrast within a worker, like its kernel, and leaves the zero.
const LEADING_LEVEL: [bool; TARGETS] = [true, false, true, true];

/// One number per target.
type Each = [f64; TARGETS];
/// Kernel entries: target, half of the probes.
type Entries = [[f64; 2]; TARGETS];

fn add(a: Each, b: Each) -> Each {
    core::array::from_fn(|t| a[t] + b[t])
}

fn subtract(a: Each, b: Each) -> Each {
    core::array::from_fn(|t| a[t] - b[t])
}

fn sum_each<const K: usize>(
    count: core::ops::Range<usize>,
    term: impl Fn(usize) -> [Each; K] + Sync + Send,
) -> [Each; K] {
    const BLOCK: usize = 1_024;
    // Fixed blocks in a fixed order: the sums do not depend on the number of threads.
    let blocks: Vec<[Each; K]> = (0..count.len().div_ceil(BLOCK))
        .into_par_iter()
        .map(|block| {
            let start = count.start + block * BLOCK;
            let mut sum = [[0.0; TARGETS]; K];
            for k in start..(start + BLOCK).min(count.end) {
                for (sum, value) in sum.iter_mut().zip(term(k)) {
                    *sum = add(*sum, value);
                }
            }
            sum
        })
        .collect();
    let mut total = [[0.0; TARGETS]; K];
    for block in blocks {
        for (total, value) in total.iter_mut().zip(block) {
            *total = add(*total, value);
        }
    }
    total
}

/// A unit of a support: edge, unit, weight of its scaled outcome in the prediction, and the
/// kernel entries with the own units of the focal edge.
type SupportUnit = (usize, u32, f64, [Entries; 2]);

/// See `Evaluation::reroute`.
type Rerouted = [Option<(f64, f64)>; 2];

struct Evaluation<'a> {
    panel: &'a SplitPanel,
    input: PanelOutcome<'a>,
    products: &'a Products,
    /// Leave-out ratios of the mover units.
    ratio: Vec<Each>,
    scratch: Mutex<Vec<Scratch>>,
    searches: Arc<Searches>,
    /// Targets whose kernel has an entry between the matches of a two-match worker.
    level: [bool; TARGETS],
    /// Standard deviation of the leading score over that of the remainder.
    metric: Each,
    overlap: Overlap<'a>,
    /// The targets as combinations of the primitive components where they are not the four reported
    /// ones. None of them then is the firm variance, with its products of wage changes.
    weights: Option<&'a [Weights; TARGETS]>,
    /// The targets' weights on the worker variance.
    worker: Each,
    /// The noise of the projected entries is asked for (`TargetVariance::entry_error`), or else zero.
    noise: bool,
}

/// The corrections of the two branches of a two-match worker for what its two predictions share, by
/// version, branch and target.
type Corrections = [[[f32; TARGETS]; 2]; VERSIONS];

/// These corrections take most of the time of the first term and depend on the leave-out ratios of
/// other units alone, through the small entries of the kernel. The estimate keeps them, and its
/// replicates, whose ratios differ a little, take them as they are.
#[derive(Clone, Copy)]
enum Overlap<'a> {
    Compute,
    Keep(&'a [OnceLock<Corrections>]),
    Take(&'a [OnceLock<Corrections>]),
}

impl Evaluation<'_> {
    /// `SplitPanel::raw` for the targets of this evaluation.
    #[inline]
    fn raw(&self, slot: usize) -> ([f64; 2], Entries) {
        let Some(weights) = self.weights else {
            return self.panel.raw(slot);
        };
        let (p, b) = self.panel.primitive(slot);
        let of = |w: &Weights| [0, 1].map(|h| combine(w, [b[0][h], b[1][h], b[2][h]]));
        (p, weights.each_ref().map(of))
    }

    /// Target `t` is the firm variance, which takes a two-match worker as one unit.
    #[inline]
    fn is_firm(&self, t: usize) -> bool {
        t == FIRM && self.weights.is_none()
    }

    /// `Products::first` for the targets of this evaluation.
    fn first_products(&self, t: usize) -> &[f64] {
        if self.is_firm(t) {
            self.products.first(t)
        } else {
            &self.products.single[0]
        }
    }

    /// C_uv of a listed pair.
    fn kernel(&self, Listed { slot, u, v }: Listed) -> Entries {
        let (p, b) = self.raw(slot);
        let (ru, rv) = (&self.ratio[u as usize], &self.ratio[v as usize]);
        let edge = &self.panel.network.unit_edge;
        let vectors = self.input.leading.map(|x| match x.between {
            Some(between) if edge[u as usize] != edge[v as usize] => (x.value, between),
            _ => (x.value, x.mode),
        });
        core::array::from_fn(|t| {
            let direction = vectors.map_or(0.0, |(value, vector)| {
                value[t] * vector[t][u as usize] * vector[t][v as usize]
            });
            if u == v {
                [0, 1].map(|h| b[t][h] - direction - (1.0 - p[h]) * ru[t])
            } else {
                let half = 0.5 * (ru[t] + rv[t]);
                [0, 1].map(|h| b[t][h] - direction + p[h] * half)
            }
        })
    }

    /// Estimates the square of the entry (u, v) that the estimated ratios leave where the kernel
    /// is zero: on the diagonal, and between the two matches of a worker for the targets without
    /// the worker effect. It is the error of B_uv and of the leverages behind the ratios.
    fn leftover(&self, pair: Listed) -> Each {
        let Listed { slot, u, v } = pair;
        let (p, b) = self.raw(slot);
        let exact = |u: u32| self.panel.exact.binary_search(&u).is_ok();
        let probes = match self.panel.leverage_probes() {
            Some(probes) if !exact(u) && !exact(v) => probes,
            _ => return self.kernel(pair).map(|c| c[0] * c[1]),
        };
        let (ru, rv) = (&self.ratio[u as usize], &self.ratio[v as usize]);
        // At u = v the normalized leverage estimate has variance 4 P^2 M^2 / probes. Within a
        // worker with two matches M_uv^2 = M_uu M_vv and the ratio errors are in proportion.
        let leverage =
            |slot: usize| (self.panel.raw(slot).0.iter().sum::<f64>() / 2.0).clamp(0.0, 1.0);
        let spread = if u == v {
            let p = (p[0] + p[1]) / 2.0;
            (p * (1.0 - p)).powi(2)
        } else {
            let [p, q] = [u, v].map(|x| leverage(x as usize));
            p * q * (1.0 - p) * (1.0 - q)
        };
        core::array::from_fn(|t| {
            let ratio = (ru[t] + rv[t]) / 2.0;
            ((b[t][0] - b[t][1]) / 2.0).powi(2) + 4.0 * ratio * ratio * spread / probes
        })
    }

    fn load(&self, u: usize) -> Each {
        self.input.load.map(|x| x[u])
    }

    /// The entry C_uu that a projected leave-out ratio leaves in the kernel of the estimate, where
    /// the entries of B and P are exact. Elsewhere it is not known, and zero stands for it.
    fn own_entry(&self, u: usize) -> Each {
        let panel = self.panel;
        if matches!(panel.values, Values::Exact(_))
            || panel.exact.binary_search(&(u as u32)).is_ok()
        {
            self.kernel(Listing::diagonal(u)).map(mean)
        } else {
            [0.0; TARGETS]
        }
    }

    /// Within term w and, for a flagged unit, the bound 4 F^2 that replaces its first term.
    fn control(&self, u: usize) -> Option<(Each, Option<Each>)> {
        self.input.controls.map(|c| {
            let bound = c.flagged[u].then(|| c.bound.map(|x| 4.0 * x[u] * x[u]));
            (c.within.map(|x| x[u]), bound)
        })
    }

    fn units(&self, e: usize) -> &[u32] {
        let x = &self.panel.network.edge_units[e];
        &x[..if x[1] == NONE { 1 } else { 2 }]
    }

    /// Unit `u` is flagged: it enters with its bound and no pair products.
    fn dropped(&self, u: usize) -> bool {
        self.input.controls.is_some_and(|c| c.flagged[u])
    }

    /// A unit of edge `e` is flagged (the two of a two-match worker share their flag).
    fn dropped_edge(&self, e: usize) -> bool {
        self.units(e).iter().any(|&u| self.dropped(u as usize))
    }

    fn square(&self, u: u32) -> f64 {
        let y = self.input.outcome[u as usize];
        y * y
    }

    /// Sign-safe products for the ordered pair (u, v) of units of edges (e, l): for a
    /// nonnegative and for a negative coefficient.
    fn product(&self, case: u8, (e, u): (usize, u32), (l, v): (usize, u32)) -> [f64; 2] {
        let panel = self.panel;
        let sup = panel.supports();
        let single = |e: usize, u: u32, other: usize| {
            self.products.single[usize::from(sup.has(0, e, other))][u as usize]
        };
        let split = |e: usize, u: u32| {
            panel.mass[u as usize] * self.products.residual[0][e] * self.products.residual[1][e]
        };
        match case {
            1 => [single(e, u, l) * single(l, v, e); 2],
            2 => [split(e, u) * single(l, v, e); 2],
            3 => [single(e, u, l) * split(l, v); 2],
            4 => [0.0, single(e, u, l) * self.square(v)],
            5 => [0.0, self.square(u) * single(l, v, e)],
            _ => [0.0, self.square(u) * self.square(v)],
        }
    }

    /// One result per block of items, with a path search at hand.
    fn blocks<T: Default + Send>(
        &self,
        count: usize,
        step: impl Fn(&mut T, usize, &mut Scratch) -> Result<()> + Sync + Send,
    ) -> Result<Vec<T>> {
        const BLOCK: usize = 1_024;
        let graph = &self.panel.network.graph;
        (0..count.div_ceil(BLOCK))
            .into_par_iter()
            .map(|block| {
                let spare = self.scratch.lock().ok().and_then(|mut x| x.pop());
                let mut scratch =
                    spare.unwrap_or_else(|| Scratch::new(graph.n_firms(), graph.n_edges()));
                let mut out = T::default();
                for k in block * BLOCK..((block + 1) * BLOCK).min(count) {
                    step(&mut out, k, &mut scratch)?;
                }
                if let Ok(mut pool) = self.scratch.lock() {
                    pool.push(scratch);
                }
                Ok(out)
            })
            .collect()
    }

    /// The items that `keep` returns, in order.
    fn map_search<T: Send>(
        &self,
        count: usize,
        keep: impl Fn(usize, &mut Scratch) -> Result<Option<T>> + Sync + Send,
    ) -> Result<Vec<T>> {
        let blocks = self.blocks(count, |out: &mut Vec<T>, k, scratch| {
            out.extend(keep(k, scratch)?);
            Ok(())
        })?;
        Ok(blocks.into_iter().flatten().collect())
    }

    /// Sums of K terms.
    fn sum_search<const K: usize>(
        &self,
        count: usize,
        term: impl Fn(usize, &mut Scratch) -> Result<[Each; K]> + Sync + Send,
    ) -> Result<[Each; K]> {
        let blocks = self.blocks(count, |sum: &mut Option<[Each; K]>, k, scratch| {
            let sum = sum.get_or_insert([[0.0; TARGETS]; K]);
            for (sum, value) in sum.iter_mut().zip(term(k, scratch)?) {
                *sum = add(*sum, value);
            }
            Ok(())
        })?;
        let mut total = [[0.0; TARGETS]; K];
        for block in blocks.into_iter().flatten() {
            for (total, value) in total.iter_mut().zip(block) {
                *total = add(*total, value);
            }
        }
        Ok(total)
    }

    /// Residuals for a product of the error variances of edges `e` and `l` that use each other.
    ///
    /// One edge gives two disjoint predictions that avoid the other edge, the other edge one
    /// prediction that avoids the first. The product of the two residuals with the leave-out
    /// product of the other edge is unbiased for the product of the variances, whatever the
    /// predictions share: no error enters both of the two residuals. Either edge may take
    /// either part; the result holds (product of the two residuals, residual of the other edge).
    fn reroute(&self, scratch: &mut Scratch, e: usize, l: usize) -> Result<Rerouted> {
        let mut out = [None; 2];
        if self.panel.options.reroute {
            for (out, (p, q)) in out.iter_mut().zip([(e, l), (l, e)]) {
                if let Some(other) = self.avoiding(q, p) {
                    *out = self
                        .split_avoiding(scratch, p, q)?
                        .map(|square| (square, other));
                }
            }
        }
        Ok(out)
    }

    /// An estimate whose mean is at most sum_{u,v} c_uv s_u s_v over the units u of edge `e` and
    /// v of edge `l`, with s the error variances. The variance of a contrast is the sum of the
    /// variances of two match means, so a two-match worker that gives the two residuals enters
    /// with the smaller of its two coefficients: the one that is smaller in `choice`.
    fn rerouted_sum(
        &self,
        rerouted: &Rerouted,
        (e, l): (usize, usize),
        (coefficient, choice): (&[[Each; 2]; 2], &[[Each; 2]; 2]),
    ) -> Each {
        let count = rerouted.iter().flatten().count() as f64;
        let mut sum = [0.0; TARGETS];
        for (k, (p, q)) in [(e, l), (l, e)].into_iter().enumerate() {
            let Some((square, other)) = rerouted[k] else {
                continue;
            };
            for (b, &v) in self.units(q).iter().enumerate() {
                let leave_out = self.input.outcome[v as usize]
                    * self.panel.sign(v as usize)
                    * self.panel.mass[v as usize].sqrt()
                    * other;
                for (t, sum) in sum.iter_mut().enumerate() {
                    let scaled = |x: &[[Each; 2]; 2], a: usize| {
                        let c = if k == 0 { x[a][b][t] } else { x[b][a][t] };
                        c * self.panel.mass[self.units(p)[a] as usize]
                    };
                    let second = self.units(p).len() == 2 && scaled(choice, 1) < scaled(choice, 0);
                    let least = scaled(coefficient, usize::from(second));
                    *sum += least * square * leave_out / count;
                }
            }
        }
        sum
    }

    /// A residual of edge `e` whose prediction avoids edge `l`.
    fn avoiding(&self, e: usize, l: usize) -> Option<f64> {
        let sup = self.panel.supports();
        if !sup.has(0, e, l) {
            Some(self.products.residual[0][e])
        } else if sup.one(e) {
            None
        } else {
            Some(self.products.residual[1][e])
        }
    }

    /// The product of two residuals of edge `e` from disjoint predictions that avoid edge `l`.
    fn split_avoiding(&self, scratch: &mut Scratch, e: usize, l: usize) -> Result<Option<f64>> {
        let sup = self.panel.supports();
        if sup.one(e) {
            return Ok(None);
        }
        let kept = match (sup.has(0, e, l), sup.has(1, e, l)) {
            (false, false) => {
                return Ok(Some(
                    self.products.residual[0][e] * self.products.residual[1][e],
                ))
            }
            (true, _) => 1,
            (_, true) => 0,
        };
        let pair = (e as u32, l as u32);
        let prediction = self.searches.get(pair, || {
            let panel = self.panel;
            let sets = [0, 1].map(|s| sup.get(s, e).len());
            let limits = (2, most_rerouted(&panel.options.predictions, sets));
            let taken = sup.get(kept, e);
            let (weights, visits) = match &panel.renumbered {
                None => scratch.reroute(&panel.network.graph, pair, taken, limits)?,
                Some(of) => of.reroute(scratch, pair, taken, limits)?,
            };
            let prediction = weights.map(|weights| {
                weights
                    .iter()
                    .map(|&(x, w)| w * self.products.value[x as usize])
                    .sum()
            });
            Ok((prediction, visits))
        })?;
        Ok(prediction.map(|prediction| {
            self.products.residual[kept][e] * (self.products.value[e] - prediction)
        }))
    }

    /// A unit of a worker with three or more matches: its part of the first term with two
    /// predictions and with one, of which one is zero, and its fallback.
    fn single_unit(&self, e: usize) -> [Each; 3] {
        let u = self.units(e)[0] as usize;
        let mass = self.panel.mass[u];
        let load = self.load(u);
        let square: Each = load.map(|g| 4.0 * mass * g * g);
        let (r1, r2) = (self.products.residual[0][e], self.products.residual[1][e]);
        let alone = self.products.alone[e];
        let mut fallback = square.map(|x| x * alone * alone);
        let mut first = square.map(|x| x * r1 * r2);
        if let Some((w, bound)) = self.control(u) {
            for t in 0..TARGETS {
                let g = mass.sqrt() * load[t];
                fallback[t] += 8.0 * g * w[t] * alone + 4.0 * w[t] * w[t];
                first[t] += 4.0 * g * w[t] * (r1 + r2) + 4.0 * w[t] * w[t];
            }
            if let Some(bound) = bound {
                (first, fallback) = (bound, bound);
            }
        }
        if self.panel.supports().one(e) {
            [[0.0; TARGETS], fallback, fallback]
        } else {
            [first, [0.0; TARGETS], fallback]
        }
    }

    /// The first term, the fallback and the squares of the stayers in blocks, which both hold, as
    /// in `run` but without any pair term.
    fn first_term(&self) -> Result<[Each; 3]> {
        let panel = self.panel;
        let contrasts = panel.network.contrasts;
        let [split, one, fallback] =
            sum_each(contrasts..panel.network.edges(), |e| self.single_unit(e));
        let [contrast, contrast_fallback] = self.sum_search(contrasts, |e, scratch| {
            let [first, fallback, ..] = self.two_match(e, scratch)?;
            Ok([first, fallback])
        })?;
        let [stayers, stayer_fallback, block] =
            sum_each(0..panel.stayers.len(), |k| match self.input.blocks {
                None => {
                    let x = self.stayer(panel.stayer(k));
                    [add(x[0], x[5]), x[2], [0.0; TARGETS]]
                }
                Some(blocks) => {
                    let group = (k, panel.stayer(k));
                    let change = stayer_change(&self.input, &self.worker, &blocks, group);
                    [change.map(|x| x * x); 3]
                }
            });
        Ok([
            add(add(split, one), add(contrast, stayers)),
            add(add(fallback, contrast_fallback), stayer_fallback),
            block,
        ])
    }

    /// A unit whose products the fitted controls influence too much enters with its bound
    /// alone: every product of a pair that holds it, and every correction of its own first term,
    /// is left out of the pair term, as `separable` leaves out its leave-out products.
    fn run(&self, separable: Each) -> Result<[TargetVariance; TARGETS]> {
        let panel = self.panel;
        let single: [&[f64]; TARGETS] = core::array::from_fn(|t| self.first_products(t));
        let [diagonal] = sum_each(0..panel.movers, |u| {
            if self.dropped(u) {
                return [[0.0; TARGETS]];
            }
            let c = self.leftover(Listing::diagonal(u));
            [core::array::from_fn(|t| c[t] * single[t][u] * single[t][u])]
        });

        // Units of workers with three or more matches, and the H term of those with two
        // predictions: 4 sum_m (sum_i C_mi P_mi,1 a_i) (sum_l C_ml P_ml,2 a_l).
        let contrasts = panel.network.contrasts;
        let [split, one, unit_fallback, h_term] = sum_each(contrasts..panel.network.edges(), |e| {
            let [first, one, fallback] = self.single_unit(e);
            if panel.supports().one(e) {
                return [first, one, fallback, [0.0; TARGETS]];
            }
            let h = if self.dropped(self.units(e)[0] as usize) {
                [0.0; TARGETS]
            } else {
                self.dependence(e)
            };
            [first, one, fallback, h]
        });
        // The contrasts are units with two predictions for the firm variance.
        let units = if self.is_firm(FIRM) { contrasts } else { 0 };
        let [firm_h_term] = sum_each(0..units, |e| {
            let mut h = [0.0; TARGETS];
            if !panel.supports().one(e) && !self.dropped(self.units(e)[0] as usize) {
                h[FIRM] = self.dependence(e)[FIRM];
            }
            [h]
        });
        let [contrast, contrast_fallback, score, score_remainder, contrast_share] =
            self.sum_search(contrasts, |e, scratch| self.two_match(e, scratch))?;
        // With the variance of the sampling of these pairs: (1 - p) / p^2 x^2 at probability p.
        let [corrections, sampling, entries] =
            self.sum_search(panel.frame.len(), |k, scratch| {
                let pair = panel.frame[k];
                if self.dropped_edge(pair.i as usize) || self.dropped_edge(pair.l as usize) {
                    return Ok([[0.0; TARGETS]; 3]);
                }
                let [value, noise] = self.exceptional(k, scratch, false)?;
                let share = f64::from(panel.frame[k].missed);
                Ok([value, value.map(|x| share * x * x), noise.map(|x| x * x)])
            })?;
        let [own, own_noise] = sum_each(0..contrasts, |e| {
            if self.dropped_edge(e) {
                return [[0.0; TARGETS]; 2];
            }
            let [value, noise] = self.own(e, None);
            [value, noise.map(|x| x * x)]
        });
        // As blocks the stayers' records have no part of their own, and as single units no block. The
        // lead shares take the estimate with independent records, of the reported targets only.
        let independent = self.input.blocks.is_none() || self.weights.is_none();
        let units = if independent { panel.stayers.len() } else { 0 };
        let records = sum_each(0..units, |k| self.stayer(panel.stayer(k)));
        let (stayers, [block]) = match self.input.blocks {
            None => (records, [[0.0; TARGETS]]),
            Some(blocks) => (
                [[0.0; TARGETS]; 6],
                sum_each(0..panel.stayers.len(), |k| {
                    let group = (k, panel.stayer(k));
                    let change = stayer_change(&self.input, &self.worker, &blocks, group);
                    [change.map(|x| x * x)]
                }),
            ),
        };
        Ok(core::array::from_fn(|t| {
            let first_split = split[t] + stayers[0][t];
            let first_contrast = contrast[t] + stayers[5][t];
            // What the contrast rule puts in place of the squares of single matches; exactly zero
            // where it is the rule.
            let share = contrast_share[t] - contrast[t];
            let share_records = (contrast_share[t] + stayers[1][t]) - first_contrast;
            let pair = 2.0
                * (separable[t] - diagonal[t] - stayers[4][t]
                    + h_term[t]
                    + firm_h_term[t]
                    + corrections[t]
                    + own[t]
                    + stayers[3][t]);
            let variance = first_split + one[t] + first_contrast + block[t] - pair;
            let fallback = unit_fallback[t] + contrast_fallback[t] + stayers[2][t] + block[t];
            let first = first_split + one[t] + first_contrast + block[t];
            TargetVariance {
                variance,
                first_split,
                first_single: one[t],
                first_contrast,
                pair,
                sampling_error: 2.0 * sampling[t].sqrt(),
                entry_error: 2.0 * (entries[t] + own_noise[t]).sqrt(),
                fallback,
                stayers: block[t],
                movers: split[t] + one[t] + contrast_share[t],
                records: match self.input.blocks {
                    None => [variance + share_records, first + share_records, fallback],
                    Some(blocks) => {
                        // The movers' part with the records' own terms in place of the blocks.
                        let first = first - block[t] + records[0][t] + records[1][t] + share;
                        let pair = pair + 2.0 * (blocks.pairs[t] - records[4][t] + records[3][t]);
                        [first - pair, first, fallback - block[t] + records[2][t]]
                    }
                },
                score: [score[t], score_remainder[t]],
            }
        }))
    }

    /// Takes the pair of matches of a two-match worker out of the separable sum: they have no
    /// product. With the standard deviation of its noise from the projected entry.
    fn own(&self, e: usize, tie: Option<f64>) -> [Each; 2] {
        let panel = self.panel;
        let [a, b] = panel.network.edge_units[e];
        let pair = panel.listing().within(e);
        let (entry, zero, noise) = (
            self.kernel(pair),
            self.leftover(pair),
            self.noise(pair, tie),
        );
        let mut out = [[0.0; TARGETS]; 2];
        for t in 0..TARGETS {
            let single = self.first_products(t);
            let product = -2.0 * single[a as usize] * single[b as usize];
            if self.level[t] {
                out[0][t] = entry[t][0] * entry[t][1] * product;
                out[1][t] = noise[t] * product.abs();
            } else {
                out[0][t] = zero[t] * product;
            }
        }
        out
    }

    /// Standard deviation of the product of the two halves of C_uv, as if the probes were normal:
    /// with the variance s^2 of either half, 2 C^2 s^2 + s^4 is the variance of the product.
    ///
    /// With `tie` the entries of the pair itself are replaced by this share of their bounds from
    /// the diagonals. The choice of exact entries needs a prediction that does not depend on the
    /// noise it is to remove.
    fn noise(&self, pair: Listed, tie: Option<f64>) -> Each {
        let panel = self.panel;
        let Listed { slot, u, v } = pair;
        let exact = |u: u32| panel.exact.binary_search(&u).is_ok();
        if !self.noise || matches!(panel.values, Values::Exact(_)) || exact(u) || exact(v) {
            return [0.0; TARGETS];
        }
        let slots = [u as usize, v as usize, slot];
        let [(pu, bu), (pv, bv), (p, b)] = slots.map(|x| {
            let (p, b) = self.raw(x);
            (mean(p), b.map(mean))
        });
        // A probe gives a combination of the components the form X_u' A X_v in its two sides, with A the
        // weights (a_W, a_C / 2; a_C / 2, a_F). With S the covariances of the sides, the variance of the
        // form is tr(A S_u A S_v) + tr(A S_uv A S_uv), and for two by two matrices tr(A S A T) =
        // tr(A S) tr(A T) - det(A) (S_11 T_22 + S_22 T_11 - 2 S_12 T_12).
        let mixed = self.weights.map(|weights| {
            let [x, y, z] = slots.map(|slot| panel.primitive(slot).1.map(mean));
            let of = |s: [f64; 3], t: [f64; 3]| s[0] * t[1] + s[1] * t[0] - 2.0 * s[2] * t[2];
            let (own, pair) = (of(x, y), of(z, z));
            weights.map(|w| {
                let determinant = w[0] * w[1] - 0.25 * w[2] * w[2];
                [determinant * own, determinant * pair]
            })
        });
        let (ru, rv) = (&self.ratio[u as usize], &self.ratio[v as usize]);
        let [leverage, target] = panel.scale.map(mean);
        let c = self.kernel(pair);
        core::array::from_fn(|t| {
            let ratio = 0.5 * (ru[t] + rv[t]);
            // Variance of the product of the two sides of one target probe, and of one leverage
            // probe: the part from the diagonals and that from the entries of the pair.
            let (own, pair) = if let Some(mixed) = &mixed {
                let [own, pair] = mixed[t];
                (bu[t] * bv[t] - own, b[t] * b[t] - pair)
            } else if t == 2 {
                (
                    0.25 * (bu[0] * bv[1] + bu[1] * bv[0] + 2.0 * bu[2] * bv[2]),
                    0.5 * (b[2] * b[2] + b[0] * b[1]),
                )
            } else {
                (bu[t] * bv[t], b[t] * b[t])
            };
            let (own, product) = (own.max(0.0), (pu * pv).max(0.0));
            let (variance, square) = match tie {
                Some(tie) => (
                    (1.0 + tie * tie) * (target * own + leverage * ratio * ratio * product),
                    (tie * (own.sqrt() + ratio.abs() * product.sqrt())).powi(2),
                ),
                None => (
                    target * (own + pair).max(0.0) + leverage * ratio * ratio * (product + p * p),
                    (c[t][0] * c[t][1]).abs(),
                ),
            };
            (variance * (2.0 * square + variance)).sqrt()
        })
    }

    /// How closely the first predictions tie two edges together, between zero and one: the weight
    /// of one edge in the prediction of the other, or the products of their weights on the same
    /// edges, in units of the scaled outcomes.
    fn tie(&self, e: usize, l: usize) -> f64 {
        let panel = self.panel;
        let sup = panel.supports();
        let mass = |e: usize| -> f64 {
            let units = self.units(e).iter();
            1.0 / units.map(|&u| 1.0 / panel.mass[u as usize]).sum::<f64>()
        };
        let direct = |e: usize, l: usize| {
            sup.position(0, e, l).map_or(0.0, |k| {
                panel.paths.weights[0][k].abs() * (mass(e) / mass(l)).sqrt()
            })
        };
        let (a, b) = (sup.get(0, e), sup.get(0, l));
        let (p, q) = (panel.paths.weights_of(0, e), panel.paths.weights_of(0, l));
        let (mut x, mut y, mut shared) = (0, 0, 0.0);
        while x < a.len() && y < b.len() {
            match a[x].cmp(&b[y]) {
                core::cmp::Ordering::Less => x += 1,
                core::cmp::Ordering::Greater => y += 1,
                core::cmp::Ordering::Equal => {
                    shared += (p[x] * q[y]).abs() / mass(a[x] as usize);
                    x += 1;
                    y += 1;
                }
            }
        }
        let shared = shared * (mass(e) * mass(l)).sqrt();
        direct(e, l).max(direct(l, e)).max(shared).min(1.0)
    }

    /// 4 (sum_i C_ei P_ei,1 a_i) (sum_l C_el P_el,2 a_l) for the first unit of edge `e`, with a the
    /// first leave-out products: what the two predictions share with the load of the edge.
    fn dependence(&self, e: usize) -> Each {
        let side = [0, 1].map(|s| {
            let mut sum = [[0.0; 2]; TARGETS];
            self.support(e, s, |first, unit, weight| {
                let pair = self.panel.listing().block(first, (e, 0), unit);
                if self.dropped(pair.v as usize) {
                    return;
                }
                let c = self.kernel(pair);
                for (t, sum) in sum.iter_mut().enumerate() {
                    let scale = weight * self.first_products(t)[pair.v as usize];
                    for h in 0..2 {
                        sum[h] += c[t][h] * scale;
                    }
                }
            });
            sum
        });
        let mass = self.panel.mass[self.units(e)[0] as usize];
        core::array::from_fn(|t| 4.0 * mass * cross(side[0][t], side[1][t]))
    }

    /// Products of the variances of the values of edges `e` and `l`, each edge one unit, for a
    /// nonnegative and for a negative coefficient (compare `product`), given their case as units.
    fn edge_product(&self, case: u8, e: usize, l: usize) -> [f64; 2] {
        let sup = self.panel.supports().as_units();
        let x = self.products;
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

    /// Visits the units of support `s` of edge `e`: the first slot of the block of `e` and the
    /// support edge, that edge with the position of the unit in it, and the weight of the
    /// unit's scaled outcome in the prediction of the edge value.
    fn support(&self, e: usize, s: usize, mut visit: impl FnMut(u32, (usize, usize), f64)) {
        let panel = self.panel;
        for k in panel.paths.offsets[s][e]..panel.paths.offsets[s][e + 1] {
            let l = panel.paths.edges[s][k] as usize;
            for (j, &v) in self.units(l).iter().enumerate() {
                let sign = if j == 1 { -1.0 } else { 1.0 };
                visit(
                    panel.layout.support_slot[s][k],
                    (l, j),
                    sign * panel.paths.weights[s][k] / panel.mass[v as usize].sqrt(),
                );
            }
        }
    }

    /// The two matches of a two-match worker one by one, for the targets whose kernel joins them:
    /// the sum of the squared changes of the estimate when either match's outcome is replaced by
    /// its prediction from the fit without it, and with a leading direction the sums of the squared
    /// change of the score and of the product of the two changes.
    ///
    /// Given the other outcomes the load (Cy)_u is fixed and the residual r_u is the unit's error
    /// plus a fixed number, so the squares supply the unit's part of the variance whatever the
    /// distribution of its error. The products of the two matches' errors are then supplied twice.
    ///
    /// Without a leading direction the smaller square goes where `kept_squares` says so, unless a
    /// control varies within either match. The outer products of the two changes with a leading
    /// score have no such rule: neither may be left out of a matrix that bounds every combination.
    fn single_matches(&self, own: [usize; 2], alone: f64) -> [Each; 3] {
        let mut out = [[0.0; TARGETS]; 3];
        let varies = |u: usize| self.input.controls.is_some_and(|c| c.varies[u]);
        let one_square = self.input.leading.is_none() && !own.into_iter().any(varies);
        let mut changes = [[0.0; 2]; TARGETS];
        for (x, (u, sign)) in own.into_iter().zip([1.0, -1.0]).enumerate() {
            let residual = sign * self.panel.mass[u].sqrt() * alone;
            let (load, entry) = (self.load(u), self.own_entry(u));
            let within = self.control(u).map_or([0.0; TARGETS], |x| x.0);
            for t in (0..TARGETS).filter(|&t| self.level[t]) {
                let change =
                    2.0 * (load[t] * residual + within[t]) - entry[t] * residual * residual;
                let score = self.input.leading.map_or(0.0, |x| {
                    x.weight[t][u] * residual + x.within.map_or(0.0, |w| w[t][u])
                });
                out[0][t] += change * change;
                out[1][t] += score * score;
                out[2][t] += score * change;
                changes[t][x] = change;
            }
        }
        if one_square {
            out[0] = changes.map(kept_squares);
        }
        out
    }

    /// First-term contribution of a two-match worker, its fallback, its part of the variance of
    /// a leading score and of the covariance of the score with the remainder, and the first-term
    /// contribution under the contrast rule, which is the first number unless
    /// `PanelOptions::two_match_squares`.
    fn two_match(&self, e: usize, scratch: &mut Scratch) -> Result<[Each; 5]> {
        const NONE_ADDED: Each = [0.0; TARGETS];
        let panel = self.panel;
        let sup = panel.supports();
        let own = panel.network.edge_units[e].map(|u| u as usize);
        let mass = own.map(|u| panel.mass[u]);
        let (r1, r2) = (self.products.residual[0][e], self.products.residual[1][e]);
        let within = self.kernel(panel.listing().within(e));
        let load = own.map(|u| self.load(u));
        let alone = self.products.alone[e];
        let bound = |x: usize, t: usize| 4.0 * mass[x] * load[x][t] * load[x][t] * alone * alone;
        // The part of the records' deviations from their match means needs no bound: the
        // contrast residual over k_x has the error of match x.
        let mut within_match = [[0.0; TARGETS]; 2];
        let mut deviations = [false; TARGETS];
        if let [Some((wa, fa)), Some((wb, fb))] = own.map(|u| self.control(u)) {
            if let (Some(fa), Some(fb)) = (fa, fb) {
                let both = add(fa, fb);
                return Ok([both, both, NONE_ADDED, NONE_ADDED, both]);
            }
            deviations = core::array::from_fn(|t| wa[t] != 0.0 || wb[t] != 0.0);
            for (k, mean) in [(r1 + r2) / 2.0, alone].into_iter().enumerate() {
                for (x, w) in [wa, wb].iter().enumerate() {
                    let residual = if x == 0 { mean } else { -mean } * mass[x].sqrt();
                    for t in 0..TARGETS {
                        within_match[k][t] +=
                            8.0 * load[x][t] * w[t] * residual + 4.0 * w[t] * w[t];
                    }
                }
            }
        }
        let squares = |complete: bool| -> Each {
            core::array::from_fn(|t| {
                within_match[1][t]
                    + if self.level[t] || complete {
                        bound(0, t) + bound(1, t)
                    } else {
                        bound(0, t).max(bound(1, t))
                    }
            })
        };
        // With within-match deviations the fallback is the two matches' complete squares: the
        // larger square alone with both matches' cross terms can be negative.
        let fallback: Each = core::array::from_fn(|t| squares(deviations[t])[t]);
        let single = panel
            .options
            .two_match_squares
            .then(|| self.single_matches(own, alone));
        // The reported contribution and score, given those of the contrast rule.
        let reported = |first: Each, score: [Each; 2]| -> [Each; 5] {
            let pick = |k: usize, other: Each| -> Each {
                single.map_or(other, |x| {
                    core::array::from_fn(|t| if self.level[t] { x[k][t] } else { other[t] })
                })
            };
            let [variance, covariance] = score;
            let score = [pick(1, variance), pick(2, covariance)];
            [pick(0, first), fallback, score[0], score[1], first]
        };
        if sup.one(e) {
            // With a within-worker entry the two matches are single units, each with its own
            // squared residual.
            return Ok(reported(squares(false), [NONE_ADDED; 2]));
        }
        // The corrections belong to the targets whose kernel joins the two matches and, without a
        // leading direction, to the covariance. A remainder joins them for all targets but the
        // firm variance, so no contrast there needs any when its matches enter one by one.
        let corrected = (single.is_none() || self.input.leading.is_none())
            && !matches!(self.overlap, Overlap::Take(_));
        let side: [Vec<SupportUnit>; 2] = [0, 1].map(|s| {
            if !corrected {
                return Vec::new();
            }
            let mut list = Vec::with_capacity(32);
            self.support(e, s, |first, unit, weight| {
                let [x, y] = [0, 1].map(|a| panel.listing().block(first, (e, a), unit));
                list.push((unit.0, x.v, weight, [self.kernel(x), self.kernel(y)]));
            });
            list
        });
        let root = (mass[0] * mass[1]).sqrt();
        // Every branch with either assignment of the two halves to the factors of a product, and
        // with their mean; see `CHOOSES`.
        let mut branch = [[[0.0; TARGETS]; 2]; VERSIONS];
        let mut adjusted_load = [[0.0; TARGETS]; 2];
        // Entries u_l of the corrections, by branch, target and half.
        let entry = |c: &[Entries; 2], weight: f64| -> [Entries; 2] {
            [0, 1].map(|x| {
                let (sign, scale) = (if x == 0 { -0.25 } else { 0.25 }, mass[x].sqrt());
                core::array::from_fn(|t| {
                    [0, 1].map(|h| {
                        let extra = if self.level[t] {
                            sign * within[t][h] * root * weight
                        } else {
                            0.0
                        };
                        (scale * c[x][t][h] + extra) * weight
                    })
                })
            })
        };
        for x in 0..2 {
            let sign = if x == 0 { 0.25 } else { -0.25 };
            for t in 0..TARGETS {
                let adjusted = [0, 1].map(|h| {
                    let shift = if self.level[t] {
                        sign * within[t][h] * root * (r1 + r2)
                    } else {
                        0.0
                    };
                    mass[x].sqrt() * load[x][t] + shift
                });
                adjusted_load[x][t] = 0.5 * (adjusted[0] + adjusted[1]);
                for branch in &mut branch {
                    branch[x][t] = 4.0 * adjusted[0] * adjusted[1] * r1 * r2;
                }
            }
        }
        let uncorrected = branch;
        // 8 sum over the two supports of u_l u_l' var_l var_l'.
        let entries = [0, 1]
            .map(|s| -> Vec<[Entries; 2]> { side[s].iter().map(|z| entry(&z.3, z.2)).collect() });
        let mut at = [0; 2];
        for first in side[0].chunk_by(|a, b| a.0 == b.0) {
            let l = first[0].0;
            at[1] = 0;
            for second in side[1].chunk_by(|a, b| a.0 == b.0) {
                let m = second[0].0;
                let case = sup.case(l, m);
                // Entries by branch, unit of l and unit of m.
                let mut coefficient = [[[[[0.0; TARGETS]; 2]; 2]; 2]; VERSIONS];
                for a in 0..first.len() {
                    let left = &entries[0][at[0] + a];
                    for b in 0..second.len() {
                        let right = &entries[1][at[1] + b];
                        for x in 0..2 {
                            // The pair term holds this part for the firm variance.
                            for t in (0..TARGETS).filter(|&t| !self.is_firm(t)) {
                                for (h, product) in
                                    versions(left[x][t], right[x][t]).into_iter().enumerate()
                                {
                                    coefficient[h][x][a][b][t] = 8.0 * product;
                                }
                            }
                        }
                    }
                }
                at[1] += second.len();
                if case >= 4 {
                    let rerouted = self.reroute(scratch, l, m)?;
                    if rerouted.iter().any(Option::is_some) {
                        for h in 0..VERSIONS {
                            for x in 0..2 {
                                let c = (&coefficient[h][x], &coefficient[CHOOSES[h]][x]);
                                let sum = self.rerouted_sum(&rerouted, (l, m), c);
                                branch[h][x] = subtract(branch[h][x], sum);
                            }
                        }
                        continue;
                    }
                }
                for (a, &(_, u, _, _)) in first.iter().enumerate() {
                    for (b, &(_, v, _, _)) in second.iter().enumerate() {
                        let product = self.product(case, (l, u), (m, v));
                        for h in 0..VERSIONS {
                            for x in 0..2 {
                                for t in 0..TARGETS {
                                    let negative = coefficient[CHOOSES[h]][x][a][b][t] < 0.0;
                                    branch[h][x][t] -=
                                        coefficient[h][x][a][b][t] * product[usize::from(negative)];
                                }
                            }
                        }
                    }
                }
            }
            at[0] += first.len();
        }
        self.level_correction(scratch, (e, own, mass), (&within, &side), &mut branch)?;
        let each = |f: &dyn Fn(usize, usize, usize) -> f64| -> [[Each; 2]; VERSIONS] {
            core::array::from_fn(|h| core::array::from_fn(|x| core::array::from_fn(|t| f(h, x, t))))
        };
        match self.overlap {
            Overlap::Compute => {}
            Overlap::Keep(kept) => {
                let found = each(&|h, x, t| uncorrected[h][x][t] - branch[h][x][t]);
                let _ = kept[e].set(found.map(|x| x.map(|x| x.map(|x| x as f32))));
            }
            Overlap::Take(kept) => {
                if let Some(kept) = kept[e].get() {
                    branch = each(&|h, x, t| branch[h][x][t] - f64::from(kept[h][x][t]));
                }
            }
        }
        let mut first: Each = core::array::from_fn(|t| {
            let chosen = |h: usize| {
                let [x, y] = [0, 1].map(|x| branch[CHOOSES[h]][x][t]);
                branch[h][usize::from(y > x)][t]
            };
            (chosen(0) + chosen(1) + chosen(2)) / 3.0
        });
        let mut score = [NONE_ADDED; 2];
        if let Some(leading) = self.input.leading {
            // The two branches as matrices, with their corrections in the 22 entry, and the
            // upper bound of both with the least trace.
            for t in 0..TARGETS {
                let metric = self.metric[t];
                let [x, y] = [0, 1].map(|x| {
                    let w = mass[x].sqrt() * leading.weight[t][own[x]];
                    let covariance = 2.0 * w * adjusted_load[x][t] * r1 * r2;
                    [
                        w * w * r1 * r2,
                        metric * covariance,
                        metric * metric * branch[2][x][t],
                    ]
                });
                let upper = least_upper(x, y);
                score[0][t] = upper[0];
                score[1][t] = upper[1] / metric;
                first[t] = upper[2] / (metric * metric);
            }
        }
        Ok(reported(add(first, within_match[0]), score))
    }

    /// Subtracts the correction Lambda from both branches: products of the variance of each own
    /// match with the variances of the units of both supports.
    fn level_correction(
        &self,
        scratch: &mut Scratch,
        (e, own, mass): (usize, [usize; 2], [f64; 2]),
        (within, side): (&Entries, &[Vec<SupportUnit>; 2]),
        branch: &mut [[Each; 2]; VERSIONS],
    ) -> Result<()> {
        let sup = self.panel.supports();
        let total = mass[0] + mass[1];
        let k = [(mass[1] / total).sqrt(), -(mass[0] / total).sqrt()];
        let kappa = (mass[0] * mass[1] / total).sqrt();
        for s in 0..2 {
            let other = sup.get(1 - s, e);
            for group in side[s].chunk_by(|a, b| a.0 == b.0) {
                let l = group[0].0;
                // Coefficients by branch, own match and unit of l.
                let mut coefficient = [[[[[0.0; TARGETS]; 2]; 2]; 2]; VERSIONS];
                for (b, (_, _, weight, c)) in group.iter().enumerate() {
                    let pi = kappa * weight;
                    for x in 0..2 {
                        let o = 1 - x;
                        for t in (0..TARGETS).filter(|&t| self.level[t]) {
                            let d = within[t].map(|c| c / (2.0 * k[o]));
                            let a = [0, 1]
                                .map(|h| (c[x][t][h] + within[t][h] * pi / (4.0 * k[o])) * pi);
                            let quarter = d[0] * d[1] * pi * pi / 4.0;
                            for (coefficient, da) in coefficient.iter_mut().zip(versions(d, a)) {
                                coefficient[x][x][b][t] = 4.0 * (3.0 * da - quarter);
                                coefficient[x][o][b][t] =
                                    4.0 * (k[o] / k[x]).powi(2) * (-da - quarter);
                            }
                        }
                    }
                }
                let case = sup.case(e, l);
                let independent: Vec<Option<f64>> = group
                    .iter()
                    .map(|&(_, v, _, _)| self.independent_product(e, l, v, other))
                    .collect();
                if case >= 4 && independent.iter().any(Option::is_none) {
                    let rerouted = self.reroute(scratch, e, l)?;
                    if rerouted.iter().any(Option::is_some) {
                        for h in 0..VERSIONS {
                            for x in 0..2 {
                                let c = (&coefficient[h][x], &coefficient[CHOOSES[h]][x]);
                                let sum = self.rerouted_sum(&rerouted, (e, l), c);
                                branch[h][x] = subtract(branch[h][x], sum);
                            }
                        }
                        continue;
                    }
                }
                for (b, &(_, v, _, _)) in group.iter().enumerate() {
                    let products = [0, 1].map(|x| match independent[b] {
                        Some(product) => [self.products.single[1 - s][own[x]] * product; 2],
                        None => self.product(case, (e, own[x] as u32), (l, v)),
                    });
                    for h in 0..VERSIONS {
                        for x in 0..2 {
                            for unit in 0..2 {
                                for t in 0..TARGETS {
                                    let negative = coefficient[CHOOSES[h]][x][unit][b][t] < 0.0;
                                    branch[h][x][t] -= coefficient[h][x][unit][b][t]
                                        * products[unit][usize::from(negative)];
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// A product for the variance of unit v of edge l that is independent of worker `e` and of
    /// its prediction from the set `other`.
    fn independent_product(&self, e: usize, l: usize, v: u32, other: &[u32]) -> Option<f64> {
        let sup = self.panel.supports();
        let disjoint = |a: &[u32]| !a.iter().any(|z| other.binary_search(z).is_ok());
        let v = v as usize;
        if self.panel.network.is_contrast(l) {
            (0..if sup.one(l) { 1 } else { 2 })
                .find(|&s| !sup.has(s, l, e) && disjoint(sup.get(s, l)))
                .map(|s| self.products.single[s][v])
        } else if sup.one(l) {
            (!sup.has(0, l, e) && disjoint(sup.get(0, l))).then(|| self.products.single[0][v])
        } else {
            (!sup.has(0, l, e) && !sup.has(1, l, e)).then(|| {
                self.panel.mass[v] * self.products.residual[0][l] * self.products.residual[1][l]
            })
        }
    }

    /// Correction of the separable sum for one exceptional pair of edges, both orders, and the
    /// standard deviation of its noise from the projected entries, as they came out or, if
    /// `predicted`, without use of the entries of the pair.
    fn exceptional(
        &self,
        index: usize,
        scratch: &mut Scratch,
        predicted: bool,
    ) -> Result<[Each; 2]> {
        let pair = self.panel.frame[index];
        let (e, l) = (pair.i as usize, pair.l as usize);
        let tie = predicted.then(|| self.tie(e, l));
        let mut noise = [0.0; TARGETS];
        let first = self.panel.layout.frame_slot[index];
        for a in 0..self.units(e).len() {
            for b in 0..self.units(l).len() {
                let pair = self.panel.listing().block(first, (e, a), (l, b));
                noise = add(noise, self.noise(pair, tie));
            }
        }
        let (value, size) = self.correction(index, scratch)?;
        // The correction is in proportion to its coefficients, whose size it returns.
        let error = core::array::from_fn(|t| {
            if size[t] > 0.0 {
                (value[t] * noise[t] / size[t]).abs()
            } else {
                0.0
            }
        });
        Ok([value, error])
    }

    fn correction(&self, index: usize, scratch: &mut Scratch) -> Result<(Each, Each)> {
        let panel = self.panel;
        let sup = panel.supports();
        let pair = panel.frame[index];
        let (e, l) = (pair.i as usize, pair.l as usize);
        let (us, vs) = (self.units(e), self.units(l));
        // C_uv^2 and 2 sum_m C_mu P_mu,s C_mv P_mv,s' over units m with u and v in opposite sets.
        // `sign` is the same with the mean of the two halves in every factor. It decides which
        // product a coefficient takes and which of two coefficients is the smaller one; the
        // products of the halves enter the sum. These are unbiased but fall below zero where
        // C_uv^2 is small: half of these pairs would take the bound for negative coefficients,
        // and all of them the smaller of two values, on account of noise.
        let mut coefficient = [[[0.0_f64; TARGETS]; 2]; 2];
        let mut sign = coefficient;
        for a in 0..us.len() {
            for b in 0..vs.len() {
                let first = panel.layout.frame_slot[index];
                let x = self.kernel(panel.listing().block(first, (e, a), (l, b)));
                coefficient[a][b] = x.map(|x| x[0] * x[1]);
                sign[a][b] = x.map(|x| mean(x) * mean(x));
            }
        }
        let (start, users) = panel.users.get_or_init(|| panel.users());
        let mine = &users[start[e]..start[e + 1]];
        let theirs = &users[start[l]..start[l + 1]];
        let (mut x, mut y) = (0, 0);
        while x < mine.len() && y < theirs.len() {
            match mine[x].0.cmp(&theirs[y].0) {
                core::cmp::Ordering::Less => x += 1,
                core::cmp::Ordering::Greater => y += 1,
                core::cmp::Ordering::Equal => {
                    let m = mine[x].0 as usize;
                    let (p, q) = (mine[x].1, theirs[y].1);
                    // A flagged unit m has its bound in place of the first term these correct.
                    if p & 1 != q & 1 && !self.dropped_edge(m) {
                        let f = panel.mass[self.units(m)[0] as usize];
                        // A contrast is a unit with two predictions for the firm variance only.
                        let targets = if panel.network.is_contrast(m) {
                            FIRM..FIRM + usize::from(self.is_firm(FIRM))
                        } else {
                            0..TARGETS
                        };
                        // The entry of the first unit of m with a unit of the edge that m uses.
                        let term = |code: u32, unit: (usize, usize)| -> Entries {
                            let (s, k) = ((code & 1) as usize, (code >> 1) as usize);
                            let first = panel.layout.support_slot[s][k];
                            let pair = panel.listing().block(first, (m, 0), unit);
                            let sign = if unit.1 == 1 { -1.0 } else { 1.0 };
                            let weight = sign * panel.paths.weights[s][k]
                                / panel.mass[pair.v as usize].sqrt();
                            self.kernel(pair).map(|c| c.map(|c| c * weight))
                        };
                        for a in 0..us.len() {
                            let left = term(p, (e, a));
                            for b in 0..vs.len() {
                                let right = term(q, (l, b));
                                for t in targets.clone() {
                                    coefficient[a][b][t] += 2.0 * f * cross(left[t], right[t]);
                                    sign[a][b][t] += 2.0 * f * mean(left[t]) * mean(right[t]);
                                }
                            }
                        }
                    }
                    x += 1;
                    y += 1;
                }
            }
        }
        let size = coefficient
            .iter()
            .flatten()
            .fold([0.0; TARGETS], |sum, c| add(sum, c.map(f64::abs)));
        let single = &self.products.single[0];
        let weight = f64::from(pair.weight);
        let [forward, backward, as_units @ ..] = panel.cases()[index];
        let firm = if self.is_firm(FIRM) {
            let inputs = (&coefficient, &sign);
            let firm = weight * self.exceptional_firm(scratch, (e, l), as_units, inputs)?;
            for c in coefficient.iter_mut().flatten() {
                c[FIRM] = 0.0;
            }
            Some(firm)
        } else {
            None
        };
        let with_firm = |mut sum: Each| {
            sum[FIRM] = firm.unwrap_or(sum[FIRM]);
            sum
        };
        // Contrast product: the variance of the contrast of a two-match worker times the
        // leave-out product of a unit that neither uses it nor is used by it.
        let contrast = |w: usize, other: usize| {
            panel.network.is_contrast(w)
                && !sup.one(w)
                && !sup.has(0, w, other)
                && !sup.has(1, w, other)
                && !sup.has(0, other, w)
                && (!panel.network.is_contrast(other) || panel.before(w, other))
        };
        let swapped = !contrast(e, l) && contrast(l, e);
        let mut sum = [0.0; TARGETS];
        if contrast(e, l) || swapped {
            let (w, own, outside) = if swapped { (l, vs, us) } else { (e, us, vs) };
            let tau = self.products.residual[0][w] * self.products.residual[1][w];
            let mass = [0, 1].map(|a| panel.mass[own[a] as usize]);
            let own = [0, 1].map(|a| single[own[a] as usize]);
            for (b, &v) in outside.iter().enumerate() {
                let of = |x: &[[Each; 2]; 2], a: usize| if swapped { x[b][a] } else { x[a][b] };
                let c = [0, 1].map(|a| of(&coefficient, a));
                let choice = [0, 1].map(|a| of(&sign, a));
                for (t, sum) in sum.iter_mut().enumerate() {
                    let k = usize::from(choice[1][t] * mass[1] < choice[0][t] * mass[0]);
                    let least = c[k][t] * mass[k];
                    *sum +=
                        single[v as usize] * (least * tau - c[0][t] * own[0] - c[1][t] * own[1]);
                }
            }
            return Ok((with_firm(sum.map(|x| 2.0 * weight * x)), size));
        }
        if forward >= 4 && backward >= 4 {
            let rerouted = self.reroute(scratch, e, l)?;
            if rerouted.iter().any(Option::is_some) {
                let mut sum = self.rerouted_sum(&rerouted, (e, l), (&coefficient, &sign));
                for (a, &u) in us.iter().enumerate() {
                    for (b, &v) in vs.iter().enumerate() {
                        let default = single[u as usize] * single[v as usize];
                        for (sum, &c) in sum.iter_mut().zip(&coefficient[a][b]) {
                            *sum -= c * default;
                        }
                    }
                }
                return Ok((with_firm(sum.map(|x| 2.0 * weight * x)), size));
            }
        }
        for (a, &u) in us.iter().enumerate() {
            for (b, &v) in vs.iter().enumerate() {
                let one = self.product(forward, (e, u), (l, v));
                let two = self.product(backward, (l, v), (e, u));
                let default = 2.0 * single[u as usize] * single[v as usize];
                for ((sum, &c), &sign) in sum.iter_mut().zip(&coefficient[a][b]).zip(&sign[a][b]) {
                    let sign = usize::from(sign < 0.0);
                    *sum += c * (one[sign] + two[sign] - default);
                }
            }
        }
        Ok((with_firm(sum.map(|x| weight * x)), size))
    }

    /// The same correction for the firm variance, with the two edges as the two units: KSS's pair
    /// rules, and products made for the pair where these have no unbiased one.
    fn exceptional_firm(
        &self,
        scratch: &mut Scratch,
        (e, l): (usize, usize),
        [forward, backward]: [u8; 2],
        (coefficient, sign): (&[[Each; 2]; 2], &[[Each; 2]; 2]),
    ) -> Result<f64> {
        let (us, vs) = (self.units(e), self.units(l));
        // All entries of a pair of edges are the same multiple of the inverse masses.
        let average = |x: &[[Each; 2]; 2]| {
            let mut sum = 0.0;
            for (a, &u) in us.iter().enumerate() {
                for (b, &v) in vs.iter().enumerate() {
                    let mass = self.panel.mass[u as usize] * self.panel.mass[v as usize];
                    sum += x[a][b][FIRM] * mass;
                }
            }
            sum / (us.len() * vs.len()) as f64
        };
        let (c, negative) = (average(coefficient), average(sign) < 0.0);
        let x = self.products;
        let default = x.value[e] * x.residual[0][e] * x.value[l] * x.residual[0][l];
        if forward >= 4 && backward >= 4 {
            let rerouted = self.reroute(scratch, e, l)?;
            let count = rerouted.iter().flatten().count();
            if count > 0 {
                let product: f64 = rerouted
                    .iter()
                    .zip([l, e])
                    .filter_map(|(found, other)| {
                        found.map(|(square, residual)| square * x.value[other] * residual)
                    })
                    .sum();
                return Ok(2.0 * c * (product / count as f64 - default));
            }
        }
        let sign = usize::from(negative);
        let one = self.edge_product(forward, e, l)[sign];
        let two = self.edge_product(backward, l, e)[sign];
        Ok(c * (one + two - 2.0 * default))
    }

    /// Independent records of one stayer: split and contrast first terms, fallback, correction of
    /// the pair sum, the diagonal in the separable sum, and the reported contrast first term, which
    /// is the second number unless each of two records enters with its own square.
    fn stayer(&self, group: &[u32]) -> [Each; 6] {
        let y = self.input.outcome;
        let single = &self.products.single;
        let size = group.len();
        let t = size as f64;
        let kernel = StayerKernel::new(&self.input, &self.worker, group);
        let load = |u: u32| -> Each {
            let (g, diagonal) = (self.load(u as usize), kernel.diagonal(u));
            core::array::from_fn(|k| g[k] - diagonal[k] * y[u as usize])
        };
        let mut out = [[0.0; TARGETS]; 6];
        for &u in group.iter().filter(|&&u| !self.dropped(u as usize)) {
            let a = single[0][u as usize];
            out[4] = add(out[4], kernel.diagonal(u).map(|d| d * d * a * a));
        }
        if let [p, q] = *group {
            let c = kernel.between(p, q);
            let difference = y[p as usize] - y[q as usize];
            let tau = difference * difference;
            let (g, h) = (load(p), load(q));
            for k in 0..TARGETS {
                let shift = c[k] * difference / 2.0;
                let (a, b) = (g[k] + shift, h[k] - shift);
                out[1][k] = 4.0 * (a * a).max(b * b) * tau;
                out[2][k] = 4.0
                    * tau
                    * if self.level[k] {
                        g[k] * g[k] + h[k] * h[k]
                    } else {
                        (g[k] * g[k]).max(h[k] * h[k])
                    };
                if !self.dropped(p as usize) && !self.dropped(q as usize) {
                    out[3][k] = -2.0 * c[k] * c[k] * single[0][p as usize] * single[0][q as usize];
                }
            }
            out[5] = out[1];
            if self.panel.options.two_match_squares {
                let [a, b] = record_changes(&self.input, &self.worker, [p, q], difference);
                for k in (0..TARGETS).filter(|&k| self.level[k]) {
                    out[5][k] = if self.input.leading.is_none() {
                        kept_squares([a[k], b[k]])
                    } else {
                        a[k] * a[k] + b[k] * b[k]
                    };
                }
            }
            if let [Some((_, Some(f))), Some((_, Some(g)))] =
                [p, q].map(|u| self.control(u as usize))
            {
                (out[1], out[2], out[5]) = (add(f, g), add(f, g), add(f, g));
            }
            return out;
        }
        let (mean, square) = stayer_moments(group, y);
        for &u in group {
            let first = load(u).map(|g| 4.0 * g * g);
            if let Some((_, Some(bound))) = self.control(u as usize) {
                out[0] = add(out[0], bound);
                out[2] = add(out[2], bound);
                continue;
            }
            let (_, q) = stayer_record(size, y[u as usize] - mean, square);
            out[0] = add(out[0], first.map(|x| x * q));
            let alone = self.input.left_out[u as usize];
            out[2] = add(out[2], first.map(|x| x * alone * alone));
        }
        // The estimate q of a third record's variance holds e_i e_l with the coefficient
        // 2 / ((t - 1)(t - 2)); over the other records k, and doubled as in the pair sum, this adds
        // 4 / ((t - 1)(t - 2)) times the sum of C_ki C_kl to the coefficient C_il^2 of the product of
        // the variances of i and l. With C_il = p_i + p_l that sum has a closed form in the sums of
        // p and p^2. A flagged record has its bound in place of q, and adds nothing. Every
        // leave-out product of a record uses all the others, so a pair has no product of two of
        // them: with fewer than four records, or without products made for the pair, it takes
        // none, which leaves the estimate too large in mean.
        let mut kept = 0.0;
        let mut part = [[0.0; TARGETS]; 2];
        for &u in group.iter().filter(|&&u| !self.dropped(u as usize)) {
            let p = kernel.part(u);
            kept += 1.0;
            part = [add(part[0], p), add(part[1], p.map(|x| x * x))];
        }
        let reroute = self.panel.options.reroute && size >= 4;
        for &i in group {
            for &l in group {
                let (u, v) = (i as usize, l as usize);
                if v == u || self.dropped(u) || self.dropped(v) {
                    continue;
                }
                let (p, q) = (kernel.part(i), kernel.part(l));
                let product = if reroute {
                    stayer_product(size, y[u] - mean, (y[v], y[v] - mean), square)
                } else {
                    0.0
                };
                for k in 0..TARGETS {
                    let c = p[k] + q[k];
                    let others = part[1][k] - p[k] * p[k] - q[k] * q[k]
                        + c * (part[0][k] - c)
                        + (kept - 2.0) * p[k] * q[k];
                    let corrected = c * c + 4.0 / ((t - 1.0) * (t - 2.0)) * others;
                    out[3][k] += corrected * product - c * c * single[0][u] * single[0][v];
                }
            }
        }
        out
    }
}

/// Sums for the covariance of the leading score b = mode'y with the remainder.
///
/// A unit with the vector g = (weight, 2 load) and the error variance s adds s g g'. The sum of
/// the variances of the two match means is all that is known of a two-match worker; s g g' of
/// either match is at most that sum times N, the upper bound of the two matrices g g' with the
/// least trace. The two coordinates are measured in units of their standard deviations.
struct LeadingSums<'a> {
    panel: &'a SplitPanel,
    input: PanelOutcome<'a>,
    products: &'a Products,
}

#[derive(Clone, Copy, Debug, Default)]
struct LeadingSum {
    estimate: [f64; 2],
    /// What N adds to the 22 entry over the rule of the larger load.
    excess: f64,
    bound: [f64; 3],
    /// The part of the stayers as blocks in entries 11, 12 and 22.
    stayers: [f64; 3],
}

type Vector = [f64; 2];

impl LeadingSums<'_> {
    fn run(&self) -> Result<[LeadingSum; TARGETS]> {
        let Some(leading) = self.input.leading else {
            return Err(BackendError::invalid(
                "split_panel",
                "the covariance of the leading scores needs the directions",
            ));
        };
        let panel = self.panel;
        let contrasts = panel.network.contrasts;
        let edges = panel.network.edges();
        let stayers = panel.stayers.len();
        let metric = self.input.metric(self.products);
        let out = core::array::from_fn(|t| {
            let metric = metric[t];
            let mut total = LeadingSum::default();
            let mut take = |x: LeadingSum| {
                for k in 0..2 {
                    total.estimate[k] += x.estimate[k];
                }
                total.excess += x.excess;
                for k in 0..3 {
                    total.bound[k] += x.bound[k];
                    total.stayers[k] += x.stayers[k];
                }
            };
            for e in 0..contrasts {
                take(self.contrast(&leading, t, metric, e));
            }
            for e in contrasts..edges {
                take(self.unit(&leading, t, e));
            }
            for k in 0..stayers {
                take(match self.input.blocks {
                    None => self.stayer(&leading, t, metric, k),
                    Some(blocks) => self.block(&leading, t, k, &blocks),
                });
            }
            total
        });
        Ok(out)
    }

    /// (weight, 2 load) of a unit, its deviations within the unit, and its bound if flagged.
    fn vectors(
        &self,
        leading: &Leading<'_>,
        t: usize,
        u: usize,
    ) -> (Vector, Vector, Option<Vector>) {
        let g = [leading.weight[t][u], 2.0 * self.input.load[t][u]];
        match (self.input.controls, leading.within, leading.bound) {
            (Some(c), Some(within), Some(bound)) => (
                g,
                [within[t][u], 2.0 * c.within[t][u]],
                c.flagged[u].then(|| [bound[t][u], 2.0 * c.bound[t][u]]),
            ),
            _ => (g, [0.0; 2], None),
        }
    }

    fn unit(&self, leading: &Leading<'_>, t: usize, e: usize) -> LeadingSum {
        let u = self.panel.network.edge_units[e][0] as usize;
        let root = self.panel.mass[u].sqrt();
        let (r1, r2) = (self.products.residual[0][e], self.products.residual[1][e]);
        let alone = root * self.products.alone[e];
        let split = if self.panel.supports().one(e) {
            residuals(alone, alone)
        } else {
            residuals(root * r1, root * r2)
        };
        self.record(leading, t, u, split, alone)
    }

    /// One unit with the product and the sum of the scaled residuals of its two predictions, and
    /// the residual of the bound. The estimate is bilinear in the two residuals: for a unit
    /// with residuals r1 and r2 the outer product of g r1 + w and g r2 + w.
    fn record(
        &self,
        leading: &Leading<'_>,
        t: usize,
        u: usize,
        (product, sum): (f64, f64),
        alone: f64,
    ) -> LeadingSum {
        let (g, w, flagged) = self.vectors(leading, t, u);
        let z = match flagged {
            Some(f) => f,
            None => [g[0] * alone + w[0], g[1] * alone + w[1]],
        };
        let estimate = match flagged {
            Some(f) => [f[0] * f[0], f[0] * f[1]],
            None => [
                g[0] * g[0] * product + g[0] * w[0] * sum + w[0] * w[0],
                g[0] * g[1] * product + 0.5 * (g[0] * w[1] + g[1] * w[0]) * sum + w[0] * w[1],
            ],
        };
        LeadingSum {
            estimate,
            excess: 0.0,
            bound: [z[0] * z[0], z[0] * z[1], z[1] * z[1]],
            stayers: [0.0; 3],
        }
    }

    /// A stayer as one block: the outer product of the changes of the score and of the remainder
    /// at its centre, in both matrices. The Efron-Stein inequality holds for every combination
    /// of the two. Entry 22 of the estimate is in `TargetVariance::stayers` of the remainder.
    fn block(
        &self,
        leading: &Leading<'_>,
        t: usize,
        k: usize,
        blocks: &StayerBlocks<'_>,
    ) -> LeadingSum {
        let group = self.panel.stayer(k);
        let score: f64 = group
            .iter()
            .map(|&u| leading.weight[t][u as usize] * blocks.deviation[u as usize])
            .sum();
        let remainder = stayer_change(&self.input, &WORKER, blocks, (k, group))[t];
        let outer = [score * score, score * remainder, remainder * remainder];
        LeadingSum {
            estimate: [outer[0], outer[1]],
            excess: 0.0,
            bound: outer,
            stayers: outer,
        }
    }

    /// Two units of which only the sum of the variances of their means is known. `g` and `loads`
    /// are the vectors without and with the adjusted loads, in means; `first` and `square` the
    /// estimates of that sum from two residuals and from one.
    fn pair(
        metric: f64,
        g: [Vector; 2],
        loads: [f64; 2],
        (first, square): (f64, f64),
    ) -> LeadingSum {
        let upper = |second: [f64; 2]| {
            let [a, b] = [0, 1].map(|x| {
                let (p, q) = (g[x][0], metric * second[x]);
                [p * p, p * q, q * q]
            });
            let n = least_upper(a, b);
            [n[0], n[1] / metric, n[2] / (metric * metric)]
        };
        let n = upper(loads);
        let m = upper([g[0][1], g[1][1]]);
        LeadingSum {
            estimate: [n[0] * first, n[1] * first],
            excess: (n[2] - (loads[0] * loads[0]).max(loads[1] * loads[1])) * first,
            bound: m.map(|x| x * square),
            stayers: [0.0; 3],
        }
    }

    /// Two-match worker. With two contrast predictions its estimate is in `two_match`, where the
    /// corrections of the two branches are, and so is that of any whose matches enter one by one.
    fn contrast(&self, leading: &Leading<'_>, t: usize, metric: f64, e: usize) -> LeadingSum {
        let panel = self.panel;
        let own = panel.network.edge_units[e].map(|u| u as usize);
        let root = own.map(|u| panel.mass[u].sqrt());
        let (r1, r2) = (self.products.residual[0][e], self.products.residual[1][e]);
        let parts = own.map(|u| self.vectors(leading, t, u));
        let one = panel.supports().one(e);
        let alone = self.products.alone[e];
        let (flagged, squares) = (parts[0].2.is_some(), panel.options.two_match_squares);
        if flagged || ((one || squares) && LEADING_LEVEL[t]) {
            // The two matches are single units, each with its own squared residual.
            let [a, b] = [(0, 1.0), (1, -1.0)].map(|(x, sign)| {
                let r = sign * root[x] * alone;
                self.record(leading, t, own[x], residuals(r, r), r)
            });
            return LeadingSum {
                estimate: if squares && !flagged {
                    [0.0; 2]
                } else {
                    [0, 1].map(|k| a.estimate[k] + b.estimate[k])
                },
                excess: 0.0,
                bound: [0, 1, 2].map(|k| a.bound[k] + b.bound[k]),
                stayers: [0.0; 3],
            };
        }
        let g = [0, 1].map(|x| parts[x].0.map(|v| root[x] * v));
        let square = alone * alone;
        let first = if one { square } else { 0.0 };
        let mut out = Self::pair(metric, g, [g[0][1], g[1][1]], (first, square));
        // With within-match deviations the bound is the sum of the two matches' complete outer
        // products, positive semidefinite by construction.
        if LEADING_LEVEL[t] || parts.iter().any(|x| x.1 != [0.0; 2]) {
            out.bound = unit_bound(&g, square);
        }
        // Deviations within the matches: the contrast residual has the error of either mean.
        for (x, sign) in [(0, 1.0), (1, -1.0)] {
            let w = parts[x].1;
            let mean = if one { alone } else { 0.5 * (r1 + r2) };
            let residual = [sign * mean, sign * alone];
            for (k, (i, j)) in [(0, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                let term = |r: f64| (g[x][i] * w[j] + g[x][j] * w[i]) * r + w[i] * w[j];
                if k < 2 {
                    out.estimate[k] += term(residual[0]);
                }
                out.bound[k] += term(residual[1]);
            }
        }
        out
    }

    fn stayer(&self, leading: &Leading<'_>, t: usize, metric: f64, k: usize) -> LeadingSum {
        let panel = self.panel;
        let group = panel.stayer(k);
        let y = self.input.outcome;
        if let [p, q] = *group {
            let difference = y[p as usize] - y[q as usize];
            let parts = [p, q].map(|u| self.vectors(leading, t, u as usize));
            if parts[0].2.is_none() {
                let n = self.input.records;
                let w = leading.mode[t][p as usize];
                let b = if LEVEL[t] {
                    1.0 / (2.0 * n) - 1.0 / (n * n)
                } else {
                    0.0
                };
                let ratio = self.input.ratio[t];
                let ratio = 0.5 * (ratio[p as usize] + ratio[q as usize]);
                let c = b - leading.value[t] * w * w + 0.5 * ratio;
                let shift = c * difference;
                let g = parts.map(|x| x.0);
                let tau = difference * difference;
                if panel.options.two_match_squares && LEADING_LEVEL[t] {
                    // Each record with its own changes; `Evaluation::stayer` has the 22 entry.
                    let change = record_changes(&self.input, &WORKER, [p, q], difference);
                    let change = change.map(|x| x[t]);
                    let score = [g[0][0] * difference, -g[1][0] * difference];
                    return LeadingSum {
                        estimate: [
                            score[0] * score[0] + score[1] * score[1],
                            score[0] * change[0] + score[1] * change[1],
                        ],
                        excess: 0.0,
                        bound: unit_bound(&g, tau),
                        stayers: [0.0; 3],
                    };
                }
                let mut out = Self::pair(metric, g, [g[0][1] + shift, g[1][1] - shift], (tau, tau));
                if LEADING_LEVEL[t] {
                    out.bound = unit_bound(&g, tau);
                }
                return out;
            }
        }
        let mut out = LeadingSum::default();
        let (mean, square) = stayer_moments(group, y);
        for &u in group {
            let (d, q) = stayer_record(group.len(), y[u as usize] - mean, square);
            let alone = self.input.left_out[u as usize];
            let x = self.record(leading, t, u as usize, (q, 2.0 * d), alone);
            for k in 0..2 {
                out.estimate[k] += x.estimate[k];
            }
            for k in 0..3 {
                out.bound[k] += x.bound[k];
            }
        }
        out
    }
}

/// Product and sum of two residuals, which `LeadingSums::record` takes.
fn residuals(r1: f64, r2: f64) -> (f64, f64) {
    (r1 * r2, r1 + r2)
}

/// The two units one by one, each with the same squared residual of its mean.
fn unit_bound(g: &[Vector; 2], square: f64) -> [f64; 3] {
    [(0, 0), (0, 1), (1, 1)].map(|(i, j)| square * (g[0][i] * g[0][j] + g[1][i] * g[1][j]))
}

/// (A + B + |A - B|) / 2 for symmetric 2 x 2 matrices given by their entries 11, 12 and 22.
fn least_upper(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    let d = [0, 1, 2].map(|k| a[k] - b[k]);
    let (determinant, trace) = (d[0] * d[2] - d[1] * d[1], d[0] + d[2]);
    let spread = (trace * trace - 4.0 * determinant).max(0.0).sqrt();
    let size = if determinant >= 0.0 || spread == 0.0 {
        d.map(|x| x * trace.signum())
    } else {
        [
            (d[0] * d[0] + d[1] * d[1] - determinant) / spread,
            d[1] * trace / spread,
            (d[1] * d[1] + d[2] * d[2] - determinant) / spread,
        ]
    };
    [0, 1, 2].map(|k| 0.5 * (a[k] + b[k] + size[k]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A position k of side s is packed as 2k + s in 32 bits: 2^31 positions on a side fit, one
    /// more would alias the first and is refused with the error of too many listed pairs.
    #[test]
    fn support_positions_that_would_alias_are_refused() {
        assert!(support_positions([1 << 31, 1 << 31]).is_ok());
        for lengths in [[(1 << 31) + 1, 0], [0, (1 << 31) + 1]] {
            let error = support_positions(lengths).unwrap_err();
            assert_eq!(error.code, ErrorCode::ResourceLimit);
        }
        assert_eq!(((((1_u64 << 31) - 1) << 1) | 1) as u32, u32::MAX);
    }

    /// The outside review's example for the squares of two matches: loads g = 1 + V and h = -1 + U and the
    /// contrast U - V, with the errors U and V of two points at 0 and 1 less their probabilities p and 1 - p. The mean
    /// of what is kept is to be at least E(4 g^2) Var U + E(4 h^2) Var V, all but the product of the worker's
    /// own two variances. The larger square alone falls short; the rule does not.
    #[test]
    fn the_larger_square_is_enough_only_for_loads_of_one_sign() {
        let mut lowest = [f64::INFINITY; 2];
        for p in [0.05, 0.1, 0.2, 0.25, 0.3] {
            let variance = p * (1.0 - p);
            let need = 4.0 * (2.0 * variance + 2.0 * variance * variance);
            let (mut kept, mut larger) = (0.0, 0.0);
            for (i, j) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let (u, v) = (f64::from(i) - p, f64::from(j) - (1.0 - p));
                let weight =
                    (if i == 1 { p } else { 1.0 - p }) * (if j == 1 { 1.0 - p } else { p });
                let changes = [2.0 * (1.0 + v) * (u - v), -2.0 * (-1.0 + u) * (u - v)];
                kept += weight * kept_squares(changes);
                larger += weight * changes[0].powi(2).max(changes[1].powi(2));
            }
            lowest = [lowest[0].min(kept / need), lowest[1].min(larger / need)];
        }
        assert!(lowest[0] > 1.05 && lowest[1] < 0.85, "{lowest:?}");
        // One sign, and the changes of opposite sign.
        assert_eq!(kept_squares([3.0, -2.0]), 9.0);
        assert_eq!(kept_squares([3.0, 2.0]), 13.0);
    }

    struct Rng(u64);

    impl Rng {
        fn uniform(&mut self) -> f64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
        }
        /// Skewed errors with mean zero and variance one.
        fn error(&mut self) -> f64 {
            -self.uniform().max(1e-300).ln() - 1.0
        }
    }

    /// Workers with two or three matches at eight firms.
    fn panel() -> (Vec<u32>, Vec<u32>, Vec<f64>) {
        let mut rng = Rng(11);
        let (mut worker, mut firm, mut mass) = (Vec::new(), Vec::new(), Vec::new());
        for w in 0..36_u32 {
            let first = (rng.uniform() * 8.0) as u32;
            for k in 0..2 + w % 2 {
                worker.push(w);
                firm.push((first + k * (1 + w % 3)) % 8);
                mass.push(1.0 + f64::from((w + k) % 3));
            }
        }
        (worker, firm, mass)
    }

    /// Workers with two to four matches at `firms` firms.
    fn wide(workers: u32, firms: u32) -> (Vec<u32>, Vec<u32>, Vec<f64>) {
        let mut rng = Rng(23);
        let (mut worker, mut firm, mut mass) = (Vec::new(), Vec::new(), Vec::new());
        for w in 0..workers {
            let mut own: Vec<u32> = Vec::new();
            while own.len() < 2 + (w % 5 / 2) as usize {
                let f = (rng.uniform() * f64::from(firms)) as u32;
                if !own.contains(&f) {
                    own.push(f);
                }
            }
            for (k, f) in own.into_iter().enumerate() {
                worker.push(w);
                firm.push(f);
                mass.push(1.0 + f64::from((w + k as u32) % 3));
            }
        }
        (worker, firm, mass)
    }

    /// The pairs as one flat list of units, as the panel kept them before the positions came
    /// from the blocks, with the first slot of every support block and of every exceptional
    /// pair. Written from the network, the predictions and the frame alone.
    fn flat(panel: &SplitPanel) -> (Vec<(u32, u32)>, [Vec<usize>; 2], Vec<usize>) {
        let (network, paths) = (&panel.network, &panel.paths);
        let units = |e: usize| network.edge_units[e].into_iter().filter(|&u| u != NONE);
        let mut list: Vec<(u32, u32)> = (0..panel.movers as u32).map(|u| (u, u)).collect();
        list.extend(
            network.edge_units[..network.contrasts]
                .iter()
                .map(|x| (x[0], x[1])),
        );
        let push = |list: &mut Vec<(u32, u32)>, e: usize, l: usize| {
            let at = list.len();
            for u in units(e) {
                for v in units(l) {
                    list.push((u, v));
                }
            }
            at
        };
        let mut support = [Vec::new(), Vec::new()];
        for e in 0..network.edges() {
            for s in 0..2 {
                for k in paths.offsets[s][e]..paths.offsets[s][e + 1] {
                    support[s].push(push(&mut list, e, paths.edges[s][k] as usize));
                }
            }
        }
        let frame = panel
            .frame
            .iter()
            .map(|pair| {
                let (i, l) = (pair.i as usize, pair.l as usize);
                let first = paths.offsets[0][i]..paths.offsets[0][i + 1];
                match first.clone().find(|&k| paths.edges[0][k] == pair.l) {
                    Some(k) => support[0][k],
                    None => push(&mut list, i, l),
                }
            })
            .collect();
        (list, support, frame)
    }

    #[test]
    fn the_listed_pairs_are_those_of_the_flat_list() {
        // Few pairs in one stretch, and several stretches of every part with all or with a
        // sample of the exceptional pairs.
        const ALL: usize = 2_000_000;
        let cases = [(panel(), 36, 8), (wide(6_000, 300), 6_000, 300)];
        let mut exceptional = Vec::new();
        for (budget, (worker, firm, mass), workers, firms) in cases
            .iter()
            .flat_map(|(x, workers, firms)| [ALL, 500].map(|pairs| (pairs, x, *workers, *firms)))
        {
            let units = PanelUnits {
                outcome: &[],
                worker,
                firm,
                mass,
                movers: worker.len(),
                workers,
                firms,
            };
            let options = PanelOptions {
                pairs: budget,
                ..PanelOptions::default()
            };
            let panel = SplitPanel::plan(units, options).unwrap();
            let (list, support, frame) = flat(&panel);
            let (listing, layout) = (panel.listing(), &panel.layout);
            assert_eq!(panel.listed_pairs(), list.len());

            let mut walked = Vec::new();
            for (run, first) in layout.runs.iter().enumerate() {
                assert_eq!(first.slot, walked.len());
                listing.walk(run, |u, v| walked.push((u, v)));
            }
            assert_eq!(walked, list);
            let mut entries = vec![(NONE, NONE); list.len()];
            listing.for_each(&mut entries, |entry, u, v| *entry = (u, v));
            assert_eq!(entries, list);
            let pieces = listing.pieces(&mut entries);
            assert_eq!(pieces.len(), layout.runs.len());
            assert_eq!(pieces.iter().map(|x| x.len()).sum::<usize>(), list.len());

            // The positions that the evaluation asks for.
            let at = |pair: Listed| {
                assert_eq!(list[pair.slot], (pair.u, pair.v));
                pair.slot
            };
            for u in 0..panel.movers {
                assert_eq!(at(Listing::diagonal(u)), u);
            }
            for e in 0..panel.network.contrasts {
                assert_eq!(at(listing.within(e)), panel.movers + e);
            }
            let block = |first: u32, e: usize, l: usize| {
                let mut slot = first as usize;
                for a in 0..listing.units(e).len() {
                    for b in 0..listing.units(l).len() {
                        let pair = listing.block(first, (e, a), (l, b));
                        assert_eq!((pair.u, pair.v), (listing.units(e)[a], listing.units(l)[b]));
                        assert_eq!(at(pair), slot);
                        slot += 1;
                    }
                }
            };
            for e in 0..panel.network.edges() {
                for s in 0..2 {
                    for k in panel.paths.offsets[s][e]..panel.paths.offsets[s][e + 1] {
                        assert_eq!(layout.support_slot[s][k] as usize, support[s][k]);
                        block(
                            layout.support_slot[s][k],
                            e,
                            panel.paths.edges[s][k] as usize,
                        );
                    }
                }
            }
            let own = layout.runs.iter().find(|run| run.part == Part::Frame);
            let mut unlisted = 0;
            for (k, pair) in panel.frame.iter().enumerate() {
                assert_eq!(layout.frame_slot[k] as usize, frame[k]);
                block(layout.frame_slot[k], pair.i as usize, pair.l as usize);
                unlisted += usize::from(own.is_some_and(|run| frame[k] >= run.slot));
            }
            // Exceptional pairs with entries of their own and with those of a support.
            assert!(unlisted > 0 && unlisted < panel.frame.len());
            exceptional.push(panel.frame.len());
            if worker.len() > 4 * RUN && budget == ALL {
                for part in [Part::Diagonal, Part::Within, Part::Support, Part::Frame] {
                    let stretches = layout.runs.iter().filter(|run| run.part == part).count();
                    assert!(stretches > 1, "{part:?}");
                }
            }
        }
        // The small budget leaves a sample of the exceptional pairs.
        assert!(exceptional[1] < exceptional[0] && exceptional[3] < exceptional[2] / 10);
    }

    /// Projections in batches of any width: every block of a half is added once, the incomplete
    /// block at the end of a batch waits for the next one, and the last blocks of the two halves
    /// are added with the batches that complete them. The entries are the sums over the probes
    /// of each half, and the same bits whatever the widths.
    #[test]
    fn entries_do_not_depend_on_the_batch_widths() {
        let (worker, firm, mass) = panel();
        let units = PanelUnits {
            outcome: &[],
            worker: &worker,
            firm: &firm,
            mass: &mass,
            movers: worker.len(),
            workers: 36,
            firms: 8,
        };
        // Halves of 22 and 23 probes, neither a multiple of the block.
        let probes = 45;
        let mut rng = Rng(5);
        let values: Vec<[Vec<f64>; 3]> = (0..probes)
            .map(|_| core::array::from_fn(|_| (0..worker.len()).map(|_| rng.error()).collect()))
            .collect();
        let record = |widths: &[usize]| {
            let mut panel = SplitPanel::plan(units, PanelOptions::default()).unwrap();
            let (mut first, mut k) = (0, 0);
            while first < probes {
                let width = widths[k % widths.len()].min(probes - first);
                let values = &values;
                let side = move |s: usize| move |c: usize, u: usize| values[first + c][s][u];
                panel
                    .record_leverage((first, width, probes), side(0))
                    .unwrap();
                panel
                    .record_target((first, width, probes), side(1), side(2))
                    .unwrap();
                (first, k) = (first + width, k + 1);
            }
            assert!(panel.carry.iter().all(Carry::is_empty));
            panel
        };
        let bits = |panel: &SplitPanel| -> Vec<u64> {
            (0..panel.layout.listed)
                .flat_map(|slot| {
                    let (p, b) = panel.raw(slot);
                    p.into_iter().chain(b.into_iter().flatten())
                })
                .map(f64::to_bits)
                .collect()
        };
        let whole = record(&[probes]);
        let listing = whole.listing();
        let mut pairs = Vec::new();
        for run in 0..listing.layout.runs.len() {
            listing.walk(run, |u, v| pairs.push((u as usize, v as usize)));
        }
        for (slot, &(u, v)) in pairs.iter().enumerate() {
            let (p, b) = whole.raw(slot);
            let got = [p, b[0], b[1], b[2]];
            for (h, half) in [0..probes / 2, probes / 2..probes].into_iter().enumerate() {
                let mean = |f: &dyn Fn(&[Vec<f64>; 3]) -> f64| -> [f64; 2] {
                    let n = half.len() as f64;
                    half.clone().fold([0.0; 2], |[sum, size], k| {
                        let x = f(&values[k]);
                        [sum + x / n, size + x.abs() / n]
                    })
                };
                let want = [
                    mean(&|x| x[0][u] * x[0][v]),
                    mean(&|x| x[1][u] * x[1][v]),
                    mean(&|x| x[2][u] * x[2][v]),
                    mean(&|x| 0.5 * (x[1][u] * x[2][v] + x[2][u] * x[1][v])),
                ];
                for (t, [want, size]) in want.into_iter().enumerate() {
                    let error = (got[t][h] - want).abs();
                    assert!(error <= 1e-5 * size, "pair {u} {v} entry {t} half {h}");
                }
            }
        }
        let reference = bits(&whole);
        for widths in [
            &[1][..],
            &[3],
            &[8],
            &[13],
            &[21, 2],
            &[5, 17, 1],
            &[22, 23],
        ] {
            assert!(bits(&record(widths)) == reference, "widths {widths:?}");
        }
        // A batch that does not follow the last one is refused.
        let mut panel = SplitPanel::plan(units, PanelOptions::default()).unwrap();
        panel.record_leverage((0, 5, probes), |_, _| 1.0).unwrap();
        for first in [0, 8] {
            let error = panel.record_leverage((first, 3, probes), |_, _| 1.0);
            assert_eq!(error.unwrap_err().code, ErrorCode::InternalInvariantFailed);
        }
    }

    #[test]
    fn entries_that_cannot_be_allocated_are_an_error() {
        // Too many pairs for 32-bit slots: refused without a request for memory.
        let error = entries::<Target>(u32::MAX as usize).unwrap_err();
        assert_eq!(error.code, ErrorCode::ResourceLimit);
        // More memory than an address space holds.
        #[derive(Clone, Debug)]
        struct Large(#[allow(dead_code)] [u64; 1 << 17]);
        impl Default for Large {
            fn default() -> Self {
                Self([0; 1 << 17])
            }
        }
        let error = entries::<Large>(u32::MAX as usize - 1).unwrap_err();
        assert_eq!(error.code, ErrorCode::AllocationFailed);
        assert_eq!(entries::<Leverage>(3).unwrap(), vec![[0.0_f32; 2]; 3]);
    }

    #[test]
    fn rerouted_products_are_unbiased_for_pairs_that_use_each_other() {
        let (worker, firm, mass) = panel();
        let units = PanelUnits {
            outcome: &[],
            worker: &worker,
            firm: &firm,
            mass: &mass,
            movers: worker.len(),
            workers: 36,
            firms: 8,
        };
        let panel = SplitPanel::plan(units, PanelOptions::default()).unwrap();
        let sup = panel.supports();
        let edges = panel.network.edges();
        let pairs: Vec<(usize, usize)> = (0..edges)
            .flat_map(|e| (e + 1..edges).map(move |l| (e, l)))
            .filter(|&(e, l)| sup.has(0, e, l) && sup.has(0, l, e))
            .take(40)
            .collect();
        assert!(pairs.len() > 10);
        let n = worker.len();
        // Scaled outcomes with means from worker and firm effects and unequal error variances.
        let mut rng = Rng(5);
        let effect: Vec<f64> = (0..44).map(|_| rng.uniform()).collect();
        let mean: Vec<f64> = (0..n)
            .map(|u| effect[worker[u] as usize] + effect[36 + firm[u] as usize])
            .collect();
        let scale: Vec<f64> = (0..n).map(|_| 0.3 + rng.uniform()).collect();
        // Coefficients in proportion to the inverse masses make the bound for a two-match
        // worker exact.
        let zero = vec![0.0; n];
        let draws = 60_000;
        let mut sums = vec![(0.0, 0.0); pairs.len()];
        for _ in 0..draws {
            let y: Vec<f64> = (0..n)
                .map(|u| mass[u].sqrt() * (mean[u] + scale[u] * rng.error()))
                .collect();
            let products = panel.products_of(&y);
            let evaluation = Evaluation {
                panel: &panel,
                input: PanelOutcome {
                    outcome: &y,
                    load: [&zero; TARGETS],
                    ratio: [&zero; TARGETS],
                    left_out: &zero,
                    maker_inverse: &zero,
                    records: n as f64,
                    controls: None,
                    blocks: None,
                    leading: None,
                },
                products: &products,
                ratio: Vec::new(),
                overlap: Overlap::Compute,
                scratch: Mutex::default(),
                searches: Arc::new(Searches::new(0, Arc::new(Steps::new([u64::MAX, 0], 0, 0)))),
                level: LEVEL,
                metric: [1.0; TARGETS],
                weights: None,
                worker: WORKER,
                noise: true,
            };
            let graph = &panel.network.graph;
            let mut scratch = Scratch::new(graph.n_firms(), graph.n_edges());
            for (&(e, l), sum) in pairs.iter().zip(&mut sums) {
                let mut coefficient = [[[0.0; TARGETS]; 2]; 2];
                for (a, &u) in evaluation.units(e).iter().enumerate() {
                    for (b, &v) in evaluation.units(l).iter().enumerate() {
                        coefficient[a][b] = [1.0 / (mass[u as usize] * mass[v as usize]); TARGETS];
                    }
                }
                let rerouted = evaluation.reroute(&mut scratch, e, l).unwrap();
                assert!(rerouted.iter().any(Option::is_some));
                let value =
                    evaluation.rerouted_sum(&rerouted, (e, l), (&coefficient, &coefficient))[0];
                sum.0 += value;
                sum.1 += value * value;
            }
        }
        for (&(e, l), sum) in pairs.iter().zip(&sums) {
            // The scaled errors have variance mass scale^2.
            let variance = |e: usize| -> f64 {
                panel.network.edge_units[e]
                    .iter()
                    .filter(|&&u| u != NONE)
                    .map(|&u| scale[u as usize].powi(2))
                    .sum()
            };
            let n = f64::from(draws);
            let mean = sum.0 / n;
            let error = ((sum.1 / n - mean * mean) / n).sqrt();
            assert!(
                (mean - variance(e) * variance(l)).abs() < 4.5 * error,
                "edges {e} and {l}: {mean} against {}",
                variance(e) * variance(l)
            );
        }
    }

    /// The residual and the product of a stayer's record are the means of e_1 and of e_1 e_2
    /// over every split of the other records into two groups of ceil(m/2) and floor(m/2).
    #[test]
    fn stayer_residuals_are_their_means_over_the_balanced_splits() {
        let mut rng = Rng(17);
        for size in 3..=7_usize {
            let y: Vec<f64> = (0..size).map(|_| 3.0 + rng.error()).collect();
            let group: Vec<u32> = (0..size as u32).collect();
            let (mean, square) = stayer_moments(&group, &y);
            for k in 0..size {
                let others: Vec<usize> = (0..size).filter(|&j| j != k).collect();
                let m = others.len();
                let (mut residual, mut product, mut splits) = ([0.0; 2], 0.0, 0.0);
                for subset in 0_u32..1 << m {
                    if subset.count_ones() as usize != m.div_ceil(2) {
                        continue;
                    }
                    let (mut sum, mut count) = ([0.0; 2], [0.0; 2]);
                    for (position, &j) in others.iter().enumerate() {
                        let g = usize::from(subset & (1 << position) == 0);
                        sum[g] += y[j];
                        count[g] += 1.0;
                    }
                    let [e1, e2] = [0, 1].map(|g| y[k] - sum[g] / count[g]);
                    residual = [residual[0] + e1, residual[1] + e2];
                    product += e1 * e2;
                    splits += 1.0;
                }
                let (d, q) = stayer_record(size, y[k] - mean, square);
                for r in residual {
                    assert!((d - r / splits).abs() < 1e-12, "{size} {k}");
                }
                assert!((q - product / splits).abs() < 1e-12, "{size} {k}");
            }
        }
    }

    /// q of a record is unbiased for its error variance, and the product of a pair for the
    /// product of the two variances, with skewed errors of unequal variances around a common
    /// mean.
    #[test]
    fn stayer_products_are_unbiased() {
        let scale = [0.4, 1.0, 0.7, 1.3, 0.5, 0.9, 1.1];
        let mut rng = Rng(3);
        let within = |sum: f64, square: f64, n: f64, want: f64, what: &str| {
            let mean = sum / n;
            let error = ((square / n - mean * mean) / n).sqrt();
            assert!((mean - want).abs() < 4.5 * error, "{what}: {mean} {want}");
        };
        for size in 3..=7 {
            let group: Vec<u32> = (0..size as u32).collect();
            let pairs = [(0, 1), (2, 0), (1, 3), (size - 1, 2)];
            let draws = 200_000;
            let mut records = vec![(0.0, 0.0); size];
            let mut products = vec![(0.0, 0.0); pairs.len()];
            for _ in 0..draws {
                let y: Vec<f64> = (0..size).map(|k| 2.0 + scale[k] * rng.error()).collect();
                let (mean, square) = stayer_moments(&group, &y);
                for (k, sum) in records.iter_mut().enumerate() {
                    let (_, q) = stayer_record(size, y[k] - mean, square);
                    *sum = (sum.0 + q, sum.1 + q * q);
                }
                if size < 4 {
                    continue;
                }
                for (&(i, l), sum) in pairs.iter().zip(&mut products) {
                    if i == l {
                        continue;
                    }
                    let value = stayer_product(size, y[i] - mean, (y[l], y[l] - mean), square);
                    *sum = (sum.0 + value, sum.1 + value * value);
                }
            }
            let n = f64::from(draws);
            for (k, sum) in records.iter().enumerate() {
                within(sum.0, sum.1, n, scale[k].powi(2), &format!("{size} {k}"));
            }
            for (&(i, l), sum) in pairs.iter().zip(&products) {
                if size >= 4 && i != l {
                    let want = (scale[i] * scale[l]).powi(2);
                    within(sum.0, sum.1, n, want, &format!("{size} {i} {l}"));
                }
            }
        }
    }

    /// Which square a contrast with one prediction takes, the contrast or the leave-out
    /// residual, does not depend on the contrast's own outcome.
    #[test]
    fn the_square_of_a_contrast_with_one_prediction_is_chosen_without_its_outcome() {
        // Two-match workers at eight firms, and firms 8 to 19 each joined to two of them by one
        // worker on either side: these workers' contrasts have one prediction, through the other,
        // and the predictions of contrasts between the two firms can run through them.
        let mut rng = Rng(37);
        let (mut worker, mut firm, mut mass) = (Vec::new(), Vec::new(), Vec::new());
        let mut add = |w: u32, a: u32, b: u32, f: f64| {
            for (k, x) in [a, b].into_iter().enumerate() {
                worker.push(w);
                firm.push(x);
                mass.push(f + k as f64);
            }
        };
        let mut w = 0;
        while w < 60 {
            let a = (rng.uniform() * 8.0) as u32;
            let b = (rng.uniform() * 8.0) as u32;
            if a != b {
                add(w, a, b, 1.0 + f64::from(w % 3));
                w += 1;
            }
        }
        for h in 0..12 {
            let (a, b) = (h % 8, (h + 1 + h / 8) % 8);
            add(w, a, 8 + h, 1.0);
            add(w + 1, 8 + h, b, 2.0);
            w += 2;
        }
        let units = PanelUnits {
            outcome: &[],
            worker: &worker,
            firm: &firm,
            mass: &mass,
            movers: worker.len(),
            workers: w as usize,
            firms: 20,
        };
        let panel = SplitPanel::plan(units, PanelOptions::default()).unwrap();
        let (network, sup) = (&panel.network, panel.supports());
        let (start, users) = panel.users.get_or_init(|| panel.users());
        // Contrasts with one prediction that the predictions of contrasts with two use.
        let used: Vec<usize> = (0..network.contrasts)
            .filter(|&e| sup.one(e))
            .filter(|&e| {
                users[start[e]..start[e + 1]]
                    .iter()
                    .any(|&(m, _)| (m as usize) < network.contrasts)
            })
            .collect();
        let ones = (0..network.contrasts).filter(|&e| sup.one(e)).count();
        assert!(
            used.len() >= 5,
            "{} of {ones} of {}",
            used.len(),
            network.contrasts
        );
        let n = worker.len();
        let mut rng = Rng(41);
        let effect: Vec<f64> = (0..w + 20).map(|_| rng.uniform()).collect();
        let base: Vec<f64> = (0..n)
            .map(|u| {
                let mean = effect[worker[u] as usize] + 0.2 * effect[(w + firm[u]) as usize];
                mass[u].sqrt() * (mean + 0.3 * rng.error())
            })
            .collect();
        let left_out: Vec<f64> = (0..n).map(|_| rng.error()).collect();
        let maker_inverse: Vec<f64> = (0..n).map(|_| 1.5 + 3.0 * rng.uniform()).collect();
        let zero = vec![0.0; n];
        let choice = |y: &[f64], e: usize| {
            let products = panel.products(&PanelOutcome {
                outcome: y,
                load: [&zero; TARGETS],
                ratio: [&zero; TARGETS],
                left_out: &left_out,
                maker_inverse: &maker_inverse,
                records: n as f64,
                controls: None,
                blocks: None,
                leading: None,
            });
            products.alone[e] == products.value[e]
        };
        let (mut contrast, mut residual) = (0, 0);
        for &e in &used {
            let own = network.edge_units[e];
            let want = choice(&base, e);
            (contrast, residual) = if want {
                (contrast + 1, residual)
            } else {
                (contrast, residual + 1)
            };
            for shift in [-40.0, -6.0, -1.0, 0.5, 3.0, 25.0] {
                let mut y = base.clone();
                y[own[0] as usize] += shift * mass[own[0] as usize].sqrt();
                y[own[1] as usize] -= 0.3 * shift * mass[own[1] as usize].sqrt();
                assert_eq!(choice(&y, e), want, "contrast {e}, shift {shift}");
            }
        }
        // Both squares are taken somewhere.
        assert!(contrast > 0 && residual > 0, "{contrast} {residual}");
    }

    #[test]
    fn the_least_upper_bound_dominates_both_matrices() {
        let mut rng = Rng(7);
        for _ in 0..1_000 {
            let [a, b] = [0, 1].map(|_| {
                let (p, q) = (rng.uniform() - 0.5, rng.uniform() - 0.5);
                [p * p, p * q, q * q]
            });
            let n = least_upper(a, b);
            for x in [a, b] {
                let d = [0, 1, 2].map(|k| n[k] - x[k]);
                assert!(d[0] > -1e-12 && d[2] > -1e-12 && d[0] * d[2] - d[1] * d[1] > -1e-12);
            }
            assert!(n[0] + n[2] <= a[0] + a[2] + b[0] + b[2] + 1e-12);
        }
    }
}
