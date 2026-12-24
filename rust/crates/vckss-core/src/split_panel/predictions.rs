// SPDX-License-Identifier: MIT

//! Two predictions of every edge value from disjoint sets of other edges.
//!
//! The first two paths are shortest paths found one after the other. Where the second search
//! fails although the network allows two disjoint paths, both come from the residual-flow
//! search instead. Further paths that avoid every edge used so far are added alternately to the
//! two sets, and each step of a path is widened by unused parallel edges. A prediction is the least-squares fit of the focal contrast on its set: the
//! unit electrical flow between the focal nodes. The sets depend on the network only.
//!
//! An edge that enters many sets makes many pairs of predictions dependent. The parallel edges
//! are therefore taken in cyclic order from the focal edge, and their number is capped.
//!
//! A path is never cut short: a prediction from a part of one would not have the mean of the focal
//! value. Where the network has long detours only, as on a ring of firms, the work grows with a high
//! power of their length, so the searches and fits count their steps and stop with an error
//! at a limit, which depends on the number of edges alone.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use rayon::prelude::*;

use crate::error::{BackendError, ErrorCode, Result};
use crate::split_inference::graph::{
    cut_pair_classes, witnesses_search, PathTelemetry, Scratch as FlowScratch,
};
use crate::split_inference::{MoverGraph, SplitPaths, WitnessStatus};

/// Edge visits spent on the surroundings of a node per focal edge that uses them.
const BALL_VISITS: usize = 64;
/// Edge visits of one search towards these surroundings before the general search takes over.
const SEARCH_VISITS: usize = 4_000;
/// A general search is cheap where one more level around the root takes fewer edge visits.
const LARGE_LEVEL: usize = 4 * SEARCH_VISITS;
/// Edges of a set beyond which its fit, with a matrix over its nodes, is refused.
const LONGEST: usize = 2_000;
/// Steps that a thread keeps before it adds them to the common count.
const SHARE: u64 = 1 << 22;

/// The refusal of a network whose plan takes too much work. The command reads the first words.
pub(super) fn too_much(what: &str) -> BackendError {
    BackendError::new(
        ErrorCode::ResourceLimit,
        "split_panel_plan",
        format!("planning the split-sample standard errors {what}"),
    )
}

/// Steps of the fit of a set of `edges` edges: the factor of a matrix over at most as many nodes.
pub(super) fn fit_steps(edges: usize) -> u64 {
    (edges as u64 + 1).saturating_pow(3) / 6
}

/// The most edges of a prediction that is made for a pair in place of one of the sets of an edge, given the
/// numbers of edges of the two. A pair whose detour is longer gets none and takes the rule for pairs without
/// one, which is valid as well. The limit follows from the design alone, and no path is cut to meet it.
pub(super) fn most_rerouted(options: &PredictionOptions, sets: [usize; 2]) -> usize {
    options.rerouted.max(sets[0]).max(sets[1])
}

/// The steps of the fits that an evaluation can ask for: at most one prediction for every edge in the sets of an
/// edge with two of them.
pub(super) fn rerouted_steps(options: &PredictionOptions, sets: [usize; 2]) -> u64 {
    let fit = fit_steps(most_rerouted(options, sets));
    fit.saturating_mul((sets[0] + sets[1]) as u64)
}

/// Edges visited and steps of the fits, over all threads.
#[derive(Debug)]
pub(super) struct Steps {
    limit: u64,
    spent: AtomicU64,
}

impl Steps {
    pub fn new([fixed, by_edge]: [u64; 2], edges: usize, spent: u64) -> Self {
        Self {
            limit: fixed.saturating_add(by_edge.saturating_mul(edges as u64)),
            spent: AtomicU64::new(spent),
        }
    }

    pub fn spent(&self) -> u64 {
        self.spent.load(Ordering::Relaxed)
    }

