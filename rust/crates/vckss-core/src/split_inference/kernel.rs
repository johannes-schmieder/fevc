// SPDX-License-Identifier: MIT

//! Laplacian solves and the leave-out kernels of the differenced mover design.
//!
//! With x_i = e_head - e_tail, S = X'X is the weighted firm Laplacian of the mover multigraph.
//! Every quantity used here is invariant to adding a constant to the firm effects of a
//! connected component, so solves on the zero-sum quotient are sufficient.

use cmg::{CmgOptions, CmgPreconditioner, Laplacian, PcgOptions, PcgWorkspace, SolveContext};

use crate::error::{BackendError, ErrorCode, Result};

/// CMG-preconditioned conjugate gradients on a firm Laplacian built from mover edges.
#[derive(Debug)]
pub struct LaplacianSolver {
    graph: Laplacian,
    preconditioner: CmgPreconditioner,
    options: PcgOptions,
    n_firms: usize,
}

impl LaplacianSolver {
    pub fn new(n_firms: usize, tail: &[u32], head: &[u32], tolerance: f64) -> Result<Self> {
        let edges = tail
            .iter()
            .zip(head)
            .map(|(&a, &b)| (a as usize, b as usize, 1.0));
        Self::weighted(n_firms, edges, tolerance)
    }

    /// The solver for the Laplacian of weighted edges (node, node, weight), none a loop.
    pub fn weighted(
        n_firms: usize,
        edges: impl IntoIterator<Item = (usize, usize, f64)>,
        tolerance: f64,
    ) -> Result<Self> {
        let graph = Laplacian::from_edges(n_firms, edges).map_err(cmg_error)?;
        let preconditioner =
            CmgPreconditioner::build(&graph, CmgOptions::default()).map_err(cmg_error)?;
        let options = PcgOptions {
            relative_tolerance: tolerance,
            max_iterations: 5_000,
            ..PcgOptions::default()
        };
        Ok(Self {
            graph,
            preconditioner,
            options,
            n_firms,
        })
    }

    pub fn n_firms(&self) -> usize {
        self.n_firms
    }

    pub fn workspace(&self) -> PcgWorkspace {
        PcgWorkspace::new(&self.preconditioner)
    }

    /// Solve S u = rhs for a component-compatible right-hand side; returns (u, iterations).
    pub fn solve(&self, rhs: &[f64], workspace: &mut PcgWorkspace) -> Result<(Vec<f64>, usize)> {
        let result = cmg::solve_pcg_with(
            &self.graph,
            &self.preconditioner,
            rhs,
            self.options,
            workspace,
            SolveContext::default(),
        )
        .map_err(cmg_error)?;
        let iterations = result.iterations();
        Ok((result.into_solution(), iterations))
    }
}

fn cmg_error(error: cmg::CmgError) -> BackendError {
    BackendError::new(ErrorCode::InvalidInput, "split_solver", format!("{error}"))
}

/// x_i' v for every mover: v[head] - v[tail].
pub fn apply_x(tail: &[u32], head: &[u32], v: &[f64]) -> Vec<f64> {
    tail.iter()
        .zip(head)
        .map(|(&a, &b)| v[b as usize] - v[a as usize])
        .collect()
}

/// X' w in firm space.
pub fn apply_xt(tail: &[u32], head: &[u32], w: &[f64], n_firms: usize) -> Vec<f64> {
    let mut out = vec![0.0; n_firms];
    for ((&a, &b), &value) in tail.iter().zip(head).zip(w) {
        out[b as usize] += value;
        out[a as usize] -= value;
    }
    out
}

/// The leading direction of the firm-variance target (KSS q = 1): A v = lambda S v with
/// v'S v = 1, and sv = S v. The deflated target is A_1 = (I - sv v') A (I - v sv'), which equals
/// A - lambda sv sv' for an exact eigenvector and is positive semidefinite for any v, so that
/// B_1 = B - lambda w w' with w = X v.
#[derive(Clone, Debug)]
pub struct Deflation {
    pub lambda: f64,
    pub v: Vec<f64>,
    pub sv: Vec<f64>,
}

