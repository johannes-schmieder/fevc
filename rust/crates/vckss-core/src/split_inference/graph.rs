// SPDX-License-Identifier: MIT

//! Mover multigraph and two edge-disjoint witness paths per mover.
//!
//! In the first-differenced two-period model each mover is one edge between its two firms and
//! one independent unit. The signed sum of wage changes along a path joining the endpoints of
//! mover `i` that avoids `i` is an unbiased prediction of `x_i' beta`; two edge-disjoint such
//! paths are the split predictions of KSS (Section 5.2). Paths are found with two
//! breadth-first augmentations in the residual graph, so the second search can reroute the
//! first path (greedy deletion misses second paths that exist). By Menger's theorem a second
//! augmentation fails exactly when the mover is a two-edge cut after its own removal.

use rayon::prelude::*;

use crate::error::{BackendError, Result};

/// Undirected multigraph over firms; edge `i` is mover `i` oriented from `tail` to `head`.
#[derive(Clone, Debug)]
pub struct MoverGraph {
    n_firms: usize,
    tail: Vec<u32>,
    head: Vec<u32>,
    offsets: Vec<usize>,
    // Incidence in edge order at each firm: (neighbour, edge). Contiguous for cache locality.
    incidence: Vec<(u32, u32)>,
}

impl MoverGraph {
    pub fn new(n_firms: usize, tail: Vec<u32>, head: Vec<u32>) -> Result<Self> {
        if tail.len() != head.len() {
            return Err(BackendError::invalid(
                "split_graph",
                "tail and head lengths differ",
            ));
        }
        if tail.len() >= u32::MAX as usize || n_firms >= u32::MAX as usize {
            return Err(BackendError::invalid(
                "split_graph",
                "graph exceeds u32 indexing",
            ));
        }
        let mut degree = vec![0_usize; n_firms + 1];
        for (&a, &b) in tail.iter().zip(&head) {
            if a as usize >= n_firms || b as usize >= n_firms {
                return Err(BackendError::invalid(
                    "split_graph",
                    "firm index out of range",
                ));
            }
            if a == b {
                return Err(BackendError::invalid(
                    "split_graph",
                    "a mover edge must join two different firms",
                ));
            }
            degree[a as usize + 1] += 1;
            degree[b as usize + 1] += 1;
        }
        for f in 0..n_firms {
            degree[f + 1] += degree[f];
        }
        let offsets = degree;
        let mut fill = offsets.clone();
        let mut incidence = vec![(0_u32, 0_u32); 2 * tail.len()];
        for (k, (&a, &b)) in tail.iter().zip(&head).enumerate() {
            incidence[fill[a as usize]] = (b, k as u32);
            fill[a as usize] += 1;
            incidence[fill[b as usize]] = (a, k as u32);
            fill[b as usize] += 1;
        }
        Ok(Self {
            n_firms,
            tail,
            head,
            offsets,
            incidence,
        })
    }

    pub fn n_firms(&self) -> usize {
        self.n_firms
    }

    pub fn n_edges(&self) -> usize {
        self.tail.len()
    }

    pub fn tail(&self) -> &[u32] {
        &self.tail
    }

    pub fn head(&self) -> &[u32] {
        &self.head
    }

    pub(crate) fn neighbours(&self, firm: usize) -> &[(u32, u32)] {
        &self.incidence[self.offsets[firm]..self.offsets[firm + 1]]
    }

    /// Connected component label of every firm and the number of components.
    pub fn components(&self) -> (Vec<u32>, usize) {
        let mut label = vec![u32::MAX; self.n_firms];
        let mut count = 0_u32;
        let mut stack = Vec::new();
        for start in 0..self.n_firms {
            if label[start] != u32::MAX {
                continue;
            }
            label[start] = count;
            stack.push(start as u32);
            while let Some(f) = stack.pop() {
                for &(g, _) in self.neighbours(f as usize) {
                    if label[g as usize] == u32::MAX {
                        label[g as usize] = count;
                        stack.push(g);
                    }
                }
            }
            count += 1;
        }
        (label, count as usize)
    }
}

/// Status of the predictions for one mover.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WitnessStatus {
    /// No leave-one-out prediction exists (the mover is a bridge): outside the design.
    None,
    /// One prediction only (KSS supplement: Q_i = 1).
    One,
    /// Two edge-disjoint predictions.
    Two,
}

/// Signed path supports of the two predictions of every mover, stored as CSR.
#[derive(Clone, Debug)]
pub struct SplitPaths {
    pub offsets: [Vec<usize>; 2],
    pub edges: [Vec<u32>; 2],
    pub signs: [Vec<i8>; 2],
    /// Prediction weights (sign times averaging weight); +-1 for single-path predictions.
    pub weights: [Vec<f64>; 2],
    pub status: Vec<WitnessStatus>,
    pub telemetry: PathTelemetry,
}

