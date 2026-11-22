// SPDX-License-Identifier: MIT

//! Match-independent variance bounds for the two-period levels design (exact, uncentered).
//!
//! Model: y_wt = alpha_w + psi_{j(w,t)} + e_wt, two unit-weight records per worker. Errors are
//! independent across full worker-firm matches and arbitrary within a match: a stayer's two
//! records form one match, a mover's two records are two matches. The point estimates are the
//! record-deletion KSS estimates y'C_k y. With two unit-weight records per worker the
//! within-worker coefficient is A_ww / 2, so the firm variance and the worker-firm covariance
//! are match-hollow on every population, and the worker variance is match-hollow exactly on
//! populations without single-match workers (here: movers). The all-worker worker variance is
//! reported as a reference point only; no unbiased quadratic estimator of it exists under
//! these assumptions.
//!
//! For match-hollow kernels and predictions b_g built without a wage of match g,
//!     U_kl = sum_g s_gk s_gl,   s_gk = 2 (C_k y)_g'(y_g - b_g),
//! satisfies E[U] - Cov(T) >= 0. A mover record is predicted by the whole-match leave-out fit
//! (its residual is the leave-out residual of the worker's wage change), optionally blended
//! with a center by a fixed weight; a stayer match, whose deletion loses its worker effect, by
//! a center built from other workers. sqrt(U_kk) is an estimated conservative scale:
//! conservative in expectation, which by itself is not confidence-interval coverage.
//!
//! All operators reduce to solves on the firm Laplacian of the mover graph: the fit of a record
//! vector, X S^+ c for a coefficient-space vector, and one solve per mover for the kernel
//! diagonals B_ii.

use rayon::prelude::*;
use std::time::Instant;

use super::driver::leave_one_out_set;
use super::inference::critical_upper;
use super::kernel::LaplacianSolver;
use crate::error::{BackendError, ErrorCode, Result};
use crate::parallel::compensated_sum;

/// Two-period worker rows in levels.
#[derive(Clone, Debug)]
pub struct LevelRows<'a> {
    pub firm1: &'a [u32],
    pub firm2: &'a [u32],
    pub y1: &'a [f64],
    pub y2: &'a [f64],
    pub n_firms: usize,
}

/// Center for single-match workers and for the fixed blend: the mean wage of the other
/// matches at the same firm, or of all other matches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Center {
    Coworker,
    Grand,
}

#[derive(Clone, Copy, Debug)]
pub struct MatchBoundOptions {
    pub tolerance: f64,
    /// Remove the full-sample year coefficient once (held fixed; results are conditional).
    pub year_offset: bool,
    /// Weight of the whole-match leave-out fit in a mover record's prediction (1: the fit).
    pub fit_weight: f64,
    /// Design-only leverage shrinkage: the fit weight of a mover's records is multiplied by
    /// (1 - p) / ((1 - p) + shrink * p), p the leave-out leverage of its wage change, because
    /// the leave-out fit's error grows like p / (1 - p). Zero turns it off. The weights use
    /// no outcome, so the bound's proof is unchanged.
    pub shrink: f64,
    pub center: Center,
    /// Two-match refinement for movers (used when `fit_weight` is 1); 1 is the plain bound.
    pub eta: f64,
    pub alpha: f64,
    pub point_only: bool,
}

impl Default for MatchBoundOptions {
    fn default() -> Self {
        Self {
            tolerance: 1e-10,
            year_offset: false,
            fit_weight: 1.0,
            shrink: 0.0,
            center: Center::Coworker,
            eta: 1.0,
            alpha: 0.05,
            point_only: false,
        }
    }
}

/// Kernel order of every per-kernel array. The last is a reference point only.
pub const KERNEL_NAMES: [&str; 6] = [
    "firm_all",
    "sorting_all",
    "worker_movers",
    "firm_movers",
    "sorting_movers",
    "worker_all",
];
/// Kernels that enter the joint bound (the first five).
pub const BOUNDED: usize = 5;