/// The symmetric target defining B = X S^+ A S^+ X' (or B = Q / r for a restriction).
#[derive(Debug)]
pub enum Target {
    /// Person-year-weighted firm variance, A = (diag(n) - n n'/N) / N for firm masses n,
    /// optionally deflated by its leading direction.
    FirmVariance {
        mass: Vec<f64>,
        total: f64,
        deflation: Option<Box<Deflation>>,
    },
    /// Equality restrictions by contraction: firm f of the unrestricted design is firm
    /// map[f] of the restricted design, which is fit on the same rows.
    Equality {
        restricted: Box<LaplacianSolver>,
        map: Vec<u32>,
        rank: usize,
    },
    /// Few general restrictions H0: R beta = 0. z holds S^+ R' row-major (J x r) and ginv
    /// the r x r pseudo-inverse of R S^+ R'.
    LowRank {
        z: Vec<f64>,
        ginv: Vec<f64>,
        r: usize,
        rank: usize,
    },
}

impl Target {
    pub fn firm_variance(mass: Vec<f64>) -> Result<Self> {
        if mass.iter().any(|&m| !m.is_finite() || m < 0.0) {
            return Err(BackendError::invalid(
                "split_target",
                "firm masses must be nonnegative",
            ));
        }
        let total: f64 = mass.iter().sum();
        if total <= 0.0 {
            return Err(BackendError::invalid(
                "split_target",
                "firm masses sum to zero",
            ));
        }
        Ok(Self::FirmVariance {
            mass,
            total,
            deflation: None,
        })
    }

    /// The same firm-variance target deflated by its leading direction.
    pub fn deflated(&self, deflation: Deflation) -> Result<Self> {
        match self {
            Self::FirmVariance { mass, total, .. } => Ok(Self::FirmVariance {
                mass: mass.clone(),
                total: *total,
                deflation: Some(Box::new(deflation)),
            }),
            _ => Err(BackendError::invalid(
                "split_target",
                "only the firm-variance target can be deflated",
            )),
        }
    }

    pub fn deflation(&self) -> Option<&Deflation> {
        match self {
            Self::FirmVariance { deflation, .. } => deflation.as_deref(),
            _ => None,
        }
    }

    /// Phi' x for the factor A = Phi'Phi, Phi'x = N^{-1/2} (sqrt(n) x - n sum(sqrt(n) x) / N)
    /// (undeflated; the projection probes use the same factor).
    pub fn factor_t(&self, x: &[f64]) -> Vec<f64> {
        match self {
            Self::FirmVariance { mass, total, .. } => {
                let sum: f64 = mass.iter().zip(x).map(|(m, v)| m.sqrt() * v).sum();
                let scale = total.sqrt().recip();
                mass.iter()
                    .zip(x)
                    .map(|(m, v)| scale * (m.sqrt() * v - m * sum / total))
                    .collect()
            }
            _ => unreachable!("factor_t is only defined for the firm-variance target"),
        }
    }

    /// Phi u, the transpose of `factor_t`: N^{-1/2} sqrt(n) (u - n'u / N).
    pub fn factor(&self, u: &[f64]) -> Vec<f64> {
        match self {
            Self::FirmVariance { mass, total, .. } => {
                let nu: f64 = mass.iter().zip(u).map(|(m, x)| m * x).sum::<f64>() / total;
                let scale = total.sqrt().recip();
                mass.iter()
                    .zip(u)
                    .map(|(m, x)| scale * m.sqrt() * (x - nu))
                    .collect()
            }
            _ => unreachable!("factor is only defined for the firm-variance target"),
        }
    }

    /// Divisor of the target (1 for components, the restriction rank for tests).
    pub fn rank(&self) -> usize {
        match self {
            Self::FirmVariance { .. } => 1,
            Self::Equality { rank, .. } | Self::LowRank { rank, .. } => *rank,
        }
    }

    pub fn apply_a(&self, u: &[f64]) -> Vec<f64> {
        match self {
            Self::FirmVariance {
                mass,
                total,
                deflation,
            } => {
                let base = |u: &[f64]| -> Vec<f64> {
                    let nu: f64 = mass.iter().zip(u).map(|(m, x)| m * x).sum();
                    mass.iter()
                        .zip(u)
                        .map(|(m, x)| (m * x - m * nu / total) / total)
                        .collect()
                };
                match deflation {
                    None => base(u),
                    Some(d) => {
                        let c: f64 = d.sv.iter().zip(u).map(|(a, b)| a * b).sum();
                        let u1: Vec<f64> = u.iter().zip(&d.v).map(|(x, v)| x - c * v).collect();
                        let mut a = base(&u1);
                        let e: f64 = d.v.iter().zip(&a).map(|(x, y)| x * y).sum();
                        a.iter_mut().zip(&d.sv).for_each(|(x, s)| *x -= e * s);
                        a
                    }
                }
            }
            _ => unreachable!("apply_a is only defined for the firm-variance target"),
        }
    }