#[derive(Clone, Debug, Default)]
pub struct PathTelemetry {
    pub rows: usize,
    pub two_paths: usize,
    pub one_path: usize,
    pub no_path: usize,
    pub total_scanned: u64,
    pub max_scanned: u64,
    pub max_route_length: usize,
    pub mean_route_length: f64,
    /// Largest number of predictions any single mover enters.
    pub max_column_load: usize,
    /// sum_k d_k^2 over inverted-list lengths d_k: the shared-support pair frame bound.
    pub sum_squared_load: u64,
    /// sum_i |S_i1| |S_i2|: cross-support work of the H terms.
    pub cross_support_work: u64,
    /// Largest reuse of one mover within each prediction slot.
    pub max_slot_load: [usize; 2],
    /// Rows by repeated-dyad class: multiplicity >= 3, two with a bypass, two on a bridge of
    /// the simple dyad graph, and singletons (searched).
    pub dyad_rows: [usize; 4],
    /// Ordered row pairs that use each other on their direct peer paths (mutual inclusions).
    pub mutual_peer_pairs: usize,
}

impl SplitPaths {
    pub fn rows(&self) -> usize {
        self.status.len()
    }

    /// Support of prediction `s` (0 or 1) of row `i` as (edges, signs).
    pub fn path(&self, s: usize, i: usize) -> (&[u32], &[i8]) {
        let (a, b) = (self.offsets[s][i], self.offsets[s][i + 1]);
        (&self.edges[s][a..b], &self.signs[s][a..b])
    }

    /// Prediction weights of support `s` of row `i`, aligned with `path(s, i)`.
    pub fn weights_of(&self, s: usize, i: usize) -> &[f64] {
        &self.weights[s][self.offsets[s][i]..self.offsets[s][i + 1]]
    }

    /// Build from weighted supports: each prediction is sum_e w_e y_e (weights of one row's
    /// prediction sum, with orientation signs, to the focal contrast; checked by certify).
    pub fn from_weighted_rows(rows: Vec<[Vec<(u32, f64)>; 2]>, n_edges: usize) -> Result<Self> {
        let signed: Vec<[Vec<(u32, i8)>; 2]> = rows
            .iter()
            .map(|r| {
                [0, 1].map(|s| {
                    r[s].iter()
                        .map(|&(e, w)| (e, if w > 0.0 { 1 } else { -1 }))
                        .collect()
                })
            })
            .collect();
        let mut out = Self::from_rows(signed, n_edges)?;
        for s in 0..2 {
            out.weights[s] = rows
                .iter()
                .flat_map(|r| r[s].iter().map(|&(_, w)| w))
                .collect();
            if out.weights[s].iter().any(|w| !w.is_finite() || *w == 0.0) {
                return Err(BackendError::invalid(
                    "split_paths",
                    "invalid prediction weight",
                ));
            }
        }
        Ok(out)
    }

    /// Build from explicit per-row paths (used by fixtures and tests).
    pub fn from_rows(rows: Vec<[Vec<(u32, i8)>; 2]>, n_edges: usize) -> Result<Self> {
        let mut offsets = [vec![0_usize], vec![0_usize]];
        let mut edges = [Vec::new(), Vec::new()];
        let mut signs = [Vec::new(), Vec::new()];
        let mut status = Vec::with_capacity(rows.len());
        for row in &rows {
            for s in 0..2 {
                for &(e, g) in &row[s] {
                    if e as usize >= n_edges || (g != 1 && g != -1) {
                        return Err(BackendError::invalid("split_paths", "invalid path entry"));
                    }
                    edges[s].push(e);
                    signs[s].push(g);
                }
                offsets[s].push(edges[s].len());
            }
            status.push(match (row[0].is_empty(), row[1].is_empty()) {
                (true, true) => WitnessStatus::None,
                (false, true) => WitnessStatus::One,
                (false, false) => WitnessStatus::Two,
                (true, false) => {
                    return Err(BackendError::invalid(
                        "split_paths",
                        "second prediction without a first",
                    ))
                }
            });
        }
        let weights = [0, 1].map(|s| signs[s].iter().map(|&g| g as f64).collect());
        let mut paths = Self {
            offsets,
            edges,
            signs,
            weights,
            status,
            telemetry: PathTelemetry::default(),
        };
        paths.telemetry = paths.measure(n_edges, 0, 0);
        Ok(paths)
    }

    fn measure(&self, n_edges: usize, total_scanned: u64, max_scanned: u64) -> PathTelemetry {
        let rows = self.rows();
        let mut load = vec![0_u32; n_edges];
        let mut max_len = 0;
        let mut total_len = 0_usize;
        let mut paths = 0_usize;
        let mut cross = 0_u64;
        for i in 0..rows {
            let l0 = self.offsets[0][i + 1] - self.offsets[0][i];
            let l1 = self.offsets[1][i + 1] - self.offsets[1][i];
            cross += (l0 as u64) * (l1 as u64);
            for l in [l0, l1] {
                if l > 0 {
                    max_len = max_len.max(l);
                    total_len += l;
                    paths += 1;
                }
            }
        }
        let mut slot_load = [vec![0_u32; n_edges], vec![0_u32; n_edges]];
        for s in 0..2 {
            for &e in &self.edges[s] {
                load[e as usize] += 1;
                slot_load[s][e as usize] += 1;
            }
        }
        PathTelemetry {
            rows,
            two_paths: self
                .status
                .iter()
                .filter(|&&s| s == WitnessStatus::Two)
                .count(),
            one_path: self
                .status
                .iter()
                .filter(|&&s| s == WitnessStatus::One)
                .count(),
            no_path: self
                .status
                .iter()
                .filter(|&&s| s == WitnessStatus::None)
                .count(),
            total_scanned,
            max_scanned,
            max_route_length: max_len,
            mean_route_length: if paths > 0 {
                total_len as f64 / paths as f64
            } else {
                0.0
            },
            max_column_load: load.iter().copied().max().unwrap_or(0) as usize,
            sum_squared_load: load.iter().map(|&d| (d as u64) * (d as u64)).sum(),
            cross_support_work: cross,
            max_slot_load: [0, 1].map(|s| slot_load[s].iter().copied().max().unwrap_or(0) as usize),
            dyad_rows: [0; 4],
            mutual_peer_pairs: 0,
        }
    }
}

