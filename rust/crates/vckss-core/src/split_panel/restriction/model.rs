// SPDX-License-Identifier: MIT

//! The unrestricted and the restricted two-way fit on the edges of the mobility network.
//!
//! The kernel of the test has no weight on worker effects, so a worker with two matches enters
//! through the contrast of their means: one edge between the two firms, with weight
//! f_a f_b / (f_a + f_b). A match of a worker with three or more is an edge between its firm and
//! a node of the worker, with its records f as weight. On the values of the edges times the root of
//! the weight, either fit is the projection on the rows of a weighted graph Laplacian. The
//! restricted one has merged firm nodes; an edge within a class is a loop there and has the fit
//! zero. The groups of workers are parts of one graph that do not touch.

use cmg::PcgWorkspace;
use rayon::prelude::*;

use super::sample::Sample;
use crate::error::{BackendError, ErrorCode, Result};
use crate::rng::{CounterRng, ProbeDomain};
use crate::split_inference::{LaplacianSolver, MoverGraph};
use crate::split_panel::entries::zeroed;
use crate::split_panel::network::{Network, PanelUnits, NONE};

/// Groups of projections for the numerical errors.
pub(super) const GROUPS: usize = 8;

/// One fit on the edges.
#[derive(Debug)]
pub(super) struct Fit {
    /// Nodes of every edge, the same for a loop.
    ends: Vec<[u32; 2]>,
    root: Vec<f64>,
    nodes: usize,
    solver: Solver,
}

/// Nodes up to which a Laplacian is factored. On a very small one the iterative solver can also find
/// nothing but rounding in a residual and stop with an error.
pub(super) const DIRECT: usize = 1_000;
/// Residual of a direct solve on the edges, relative to the size of what they add up.
const RESIDUAL_LIMIT: f64 = 1e-9;

#[derive(Debug)]
enum Solver {
    /// Every edge is a loop: the fit is zero.
    None,
    Direct(Factor),
    Iterative(Box<LaplacianSolver>),
}

/// Cholesky factor of a Laplacian without the first node of every component.
#[derive(Debug)]
struct Factor {
    /// Row of every node, none for a node at zero.
    row: Vec<Option<u32>>,
    size: usize,
    lower: Vec<f64>,
}

/// Sum of the products in a fixed order, eight at a time.
fn inner(a: &[f64], b: &[f64]) -> f64 {
    let mut lanes = [0.0; 8];
    let (x, y) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f64 = x
        .remainder()
        .iter()
        .zip(y.remainder())
        .map(|(a, b)| a * b)
        .sum();
    for (x, y) in x.zip(y) {
        for k in 0..8 {
            lanes[k] += x[k] * y[k];
        }
    }
    lanes.iter().sum::<f64>() + rest
}

impl Factor {
    fn new(part: &[u32], edges: impl Iterator<Item = (usize, usize, f64)>) -> Result<Self> {
        let mut seen = std::collections::HashSet::new();
        let mut size = 0;
        let row: Vec<Option<u32>> = part
            .iter()
            .map(|&part| {
                if seen.insert(part) {
                    return None;
                }
                size += 1;
                Some(size as u32 - 1)
            })
            .collect();
        let mut lower = zeroed::<f64>(size * size, "entries of a factor")?;
        for (a, b, weight) in edges {
            let (a, b) = (row[a].map(|x| x as usize), row[b].map(|x| x as usize));
            for x in [a, b].into_iter().flatten() {
                lower[x * size + x] += weight;
            }
            if let (Some(a), Some(b)) = (a, b) {
                lower[a.max(b) * size + a.min(b)] -= weight;
            }
        }
        for k in 0..size {
            let (done, rest) = lower.split_at_mut((k + 1) * size);
            let pivot = &mut done[k * size..];
            let square = pivot[k] - inner(&pivot[..k], &pivot[..k]);
            if square.is_nan() || square <= 0.0 {
                return Err(BackendError::new(
                    ErrorCode::SingularInformation,
                    "restriction_model",
                    "a two-way fit has no factor",
                ));
            }
            pivot[k] = square.sqrt();
            let pivot = &*pivot;
            rest.par_chunks_mut(size).with_min_len(32).for_each(|row| {
                row[k] = (row[k] - inner(&row[..k], &pivot[..k])) / pivot[k];
            });
        }
        // The upper triangle holds the factor's transpose, for the second substitution.
        for i in 0..size {
            for j in 0..i {
                lower[j * size + i] = lower[i * size + j];
            }
        }
        Ok(Self { row, size, lower })
    }