#[derive(Clone, Debug, Default)]
pub struct MatchBoundOutput {
    pub estimate: [f64; 6],
    /// Largest within-match coefficient |C_il| (stayer matches): the hollowness certificate.
    pub within_match: [f64; 6],
    pub eligible: [bool; 6],
    /// Largest relative error of the signal identity y = X beta => y'Cy = beta'A beta.
    pub signal_error: f64,
    /// Joint bound over the first five kernels (row-major 5 x 5); NaN when point-only.
    pub bound: [f64; 25],
    /// Variance of the sum on movers: estimate and bound through the contrast (1, 1, 2).
    pub sum_movers: (f64, f64),
    pub critical: f64,
    pub movers: usize,
    pub stayers: usize,
    pub firms: usize,
    pub year_offset: f64,
    pub keep: Vec<bool>,
    pub seconds_design: f64,
    pub seconds_diagonals: f64,
    pub seconds_scores: f64,
    pub seconds_bound: f64,
    pub seconds: f64,
    pub solves: usize,
}

/// A record vector: movers' first and second records, stayers' first and second records.
#[derive(Clone, Debug)]
struct Rec {
    m1: Vec<f64>,
    m2: Vec<f64>,
    s1: Vec<f64>,
    s2: Vec<f64>,
}

impl Rec {
    fn zeros(nm: usize, ns: usize) -> Self {
        Self {
            m1: vec![0.0; nm],
            m2: vec![0.0; nm],
            s1: vec![0.0; ns],
            s2: vec![0.0; ns],
        }
    }

    fn dot(&self, o: &Rec) -> f64 {
        let t: Vec<f64> = self
            .m1
            .iter()
            .zip(&o.m1)
            .chain(self.m2.iter().zip(&o.m2))
            .chain(self.s1.iter().zip(&o.s1))
            .chain(self.s2.iter().zip(&o.s2))
            .map(|(a, b)| a * b)
            .collect();
        compensated_sum(&t)
    }