/// Query-local scratch. Stamps avoid clearing O(J) and O(m) arrays between queries.
pub(crate) struct Scratch {
    node_stamp: Vec<u32>,
    parent_edge: Vec<u32>,
    parent_node: Vec<u32>,
    edge_stamp: Vec<u32>,
    flow: Vec<i8>,
    flow_edges: Vec<u32>,
    queue: Vec<u32>,
    stamp: u32,
    edge_epoch: u32,
    back_stamp: Vec<u32>,
    child_node: Vec<u32>,
    child_edge: Vec<u32>,
    queue_b: Vec<u32>,
    next_level: Vec<u32>,
}

impl Scratch {
    pub(crate) fn new(n_firms: usize, n_edges: usize) -> Self {
        Self {
            node_stamp: vec![0; n_firms],
            parent_edge: vec![0; n_firms],
            parent_node: vec![0; n_firms],
            edge_stamp: vec![0; n_edges],
            flow: vec![0; n_edges],
            flow_edges: Vec::new(),
            queue: Vec::new(),
            stamp: 0,
            edge_epoch: 0,
            back_stamp: vec![0; n_firms],
            child_node: vec![0; n_firms],
            child_edge: vec![0; n_firms],
            queue_b: Vec::new(),
            next_level: Vec::new(),
        }
    }

    fn next_stamp(&mut self) -> u32 {
        if self.stamp == u32::MAX {
            self.node_stamp.iter_mut().for_each(|s| *s = 0);
            self.back_stamp.iter_mut().for_each(|s| *s = 0);
            self.stamp = 0;
        }
        self.stamp += 1;
        self.stamp
    }

    fn flow_of(&self, e: u32) -> i8 {
        if self.edge_stamp[e as usize] == self.edge_epoch {
            self.flow[e as usize]
        } else {
            0
        }
    }

    fn add_flow(&mut self, e: u32, d: i8) {
        if self.edge_stamp[e as usize] != self.edge_epoch {
            self.edge_stamp[e as usize] = self.edge_epoch;
            self.flow[e as usize] = 0;
            self.flow_edges.push(e);
        }
        self.flow[e as usize] += d;
    }

    fn reset_flow(&mut self) {
        if self.edge_epoch == u32::MAX {
            self.edge_stamp.iter_mut().for_each(|s| *s = 0);
            self.edge_epoch = 0;
        }
        self.edge_epoch += 1;
        self.flow_edges.clear();
    }
}

/// Direction of edge `e` when traversed from firm `from`: +1 along its orientation.
fn direction(graph: &MoverGraph, e: u32, from: u32) -> i8 {
    if graph.tail[e as usize] == from {
        1
    } else {
        -1
    }
}

/// One BFS augmentation from s to t in the residual graph, avoiding `banned`.
fn augment(
    graph: &MoverGraph,
    s: u32,
    t: u32,
    banned: u32,
    rotate: usize,
    sc: &mut Scratch,
) -> (bool, u64) {
    let stamp = sc.next_stamp();
    sc.node_stamp[s as usize] = stamp;
    sc.queue.clear();
    sc.queue.push(s);
    let mut head = 0;
    let mut scanned = 0_u64;
    let mut found = false;
    'bfs: while head < sc.queue.len() {
        let a = sc.queue[head];
        head += 1;
        let nbrs = graph.neighbours(a as usize);
        let d = nbrs.len();
        let off = if d > 0 { rotate % d } else { 0 };
        for j in 0..d {
            let (b, e) = nbrs[(j + off) % d];
            scanned += 1;
            if e == banned || sc.node_stamp[b as usize] == stamp {
                continue;
            }
            let dir = direction(graph, e, a);
            let f = sc.flow_of(e);
            // Unit capacity in either direction; existing flow can only be cancelled.
            if f != 0 && f == dir {
                continue;
            }
            sc.node_stamp[b as usize] = stamp;
            sc.parent_node[b as usize] = a;
            sc.parent_edge[b as usize] = e;
            if b == t {
                found = true;
                break 'bfs;
            }
            sc.queue.push(b);
        }
    }
    if !found {
        return (false, scanned);
    }
    let mut node = t;
    while node != s {
        let a = sc.parent_node[node as usize];
        let e = sc.parent_edge[node as usize];
        let dir = direction(graph, e, a);
        sc.add_flow(e, dir);
        node = a;
    }
    (true, scanned)
}