    fn solve(&self, rhs: &[f64]) -> Vec<f64> {
        let n = self.size;
        let mut x = vec![0.0; n];
        for (row, rhs) in self.row.iter().zip(rhs) {
            if let Some(row) = row {
                x[*row as usize] = *rhs;
            }
        }
        for i in 0..n {
            let row = &self.lower[i * n..(i + 1) * n];
            x[i] = (x[i] - inner(&row[..i], &x[..i])) / row[i];
        }
        for i in (0..n).rev() {
            let row = &self.lower[i * n..(i + 1) * n];
            x[i] = (x[i] - inner(&row[i + 1..], &x[i + 1..])) / row[i];
        }
        self.row
            .iter()
            .map(|row| row.map_or(0.0, |k| x[k as usize]))
            .collect()
    }
}

impl Fit {
    /// With at most `direct` nodes the Laplacian is factored.
    fn new(ends: Vec<[u32; 2]>, root: &[f64], tolerance: f64, direct: usize) -> Result<Self> {
        // The solver sees the nodes with an edge only.
        let mut place = std::collections::HashMap::new();
        let mut ends = ends;
        for ends in ends.iter_mut().filter(|x| x[0] != x[1]) {
            for node in ends {
                let next = place.len() as u32;
                *node = *place.entry(*node).or_insert(next);
            }
        }
        // A loop has no place; both of its ends are the first node.
        let nodes = place.len();
        for ends in ends.iter_mut().filter(|x| x[0] == x[1]) {
            *ends = [0, 0];
        }
        let edges = || {
            let own = ends.iter().zip(root).filter(|(x, _)| x[0] != x[1]);
            own.map(|(x, root)| (x[1] as usize, x[0] as usize, root * root))
        };
        let solver = if nodes == 0 {
            Solver::None
        } else if nodes <= direct {
            let graph = MoverGraph::new(
                nodes,
                edges().map(|x| x.0 as u32).collect(),
                edges().map(|x| x.1 as u32).collect(),
            )?;
            Solver::Direct(Factor::new(&graph.components().0, edges())?)
        } else {
            let solver = LaplacianSolver::weighted(nodes, edges(), tolerance)?;
            Solver::Iterative(Box::new(solver))
        };
        Ok(Self {
            ends,
            root: root.to_vec(),
            nodes,
            solver,
        })
    }

    pub(super) fn workspace(&self) -> Option<PcgWorkspace> {
        match &self.solver {
            Solver::Iterative(solver) => Some(solver.workspace()),
            _ => None,
        }
    }

    /// The fitted values of `z`, one scaled value per edge.
    pub(super) fn fit(&self, z: &[f64], workspace: &mut Option<PcgWorkspace>) -> Result<Vec<f64>> {
        if matches!(self.solver, Solver::None) {
            return Ok(vec![0.0; z.len()]);
        }
        let mut rhs = vec![0.0; self.nodes];
        for (k, [h, t]) in self.ends.iter().enumerate() {
            let x = self.root[k] * z[k];
            rhs[*h as usize] += x;
            rhs[*t as usize] -= x;
        }
        // The size of what the edges add up; a sum far below it is rounding, and its fit is zero.
        let size = |x: &mut dyn Iterator<Item = f64>| x.map(|x| x * x).sum::<f64>().sqrt();
        let scale = size(&mut self.root.iter().zip(z).map(|(root, z)| root * z));
        if size(&mut rhs.iter().copied()) <= 1e-13 * scale {
            return Ok(vec![0.0; z.len()]);
        }
        let v = match (&self.solver, workspace) {
            (Solver::Direct(factor), _) => {
                let v = factor.solve(&rhs);
                self.certify(factor, &v, &rhs, scale)?;
                v
            }
            (Solver::Iterative(solver), Some(workspace)) => solver.solve(&rhs, workspace)?.0,
            _ => return Err(BackendError::invariant("restriction_model", "no workspace")),
        };
        Ok(self
            .ends
            .iter()
            .zip(&self.root)
            .map(|([h, t], root)| root * (v[*h as usize] - v[*t as usize]))
            .collect())
    }