    pub fn quad_a(&self, u: &[f64]) -> f64 {
        match self {
            Self::FirmVariance {
                mass,
                total,
                deflation,
            } => {
                let base = |u: &[f64]| -> f64 {
                    let nu: f64 = mass.iter().zip(u).map(|(m, x)| m * x).sum();
                    let nuu: f64 = mass.iter().zip(u).map(|(m, x)| m * x * x).sum();
                    (nuu - nu * nu / total) / total
                };
                match deflation {
                    None => base(u),
                    Some(d) => {
                        let c: f64 = d.sv.iter().zip(u).map(|(a, b)| a * b).sum();
                        let u1: Vec<f64> = u.iter().zip(&d.v).map(|(x, v)| x - c * v).collect();
                        base(&u1)
                    }
                }
            }
            _ => unreachable!(),
        }
    }
}

/// The design, its solver and one target: everything needed to apply P, B and C.
#[derive(Debug)]
pub struct KernelContext<'a> {
    pub tail: &'a [u32],
    pub head: &'a [u32],
    pub solver: &'a LaplacianSolver,
    pub target: &'a Target,
}

/// Row-specific vectors that give B_ml and M_ml for any l in O(1) (or O(r)).
#[derive(Debug)]
pub struct RowKernel {
    pub u: Vec<f64>,
    w: Vec<f64>,
    pub p_mm: f64,
    pub b_mm: f64,
    pub solves: usize,
    pub iterations: usize,
}