    fn times(&self, o: &Rec) -> Rec {
        let f =
            |a: &[f64], b: &[f64]| -> Vec<f64> { a.iter().zip(b).map(|(x, y)| x * y).collect() };
        Rec {
            m1: f(&self.m1, &o.m1),
            m2: f(&self.m2, &o.m2),
            s1: f(&self.s1, &o.s1),
            s2: f(&self.s2, &o.s2),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Comp {
    Worker,
    Firm,
    Sorting,
}

#[derive(Clone, Copy, PartialEq)]
enum Pop {
    All,
    Movers,
}

const SPEC: [(Comp, Pop); 6] = [
    (Comp::Firm, Pop::All),
    (Comp::Sorting, Pop::All),
    (Comp::Worker, Pop::Movers),
    (Comp::Firm, Pop::Movers),
    (Comp::Sorting, Pop::Movers),
    (Comp::Worker, Pop::All),
];

struct Design<'a> {
    nf: usize,
    t: Vec<u32>,
    h: Vec<u32>,
    f: Vec<u32>,
    /// Records at each firm from movers; stayer workers at each firm.
    m_mov: Vec<f64>,
    n_stay: Vec<f64>,
    solver: &'a LaplacianSolver,
}

struct Beta {
    alpha_m: Vec<f64>,
    alpha_s: Vec<f64>,
    psi: Vec<f64>,
}

impl Design<'_> {
    fn nm(&self) -> usize {
        self.t.len()
    }
    fn ns(&self) -> usize {
        self.f.len()
    }
    fn n_pop(&self, pop: Pop) -> f64 {
        match pop {
            Pop::All => 2.0 * (self.nm() + self.ns()) as f64,
            Pop::Movers => 2.0 * self.nm() as f64,
        }
    }
    /// Records of the population at each firm.
    fn mass(&self, pop: Pop) -> Vec<f64> {
        match pop {
            Pop::Movers => self.m_mov.clone(),
            Pop::All => self
                .m_mov
                .iter()
                .zip(&self.n_stay)
                .map(|(a, b)| a + 2.0 * b)
                .collect(),
        }
    }

    fn solve(&self, rhs: &[f64]) -> Result<Vec<f64>> {
        let mut ws = self.solver.workspace();
        Ok(self.solver.solve(rhs, &mut ws)?.0)
    }

    /// Least-squares coefficients of a record vector (a gauge of the null direction).
    fn beta(&self, v: &Rec) -> Result<Beta> {
        let mut rhs = vec![0.0; self.nf];
        for m in 0..self.nm() {
            let d = v.m2[m] - v.m1[m];
            rhs[self.h[m] as usize] += d;
            rhs[self.t[m] as usize] -= d;
        }
        let psi = self.solve(&rhs)?;
        let alpha_m = (0..self.nm())
            .map(|m| {
                0.5 * (v.m1[m] + v.m2[m])
                    - 0.5 * (psi[self.t[m] as usize] + psi[self.h[m] as usize])
            })
            .collect();
        let alpha_s = (0..self.ns())
            .map(|s| 0.5 * (v.s1[s] + v.s2[s]) - psi[self.f[s] as usize])
            .collect();
        Ok(Beta {
            alpha_m,
            alpha_s,
            psi,
        })
    }

    /// Fitted values P v.
    fn fitted(&self, v: &Rec) -> Result<Rec> {
        let b = self.beta(v)?;
        let mut out = Rec::zeros(self.nm(), self.ns());
        for m in 0..self.nm() {
            let mean = 0.5 * (v.m1[m] + v.m2[m]);
            let delta = b.psi[self.h[m] as usize] - b.psi[self.t[m] as usize];
            out.m1[m] = mean - 0.5 * delta;
            out.m2[m] = mean + 0.5 * delta;
        }
        for s in 0..self.ns() {
            let mean = 0.5 * (v.s1[s] + v.s2[s]);
            out.s1[s] = mean;
            out.s2[s] = mean;
        }
        Ok(out)
    }

    /// c = A_k beta in coefficient space: (worker part for movers, for stayers, firm part).
    fn target(&self, comp: Comp, pop: Pop, b: &Beta) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
        let n = self.n_pop(pop);
        let mass = self.mass(pop);
        let stay = pop == Pop::All;
        let abar = (2.0 * b.alpha_m.iter().sum::<f64>()
            + if stay {
                2.0 * b.alpha_s.iter().sum::<f64>()
            } else {
                0.0
            })
            / n;
        let pbar = mass.iter().zip(&b.psi).map(|(m, p)| m * p).sum::<f64>() / n;
        let (mut ca_m, mut ca_s, mut cp) = (
            vec![0.0; self.nm()],
            vec![0.0; self.ns()],
            vec![0.0; self.nf],
        );
        match comp {
            Comp::Worker => {
                for m in 0..self.nm() {
                    ca_m[m] = 2.0 * (b.alpha_m[m] - abar) / n;
                }
                if stay {
                    for s in 0..self.ns() {
                        ca_s[s] = 2.0 * (b.alpha_s[s] - abar) / n;
                    }
                }
            }
            Comp::Firm => {
                for j in 0..self.nf {
                    cp[j] = mass[j] * (b.psi[j] - pbar) / n;
                }
            }
            Comp::Sorting => {
                for m in 0..self.nm() {
                    let (t, h) = (self.t[m] as usize, self.h[m] as usize);
                    ca_m[m] = 0.5 * (b.psi[t] + b.psi[h] - 2.0 * pbar) / n;
                    let a = 0.5 * (b.alpha_m[m] - abar) / n;
                    cp[t] += a;
                    cp[h] += a;
                }
                if stay {
                    for s in 0..self.ns() {
                        let j = self.f[s] as usize;
                        ca_s[s] = (b.psi[j] - pbar) / n;
                        cp[j] += (b.alpha_s[s] - abar) / n;
                    }
                }
            }
        }
        (ca_m, ca_s, cp)
    }

    /// X S^+ c for a coefficient-space vector c orthogonal to the null direction.
    fn xsinv(&self, ca_m: &[f64], ca_s: &[f64], cp: &[f64]) -> Result<Rec> {
        let mut rhs = cp.to_vec();
        for m in 0..self.nm() {
            rhs[self.t[m] as usize] -= 0.5 * ca_m[m];
            rhs[self.h[m] as usize] -= 0.5 * ca_m[m];
        }
        for s in 0..self.ns() {
            rhs[self.f[s] as usize] -= ca_s[s];
        }
        // (L / 2) t = rhs for the firm part; the worker part follows record by record.
        let t = self.solve(&rhs)?;
        let mut out = Rec::zeros(self.nm(), self.ns());
        for m in 0..self.nm() {
            let delta = 2.0 * (t[self.h[m] as usize] - t[self.t[m] as usize]);
            out.m1[m] = 0.5 * ca_m[m] - 0.5 * delta;
            out.m2[m] = 0.5 * ca_m[m] + 0.5 * delta;
        }
        for s in 0..self.ns() {
            out.s1[s] = 0.5 * ca_s[s];
            out.s2[s] = 0.5 * ca_s[s];
        }
        Ok(out)
    }