    /// A generalized inverse of the factored Laplacian, node by node: the inverse without the first
    /// node of every component. The fits use differences within a component alone.
    fn inverse(&self) -> Result<Vec<f64>> {
        let Solver::Direct(factor) = &self.solver else {
            return Ok(Vec::new());
        };
        let mut out = zeroed::<f64>(self.nodes * self.nodes, "entries of the exact geometry")?;
        out.par_chunks_mut(self.nodes)
            .enumerate()
            .map(|(i, row)| {
                let mut rhs = vec![0.0; row.len()];
                rhs[i] = 1.0;
                row.copy_from_slice(&factor.solve(&rhs));
                self.certify(factor, row, &rhs, 1.0)
            })
            .collect::<Result<()>>()?;
        Ok(out)
    }

    /// The complete residual of a direct solution on the edges, against the size of the right-hand
    /// side; the iterative solver has such a check of its own.
    fn certify(&self, factor: &Factor, v: &[f64], rhs: &[f64], scale: f64) -> Result<()> {
        let mut residual = rhs.to_vec();
        for ([h, t], root) in self.ends.iter().zip(&self.root) {
            let (h, t) = (*h as usize, *t as usize);
            let x = root * root * (v[h] - v[t]);
            residual[h] -= x;
            residual[t] += x;
        }
        let kept = residual.iter().zip(&factor.row).filter(|x| x.1.is_some());
        let size = kept.map(|(x, _)| x * x).sum::<f64>().sqrt();
        if size.is_nan() || size > RESIDUAL_LIMIT * scale {
            return Err(BackendError::new(
                ErrorCode::FullResidualFailed,
                "restriction_model",
                format!("a direct solve has the residual {size:e} at the scale {scale:e}"),
            ));
        }
        Ok(())
    }
}

/// Entries of both projections between two edges, from the pseudoinverses of the two Laplacians.
#[derive(Debug)]
struct Inverses([Vec<f64>; 2]);

/// The network with both fits.
#[derive(Debug)]
pub(super) struct Model {
    pub network: Network,
    /// Root of the weight of every edge.
    pub root: Vec<f64>,
    /// Weights of the scaled means of the two units in the scaled value of the edge; one and zero
    /// for one unit.
    pub part: Vec<[f64; 2]>,
    /// The unrestricted and the restricted fit.
    pub fits: [Fit; 2],
    /// Rank of the restrictions without controls, by counting.
    pub rank: usize,
    exact: Option<Inverses>,
}

impl Model {
    /// The entries of the projections are exact where the network has at most `exact` nodes and edges;
    /// a fit with at most `direct` nodes is factored.
    pub(super) fn new(
        sample: &Sample,
        tolerance: f64,
        exact: [usize; 2],
        direct: usize,
    ) -> Result<Self> {
        let network = Network::new(PanelUnits {
            worker: &sample.worker,
            firm: &sample.level,
            mass: &sample.mass,
            outcome: &[],
            movers: sample.worker.len(),
            workers: sample.workers,
            firms: sample.restricted.len(),
        })?;
        let (mut root, mut part) = (Vec::new(), Vec::new());
        for &[a, b] in &network.edge_units {
            let own = sample.mass[a as usize];
            if b == NONE {
                root.push(own.sqrt());
                part.push([1.0, 0.0]);
            } else {
                let other = sample.mass[b as usize];
                let total = own + other;
                root.push((own * other / total).sqrt());
                part.push([(other / total).sqrt(), -(own / total).sqrt()]);
            }
        }
        let (levels, merged) = (sample.restricted.len(), sample.restricted_levels);
        let restricted = |node: u32| -> u32 {
            let node = node as usize;
            if node < levels {
                sample.restricted[node]
            } else {
                (node - levels + merged) as u32
            }
        };
        let ends: Vec<[u32; 2]> = network
            .graph
            .head()
            .iter()
            .zip(network.graph.tail())
            .map(|(&h, &t)| [h, t])
            .collect();
        let tied: Vec<[u32; 2]> = ends.iter().map(|x| x.map(restricted)).collect();
        // rank = levels less components of the unrestricted model, less the same of the restricted.
        let parts = |ends: &[[u32; 2]], nodes: usize| -> Result<usize> {
            let mut parent: Vec<u32> = (0..nodes as u32).collect();
            fn find(parent: &mut [u32], mut x: u32) -> u32 {
                while parent[x as usize] != x {
                    parent[x as usize] = parent[parent[x as usize] as usize];
                    x = parent[x as usize];
                }
                x
            }
            for &[a, b] in ends {
                let (a, b) = (find(&mut parent, a), find(&mut parent, b));
                parent[a as usize] = b;
            }
            Ok((0..nodes).filter(|&k| parent[k] == k as u32).count())
        };
        let nodes = network.graph.n_firms();
        let free = levels - parts(&ends, nodes)?;
        let kept = merged - parts(&tied, nodes - levels + merged)?;
        let small = nodes <= exact[0] && root.len() <= exact[1];
        // Exact entries need the factors.
        let direct = if small { nodes } else { direct };
        let fit = |ends| Fit::new(ends, &root, tolerance, direct);
        let fits = [fit(ends)?, fit(tied)?];
        let exact = if small {
            Some(Inverses([fits[0].inverse()?, fits[1].inverse()?]))
        } else {
            None
        };
        Ok(Self {
            network,
            root,
            part,
            fits,
            rank: free - kept,
            exact,
        })
    }