    /// Whether this fails anywhere depends on the total alone, not on the order of the threads.
    pub fn add(&self, steps: u64) -> Result<()> {
        let add = |x: u64| Some(x.saturating_add(steps));
        let (set, get) = (Ordering::Relaxed, Ordering::Relaxed);
        let before = self.spent.fetch_update(set, get, add).unwrap_or(u64::MAX);
        if before.saturating_add(steps) > self.limit {
            return Err(too_much(&format!(
                "takes more than {} steps on this network",
                self.limit
            )));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PredictionOptions {
    /// Disjoint paths per edge over both sets.
    pub paths: usize,
    /// Parallel edges added per step of a path.
    pub parallel: usize,
    /// A set is not enlarged beyond this many edges.
    pub cap: usize,
    /// A prediction made for a pair has at most this many edges, or as many as the larger set of its edge
    /// (`most_rerouted`). On simulated panels of up to 215,000 workers none had more than 17.
    pub rerouted: usize,
    /// Steps allowed, and those allowed besides for every edge of the network. A step takes about a
    /// nanosecond of one thread. Panels of the usual shape need 300 to 100,000 per edge, more
    /// on larger ones.
    pub steps: [u64; 2],
}

impl Default for PredictionOptions {
    fn default() -> Self {
        Self {
            paths: 6,
            parallel: 3,
            cap: 40,
            rerouted: 24,
            steps: [100_000_000_000, 500_000],
        }
    }
}

/// Edges grouped by their unordered pair of nodes.
struct Parallel {
    of: Vec<u32>,
    position: Vec<u32>,
    start: Vec<usize>,
    edges: Vec<u32>,
}

impl Parallel {
    fn new(graph: &MoverGraph) -> Self {
        let n = graph.n_edges();
        let mut keyed: Vec<(u64, u32)> = (0..n)
            .into_par_iter()
            .map(|e| {
                let (a, b) = (graph.tail()[e], graph.head()[e]);
                ((u64::from(a.min(b)) << 32) | u64::from(a.max(b)), e as u32)
            })
            .collect();
        keyed.par_sort_unstable();
        let mut of = vec![0_u32; n];
        let mut position = vec![0_u32; n];
        let mut start = Vec::new();
        for (k, &(key, e)) in keyed.iter().enumerate() {
            if k == 0 || keyed[k - 1].0 != key {
                start.push(k);
            }
            of[e as usize] = (start.len() - 1) as u32;
            position[e as usize] = k as u32;
        }
        start.push(n);
        Self {
            of,
            position,
            start,
            edges: keyed.into_iter().map(|x| x.1).collect(),
        }
    }

    /// Edges parallel to `e` (itself included) and the position of `e` among them.
    fn of(&self, e: u32) -> (&[u32], usize) {
        let g = self.of[e as usize] as usize;
        (
            &self.edges[self.start[g]..self.start[g + 1]],
            self.position[e as usize] as usize - self.start[g],
        )
    }
}

/// The nodes around a root, each with its link towards the root. Focal edges that share the
/// root share this work, so a search needs to walk only from the other end until it meets them.
/// The arrays are allocated with the first use.
#[derive(Default)]
struct Ball {
    epoch: u32,
    seen: Vec<u32>,
    link: Vec<(u32, u32)>,
    depth: Vec<u32>,
    levels: u32,
    /// Nodes of the last level, and the edge visits of adding the next one.
    level: Vec<u32>,
    cost: usize,
    /// Edge visits since they were last counted.
    steps: u64,
}

/// Result of a search towards the surroundings of a root.
#[derive(PartialEq)]
enum Near {
    Found,
    /// No path by this route.
    None,
    /// The limit on the edge visits was reached first.
    TooFar,
}

impl Ball {
    /// Complete levels around `root` within the number of edge visits.
    fn grow(&mut self, graph: &MoverGraph, root: u32, visits: usize) {
        if self.seen.is_empty() {
            let nodes = graph.n_firms();
            self.seen = vec![0; nodes];
            self.link = vec![(0, 0); nodes];
            self.depth = vec![0; nodes];
        }
        self.epoch += 1;
        self.levels = 0;
        self.seen[root as usize] = self.epoch;
        self.depth[root as usize] = 0;
        self.level.clear();
        self.level.push(root);
        self.cost = graph.neighbours(root as usize).len();
        let mut left = visits;
        while !self.level.is_empty() && self.cost <= left {
            left -= self.cost;
            self.extend(graph);
        }
    }

    /// Adds the next level.
    fn extend(&mut self, graph: &MoverGraph) {
        self.levels += 1;
        self.steps += self.cost as u64;
        let mut next = Vec::new();
        for &x in &self.level {
            for &(y, e) in graph.neighbours(x as usize) {
                if self.seen[y as usize] != self.epoch {
                    self.seen[y as usize] = self.epoch;
                    self.link[y as usize] = (x, e);
                    self.depth[y as usize] = self.levels;
                    next.push(y);
                }
            }
        }
        self.cost = next
            .iter()
            .map(|&x| graph.neighbours(x as usize).len())
            .sum();
        self.level = next;
    }

    /// In a large network the ball can be too small to be met, and many paths then need a long
    /// general search. One more level costs about as much as one such search, and the focal edges
    /// of the root that are left, `sharing`, all use it.
    fn worth_extending(&self, sharing: usize) -> bool {
        (LARGE_LEVEL..=SEARCH_VISITS * sharing).contains(&self.cost)
    }
}

pub(super) struct Scratch {
    ball: Ball,
    /// Focal edges that still share the ball, the current one included.
    sharing: usize,
    chain: Vec<u32>,
    /// Edges that may not be used for the current focal edge.
    banned: Vec<u32>,
    focal: u32,
    seen: [Vec<u32>; 2],
    link: [Vec<(u32, u32)>; 2],
    epoch: u32,
    frontier: [Vec<u32>; 2],
    next: Vec<u32>,
    local: Vec<u32>,
    matrix: Vec<f64>,
    potential: Vec<f64>,
    /// Edges visited and steps of the fits since they were last counted.
    steps: u64,
}

impl Scratch {
    pub(super) fn new(nodes: usize, edges: usize) -> Self {
        Self {
            ball: Ball::default(),
            sharing: 0,
            chain: Vec::new(),
            banned: vec![0; edges],
            focal: 0,
            seen: [vec![0; nodes], vec![0; nodes]],
            link: [vec![(0, 0); nodes], vec![(0, 0); nodes]],
            epoch: 0,
            frontier: [Vec::new(), Vec::new()],
            next: Vec::new(),
            local: vec![u32::MAX; nodes],
            matrix: Vec::new(),
            potential: Vec::new(),
            steps: 0,
        }
    }

    /// Adds the steps to the common count: once they are many, or `now`.
    fn count(&mut self, steps: &Steps, now: bool) -> Result<()> {
        if now || self.steps + self.ball.steps >= SHARE {
            steps.add(self.steps + self.ball.steps)?;
            (self.steps, self.ball.steps) = (0, 0);
        }
        Ok(())
    }

    fn ban(&mut self, e: u32) -> bool {
        let fresh = self.banned[e as usize] != self.focal;
        self.banned[e as usize] = self.focal;
        fresh
    }

    /// Weights of a prediction of edge `e` from at most `paths` disjoint paths that use neither
    /// edge `avoid` nor the edges `taken`, and the number of edges that the searches visited. None
    /// without such a path, or where the paths have more than `most` edges together: their fit is not
    /// begun.
    pub(super) fn reroute(
        &mut self,
        graph: &MoverGraph,
        (e, avoid): (u32, u32),
        taken: &[u32],
        (paths, most): (usize, usize),
    ) -> Result<(Option<Vec<(u32, f64)>>, u64)> {
        self.focal += 1;
        let before = self.steps;
        for &x in taken.iter().chain(&[e, avoid]) {
            self.ban(x);
        }
        let (tail, head) = (graph.tail()[e as usize], graph.head()[e as usize]);
        let (mut set, mut found) = (Vec::new(), Vec::new());
        for _ in 0..paths {
            if !self.shortest(graph, tail, head, e as usize, &mut found) {
                break;
            }
            for &x in &found {
                self.ban(x);
            }
            set.extend_from_slice(&found);
            if set.len() > most {
                break;
            }
        }
        let visits = self.steps - before;
        if set.is_empty() || set.len() > most {
            return Ok((None, visits));
        }
        let weights = self.fit(graph, e as usize, &set)?;
        Ok((Some(weights), visits))
    }

    /// The links from `node` to the root of the ball, with unused parallel edges in place of
    /// the stored ones in cyclic order from the focal edge. False if a link has none left.
    fn chain(&mut self, parallel: &Parallel, mut node: u32, root: u32) -> bool {
        self.chain.clear();
        while node != root {
            let (previous, edge) = self.ball.link[node as usize];
            let (peers, _) = parallel.of(edge);
            let Some(edge) = (0..peers.len().min(8))
                .map(|j| peers[(self.focal as usize + j) % peers.len()])
                .find(|&e| self.banned[e as usize] != self.focal)
            else {
                return false;
            };
            self.chain.push(edge);
            node = previous;
        }
        true
    }

    /// Shortest path from `s` to the root of the ball over edges that are not banned, unless the
    /// walk ends before it meets the surroundings of the root.
    fn towards(
        &mut self,
        graph: &MoverGraph,
        parallel: &Parallel,
        (s, root): (u32, u32),
        rotate: usize,
        path: &mut Vec<u32>,
    ) -> Near {
        self.epoch += 1;
        let epoch = self.epoch;
        self.seen[0][s as usize] = epoch;
        self.frontier[0].clear();
        self.frontier[0].push(s);
        let mut visits = 0;
        let mut depth = 1;
        loop {
            let frontier = core::mem::take(&mut self.frontier[0]);
            self.next.clear();
            // While nothing was met a level earlier, the remaining distance exceeds the levels
            // of the ball by that much, so the first meeting is on a shortest path.
            let enough = depth + self.ball.levels;
            let mut best: Option<(u32, u32)> = None;
            'level: for &x in &frontier {
                let near = graph.neighbours(x as usize);
                let d = near.len();
                self.steps += d as u64;
                let off = if d > 0 { rotate % d } else { 0 };
                for j in 0..d {
                    visits += 1;
                    let (y, e) = near[if j + off < d { j + off } else { j + off - d }];
                    if self.banned[e as usize] == self.focal || self.seen[0][y as usize] == epoch {
                        continue;
                    }
                    self.seen[0][y as usize] = epoch;
                    self.link[0][y as usize] = (x, e);
                    self.next.push(y);
                    if self.ball.seen[y as usize] == self.ball.epoch {
                        let total = depth + self.ball.depth[y as usize];
                        if best.is_none_or(|b| total < b.0) && self.chain(parallel, y, root) {
                            best = Some((total, y));
                        }
                    }
                    if best.is_some_and(|b| depth > 1 && b.0 <= enough) || visits > SEARCH_VISITS {
                        break 'level;
                    }
                }
            }
            if let Some((_, meet)) = best {
                self.frontier[0] = frontier;
                if !self.chain(parallel, meet, root) {
                    return Near::None;
                }
                path.clear();
                path.extend_from_slice(&self.chain);
                let mut node = meet;
                while node != s {
                    let (previous, edge) = self.link[0][node as usize];
                    if path.contains(&edge) {
                        return Near::None;
                    }
                    path.push(edge);
                    node = previous;
                }
                return Near::Found;
            }
            self.frontier[0] = core::mem::replace(&mut self.next, frontier);
            if visits > SEARCH_VISITS {
                return Near::TooFar;
            }
            if self.frontier[0].is_empty() {
                return Near::None;
            }
            depth += 1;
        }
    }

    /// Shortest path between two nodes over edges that are not banned, by searches from both
    /// ends that expand the cheaper frontier.
    fn shortest(
        &mut self,
        graph: &MoverGraph,
        s: u32,
        t: u32,
        rotate: usize,
        path: &mut Vec<u32>,
    ) -> bool {
        self.epoch += 1;
        let epoch = self.epoch;
        self.seen[0][s as usize] = epoch;
        self.seen[1][t as usize] = epoch;
        for (side, node) in [(0, s), (1, t)] {
            self.frontier[side].clear();
            self.frontier[side].push(node);
        }
        let meet = 'search: loop {
            if self.frontier[0].is_empty() || self.frontier[1].is_empty() {
                break None;
            }
            let cost = |side: usize| -> usize {
                self.frontier[side]
                    .iter()
                    .map(|&x| graph.neighbours(x as usize).len())
                    .sum()
            };
            let side = usize::from(cost(0) > cost(1));
            self.next.clear();
            let frontier = core::mem::take(&mut self.frontier[side]);
            for &x in &frontier {
                let near = graph.neighbours(x as usize);
                let d = near.len();
                self.steps += d as u64;
                let off = if d > 0 { rotate % d } else { 0 };
                for j in 0..d {
                    let (y, e) = near[if j + off < d { j + off } else { j + off - d }];
                    if self.banned[e as usize] == self.focal {
                        continue;
                    }
                    if self.seen[1 - side][y as usize] == epoch {
                        break 'search Some((side, x, e, y));
                    }
                    if self.seen[side][y as usize] != epoch {
                        self.seen[side][y as usize] = epoch;
                        self.link[side][y as usize] = (x, e);
                        self.next.push(y);
                    }
                }
            }
            self.frontier[side] = core::mem::replace(&mut self.next, frontier);
        };
        path.clear();
        let Some((side, x, e, y)) = meet else {
            return false;
        };
        path.push(e);
        for (end, mut node, goal) in [(side, x, [s, t][side]), (1 - side, y, [s, t][1 - side])] {
            while node != goal {
                let (previous, edge) = self.link[end][node as usize];
                path.push(edge);
                node = previous;
            }
        }
        true
    }

    /// Unit electrical flow from tail to head of the focal edge on `set`.
    fn fit(&mut self, graph: &MoverGraph, focal: usize, set: &[u32]) -> Result<Vec<(u32, f64)>> {
        let (tail, head) = (graph.tail(), graph.head());
        let mut nodes: Vec<u32> = Vec::with_capacity(set.len() + 1);
        // The focal tail is grounded: it gets the last index.
        let ground = tail[focal];
        let fail = |message: &str| BackendError::invalid("split_panel_predictions", message);
        for node in core::iter::once(head[focal]).chain(
            set.iter()
                .flat_map(|&e| [tail[e as usize], head[e as usize]]),
        ) {
            if node != ground && self.local[node as usize] == u32::MAX {
                self.local[node as usize] = nodes.len() as u32;
                nodes.push(node);
            }
        }
        let m = nodes.len();
        self.local[ground as usize] = m as u32;
        self.matrix.clear();
        self.matrix.resize(m * m, 0.0);
        self.potential.clear();
        self.potential.resize(m + 1, 0.0);
        for &e in set {
            let p = self.local[tail[e as usize] as usize] as usize;
            let q = self.local[head[e as usize] as usize] as usize;
            for (x, y) in [(p, q), (q, p)] {
                if x < m {
                    self.matrix[x * m + x] += 1.0;
                    if y < m {
                        self.matrix[x * m + y] -= 1.0;
                    }
                }
            }
        }
        let a = &mut self.matrix;
        let u = &mut self.potential;
        u[0] = 1.0; // The focal head has index 0.
        let mut connected = true;
        for j in 0..m {
            for i in j..m {
                let (mut s, (ri, rj)) = (a[i * m + j], (i * m, j * m));
                for r in 0..j {
                    s -= a[ri + r] * a[rj + r];
                }
                if i == j {
                    connected &= s > 1e-12;
                    a[ri + j] = s.max(1e-300).sqrt();
                } else {
                    a[ri + j] = s / a[rj + j];
                }
            }
        }
        for i in 0..m {
            let mut s = u[i];
            for r in 0..i {
                s -= a[i * m + r] * u[r];
            }
            u[i] = s / a[i * m + i];
        }
        for i in (0..m).rev() {
            let mut s = u[i];
            for r in i + 1..m {
                s -= a[r * m + i] * u[r];
            }
            u[i] = s / a[i * m + i];
        }
        let mut weights: Vec<(u32, f64)> = set
            .iter()
            .map(|&e| {
                let p = self.local[tail[e as usize] as usize] as usize;
                let q = self.local[head[e as usize] as usize] as usize;
                (e, self.potential[q] - self.potential[p])
            })
            .filter(|x| x.1.abs() > 1e-13)
            .collect();
        weights.sort_unstable_by_key(|x| x.0);
        self.local[ground as usize] = u32::MAX;
        for &node in &nodes {
            self.local[node as usize] = u32::MAX;
        }
        if connected {
            Ok(weights)
        } else {
            Err(fail("a prediction set does not connect the focal nodes"))
        }
    }
}

/// What the searches of all focal edges share.
struct Plan<'a> {
    graph: &'a MoverGraph,
    parallel: Parallel,
    /// 1 where the network allows one prediction only.
    class: Vec<u8>,
    options: PredictionOptions,
    steps: Steps,
}