impl KernelContext<'_> {
    pub fn n(&self) -> usize {
        self.tail.len()
    }

    fn unit_rhs(&self, m: usize) -> Vec<f64> {
        let mut rhs = vec![0.0; self.solver.n_firms()];
        rhs[self.head[m] as usize] += 1.0;
        rhs[self.tail[m] as usize] -= 1.0;
        rhs
    }

    /// Solve for the vectors of row m (one or two solves depending on the target).
    pub fn row(
        &self,
        m: usize,
        ws: &mut PcgWorkspace,
        ws_r: Option<&mut PcgWorkspace>,
    ) -> Result<RowKernel> {
        let (u, it0) = self.solver.solve(&self.unit_rhs(m), ws)?;
        let (h, t) = (self.head[m] as usize, self.tail[m] as usize);
        let p_mm = u[h] - u[t];
        match self.target {
            Target::FirmVariance { .. } => {
                let au = self.target.apply_a(&u);
                let b_mm = self.target.quad_a(&u);
                let (w, it1) = self.solver.solve(&au, ws)?;
                Ok(RowKernel {
                    u,
                    w,
                    p_mm,
                    b_mm,
                    solves: 2,
                    iterations: it0 + it1,
                })
            }
            Target::Equality {
                restricted,
                map,
                rank,
            } => {
                let mut rhs = vec![0.0; restricted.n_firms()];
                rhs[map[h] as usize] += 1.0;
                rhs[map[t] as usize] -= 1.0;
                let ws_r = ws_r.ok_or_else(|| {
                    BackendError::invalid("split_kernel", "restricted workspace missing")
                })?;
                let (w, it1) = restricted.solve(&rhs, ws_r)?;
                let pr_mm = w[map[h] as usize] - w[map[t] as usize];
                let b_mm = (p_mm - pr_mm) / *rank as f64;
                Ok(RowKernel {
                    u,
                    w,
                    p_mm,
                    b_mm,
                    solves: 2,
                    iterations: it0 + it1,
                })
            }
            Target::LowRank { z, ginv, r, rank } => {
                let zx: Vec<f64> = (0..*r).map(|j| z[h * r + j] - z[t * r + j]).collect();
                let c: Vec<f64> = (0..*r)
                    .map(|a| (0..*r).map(|b| ginv[a * r + b] * zx[b]).sum())
                    .collect();
                let b_mm = zx.iter().zip(&c).map(|(x, y)| x * y).sum::<f64>() / *rank as f64;
                Ok(RowKernel {
                    u,
                    w: c,
                    p_mm,
                    b_mm,
                    solves: 1,
                    iterations: it0,
                })
            }
        }
    }

    /// Diagonal-only row: P_mm and B_mm (the low-rank and firm-variance targets need one solve).
    pub fn diagonal(
        &self,
        m: usize,
        ws: &mut PcgWorkspace,
        ws_r: Option<&mut PcgWorkspace>,
    ) -> Result<(f64, f64, usize)> {
        match self.target {
            Target::FirmVariance { .. } => {
                let (u, it) = self.solver.solve(&self.unit_rhs(m), ws)?;
                let (h, t) = (self.head[m] as usize, self.tail[m] as usize);
                Ok((u[h] - u[t], self.target.quad_a(&u), it))
            }
            _ => {
                let row = self.row(m, ws, ws_r)?;
                Ok((row.p_mm, row.b_mm, row.iterations))
            }
        }
    }

    /// B_ml and M_ml from the row vectors of m.
    #[inline]
    pub fn entries(&self, row: &RowKernel, m: usize, l: usize) -> (f64, f64) {
        let (h, t) = (self.head[l] as usize, self.tail[l] as usize);
        let p = row.u[h] - row.u[t];
        let mm = if l == m { 1.0 - p } else { -p };
        let b = match self.target {
            Target::FirmVariance { .. } => row.w[h] - row.w[t],
            Target::Equality { map, rank, .. } => {
                (p - (row.w[map[h] as usize] - row.w[map[t] as usize])) / *rank as f64
            }
            Target::LowRank { z, r, rank, .. } => {
                let mut s = 0.0;
                for j in 0..*r {
                    s += (z[h * r + j] - z[t * r + j]) * row.w[j];
                }
                s / *rank as f64
            }
        };
        (b, mm)
    }

    /// P v = X S^+ X' v.
    pub fn apply_p(&self, v: &[f64], ws: &mut PcgWorkspace) -> Result<(Vec<f64>, Vec<f64>)> {
        let rhs = apply_xt(self.tail, self.head, v, self.solver.n_firms());
        let (u, _) = self.solver.solve(&rhs, ws)?;
        Ok((apply_x(self.tail, self.head, &u), u))
    }

    /// B v, reusing u = S^+ X' v when supplied.
    pub fn apply_b(
        &self,
        v: &[f64],
        u: &[f64],
        ws: &mut PcgWorkspace,
        ws_r: Option<&mut PcgWorkspace>,
    ) -> Result<Vec<f64>> {
        match self.target {
            Target::FirmVariance { .. } => {
                let (w, _) = self.solver.solve(&self.target.apply_a(u), ws)?;
                Ok(apply_x(self.tail, self.head, &w))
            }
            Target::Equality {
                restricted,
                map,
                rank,
            } => {
                let mut rhs = vec![0.0; restricted.n_firms()];
                for (k, &value) in v.iter().enumerate() {
                    rhs[map[self.head[k] as usize] as usize] += value;
                    rhs[map[self.tail[k] as usize] as usize] -= value;
                }
                let ws_r = ws_r.ok_or_else(|| {
                    BackendError::invalid("split_kernel", "restricted workspace missing")
                })?;
                let (w, _) = restricted.solve(&rhs, ws_r)?;
                let pv = apply_x(self.tail, self.head, u);
                Ok((0..v.len())
                    .map(|k| {
                        let (h, t) = (
                            map[self.head[k] as usize] as usize,
                            map[self.tail[k] as usize] as usize,
                        );
                        (pv[k] - (w[h] - w[t])) / *rank as f64
                    })
                    .collect())
            }
            Target::LowRank { z, ginv, r, rank } => {
                // B v = X Z G^+ Z' X' v / rank
                let xt = apply_xt(self.tail, self.head, v, self.solver.n_firms());
                let mut zt = vec![0.0; *r];
                for f in 0..self.solver.n_firms() {
                    for j in 0..*r {
                        zt[j] += z[f * r + j] * xt[f];
                    }
                }
                let c: Vec<f64> = (0..*r)
                    .map(|a| (0..*r).map(|b| ginv[a * r + b] * zt[b]).sum())
                    .collect();
                Ok((0..v.len())
                    .map(|k| {
                        let (h, t) = (self.head[k] as usize, self.tail[k] as usize);
                        (0..*r)
                            .map(|j| (z[h * r + j] - z[t * r + j]) * c[j])
                            .sum::<f64>()
                            / *rank as f64
                    })
                    .collect())
            }
        }
    }

    /// C v = B v - (D M v + M D v) / 2 with diagonal D.
    pub fn apply_c(
        &self,
        v: &[f64],
        d: &[f64],
        ws: &mut PcgWorkspace,
        ws_r: Option<&mut PcgWorkspace>,
    ) -> Result<Vec<f64>> {
        let (pv, u) = self.apply_p(v, ws)?;
        let bv = self.apply_b(v, &u, ws, ws_r)?;
        let dv: Vec<f64> = v.iter().zip(d).map(|(x, y)| x * y).collect();
        let (pdv, _) = self.apply_p(&dv, ws)?;
        Ok((0..v.len())
            .map(|k| {
                let mv = v[k] - pv[k];
                let mdv = dv[k] - pdv[k];
                bv[k] - 0.5 * (d[k] * mv + mdv)
            })
            .collect())
    }
}