    pub(super) fn edges(&self) -> usize {
        self.root.len()
    }

    /// The unrestricted fit comes from the iterative solver.
    pub(super) fn is_iterative(&self) -> bool {
        matches!(self.fits[0].solver, Solver::Iterative(_))
    }

    pub(super) fn is_exact(&self) -> bool {
        self.exact.is_some()
    }

    /// Exact entries of P_U and Q = P_U - P_R between two edges.
    pub(super) fn entry(&self, e: usize, l: usize) -> Option<[f64; 2]> {
        let Inverses(inverse) = self.exact.as_ref()?;
        let of = |m: usize| {
            let fit = &self.fits[m];
            let ([a, b], [c, d]) = (fit.ends[e], fit.ends[l]);
            if a == b || c == d {
                return 0.0;
            }
            let g = |x: u32, y: u32| inverse[m][x as usize * fit.nodes + y as usize];
            fit.root[e] * fit.root[l] * ((g(a, c) - g(a, d)) - (g(b, c) - g(b, d)))
        };
        let (p, r) = (of(0), of(1));
        Some([p, p - r])
    }

    /// Values of the edges from the scaled unit means.
    pub(super) fn edge_values(&self, units: &[f64]) -> Vec<f64> {
        let edges = self.network.edge_units.iter().zip(&self.part);
        edges
            .map(|(&[a, b], part)| {
                let first = part[0] * units[a as usize];
                if b == NONE {
                    first
                } else {
                    first + part[1] * units[b as usize]
                }
            })
            .collect()
    }

    /// P_U x and Q x for several vectors.
    pub(super) fn images(&self, x: &[Vec<f64>]) -> Result<Vec<[Vec<f64>; 2]>> {
        x.par_iter()
            .map_init(
                || self.fits.each_ref().map(Fit::workspace),
                |[free, tied], x| {
                    let p = self.fits[0].fit(x, free)?;
                    let mut q = self.fits[1].fit(x, tied)?;
                    for (q, p) in q.iter_mut().zip(&p) {
                        *q = p - *q;
                    }
                    Ok([p, q])
                },
            )
            .collect()
    }

    /// P_U x for several vectors.
    pub(super) fn unrestricted(&self, x: &[Vec<f64>]) -> Result<Vec<Vec<f64>>> {
        x.par_iter()
            .map_init(|| self.fits[0].workspace(), |w, x| self.fits[0].fit(x, w))
            .collect()
    }
}

/// The random projections: for every edge the fitted values P_U z and Q z of all sign vectors z,
/// edge by edge.
#[derive(Debug)]
pub(super) struct Projections {
    pub probes: usize,
    pub fit: Vec<f32>,
    pub gain: Vec<f32>,
    sign: Vec<i8>,
}