    /// beta'A_k beta for explicit coefficients (the signal identity's right-hand side).
    fn quadratic(&self, comp: Comp, pop: Pop, b: &Beta) -> f64 {
        let (ca_m, ca_s, cp) = self.target(comp, pop, b);
        ca_m.iter().zip(&b.alpha_m).map(|(a, b)| a * b).sum::<f64>()
            + ca_s.iter().zip(&b.alpha_s).map(|(a, b)| a * b).sum::<f64>()
            + cp.iter().zip(&b.psi).map(|(a, b)| a * b).sum::<f64>()
    }
}

/// Exact diagonals B_k,ii / M_ii of every kernel and the mover leverages of the wage change.
struct Diagonals {
    d: Vec<Rec>,
    leverage: Vec<f64>,
    solves: usize,
}

fn diagonals(dz: &Design<'_>) -> Result<Diagonals> {
    let (nm, ns, nf) = (dz.nm(), dz.ns(), dz.nf);
    let mass = [dz.mass(Pop::All), dz.mass(Pop::Movers)];
    let n_pop = [dz.n_pop(Pop::All), dz.n_pop(Pop::Movers)];
    // Movers on one firm pair share the solve g = L^+ (e_b - e_a) up to sign: one solve per
    // distinct pair, in the orientation a < b.
    let mut pairs: Vec<(u32, u32)> = (0..nm)
        .map(|m| (dz.t[m].min(dz.h[m]), dz.t[m].max(dz.h[m])))
        .collect();
    pairs.sort_unstable();
    pairs.dedup();
    // Per pair: leverage p, (g_a + g_b) / 2, sum_j n_stay_j g_j^2, and for each population
    // sum_j m_j g_j and sum_j m_j g_j^2.
    let solved: Vec<Result<[f64; 7]>> = pairs
        .par_iter()
        .map_init(
            || (dz.solver.workspace(), vec![0.0; nf]),
            |(ws, rhs), &(a, b)| -> Result<[f64; 7]> {
                let (a, b) = (a as usize, b as usize);
                rhs[b] = 1.0;
                rhs[a] = -1.0;
                let (g, _) = dz.solver.solve(rhs, ws)?;
                rhs[b] = 0.0;
                rhs[a] = 0.0;
                let p = g[b] - g[a];
                if !(p < 1.0 - 1e-9) {
                    return Err(BackendError::invalid(
                        "match_bound",
                        "a mover has no leave-one-out prediction (bridge)",
                    ));
                }
                let stay: f64 = (0..nf).map(|j| dz.n_stay[j] * g[j] * g[j]).sum();
                let dot = |w: &[f64]| -> (f64, f64) {
                    w.iter()
                        .zip(&g)
                        .fold((0.0, 0.0), |acc, (m, x)| (acc.0 + m * x, acc.1 + m * x * x))
                };
                let (mg_all, mg2_all) = dot(&mass[0]);
                let (mg_mov, mg2_mov) = dot(&mass[1]);
                Ok([
                    p,
                    0.5 * (g[a] + g[b]),
                    stay,
                    mg_all,
                    mg2_all,
                    mg_mov,
                    mg2_mov,
                ])
            },
        )
        .collect();
    let mut scalars = Vec::with_capacity(pairs.len());
    for r in solved {
        scalars.push(r?);
    }
    let rows: Vec<(f64, [f64; 12])> = (0..nm)
        .into_par_iter()
        .map(|m| {
            let key = (dz.t[m].min(dz.h[m]), dz.t[m].max(dz.h[m]));
            let v = scalars[pairs.binary_search(&key).expect("pair")];
            // The mover's own solve is +g when it moves a -> b and -g otherwise.
            let sign = if dz.t[m] < dz.h[m] { 1.0 } else { -1.0 };
            let (p, qg, stay) = (v[0], sign * v[1], v[2]);
            // sum over movers of ((g_t + g_h) / 2)^2. With L g = x_m, g'L g = p and
            // sum_k g_t g_h = (sum_j m_j g_j^2 - p) / 2, so the sum needs O(firms) work.
            let cross = 0.5 * v[6] - 0.25 * p;
            let gqg = [cross + stay, cross];
            let mg = [sign * v[3], sign * v[5]];
            let mg2 = [v[4], v[6]];
            let mut out = [0.0; 12];
            for (k, &(comp, pop)) in SPEC.iter().enumerate() {
                let q = if pop == Pop::All { 0 } else { 1 };
                let n = n_pop[q];
                for (r, sigma) in [(0, -1.0), (1, 1.0)] {
                    let sv = 1.0 - sigma * mg[q];
                    let sf = sigma * mg[q];
                    let b = match comp {
                        Comp::Worker => (2.0 * (gqg[q] + 0.25 - sigma * qg) - sv * sv / n) / n,
                        Comp::Firm => (mg2[q] - sf * sf / n) / n,
                        Comp::Sorting => (sigma * qg - 2.0 * gqg[q] - sv * sf / n) / n,
                    };
                    out[2 * k + r] = b / (0.5 * (1.0 - p));
                }
            }
            (p, out)
        })
        .collect();
    let mut d: Vec<Rec> = (0..6).map(|_| Rec::zeros(nm, ns)).collect();
    let mut leverage = vec![0.0; nm];
    for (m, (p, out)) in rows.into_iter().enumerate() {
        leverage[m] = p;
        for k in 0..6 {
            d[k].m1[m] = out[2 * k];
            d[k].m2[m] = out[2 * k + 1];
        }
    }
    // A stayer record: beta-hat of its indicator is half its worker dummy, M_ii = 1/2.
    if ns > 0 {
        let n = dz.n_pop(Pop::All);
        let value = (0.5 - 1.0 / n) / n / 0.5;
        d[5].s1.iter_mut().for_each(|v| *v = value);
        d[5].s2.iter_mut().for_each(|v| *v = value);
    }
    Ok(Diagonals {
        d,
        leverage,
        solves: pairs.len(),
    })
}

