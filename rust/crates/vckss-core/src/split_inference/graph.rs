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

    fn neighbours(&self, firm: usize) -> &[(u32, u32)] {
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
        let mut paths = Self {
            offsets,
            edges,
            signs,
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
        for s in 0..2 {
            for &e in &self.edges[s] {
                load[e as usize] += 1;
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
        }
    }
}

/// Query-local scratch. Stamps avoid clearing O(J) and O(m) arrays between queries.
struct Scratch {
    node_stamp: Vec<u32>,
    parent_edge: Vec<u32>,
    parent_node: Vec<u32>,
    edge_stamp: Vec<u32>,
    flow: Vec<i8>,
    flow_edges: Vec<u32>,
    queue: Vec<u32>,
    stamp: u32,
    edge_epoch: u32,
}

impl Scratch {
    fn new(n_firms: usize, n_edges: usize) -> Self {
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
        }
    }

    fn next_stamp(&mut self) -> u32 {
        if self.stamp == u32::MAX {
            self.node_stamp.iter_mut().for_each(|s| *s = 0);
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
    let s = graph.tail[focal as usize];
    let t = graph.head[focal as usize];
    sc.reset_flow();
    let mut scanned = 0;
    let mut found = 0;
    for _ in 0..2 {
        let (ok, sc_count) = augment(graph, s, t, focal, focal as usize, sc);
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
    let mut net = vec![0_i64; graph.n_firms()];
    for i in 0..paths.rows() {
        for s in 0..2 {
            let (edges, signs) = paths.path(s, i);
            if edges.is_empty() {
                continue;
            }
            for (&e, &g) in edges.iter().zip(signs) {
                if e as usize == i || mark[e as usize] == i as u32 {
                    return Err(BackendError::invalid(
                        "split_paths",
                        format!("row {i}: own edge or overlapping supports"),
                    ));
                }
                mark[e as usize] = i as u32;
                net[graph.head[e as usize] as usize] += g as i64;
                net[graph.tail[e as usize] as usize] -= g as i64;
            }
            let (h, t) = (graph.head[i] as usize, graph.tail[i] as usize);
            net[h] -= 1;
            net[t] += 1;
            for &e in edges {
                let (a, b) = (
                    graph.head[e as usize] as usize,
                    graph.tail[e as usize] as usize,
                );
                if net[a] != 0 || net[b] != 0 {
                    return Err(BackendError::invalid(
                        "split_paths",
                        format!("row {i}: path does not telescope to the focal contrast"),
                    ));
                }
            }
            net[h] = 0;
            net[t] = 0;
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