/// The sign of projection or draw `k` for edge `e`.
pub(super) fn sign(rng: CounterRng, domain: ProbeDomain, k: usize, e: usize) -> f64 {
    f64::from(rng.rademacher(domain, k as u64, e as u64, 0))
}

impl Projections {
    pub(super) fn new(model: &Model, probes: usize, seed: u64) -> Result<Self> {
        const BATCH: usize = 64;
        let (edges, rng) = (model.edges(), CounterRng::new(seed));
        let what = "projections of the edges";
        let mut out = Self {
            probes,
            fit: zeroed(edges * probes, what)?,
            gain: zeroed(edges * probes, what)?,
            sign: zeroed(edges * probes, what)?,
        };
        for from in (0..probes).step_by(BATCH) {
            let batch: Vec<Vec<f64>> = (from..(from + BATCH).min(probes))
                .into_par_iter()
                .map(|k| {
                    (0..edges)
                        .map(|e| sign(rng, ProbeDomain::Leverage, k, e))
                        .collect()
                })
                .collect();
            let found = model.images(&batch)?;
            let rows = out
                .fit
                .par_chunks_mut(probes)
                .zip(out.gain.par_chunks_mut(probes));
            rows.zip(out.sign.par_chunks_mut(probes))
                .enumerate()
                .for_each(|(e, ((fit, gain), sign))| {
                    for (j, [p, q]) in found.iter().enumerate() {
                        (fit[from + j], gain[from + j]) = (p[e] as f32, q[e] as f32);
                        sign[from + j] = batch[j][e] as i8;
                    }
                });
        }
        Ok(out)
    }

    /// Mean over each half of the projections of the products of the values of two edges: entries of P_U
    /// and Q whose errors in the two halves are independent.
    pub(super) fn pair(&self, e: usize, l: usize) -> [[f32; 2]; 2] {
        let middle = self.probes / 2;
        let of = |x: &[f32]| {
            let (a, b) = (
                &x[e * self.probes..(e + 1) * self.probes],
                &x[l * self.probes..(l + 1) * self.probes],
            );
            [
                (dot(&a[..middle], &b[..middle]) / middle as f64) as f32,
                (dot(&a[middle..], &b[middle..]) / (self.probes - middle) as f64) as f32,
            ]
        };
        [of(&self.fit), of(&self.gain)]
    }
}

/// Sum of the products in a fixed order.
fn dot(a: &[f32], b: &[f32]) -> f64 {
    let mut lanes = [0.0_f32; 8];
    let (x, y) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f32 = x
        .remainder()
        .iter()
        .zip(y.remainder())
        .map(|(a, b)| a * b)
        .sum();
    for (x, y) in x.zip(y) {
        for k in 0..8 {
            lanes[k] += x[k] * y[k];
        }
    }
    f64::from(lanes.iter().sum::<f32>() + rest)
}

/// Ratios and leave-out factors of the edges for the fits without controls.
#[derive(Clone, Debug, Default)]
pub(super) struct Ratios {
    /// d_e = Q_ee / (r M_ee).
    pub ratio: Vec<f64>,
    /// 1 / M_ee.
    pub inverse: Vec<f64>,
    /// Variance of the projected d_e; zero for exact entries.
    pub variance: Vec<f64>,
    /// The two without each group of projections; none for exact entries.
    pub without: Vec<[Vec<f64>; 2]>,
    /// The trace of Q before it is scaled to the rank.
    pub trace: f64,
}

impl Ratios {
    /// Exact numbers for edge `e` in place of projected ones, without an error of their own.
    pub(super) fn replace(&mut self, e: usize, ratio: f64, inverse: f64) {
        (self.ratio[e], self.inverse[e], self.variance[e]) = (ratio, inverse, 0.0);
        for [ratios, inverses] in &mut self.without {
            (ratios[e], inverses[e]) = (ratio, inverse);
        }
    }

    pub(super) fn exact(model: &Model) -> Option<Self> {
        let mut out = Self::default();
        for e in 0..model.edges() {
            let [p, q] = model.entry(e, e)?;
            out.ratio.push(q / (model.rank as f64 * (1.0 - p)));
            out.inverse.push(1.0 / (1.0 - p));
            out.trace += q;
        }
        out.variance = vec![0.0; model.edges()];
        Some(out)
    }