/// Submitted and effective rank of a user restriction, with its estimability check.
#[derive(Clone, Debug)]
pub struct RestrictionRank {
    pub submitted_rows: usize,
    pub rank: usize,
    /// Largest component sum of a restriction row relative to its absolute sum.
    pub max_component_imbalance: f64,
}

impl Target {
    /// General restrictions H0: R beta = 0 on firm effects, from triplets (row, firm, weight).
    ///
    /// Estimable rows annihilate the unidentified directions of the differenced design, which
    /// are the constants on each connected component; such rows sum to zero within every
    /// component. Redundant rows are allowed; the rank of R S^+ R' is the effective rank.
    pub fn low_rank(
        solver: &LaplacianSolver,
        component: &[u32],
        triplets: &[(usize, usize, f64)],
        rows: usize,
        rtol: f64,
    ) -> Result<(Self, RestrictionRank)> {
        let j = solver.n_firms();
        if rows == 0 {
            return Err(BackendError::invalid(
                "split_restriction",
                "no restriction rows",
            ));
        }
        let mut dense = vec![0.0; rows * j];
        for &(r, f, w) in triplets {
            if r >= rows || f >= j || !w.is_finite() {
                return Err(BackendError::invalid(
                    "split_restriction",
                    "invalid restriction triplet",
                ));
            }
            dense[r * j + f] += w;
        }
        let n_comp = component.iter().map(|&c| c as usize + 1).max().unwrap_or(0);
        let mut imbalance = 0.0_f64;
        for r in 0..rows {
            let mut sums = vec![0.0; n_comp];
            let mut abs = 0.0;
            for f in 0..j {
                sums[component[f] as usize] += dense[r * j + f];
                abs += dense[r * j + f].abs();
            }
            if abs == 0.0 {
                continue;
            }
            for s in sums {
                imbalance = imbalance.max(s.abs() / abs);
            }
        }
        if imbalance > 1e-10 {
            return Err(BackendError::new(
                ErrorCode::InvalidInput,
                "split_restriction",
                format!("restriction is not estimable (component imbalance {imbalance:.3e})"),
            ));
        }
        let mut ws = solver.workspace();
        let mut z = vec![0.0; j * rows];
        for r in 0..rows {
            let (col, _) = solver.solve(&dense[r * j..(r + 1) * j], &mut ws)?;
            for f in 0..j {
                z[f * rows + r] = col[f];
            }
        }
        let mut g = vec![0.0; rows * rows];
        for a in 0..rows {
            for b in 0..rows {
                g[a * rows + b] = (0..j).map(|f| dense[a * j + f] * z[f * rows + b]).sum();
            }
        }
        for a in 0..rows {
            for b in a + 1..rows {
                let v = 0.5 * (g[a * rows + b] + g[b * rows + a]);
                g[a * rows + b] = v;
                g[b * rows + a] = v;
            }
        }
        let (ginv, rank) = super::inference::symmetric_pinv(&g, rows, rtol);
        if rank == 0 {
            return Err(BackendError::invalid(
                "split_restriction",
                "restriction has rank zero",
            ));
        }
        Ok((
            Self::LowRank {
                z,
                ginv,
                r: rows,
                rank,
            },
            RestrictionRank {
                submitted_rows: rows,
                rank,
                max_component_imbalance: imbalance,
            },
        ))
    }
}