/// Decompose the unit flow into edge-disjoint simple s-t paths of (edge, sign).
fn decompose(graph: &MoverGraph, s: u32, t: u32, sc: &Scratch) -> Vec<Vec<(u32, i8)>> {
    // Outgoing flow edges per node, kept in a small local list (paths are short relative to m).
    let mut out: Vec<(u32, u32, i8)> = Vec::new(); // (from, edge, sign)
    for &e in &sc.flow_edges {
        let f = sc.flow[e as usize];
        if f == 0 {
            continue;
        }
        let from = if f == 1 {
            graph.tail[e as usize]
        } else {
            graph.head[e as usize]
        };
        out.push((from, e, f));
    }
    out.sort_unstable();
    let mut used = vec![false; out.len()];
    let mut paths = Vec::new();
    loop {
        let Some(first) = out
            .iter()
            .enumerate()
            .position(|(k, o)| o.0 == s && !used[k])
        else {
            break;
        };
        let _ = first;
        let mut path: Vec<(u32, i8)> = Vec::new();
        let mut nodes: Vec<u32> = vec![s];
        let mut node = s;
        while node != t {
            let start = out.partition_point(|o| o.0 < node);
            let mut k = start;
            while k < out.len() && out[k].0 == node && used[k] {
                k += 1;
            }
            if k >= out.len() || out[k].0 != node {
                // Flow conservation guarantees an outgoing edge; reaching here is a defect.
                return paths;
            }
            used[k] = true;
            let (_, e, f) = out[k];
            let next = if f == 1 {
                graph.head[e as usize]
            } else {
                graph.tail[e as usize]
            };
            if let Some(pos) = nodes.iter().position(|&v| v == next) {
                // Drop a cycle: its signed sum is zero and it would only add noise.
                nodes.truncate(pos + 1);
                path.truncate(pos);
            } else {
                nodes.push(next);
                path.push((e, f));
            }
            node = next;
        }
        paths.push(path);
    }
    paths
}

fn witnesses_for(graph: &MoverGraph, focal: u32, sc: &mut Scratch) -> (Vec<Vec<(u32, i8)>>, u64) {
    witnesses_limited(graph, focal, sc, 2)
}

/// One bidirectional BFS augmentation in the residual graph: level-synchronous searches from
/// s (forward) and t (backward) expand the smaller frontier until they meet. A step through
/// edge e from a to b is allowed unless e already carries flow in that direction; the
/// backward search checks the same condition for the eventual forward traversal. An emptied
/// frontier proves that no augmenting path exists.
fn augment_bidirectional(
    graph: &MoverGraph,
    s: u32,
    t: u32,
    banned: u32,
    rotate: usize,
    sc: &mut Scratch,
) -> (bool, u64) {
    let stamp = sc.next_stamp();
    sc.node_stamp[s as usize] = stamp;
    sc.back_stamp[t as usize] = stamp;
    sc.queue.clear();
    sc.queue.push(s);
    sc.queue_b.clear();
    sc.queue_b.push(t);
    let mut scanned = 0_u64;
    let allowed = |sc: &Scratch, e: u32, from: u32| -> bool {
        let dir = direction(graph, e, from);
        let f = sc.flow_of(e);
        !(f != 0 && f == dir)
    };
    let meet: Option<(u32, u32, u32)> = 'search: loop {
        if sc.queue.is_empty() || sc.queue_b.is_empty() {
            break 'search None;
        }
        let forward = sc.queue.len() <= sc.queue_b.len();
        sc.next_level.clear();
        let frontier = if forward {
            std::mem::take(&mut sc.queue)
        } else {
            std::mem::take(&mut sc.queue_b)
        };
        for &x in &frontier {
            let nbrs = graph.neighbours(x as usize);
            let d = nbrs.len();
            let off = if d > 0 { rotate % d } else { 0 };
            for j in 0..d {
                let (y, e) = nbrs[(j + off) % d];
                scanned += 1;
                if e == banned {
                    continue;
                }
                if forward {
                    if !allowed(sc, e, x) {
                        continue;
                    }
                    if sc.back_stamp[y as usize] == stamp {
                        break 'search Some((x, e, y));
                    }
                    if sc.node_stamp[y as usize] == stamp {
                        continue;
                    }
                    sc.node_stamp[y as usize] = stamp;
                    sc.parent_node[y as usize] = x;
                    sc.parent_edge[y as usize] = e;
                } else {
                    // The path will traverse e from y to x.
                    if !allowed(sc, e, y) {
                        continue;
                    }
                    if sc.node_stamp[y as usize] == stamp {
                        break 'search Some((y, e, x));
                    }
                    if sc.back_stamp[y as usize] == stamp {
                        continue;
                    }
                    sc.back_stamp[y as usize] = stamp;
                    sc.child_node[y as usize] = x;
                    sc.child_edge[y as usize] = e;
                }
                sc.next_level.push(y);
            }
        }
        let next = std::mem::take(&mut sc.next_level);
        if forward {
            sc.queue = next;
        } else {
            sc.queue_b = next;
        }
        sc.next_level = frontier;
    };
    let Some((a, e, b)) = meet else {
        return (false, scanned);
    };
    let mut node = a;
    while node != s {
        let p = sc.parent_node[node as usize];
        let pe = sc.parent_edge[node as usize];
        let dir = direction(graph, pe, p);
        sc.add_flow(pe, dir);
        node = p;
    }
    let dir = direction(graph, e, a);
    sc.add_flow(e, dir);
    let mut node = b;
    while node != t {
        let c = sc.child_node[node as usize];
        let ce = sc.child_edge[node as usize];
        let dir = direction(graph, ce, node);
        sc.add_flow(ce, dir);
        node = c;
    }
    (true, scanned)
}