/// Scores C_k y = B_k y - (D_k e + M (D_k y)) / 2 for every kernel.
fn kernel_scores(
    dz: &Design<'_>,
    diag: &Diagonals,
    y: &Rec,
    e: &Rec,
    b: &Beta,
) -> Result<Vec<Rec>> {
    SPEC.iter()
        .enumerate()
        .map(|(k, &(comp, pop))| -> Result<Rec> {
            let (ca_m, ca_s, cp) = dz.target(comp, pop, b);
            let by = dz.xsinv(&ca_m, &ca_s, &cp)?;
            let dy = diag.d[k].times(y);
            let pdy = dz.fitted(&dy)?;
            let de = diag.d[k].times(e);
            let f = |by: &[f64], de: &[f64], dy: &[f64], pdy: &[f64]| -> Vec<f64> {
                (0..by.len())
                    .map(|i| by[i] - 0.5 * (de[i] + dy[i] - pdy[i]))
                    .collect()
            };
            Ok(Rec {
                m1: f(&by.m1, &de.m1, &dy.m1, &pdy.m1),
                m2: f(&by.m2, &de.m2, &dy.m2, &pdy.m2),
                s1: f(&by.s1, &de.s1, &dy.s1, &pdy.s1),
                s2: f(&by.s2, &de.s2, &dy.s2, &pdy.s2),
            })
        })
        .collect()
}

fn residuals(dz: &Design<'_>, y: &Rec, b: &Beta) -> Rec {
    let mut e = Rec::zeros(dz.nm(), dz.ns());
    for m in 0..dz.nm() {
        let r = 0.5 * ((y.m2[m] - y.m1[m]) - (b.psi[dz.h[m] as usize] - b.psi[dz.t[m] as usize]));
        e.m1[m] = -r;
        e.m2[m] = r;
    }
    for s in 0..dz.ns() {
        let r = 0.5 * (y.s2[s] - y.s1[s]);
        e.s1[s] = -r;
        e.s2[s] = r;
    }
    e
}