impl Plan<'_> {
    /// The fit of a set, unless its matrix would be too large. The steps are counted first.
    fn fit(&self, sc: &mut Scratch, i: usize, set: &[u32]) -> Result<Vec<(u32, f64)>> {
        if set.len() > LONGEST {
            return Err(too_much(&format!(
                "needs a prediction from more than {LONGEST} matches"
            )));
        }
        sc.steps += fit_steps(set.len());
        sc.count(&self.steps, false)?;
        sc.fit(self.graph, i, set)
    }

    /// A path between the ends of the focal edge over unused edges, which it then bans.
    fn path(&self, sc: &mut Scratch, i: usize, root: u32, found: &mut Vec<u32>) -> bool {
        let (tail, head) = (self.graph.tail()[i], self.graph.head()[i]);
        let other = if root == tail { head } else { tail };
        let mut near = sc.towards(self.graph, &self.parallel, (other, root), i, found);
        while near == Near::TooFar && sc.ball.worth_extending(sc.sharing) {
            sc.ball.extend(self.graph);
            near = sc.towards(self.graph, &self.parallel, (other, root), i, found);
        }
        let any = near == Near::Found || sc.shortest(self.graph, tail, head, i, found);
        if any {
            for &e in found.iter() {
                sc.ban(e);
            }
        }
        any
    }

    /// Adds unused edges parallel to those from position `from` on.
    fn widen(&self, sc: &mut Scratch, set: &mut Vec<u32>, from: usize) {
        for k in from..set.len() {
            let (peers, at) = self.parallel.of(set[k]);
            let mut added = 0;
            for j in 1..peers.len() {
                if added == self.options.parallel || set.len() >= self.options.cap {
                    break;
                }
                let e = peers[(at + j) % peers.len()];
                if sc.ban(e) {
                    set.push(e);
                    added += 1;
                }
            }
        }
    }

    fn row(
        &self,
        (sc, flow, found): &mut (Scratch, Option<FlowScratch>, Vec<u32>),
        i: usize,
        root: u32,
    ) -> Result<[Vec<(u32, f64)>; 2]> {
        // Focal edges are visited once, so the index itself is a fresh stamp.
        sc.focal = i as u32 + 1;
        sc.ban(i as u32);
        let single = self.class[i] == 1;
        let mut set = [Vec::new(), Vec::new()];
        if !self.path(sc, i, root, found) {
            return Err(BackendError::invalid(
                "split_panel_predictions",
                "a mover unit has no leave-out prediction",
            ));
        }
        set[0].extend_from_slice(found);
        if single {
            return Ok([self.fit(sc, i, &set[0])?, Vec::new()]);
        }
        if self.path(sc, i, root, found) {
            set[1].extend_from_slice(found);
        } else {
            // The first path blocks every second one. The residual-flow search reroutes it.
            for &e in &set[0] {
                sc.banned[e as usize] = 0;
            }
            let flow = flow.get_or_insert_with(|| {
                FlowScratch::new(self.graph.n_firms(), self.graph.n_edges())
            });
            let (mut paths, visits) = witnesses_search(self.graph, i as u32, flow, 2, true);
            sc.steps += visits;
            paths.sort_by_key(Vec::len);
            set = [0, 1].map(|s| {
                paths
                    .get(s)
                    .map_or(Vec::new(), |p| p.iter().map(|x| x.0).collect())
            });
            for &e in set.iter().flatten() {
                sc.ban(e);
            }
            if set[1].is_empty() {
                return Ok([self.fit(sc, i, &set[0])?, Vec::new()]);
            }
        }
        for set in &mut set {
            self.widen(sc, set, 0);
        }
        for k in 2..self.options.paths {
            let set = &mut set[k % 2];
            if set.len() >= self.options.cap {
                continue;
            }
            if !self.path(sc, i, root, found) {
                break;
            }
            let from = set.len();
            set.extend_from_slice(found);
            self.widen(sc, set, from);
        }
        Ok([self.fit(sc, i, &set[0])?, self.fit(sc, i, &set[1])?])
    }
}

