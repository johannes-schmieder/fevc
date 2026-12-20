// SPDX-License-Identifier: MIT

//! Split-sample predictions as local least-squares fits on two disjoint subsamples of movers.
//!
//! KSS (2020, Section 5.2) require, for each mover i, two predictions x_i'beta_{-i,s} that are
//! unbiased, built from disjoint sets of other observations, and of bounded load. Their
//! replication code builds the two sets from edge-disjoint shortest paths in the mobility
//! network and fits the AKM model on each set. This module follows that construction with
//! deterministic choices:
//!
//! * the first two paths are the two edge-disjoint witnesses of the residual-flow search, so a
//!   second prediction exists exactly when Menger's condition holds (a greedy second shortest
//!   path can miss it). The first path keeps one mover per firm pair; the second takes every
//!   unused mover on its firm pairs;
//! * further shortest paths (fewest firm pairs) avoiding all movers used so far are added
//!   alternately to the two sets, each with every unused mover on its firm pairs, until a
//!   search fails, `max_paths` paths are used, or both sets hold `size_cap` movers (KSS: six
//!   paths and 100 movers). Movers with a single witness keep the first path alone;
//! * each prediction is the least-squares fit of the firm effects on its set. With unit
//!   weights the fitted weight of mover e is the electrical current u_head(e) - u_tail(e) for
//!   the unit flow between the focal firms, L_s u = e_head(i) - e_tail(i), so |w_e| <= 1, the
//!   weights reproduce the focal contrast exactly, and they are the minimum-norm such weights
//!   supported on the set.

use rayon::prelude::*;
use std::time::Instant;

use super::graph::{reroute, split_paths_fast, MoverGraph, SplitPaths};
use crate::error::{BackendError, Result};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroupOptions {
    /// Total disjoint paths per mover, including the two witnesses (KSS: 6).
    pub max_paths: usize,
    /// Enlargement stops once both sets hold this many movers (KSS: 100).
    pub size_cap: usize,
}