/// Residual search with at most `max` augmentations (1 skips a second search known to fail).
fn witnesses_limited(
    graph: &MoverGraph,
    focal: u32,
    sc: &mut Scratch,
    max: usize,
) -> (Vec<Vec<(u32, i8)>>, u64) {
    witnesses_search(graph, focal, sc, max, false)
}

pub(crate) fn witnesses_search(
    graph: &MoverGraph,
    focal: u32,
    sc: &mut Scratch,
    max: usize,
    bidirectional: bool,
) -> (Vec<Vec<(u32, i8)>>, u64) {
    let s = graph.tail[focal as usize];
    let t = graph.head[focal as usize];
    sc.reset_flow();
    let mut scanned = 0;
    let mut found = 0;
    for _ in 0..max {
        let (ok, sc_count) = if bidirectional {
            augment_bidirectional(graph, s, t, focal, focal as usize, sc)
        } else {
            augment(graph, s, t, focal, focal as usize, sc)
        };
        scanned += sc_count;
        if !ok {
            break;
        }
        found += 1;
    }
    if found == 0 {
        return (Vec::new(), scanned);
    }
    let mut paths = decompose(graph, s, t, sc);
    paths.sort_by_key(Vec::len);
    (paths, scanned)
}

/// Two witness paths for every mover, in parallel. Deterministic: each query is independent
/// and uses a design-only rotation (the focal index) to spread use of parallel peers.
pub fn split_paths(graph: &MoverGraph) -> Result<SplitPaths> {
    let n = graph.n_edges();
    let results: Vec<(Vec<Vec<(u32, i8)>>, u64)> = (0..n as u32)
        .into_par_iter()
        .map_init(
            || Scratch::new(graph.n_firms(), n),
            |sc, focal| witnesses_for(graph, focal, sc),
        )
        .collect();
    let mut rows = Vec::with_capacity(n);
    let mut total_scanned = 0_u64;
    let mut max_scanned = 0_u64;
    for (paths, scanned) in results {
        total_scanned += scanned;
        max_scanned = max_scanned.max(scanned);
        let mut it = paths.into_iter();
        let p0 = it.next().unwrap_or_default();
        let p1 = it.next().unwrap_or_default();
        rows.push([p0, p1]);
    }
    let mut out = SplitPaths::from_rows(rows, n)?;
    out.telemetry = out.measure(n, total_scanned, max_scanned);
    Ok(out)
}

/// Check the design contract of the supports: zero own weight, disjointness and that every
/// path telescopes to the focal contrast (so each prediction is unbiased for x_i' beta).
pub fn certify_paths(graph: &MoverGraph, paths: &SplitPaths) -> Result<()> {
    let mut mark = vec![u32::MAX; graph.n_edges()];
    let mut net = vec![0.0_f64; graph.n_firms()];
    for i in 0..paths.rows() {
        for s in 0..2 {
            let (edges, _) = paths.path(s, i);
            let weights = paths.weights_of(s, i);
            if edges.is_empty() {
                continue;
            }
            for (&e, &w) in edges.iter().zip(weights) {
                if e as usize == i || mark[e as usize] == i as u32 {
                    return Err(BackendError::invalid(
                        "split_paths",
                        format!("row {i}: own edge or overlapping supports"),
                    ));
                }
                mark[e as usize] = i as u32;
                net[graph.head[e as usize] as usize] += w;
                net[graph.tail[e as usize] as usize] -= w;
            }
            let (h, t) = (graph.head[i] as usize, graph.tail[i] as usize);
            net[h] -= 1.0;
            net[t] += 1.0;
            let mut bad = false;
            for &e in edges {
                for v in [
                    graph.head[e as usize] as usize,
                    graph.tail[e as usize] as usize,
                ] {
                    bad |= net[v].abs() > 1e-9;
                    net[v] = 0.0;
                }
            }
            bad |= net[h].abs() > 1e-9 || net[t].abs() > 1e-9;
            net[h] = 0.0;
            net[t] = 0.0;
            if bad {
                return Err(BackendError::invalid(
                    "split_paths",
                    format!("row {i}: prediction does not reproduce the focal contrast"),
                ));
            }
        }
    }
    Ok(())
}

/// Shortest signed path joining the endpoints of `focal`, avoiding it and every edge whose
/// `banned` stamp equals `stamp`. Used for pair-specific third predictions.
pub fn reroute(
    graph: &MoverGraph,
    focal: u32,
    banned: &[u32],
    stamp: u32,
    node_stamp: &mut [u32],
    parent: &mut [(u32, u32)],
    node_epoch: u32,
) -> Option<Vec<(u32, i8)>> {
    let s = graph.tail[focal as usize];
    let t = graph.head[focal as usize];
    node_stamp[s as usize] = node_epoch;
    let mut queue = vec![s];
    let mut head = 0;
    let mut found = false;
    'bfs: while head < queue.len() {
        let a = queue[head];
        head += 1;
        let nbrs = graph.neighbours(a as usize);
        let d = nbrs.len();
        let off = if d > 0 { focal as usize % d } else { 0 };
        for j in 0..d {
            let (b, e) = nbrs[(j + off) % d];
            if e == focal || banned[e as usize] == stamp || node_stamp[b as usize] == node_epoch {
                continue;
            }
            node_stamp[b as usize] = node_epoch;
            parent[b as usize] = (a, e);
            if b == t {
                found = true;
                break 'bfs;
            }
            queue.push(b);
        }
    }
    if !found {
        return None;
    }
    let mut path = Vec::new();
    let mut node = t;
    while node != s {
        let (a, e) = parent[node as usize];
        path.push((e, direction(graph, e, a)));
        node = a;
    }
    path.reverse();
    Some(path)
}