/// Point estimates, certificates and the joint match-independent bound.
pub fn match_bounds(w: &LevelRows<'_>, options: MatchBoundOptions) -> Result<MatchBoundOutput> {
    let start = Instant::now();
    let n = w.y1.len();
    if w.firm1.len() != n || w.firm2.len() != n || w.y2.len() != n {
        return Err(BackendError::invalid(
            "match_bound",
            "worker columns differ in length",
        ));
    }
    if w.firm1
        .iter()
        .chain(w.firm2)
        .any(|&f| f as usize >= w.n_firms)
        || w.y1.iter().chain(w.y2).any(|v| !v.is_finite())
    {
        return Err(BackendError::invalid(
            "match_bound",
            "invalid firm index or nonfinite outcome",
        ));
    }
    if !(options.fit_weight >= 0.0 && options.fit_weight <= 1.0)
        || !(options.eta > 0.0)
        || !(options.shrink >= 0.0)
    {
        return Err(BackendError::invalid(
            "match_bound",
            "fit weight must lie in [0, 1], eta must be positive and shrink nonnegative",
        ));
    }
    // Leave-one-out connected set of the mover graph; stayers at retained firms.
    let movers: Vec<usize> = (0..n).filter(|&i| w.firm1[i] != w.firm2[i]).collect();
    if movers.is_empty() {
        return Err(BackendError::new(
            ErrorCode::InvalidInput,
            "match_bound",
            "no movers",
        ));
    }
    let t0: Vec<u32> = movers.iter().map(|&i| w.firm1[i]).collect();
    let h0: Vec<u32> = movers.iter().map(|&i| w.firm2[i]).collect();
    let (keep_m, map, nf) = leave_one_out_set(w.n_firms, &t0, &h0);
    let mut keep = vec![false; n];
    let (mut t, mut h, mut ym1, mut ym2) = (vec![], vec![], vec![], vec![]);
    for (k, &i) in movers.iter().enumerate() {
        if keep_m[k] {
            keep[i] = true;
            t.push(map[t0[k] as usize]);
            h.push(map[h0[k] as usize]);
            ym1.push(w.y1[i]);
            ym2.push(w.y2[i]);
        }
    }
    if t.is_empty() {
        return Err(BackendError::new(
            ErrorCode::InvalidInput,
            "match_bound",
            "no movers in the connected set",
        ));
    }
    let (mut f, mut ys1, mut ys2) = (vec![], vec![], vec![]);
    for i in 0..n {
        if w.firm1[i] == w.firm2[i] && map[w.firm1[i] as usize] != u32::MAX {
            keep[i] = true;
            f.push(map[w.firm1[i] as usize]);
            ys1.push(w.y1[i]);
            ys2.push(w.y2[i]);
        }
    }
    let (nm, ns) = (t.len(), f.len());
    let solver = LaplacianSolver::new(nf, &t, &h, options.tolerance)?;
    let mut m_mov = vec![0.0; nf];
    for m in 0..nm {
        m_mov[t[m] as usize] += 1.0;
        m_mov[h[m] as usize] += 1.0;
    }
    let mut n_stay = vec![0.0; nf];
    for &j in &f {
        n_stay[j as usize] += 1.0;
    }
    let dz = Design {
        nf,
        t,
        h,
        f,
        m_mov,
        n_stay,
        solver: &solver,
    };
    let mut y = Rec {
        m1: ym1,
        m2: ym2,
        s1: ys1,
        s2: ys2,
    };
    let mut solves = 0_usize;
    // Fixed full-sample year coefficient: the constant of the wage changes given the firm
    // effects (Frisch-Waugh over all retained workers), removed from second-period wages.
    let mut offset = 0.0;
    if options.year_offset {
        let ones = Rec {
            m1: vec![0.0; nm],
            m2: vec![1.0; nm],
            s1: vec![0.0; ns],
            s2: vec![1.0; ns],
        };
        let pone = dz.fitted(&ones)?;
        let py = dz.fitted(&y)?;
        // Residualized change of the year dummy and of the outcome, record by record.
        let num: f64 = (0..nm)
            .map(|m| {
                (ones.m2[m] - pone.m2[m]) * (y.m2[m] - py.m2[m])
                    + (ones.m1[m] - pone.m1[m]) * (y.m1[m] - py.m1[m])
            })
            .sum::<f64>()
            + (0..ns)
                .map(|s| {
                    (ones.s2[s] - pone.s2[s]) * (y.s2[s] - py.s2[s])
                        + (ones.s1[s] - pone.s1[s]) * (y.s1[s] - py.s1[s])
                })
                .sum::<f64>();
        let den: f64 = (0..nm)
            .map(|m| (ones.m2[m] - pone.m2[m]).powi(2) + (ones.m1[m] - pone.m1[m]).powi(2))
            .sum::<f64>()
            + (0..ns)
                .map(|s| (ones.s2[s] - pone.s2[s]).powi(2) + (ones.s1[s] - pone.s1[s]).powi(2))
                .sum::<f64>();
        if !(den > 0.0) {
            return Err(BackendError::invalid(
                "match_bound",
                "year offset is not identified",
            ));
        }
        offset = num / den;
        y.m2.iter_mut()
            .chain(y.s2.iter_mut())
            .for_each(|v| *v -= offset);
        solves += 2;
    }
    let seconds_design = start.elapsed().as_secs_f64();

    let t1 = Instant::now();
    let diag = diagonals(&dz)?;
    solves += diag.solves;
    let seconds_diagonals = t1.elapsed().as_secs_f64();

    let t2 = Instant::now();
    let b = dz.beta(&y)?;
    let e = residuals(&dz, &y, &b);
    let load = kernel_scores(&dz, &diag, &y, &e, &b)?;
    solves += 1 + 12;
    let mut out = MatchBoundOutput {
        movers: nm,
        stayers: ns,
        firms: nf,
        year_offset: offset,
        keep,
        critical: critical_upper(options.alpha / 2.0),
        ..MatchBoundOutput::default()
    };
    for k in 0..6 {
        out.estimate[k] = y.dot(&load[k]);
    }
    // Hollowness at the true match: a stayer's two records have coefficient 2 B_aa.
    for k in 0..6 {
        let c = if ns > 0 {
            (diag.d[k].s1[0] * 0.5 * 2.0).abs()
        } else {
            0.0
        };
        out.within_match[k] = c;
        out.eligible[k] = c == 0.0;
    }
    // Signal identity on a noise-free outcome y = X beta.
    {
        let mut state = 0x5167_4E41_u64;
        let mut next = || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((state >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
        };
        let tb = Beta {
            alpha_m: (0..nm).map(|_| next()).collect(),
            alpha_s: (0..ns).map(|_| next()).collect(),
            psi: (0..nf).map(|_| next()).collect(),
        };
        let ty = Rec {
            m1: (0..nm)
                .map(|m| tb.alpha_m[m] + tb.psi[dz.t[m] as usize])
                .collect(),
            m2: (0..nm)
                .map(|m| tb.alpha_m[m] + tb.psi[dz.h[m] as usize])
                .collect(),
            s1: (0..ns)
                .map(|s| tb.alpha_s[s] + tb.psi[dz.f[s] as usize])
                .collect(),
            s2: (0..ns)
                .map(|s| tb.alpha_s[s] + tb.psi[dz.f[s] as usize])
                .collect(),
        };
        let fb = dz.beta(&ty)?;
        let fe = residuals(&dz, &ty, &fb);
        let tl = kernel_scores(&dz, &diag, &ty, &fe, &fb)?;
        solves += 13;
        for (k, &(comp, pop)) in SPEC.iter().enumerate() {
            let want = dz.quadratic(comp, pop, &tb);
            let got = ty.dot(&tl[k]);
            out.signal_error = out
                .signal_error
                .max((got - want).abs() / want.abs().max(1e-300));
        }
    }
    out.sum_movers.0 = out.estimate[2] + out.estimate[3] + 2.0 * out.estimate[4];
    let seconds_scores = t2.elapsed().as_secs_f64();

    let t3 = Instant::now();
    out.bound = [f64::NAN; 25];
    out.sum_movers.1 = f64::NAN;
    if !options.point_only {
        // Firm sums for the centers.
        let total = (2 * (nm + ns)) as f64;
        let mut sum = vec![0.0; nf];
        let mut count = vec![0.0; nf];
        for m in 0..nm {
            sum[dz.t[m] as usize] += y.m1[m];
            sum[dz.h[m] as usize] += y.m2[m];
            count[dz.t[m] as usize] += 1.0;
            count[dz.h[m] as usize] += 1.0;
        }
        for s in 0..ns {
            sum[dz.f[s] as usize] += y.s1[s] + y.s2[s];
            count[dz.f[s] as usize] += 2.0;
        }
        let grand: f64 = sum.iter().sum();
        let center = |j: usize, own: f64, own_n: f64| -> f64 {
            if options.center == Center::Coworker && count[j] > own_n {
                (sum[j] - own) / (count[j] - own_n)
            } else {
                (grand - own) / (total - own_n)
            }
        };
        let paired = options.fit_weight == 1.0 && options.shrink == 0.0 && options.eta != 1.0;
        let add = |acc: &mut [f64; 25], s: &[f64; BOUNDED], scale: f64| {
            for a in 0..BOUNDED {
                for c in 0..BOUNDED {
                    acc[a * BOUNDED + c] += scale * s[a] * s[c];
                }
            }
        };
        let mover_part = (0..nm)
            .into_par_iter()
            .fold(
                || [0.0_f64; 25],
                |mut acc, m| {
                    // Whole-match leave-out residual of the first record; the second is its negative.
                    let p = diag.leverage[m];
                    let rho = ((y.m2[m] - y.m1[m])
                        - (b.psi[dz.h[m] as usize] - b.psi[dz.t[m] as usize]))
                        / (1.0 - p);
                    let w_fit = options.fit_weight * (1.0 - p) / ((1.0 - p) + options.shrink * p);
                    if paired {
                        let (mut u, mut v) = ([0.0; BOUNDED], [0.0; BOUNDED]);
                        for k in 0..BOUNDED {
                            u[k] = (load[k].m1[m] + load[k].m2[m]) * rho;
                            v[k] = (load[k].m2[m] - load[k].m1[m]) * rho;
                        }
                        add(&mut acc, &u, 1.0 + options.eta);
                        add(&mut acc, &v, 1.0 + 1.0 / options.eta);
                    } else {
                        let r1 = w_fit * (-rho)
                            + (1.0 - w_fit) * (y.m1[m] - center(dz.t[m] as usize, y.m1[m], 1.0));
                        let r2 = w_fit * rho
                            + (1.0 - w_fit) * (y.m2[m] - center(dz.h[m] as usize, y.m2[m], 1.0));
                        let (mut s1, mut s2) = ([0.0; BOUNDED], [0.0; BOUNDED]);
                        for k in 0..BOUNDED {
                            s1[k] = 2.0 * load[k].m1[m] * r1;
                            s2[k] = 2.0 * load[k].m2[m] * r2;
                        }
                        add(&mut acc, &s1, 1.0);
                        add(&mut acc, &s2, 1.0);
                    }
                    acc
                },
            )
            .reduce(
                || [0.0_f64; 25],
                |mut a, c| {
                    for i in 0..25 {
                        a[i] += c[i];
                    }
                    a
                },
            );
        let stayer_part = (0..ns)
            .into_par_iter()
            .fold(
                || [0.0_f64; 25],
                |mut acc, s| {
                    let c = center(dz.f[s] as usize, y.s1[s] + y.s2[s], 2.0);
                    let mut sc = [0.0; BOUNDED];
                    for k in 0..BOUNDED {
                        sc[k] =
                            2.0 * (load[k].s1[s] * (y.s1[s] - c) + load[k].s2[s] * (y.s2[s] - c));
                    }
                    add(&mut acc, &sc, 1.0);
                    acc
                },
            )
            .reduce(
                || [0.0_f64; 25],
                |mut a, c| {
                    for i in 0..25 {
                        a[i] += c[i];
                    }
                    a
                },
            );
        for i in 0..25 {
            out.bound[i] = mover_part[i] + stayer_part[i];
        }
        let c = [0.0, 0.0, 1.0, 1.0, 2.0];
        out.sum_movers.1 = (0..BOUNDED)
            .map(|a| {
                (0..BOUNDED)
                    .map(|d| c[a] * out.bound[a * BOUNDED + d] * c[d])
                    .sum::<f64>()
            })
            .sum();
    }
    out.seconds_design = seconds_design;
    out.seconds_diagonals = seconds_diagonals;
    out.seconds_scores = seconds_scores;
    out.seconds_bound = t3.elapsed().as_secs_f64();
    out.solves = solves;
    out.seconds = start.elapsed().as_secs_f64();
    Ok(out)
}