/// Predictions of every edge of the network, as weights on other edges. The steps they took are
/// `total_scanned` of the telemetry.
pub fn predictions(graph: &MoverGraph, options: PredictionOptions) -> Result<SplitPaths> {
    predictions_after(graph, options, 0)
}

/// The same with the `spent` steps of other plans counted towards the limit. The telemetry has the steps of
/// this one.
pub(super) fn predictions_after(
    graph: &MoverGraph,
    options: PredictionOptions,
    spent: u64,
) -> Result<SplitPaths> {
    let n = graph.n_edges();
    let plan = Plan {
        graph,
        parallel: Parallel::new(graph),
        class: cut_pair_classes(graph, 0x5EED_CAFE_F00D),
        options,
        steps: Steps::new(options.steps, n, spent),
    };
    // Focal edges are handled together at their end with more edges.
    let degree = |x: u32| graph.neighbours(x as usize).len();
    let mut order: Vec<(u32, u32)> = (0..n)
        .into_par_iter()
        .map(|e| {
            let (a, b) = (graph.tail()[e], graph.head()[e]);
            (if degree(a) >= degree(b) { a } else { b }, e as u32)
        })
        .collect();
    order.par_sort_unstable();
    let groups: Vec<&[(u32, u32)]> = order
        .chunk_by(|a, b| a.0 == b.0)
        .flat_map(|group| group.chunks(1_024))
        .collect();
    // The work arrays are as long as the network, and most of a search is access to them. They are
    // kept from group to group: new ones for every share of the parallel loop are slow to touch.
    let idle = Mutex::new(Vec::new());
    let found: Result<Vec<Block>> = groups
        .into_par_iter()
        .map(|group| {
            let free = idle.lock().expect("no search panics").pop();
            let mut scratch =
                free.unwrap_or_else(|| (Scratch::new(graph.n_firms(), n), None, Vec::new()));
            let root = group[0].0;
            scratch.0.ball.grow(graph, root, BALL_VISITS * group.len());
            let mut block = Block::default();
            for (k, &(_, e)) in group.iter().enumerate() {
                scratch.0.sharing = group.len() - k;
                let [first, second] = plan.row(&mut scratch, e as usize, root)?;
                block
                    .rows
                    .push((e, [first.len() as u32, second.len() as u32]));
                block.weights.extend(first.into_iter().chain(second));
            }
            block.weights.shrink_to_fit();
            scratch.0.count(&plan.steps, true)?;
            idle.lock().expect("no search panics").push(scratch);
            Ok(block)
        })
        .collect();
    let mut paths = assemble(found?, n)?;
    paths.telemetry.total_scanned = plan.steps.spent.into_inner() - spent;
    Ok(paths)
}