/// Two witnesses per mover with exact repeated-dyad shortcuts, falling back to the residual
/// search. Movers on one unordered firm pair (a dyad) are independent workers whose rows of X
/// agree up to sign:
/// * multiplicity q >= 3: the peers at cyclic offsets +1 and +2 within the dyad (in edge
///   order) give two length-one witnesses; for q >= 5 no two rows use each other and every
///   worker is used exactly twice;
/// * q = 2: the other worker, plus one bypass route per dyad avoiding both workers, which
///   exists exactly when the dyad is not a bridge of the simple graph of occupied dyads
///   (otherwise the mover keeps one prediction, the supplement's case);
/// * q = 1: the residual-flow search of `split_paths`.
///
/// Signs follow each focal mover's orientation, so every path telescopes to its contrast.
pub fn split_paths_dyads(graph: &MoverGraph) -> Result<SplitPaths> {
    let n = graph.n_edges();
    let dyad_key = |e: usize| {
        let (a, b) = (graph.tail[e], graph.head[e]);
        ((a.min(b) as u64) << 32) | a.max(b) as u64
    };
    let mut order: Vec<u32> = (0..n as u32).collect();
    order.sort_by_key(|&e| (dyad_key(e as usize), e));
    // Dyad groups as ranges of `order`; position of each edge within its group.
    let mut group_of = vec![0_u32; n];
    let mut pos = vec![0_u32; n];
    let mut starts = Vec::new();
    for (k, &e) in order.iter().enumerate() {
        if k == 0 || dyad_key(order[k - 1] as usize) != dyad_key(e as usize) {
            starts.push(k);
        }
        group_of[e as usize] = (starts.len() - 1) as u32;
        pos[e as usize] = (k - starts[starts.len() - 1]) as u32;
    }
    starts.push(n);
    let n_groups = starts.len() - 1;
    // Bridges of the simple dyad graph (one edge per occupied dyad).
    let (st, sh): (Vec<u32>, Vec<u32>) = (0..n_groups)
        .map(|g| {
            let e = order[starts[g]] as usize;
            (graph.tail[e], graph.head[e])
        })
        .unzip();
    let dyad_bridge = super::driver::bridges(graph.n_firms(), &st, &sh);
    // One bypass per two-worker non-bridge dyad, oriented from the dyad's first worker's tail.
    let mut bypass: Vec<Option<Vec<(u32, i8)>>> = vec![None; n_groups];
    let two: Vec<usize> = (0..n_groups)
        .filter(|&g| starts[g + 1] - starts[g] == 2 && !dyad_bridge[g])
        .collect();
    let found: Vec<(usize, Option<Vec<(u32, i8)>>)> = two
        .par_iter()
        .map_init(
            || {
                (
                    vec![0_u32; n],
                    vec![0_u32; graph.n_firms()],
                    vec![(0_u32, 0_u32); graph.n_firms()],
                    0_u32,
                )
            },
            |(banned, node_stamp, parent, epoch), &g| {
                *epoch += 1;
                let (e0, e1) = (order[starts[g]], order[starts[g] + 1]);
                banned[e1 as usize] = *epoch;
                (
                    g,
                    reroute(graph, e0, banned, *epoch, node_stamp, parent, *epoch),
                )
            },
        )
        .collect();
    for (g, route) in found {
        bypass[g] = route;
    }
    let sign_to = |e: usize, focal: usize| -> i8 {
        if graph.tail[e] == graph.tail[focal] {
            1
        } else {
            -1
        }
    };
    let results: Vec<(Vec<Vec<(u32, i8)>>, u64, u8)> = (0..n as u32)
        .into_par_iter()
        .map_init(
            || Scratch::new(graph.n_firms(), n),
            |sc, focal| {
                let f = focal as usize;
                let g = group_of[f] as usize;
                let q = starts[g + 1] - starts[g];
                let p = pos[f] as usize;
                if q >= 3 {
                    let peer = |o: usize| order[starts[g] + (p + o) % q];
                    let (a, b) = (peer(1), peer(2));
                    (
                        vec![
                            vec![(a, sign_to(a as usize, f))],
                            vec![(b, sign_to(b as usize, f))],
                        ],
                        0,
                        0,
                    )
                } else if q == 2 {
                    let other = order[starts[g] + 1 - p];
                    let mut paths = vec![vec![(other, sign_to(other as usize, f))]];
                    if let Some(route) = &bypass[g] {
                        // The route runs from the tail of the dyad's first worker to its head.
                        let first = order[starts[g]] as usize;
                        let flip = if graph.tail[first] == graph.tail[f] {
                            1
                        } else {
                            -1
                        };
                        paths.push(route.iter().map(|&(e, s)| (e, s * flip)).collect());
                        (paths, 0, 1)
                    } else if dyad_bridge[g] {
                        (paths, 0, 2)
                    } else {
                        // Non-bridge without a found bypass cannot happen; search to be safe.
                        let (paths, scanned) = witnesses_for(graph, focal, sc);
                        (paths, scanned, 1)
                    }
                } else {
                    let (paths, scanned) = witnesses_for(graph, focal, sc);
                    (paths, scanned, 3)
                }
            },
        )
        .collect();
    let mut rows = Vec::with_capacity(n);
    let (mut total, mut maxs) = (0_u64, 0_u64);
    let mut classes = [0_usize; 4];
    for (paths, scanned, class) in results {
        total += scanned;
        maxs = maxs.max(scanned);
        classes[class as usize] += 1;
        let mut it = paths.into_iter();
        rows.push([it.next().unwrap_or_default(), it.next().unwrap_or_default()]);
    }
    let mut out = SplitPaths::from_rows(rows, n)?;
    let mut tel = out.measure(n, total, maxs);
    tel.dyad_rows = classes;
    tel.mutual_peer_pairs = mutual_inclusions(&out);
    out.telemetry = tel;
    Ok(out)
}

