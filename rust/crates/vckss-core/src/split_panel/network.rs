// SPDX-License-Identifier: MIT

//! The movers' units as the edges of one multigraph.
//!
//! The units are the deletion units of the point estimate: a mover's whole match (collapsed to
//! its mean) and each record of a stayer. Only the movers' units enter predictions of others.
//! A worker with exactly two matches a and b enters predictions through the contrast of the two
//! match means, which is free of the worker effect: one edge between the two firms. A match of a
//! worker with three or more matches is an edge between its firm and a node of its worker. With
//! node values psi (firms) and -alpha (worker nodes) the mean of every edge is the difference of
//! its end nodes, so the path search and the local fits of the two-period design apply
//! unchanged, and edge-disjoint sets use disjoint units.

use crate::error::{BackendError, Result};
use crate::split_inference::MoverGraph;

/// Absent unit or edge.
pub const NONE: u32 = u32::MAX;

/// Deletion units, the movers' units first. `mass` is the number of records of a unit.
#[derive(Clone, Copy, Debug)]
pub struct PanelUnits<'a> {
    pub worker: &'a [u32],
    pub firm: &'a [u32],
    pub mass: &'a [f64],
    /// Outcomes of the units as in the evaluation. They set the probabilities with which pairs of
    /// units are sampled and nothing else; empty for equal sizes.
    pub outcome: &'a [f64],
    pub movers: usize,
    pub workers: usize,
    pub firms: usize,
}

#[derive(Clone, Debug)]
pub struct Network {
    pub graph: MoverGraph,
    /// Units of an edge: (a, b) for a worker with two matches, (i, NONE) otherwise. The edge
    /// value is mean(a) - mean(b), or mean(i).
    pub edge_units: Vec<[u32; 2]>,
    /// Edge of every mover unit.
    pub unit_edge: Vec<u32>,
    /// Number of edges that are contrasts of two matches (they come first).
    pub contrasts: usize,
}

impl Network {
    pub fn new(units: PanelUnits<'_>) -> Result<Self> {
        let m = units.movers;
        if units.worker.len() != units.firm.len()
            || units.worker.len() != units.mass.len()
            || m > units.worker.len()
        {
            return Err(BackendError::invalid(
                "split_panel_network",
                "unit lengths disagree",
            ));
        }
        // Units of every worker, in unit order.
        let mut start = vec![0_usize; units.workers + 1];
        for &w in &units.worker[..m] {
            if w as usize >= units.workers {
                return Err(BackendError::invalid(
                    "split_panel_network",
                    "worker index out of range",
                ));
            }
            start[w as usize + 1] += 1;
        }
        for w in 0..units.workers {
            start[w + 1] += start[w];
        }
        let mut fill = start.clone();
        let mut of_worker = vec![0_u32; m];
        for (u, &w) in units.worker[..m].iter().enumerate() {
            of_worker[fill[w as usize]] = u as u32;
            fill[w as usize] += 1;
        }
        let (mut tail, mut head) = (Vec::new(), Vec::new());
        let mut edge_units = Vec::new();
        let mut unit_edge = vec![NONE; m];
        for w in 0..units.workers {
            if let [a, b] = of_worker[start[w]..start[w + 1]] {
                head.push(units.firm[a as usize]);
                tail.push(units.firm[b as usize]);
                unit_edge[a as usize] = edge_units.len() as u32;
                unit_edge[b as usize] = edge_units.len() as u32;
                edge_units.push([a, b]);
            }
        }
        let contrasts = edge_units.len();
        let mut nodes = units.firms;
        for w in 0..units.workers {
            let own = &of_worker[start[w]..start[w + 1]];
            if own.len() == 1 {
                return Err(BackendError::invalid(
                    "split_panel_network",
                    "a mover has one match",
                ));
            }
            if own.len() < 3 {
                continue;
            }
            for &i in own {
                head.push(units.firm[i as usize]);
                tail.push(nodes as u32);
                unit_edge[i as usize] = edge_units.len() as u32;
                edge_units.push([i, NONE]);
            }
            nodes += 1;
        }
        Ok(Self {
            graph: MoverGraph::new(nodes, tail, head)?,
            edge_units,
            unit_edge,
            contrasts,
        })
    }

    pub fn edges(&self) -> usize {
        self.edge_units.len()
    }

    pub fn is_contrast(&self, edge: usize) -> bool {
        edge < self.contrasts
    }
}