    /// With a, b and q the sums over the projections of the squares of P_U z, z - P_U z and Q z, the
    /// ratio is q / sum(q) (1 + a / b): each projection goes through both fits, so q belongs to
    /// a diagonal entry of Q itself, and the scale is that of the known rank. A two-match worker has
    /// one ratio, that of the contrast, which keeps the worker effect out of the statistic. The
    /// covariances of the three sums give a bias of order 1 / probes, which the jackknife over the
    /// projections removes.
    pub(super) fn projected(x: &Projections) -> Self {
        let probes = x.probes;
        let rows = |e: usize| {
            let range = e * probes..(e + 1) * probes;
            let (fit, gain, sign) = (
                &x.fit[range.clone()],
                &x.gain[range.clone()],
                &x.sign[range],
            );
            (0..probes).map(move |k| {
                let (p, q) = (f64::from(fit[k]), f64::from(gain[k]));
                [p * p, (f64::from(sign[k]) - p).powi(2), q * q]
            })
        };
        let edges = x.fit.len() / probes;
        // Sum of q over the edges for every projection, in fixed blocks.
        const BLOCK: usize = 4_096;
        let blocks: Vec<Vec<f64>> = (0..edges.div_ceil(BLOCK))
            .into_par_iter()
            .map(|block| {
                let mut sum = vec![0.0; probes];
                for e in block * BLOCK..((block + 1) * BLOCK).min(edges) {
                    for (sum, x) in sum.iter_mut().zip(rows(e)) {
                        *sum += x[2];
                    }
                }
                sum
            })
            .collect();
        let mut by_probe = vec![0.0; probes];
        for block in &blocks {
            for (sum, x) in by_probe.iter_mut().zip(block) {
                *sum += x;
            }
        }
        let trace: f64 = by_probe.iter().sum();
        let groups = GROUPS.min(probes);
        let group = |k: usize| k * groups / probes;
        let mut trace_of = vec![0.0; groups];
        for (k, x) in by_probe.iter().enumerate() {
            trace_of[group(k)] += x;
        }
        let n = probes as f64;
        // Ratio and factor from the sums that are left.
        let of = |[a, b, q]: [f64; 3], trace: f64| {
            let inverse = 1.0 + a / b;
            [q / trace * inverse, inverse]
        };
        let less = |x: [f64; 3], y: [f64; 3]| core::array::from_fn(|i| x[i] - y[i]);
        let found: Vec<([f64; 3], Vec<[f64; 2]>)> = (0..edges)
            .into_par_iter()
            .map(|e| {
                let mut sum = [0.0; 3];
                let mut by_group = vec![[0.0; 3]; groups];
                for (k, x) in rows(e).enumerate() {
                    for i in 0..3 {
                        sum[i] += x[i];
                        by_group[group(k)][i] += x[i];
                    }
                }
                let all = of(sum, trace);
                let (mut mean, mut square) = ([0.0; 2], 0.0);
                for (k, x) in rows(e).enumerate() {
                    let [ratio, inverse] = of(less(sum, x), trace - by_probe[k]);
                    // Differences from the value with all, so that nothing large cancels.
                    let change = [ratio - all[0], inverse - all[1]];
                    mean = [mean[0] + change[0] / n, mean[1] + change[1] / n];
                    square += change[0] * change[0];
                }
                let own = [0, 1].map(|i| all[i] - (n - 1.0) * mean[i]);
                let variance = (n - 1.0) / n * (square - n * mean[0] * mean[0]).max(0.0);
                let without = (0..groups).map(|g| {
                    let left = of(less(sum, by_group[g]), trace - trace_of[g]);
                    [0, 1].map(|i| own[i] + left[i] - all[i])
                });
                ([own[0], own[1], variance], without.collect())
            })
            .collect();
        let without = (0..groups)
            .map(|g| [0, 1].map(|i| found.iter().map(|x| x.1[g][i]).collect::<Vec<f64>>()));
        Self {
            ratio: found.iter().map(|x| x.0[0]).collect(),
            inverse: found.iter().map(|x| x.0[1]).collect(),
            variance: found.iter().map(|x| x.0[2]).collect(),
            without: without.collect(),
            trace: trace / n,
        }
    }
}