/// Ordered pairs (i, l) with l on a path of i and i on a path of l.
pub fn mutual_inclusions(paths: &SplitPaths) -> usize {
    let n = paths.rows();
    let mut sets: Vec<Vec<u32>> = (0..n)
        .map(|i| {
            let mut v: Vec<u32> = (0..2)
                .flat_map(|s| paths.path(s, i).0.iter().copied())
                .collect();
            v.sort_unstable();
            v
        })
        .collect();
    let mut count = 0;
    for i in 0..n {
        for &l in &sets[i] {
            if sets[l as usize].binary_search(&(i as u32)).is_ok() {
                count += 1;
            }
        }
    }
    sets.clear();
    count
}

/// Cut-pair classification by random cycle-space labels (128-bit).
///
/// On a DFS forest, a non-tree edge gets a random label and a tree edge the XOR of the labels
/// of the non-tree edges whose fundamental cycles contain it. A bridge has label zero; two
/// edges of the same 2-edge-connected component form a 2-edge cut exactly when their labels
/// agree, up to a collision probability below m^2 2^-129. A non-bridge mover has a single
/// leave-one-out prediction exactly when it lies in such a cut. Returns per edge: 0 two-path,
/// 1 one-path, 2 bridge (no prediction).
pub fn cut_pair_classes(graph: &MoverGraph, seed: u64) -> Vec<u8> {
    let (n, j) = (graph.n_edges(), graph.n_firms());
    let mix = |x: u64| {
        let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let mut tree_edge = vec![u32::MAX; j]; // edge into each vertex from its DFS parent
    let mut parent = vec![u32::MAX; j];
    let mut seen = vec![false; j];
    let mut is_tree = vec![false; n];
    let mut preorder = Vec::with_capacity(j);
    let mut stack: Vec<u32> = Vec::new();
    for root in 0..j {
        if seen[root] {
            continue;
        }
        seen[root] = true;
        stack.push(root as u32);
        while let Some(v) = stack.pop() {
            preorder.push(v);
            for &(w, e) in graph.neighbours(v as usize) {
                if !seen[w as usize] {
                    seen[w as usize] = true;
                    parent[w as usize] = v;
                    tree_edge[w as usize] = e;
                    is_tree[e as usize] = true;
                    stack.push(w);
                }
            }
        }
    }
    let mut label = vec![(0_u64, 0_u64); n];
    let mut sub = vec![(0_u64, 0_u64); j];
    for e in 0..n {
        if !is_tree[e] {
            let l = (
                mix(seed ^ (e as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93)),
                mix(!seed ^ e as u64),
            );
            label[e] = l;
            for v in [graph.tail[e] as usize, graph.head[e] as usize] {
                sub[v].0 ^= l.0;
                sub[v].1 ^= l.1;
            }
        }
    }
    for &v in preorder.iter().rev() {
        let p = parent[v as usize];
        if p != u32::MAX {
            let sv = sub[v as usize];
            label[tree_edge[v as usize] as usize] = sv;
            sub[p as usize].0 ^= sv.0;
            sub[p as usize].1 ^= sv.1;
        }
    }
    let mut order: Vec<u32> = (0..n as u32).collect();
    order.sort_unstable_by_key(|&e| label[e as usize]);
    let mut class = vec![0_u8; n];
    let mut k = 0;
    while k < n {
        let mut end = k + 1;
        while end < n && label[order[end] as usize] == label[order[k] as usize] {
            end += 1;
        }
        let zero = label[order[k] as usize] == (0, 0);
        for &e in &order[k..end] {
            class[e as usize] = if zero {
                2
            } else if end - k >= 2 {
                1
            } else {
                0
            };
        }
        k = end;
    }
    class
}

/// `split_paths` with the doomed second augmentation skipped for movers classified one-path
/// by `cut_pair_classes`. Two-path rows run the identical search, so the paths coincide with
/// `split_paths` whenever the classification is right (checked by `verify_against`).
pub fn split_paths_classified(graph: &MoverGraph) -> Result<SplitPaths> {
    let n = graph.n_edges();
    let class = cut_pair_classes(graph, 0x5EED_CAFE_F00D);
    let results: Vec<(Vec<Vec<(u32, i8)>>, u64)> = (0..n as u32)
        .into_par_iter()
        .map_init(
            || Scratch::new(graph.n_firms(), n),
            |sc, focal| {
                let max = if class[focal as usize] == 1 { 1 } else { 2 };
                let (mut paths, scanned) = witnesses_limited(graph, focal, sc, max);
                paths.sort_by_key(Vec::len);
                (paths, scanned)
            },
        )
        .collect();
    let mut rows = Vec::with_capacity(n);
    let (mut total, mut maxs) = (0_u64, 0_u64);
    for (paths, scanned) in results {
        total += scanned;
        maxs = maxs.max(scanned);
        let mut it = paths.into_iter();
        rows.push([it.next().unwrap_or_default(), it.next().unwrap_or_default()]);
    }
    let mut out = SplitPaths::from_rows(rows, n)?;
    out.telemetry = out.measure(n, total, maxs);
    Ok(out)
}

/// Fast witness search: cut-pair classification (no failing second search for one-path
/// movers) and bidirectional residual augmentations. Exact in which movers get one or two
/// predictions; the chosen paths may differ from `split_paths`, all certified the same way.
pub fn split_paths_fast(graph: &MoverGraph) -> Result<SplitPaths> {
    let n = graph.n_edges();
    let class = cut_pair_classes(graph, 0x5EED_CAFE_F00D);
    let results: Vec<(Vec<Vec<(u32, i8)>>, u64)> = (0..n as u32)
        .into_par_iter()
        .map_init(
            || Scratch::new(graph.n_firms(), n),
            |sc, focal| {
                let max = if class[focal as usize] == 1 { 1 } else { 2 };
                let (mut paths, scanned) = witnesses_search(graph, focal, sc, max, true);
                paths.sort_by_key(Vec::len);
                (paths, scanned)
            },
        )
        .collect();
    let mut rows = Vec::with_capacity(n);
    let (mut total, mut maxs) = (0_u64, 0_u64);
    for (paths, scanned) in results {
        total += scanned;
        maxs = maxs.max(scanned);
        let mut it = paths.into_iter();
        rows.push([it.next().unwrap_or_default(), it.next().unwrap_or_default()]);
    }
    let mut out = SplitPaths::from_rows(rows, n)?;
    out.telemetry = out.measure(n, total, maxs);
    Ok(out)
}

/// Averaged multi-path predictions: up to `max_paths` edge-disjoint witnesses per mover
/// (bidirectional residual augmentations; one augmentation for movers classified one-path),
/// dealt into two groups with balanced lengths (snake order over paths sorted by length).
/// Each prediction is the weighted average of its group's paths with weights proportional to
/// 1/length (the inverse noise variance of a path sum under equal noise), so it stays
/// unbiased for the focal contrast and the two supports stay disjoint. With max_paths = 2
/// this is `split_paths_fast`. Averaging shrinks the prediction weights toward +-1/m and with
/// them the H part of C~, which governs the cancellation in the variance estimate.
pub fn split_paths_multi(graph: &MoverGraph, max_paths: usize) -> Result<SplitPaths> {
    let n = graph.n_edges();
    let max_paths = max_paths.max(2);
    let class = cut_pair_classes(graph, 0x5EED_CAFE_F00D);
    let results: Vec<(Vec<Vec<(u32, i8)>>, u64)> = (0..n as u32)
        .into_par_iter()
        .map_init(
            || Scratch::new(graph.n_firms(), n),
            |sc, focal| {
                let max = if class[focal as usize] == 1 {
                    1
                } else {
                    max_paths
                };
                let (mut paths, scanned) = witnesses_search(graph, focal, sc, max, true);
                paths.sort_by_key(Vec::len);
                (paths, scanned)
            },
        )
        .collect();
    let mut rows = Vec::with_capacity(n);
    let (mut total, mut maxs) = (0_u64, 0_u64);
    for (paths, scanned) in results {
        total += scanned;
        maxs = maxs.max(scanned);
        let mut groups: [Vec<Vec<(u32, i8)>>; 2] = [Vec::new(), Vec::new()];
        for (k, p) in paths.into_iter().enumerate() {
            // Snake order A B B A A B ... balances total length between the groups.
            let g = if k % 4 == 0 || k % 4 == 3 { 0 } else { 1 };
            groups[g].push(p);
        }
        let row = [0, 1].map(|g| {
            let inv: f64 = groups[g].iter().map(|p| 1.0 / p.len() as f64).sum();
            groups[g]
                .iter()
                .flat_map(|p| {
                    let w = (1.0 / p.len() as f64) / inv;
                    p.iter().map(move |&(e, s)| (e, s as f64 * w))
                })
                .collect::<Vec<(u32, f64)>>()
        });
        rows.push(row);
    }
    let mut out = SplitPaths::from_weighted_rows(rows, n)?;
    let tel = out.measure(n, total, maxs);
    out.telemetry = tel;
    Ok(out)
}