/// Predictions of some edges, one after the other: edge, sizes of its two sets, weights.
#[derive(Default)]
struct Block {
    rows: Vec<(u32, [u32; 2])>,
    weights: Vec<(u32, f64)>,
}

fn assemble(blocks: Vec<Block>, n: usize) -> Result<SplitPaths> {
    let mut offsets = [vec![0_usize; n + 1], vec![0_usize; n + 1]];
    let mut status = vec![WitnessStatus::None; n];
    for &(e, sizes) in blocks.iter().flat_map(|block| &block.rows) {
        for s in 0..2 {
            offsets[s][e as usize + 1] = sizes[s] as usize;
        }
        status[e as usize] = if sizes[1] > 0 {
            WitnessStatus::Two
        } else {
            WitnessStatus::One
        };
    }
    for offsets in &mut offsets {
        for e in 0..n {
            offsets[e + 1] += offsets[e];
        }
    }
    let mut edges = [0, 1].map(|s| vec![0_u32; offsets[s][n]]);
    let mut weights = [0, 1].map(|s| vec![0.0_f64; offsets[s][n]]);
    for block in blocks {
        let mut from = 0;
        for (e, sizes) in block.rows {
            for s in 0..2 {
                let at = offsets[s][e as usize];
                for (k, &(l, w)) in block.weights[from..from + sizes[s] as usize]
                    .iter()
                    .enumerate()
                {
                    if !w.is_finite() || w == 0.0 {
                        return Err(BackendError::invalid(
                            "split_panel_predictions",
                            "invalid prediction weight",
                        ));
                    }
                    edges[s][at + k] = l;
                    weights[s][at + k] = w;
                }
                from += sizes[s] as usize;
            }
        }
    }
    let signs = [0, 1].map(|s| {
        weights[s]
            .iter()
            .map(|&w| if w > 0.0 { 1 } else { -1 })
            .collect()
    });
    Ok(SplitPaths {
        offsets,
        edges,
        signs,
        weights,
        status,
        telemetry: PathTelemetry::default(),
    })
}