impl Default for GroupOptions {
    fn default() -> Self {
        Self {
            max_paths: 6,
            size_cap: 100,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct GroupTelemetry {
    /// Mean set size of the first prediction (all rows) and the second (rows with two).
    pub mean_size: [f64; 2],
    pub max_size: usize,
    /// Rows by number of disjoint paths used (index 0..=max_paths, capped at 15).
    pub paths_hist: Vec<usize>,
    pub one_path: usize,
    pub no_path: usize,
    /// Largest number of firms in one local fit.
    pub max_firms: usize,
    pub seconds: f64,
}

/// Movers grouped by unordered firm pair, for taking every mover on a chosen pair.
struct Dyads {
    of: Vec<u32>,
    start: Vec<usize>,
    edges: Vec<u32>,
}

impl Dyads {
    fn new(graph: &MoverGraph) -> Self {
        let n = graph.n_edges();
        let key = |e: usize| {
            let (a, b) = (graph.tail()[e], graph.head()[e]);
            ((a.min(b) as u64) << 32) | a.max(b) as u64
        };
        let mut edges: Vec<u32> = (0..n as u32).collect();
        edges.sort_by_key(|&e| (key(e as usize), e));
        let mut of = vec![0_u32; n];
        let mut start = Vec::new();
        for (k, &e) in edges.iter().enumerate() {
            if k == 0 || key(edges[k - 1] as usize) != key(e as usize) {
                start.push(k);
            }
            of[e as usize] = (start.len() - 1) as u32;
        }
        start.push(n);
        Self { of, start, edges }
    }

    fn members(&self, e: u32) -> &[u32] {
        let g = self.of[e as usize] as usize;
        &self.edges[self.start[g]..self.start[g + 1]]
    }
}

struct Scratch {
    banned: Vec<u32>,
    stamp: u32,
    node_stamp: Vec<u32>,
    parent: Vec<(u32, u32)>,
    epoch: u32,
    local: Vec<u32>,
    local_stamp: Vec<u32>,
}

impl Scratch {
    fn new(n_firms: usize, n_edges: usize) -> Self {
        Self {
            banned: vec![0; n_edges],
            stamp: 0,
            node_stamp: vec![0; n_firms],
            parent: vec![(0, 0); n_firms],
            epoch: 0,
            local: vec![0; n_firms],
            local_stamp: vec![0; n_firms],
        }
    }

    fn next_stamp(&mut self) -> u32 {
        if self.stamp == u32::MAX {
            self.banned.iter_mut().for_each(|v| *v = 0);
            self.local_stamp.iter_mut().for_each(|v| *v = 0);
            self.stamp = 0;
        }
        self.stamp += 1;
        self.stamp
    }

    fn next_epoch(&mut self) -> u32 {
        if self.epoch == u32::MAX {
            self.node_stamp.iter_mut().for_each(|v| *v = 0);
            self.epoch = 0;
        }
        self.epoch += 1;
        self.epoch
    }
}

/// Least-squares weights of the focal contrast on a connected set of movers (unit weights):
/// the unit electrical flow from tail(focal) to head(focal) on the set's firms.
fn local_fit(
    graph: &MoverGraph,
    focal: usize,
    set: &[u32],
    sc: &mut Scratch,
    stamp: u32,
) -> Result<(Vec<(u32, f64)>, usize)> {
    let (tail, head) = (graph.tail(), graph.head());
    // Local firm indices; the focal tail is grounded (potential 0) and takes the last index.
    fn index(f: u32, stamp: u32, sc: &mut Scratch, firms: &mut Vec<u32>) {
        if sc.local_stamp[f as usize] != stamp {
            sc.local_stamp[f as usize] = stamp;
            sc.local[f as usize] = firms.len() as u32;
            firms.push(f);
        }
    }
    let mut firms: Vec<u32> = Vec::new();
    let (t, h) = (tail[focal], head[focal]);
    index(h, stamp, sc, &mut firms);
    for &e in set {
        index(tail[e as usize], stamp, sc, &mut firms);
        index(head[e as usize], stamp, sc, &mut firms);
    }
    if sc.local_stamp[t as usize] != stamp {
        return Err(BackendError::invalid(
            "split_predictions",
            "set does not reach the focal firms",
        ));
    }
    // Move the grounded firm to the end.
    let k = firms.len();
    let gt = sc.local[t as usize] as usize;
    firms.swap(gt, k - 1);
    sc.local[firms[gt] as usize] = gt as u32;
    sc.local[t as usize] = (k - 1) as u32;
    let m = k - 1;
    let pos = |f: u32, sc: &Scratch| sc.local[f as usize] as usize;
    let mut u = vec![0.0_f64; k];
    if m > 0 {
        // Dense grounded Laplacian (m <= a few hundred on these sets) and Cholesky.
        let mut a = vec![0.0_f64; m * m];
        for &e in set {
            let (p, q) = (pos(tail[e as usize], sc), pos(head[e as usize], sc));
            if p < m {
                a[p * m + p] += 1.0;
            }
            if q < m {
                a[q * m + q] += 1.0;
            }
            if p < m && q < m {
                a[p * m + q] -= 1.0;
                a[q * m + p] -= 1.0;
            }
        }
        let mut rhs = vec![0.0_f64; m];
        rhs[pos(h, sc)] = 1.0;
        for j in 0..m {
            let mut d = a[j * m + j];
            for r in 0..j {
                d -= a[j * m + r] * a[j * m + r];
            }
            if d.is_nan() || d <= 1e-12 {
                return Err(BackendError::invalid(
                    "split_predictions",
                    "local fit is not connected",
                ));
            }
            let d = d.sqrt();
            a[j * m + j] = d;
            for i in j + 1..m {
                let mut s = a[i * m + j];
                for r in 0..j {
                    s -= a[i * m + r] * a[j * m + r];
                }
                a[i * m + j] = s / d;
            }
        }
        for i in 0..m {
            let mut s = rhs[i];
            for r in 0..i {
                s -= a[i * m + r] * rhs[r];
            }
            rhs[i] = s / a[i * m + i];
        }
        for i in (0..m).rev() {
            let mut s = rhs[i];
            for r in i + 1..m {
                s -= a[r * m + i] * rhs[r];
            }
            rhs[i] = s / a[i * m + i];
        }
        u[..m].copy_from_slice(&rhs);
    }
    let mut w: Vec<(u32, f64)> = set
        .iter()
        .map(|&e| {
            let v = u[pos(head[e as usize], sc)] - u[pos(tail[e as usize], sc)];
            (e, v)
        })
        // Exact zeros (movers off every current path) carry no weight.
        .filter(|&(_, v)| v.abs() > 1e-14)
        .collect();
    w.sort_unstable_by_key(|x| x.0);
    Ok((w, k))
}

/// Two disjoint local least-squares predictions per mover (see the module documentation).
pub fn kss_predictions(
    graph: &MoverGraph,
    options: GroupOptions,
) -> Result<(SplitPaths, GroupTelemetry)> {
    let start = Instant::now();
    if options.max_paths < 2 {
        return Err(BackendError::invalid(
            "split_predictions",
            "at least two paths are required",
        ));
    }
    let n = graph.n_edges();
    let seeds = split_paths_fast(graph)?;
    let dyads = Dyads::new(graph);
    type Row = ([Vec<(u32, f64)>; 2], usize, usize);
    let rows: Vec<Result<Row>> = (0..n)
        .into_par_iter()
        .map_init(
            || Scratch::new(graph.n_firms(), n),
            |sc, i| -> Result<Row> {
                let (p1, _) = seeds.path(0, i);
                let (p2, _) = seeds.path(1, i);
                if p1.is_empty() {
                    return Ok(([vec![], vec![]], 0, 0));
                }
                let stamp = sc.next_stamp();
                sc.banned[i] = stamp;
                let mut sets: [Vec<u32>; 2] = [p1.to_vec(), vec![]];
                for &e in p1 {
                    sc.banned[e as usize] = stamp;
                }
                if p2.is_empty() {
                    let (w, k) = local_fit(graph, i, &sets[0], sc, stamp)?;
                    return Ok(([w, vec![]], 1, k));
                }
                let take_pairs = |path: &[u32], set: &mut Vec<u32>, sc: &mut Scratch| {
                    for &e in path {
                        for &f in dyads.members(e) {
                            if sc.banned[f as usize] != stamp {
                                sc.banned[f as usize] = stamp;
                                set.push(f);
                            }
                        }
                    }
                };
                for &e in p2 {
                    sc.banned[e as usize] = stamp;
                }
                sets[1].extend_from_slice(p2);
                take_pairs(p2, &mut sets[1], sc);
                let mut used = 2_usize;
                let mut failed = false;
                while !failed
                    && used + 2 <= options.max_paths
                    && sets[0].len().min(sets[1].len()) < options.size_cap
                {
                    for s in 0..2 {
                        let epoch = sc.next_epoch();
                        let found = reroute(
                            graph,
                            i as u32,
                            &sc.banned,
                            stamp,
                            &mut sc.node_stamp,
                            &mut sc.parent,
                            epoch,
                        );
                        match found {
                            Some(path) => {
                                let edges: Vec<u32> = path.iter().map(|x| x.0).collect();
                                for &e in &edges {
                                    sc.banned[e as usize] = stamp;
                                }
                                sets[s].extend_from_slice(&edges);
                                take_pairs(&edges, &mut sets[s], sc);
                                used += 1;
                            }
                            None => failed = true,
                        }
                    }
                }
                let local_stamp = sc.next_stamp();
                let (w1, k1) = local_fit(graph, i, &sets[0], sc, local_stamp)?;
                let local_stamp = sc.next_stamp();
                let (w2, k2) = local_fit(graph, i, &sets[1], sc, local_stamp)?;
                Ok(([w1, w2], used, k1.max(k2)))
            },
        )
        .collect();
    let mut weighted = Vec::with_capacity(n);
    let mut tel = GroupTelemetry {
        paths_hist: vec![0; options.max_paths.min(15) + 1],
        ..GroupTelemetry::default()
    };
    let (mut s1, mut s2, mut two) = (0_usize, 0_usize, 0_usize);
    for r in rows {
        let (row, used, k) = r?;
        let last = tel.paths_hist.len() - 1;
        tel.paths_hist[used.min(last)] += 1;
        tel.max_firms = tel.max_firms.max(k);
        tel.max_size = tel.max_size.max(row[0].len()).max(row[1].len());
        s1 += row[0].len();
        if !row[1].is_empty() {
            s2 += row[1].len();
            two += 1;
        } else if !row[0].is_empty() {
            tel.one_path += 1;
        } else {
            tel.no_path += 1;
        }
        weighted.push(row);
    }
    tel.mean_size = [s1 as f64 / n.max(1) as f64, s2 as f64 / two.max(1) as f64];
    let paths = SplitPaths::from_weighted_rows(weighted, n)?;
    tel.seconds = start.elapsed().as_secs_f64();
    Ok((paths, tel))
}
