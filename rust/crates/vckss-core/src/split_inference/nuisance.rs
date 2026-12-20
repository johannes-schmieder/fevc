// SPDX-License-Identifier: MIT

//! The common year change of the two-period model in first differences.
//!
//! Movers have dy = delta + x'psi + error, stayers dy = delta + error. fevc's default point
//! (nuisance(joint)) estimates delta jointly: in differences, an intercept over all retained
//! workers with leave-one-worker-out corrections (exactly the levels estimate with a year
//! regressor; centering cancels within a worker). KSS's replication code and fevc's
//! nuisance(fixedoffset) remove the full-sample delta_hat once and apply the mover kernel C to
//! dy - delta_hat.
//!
//! With u = S^+ m (m = X'1, the net mover inflow of each firm) and s_c = W - m'u (W retained
//! workers), the joint hat and target diagonals are the mover ones plus rank-one terms:
//!   P^J_ww = P_ww + a_w^2 / s_c,  B^J_ww = B_ww + 2 a_w r_w / s_c + tau a_w^2 / s_c^2,
//! with a_w = x_w'u - 1, r_w = x_w'S^+ A u and tau = u'A u; a stayer has P = 1 / s_c and
//! B = tau / s_c^2. The full-sample coefficient is delta_hat = sum_r h_r dy_r with
//! h_w = -a_w / s_c for movers and h_s = 1 / s_c for stayers.
//!
//! The split-sample variance is that of the fixed-offset estimate, with the estimation of
//! delta included to first order, as fevc's model-based standard errors treat estimated
//! controls: a statistic T(delta_hat) ~ T(delta) + g_T (delta_hat - delta) gets
//! g_T^2 Var(delta_hat) + 2 g_T Cov(T, delta_hat). Var(delta_hat) = sum_r h_r^2 sigma_r^2 and
//! Cov(T, delta_hat) = sum_w t_w h_w sigma_w^2 for the influence t of T use the split-sample
//! variance products of the movers and the leave-one-out products of the stayers.

use super::kernel::KernelContext;
use crate::error::{BackendError, Result};
use crate::parallel::compensated_sum;

#[derive(Clone, Debug)]
pub struct YearTerms {
    pub delta: f64,
    pub s_c: f64,
    pub a: Vec<f64>,
    pub r: Vec<f64>,
    pub tau: f64,
    /// Sum over stayers of the leave-one-out variance product dy_s (dy_s - mean of others).
    pub stayer_variance_sum: f64,
    pub stayers: usize,
    pub solves: usize,
}

impl YearTerms {
    pub fn h_mover(&self, w: usize) -> f64 {
        -self.a[w] / self.s_c
    }

    /// Var(delta_hat) from mover variance products s (one per mover row).
    pub fn var_delta(&self, s: &[f64]) -> f64 {
        let movers: Vec<f64> = (0..self.a.len())
            .map(|w| self.h_mover(w) * self.h_mover(w) * s[w])
            .collect();
        compensated_sum(&movers) + self.stayer_variance_sum / (self.s_c * self.s_c)
    }

    /// Cov(T, delta_hat) = sum_w t_w h_w sigma_w^2 for the influence t of T on mover rows.
    pub fn cov_delta(&self, t: &[f64], s: &[f64]) -> f64 {
        let v: Vec<f64> = (0..self.a.len())
            .map(|w| t[w] * self.h_mover(w) * s[w])
            .collect();
        compensated_sum(&v)
    }
}

/// Year terms from the mover design (three solves).
pub fn year_terms(
    ctx: &KernelContext<'_>,
    dy_movers: &[f64],
    stayer_dy: &[f64],
) -> Result<YearTerms> {
    let n = dy_movers.len();
    let j = ctx.solver.n_firms();
    let mut ws = ctx.solver.workspace();
    let m = super::kernel::apply_xt(ctx.tail, ctx.head, &vec![1.0; n], j);
    let (u, _) = ctx.solver.solve(&m, &mut ws)?;
    let xu = super::kernel::apply_x(ctx.tail, ctx.head, &u);
    let workers = (n + stayer_dy.len()) as f64;
    let s_c = workers - compensated_sum(&xu);
    if s_c.is_nan() || s_c <= 0.0 {
        return Err(BackendError::invalid(
            "split_nuisance",
            "the year change is not identified",
        ));
    }
    let (z, _) = ctx.solver.solve(&ctx.target.apply_a(&u), &mut ws)?;
    let r = super::kernel::apply_x(ctx.tail, ctx.head, &z);
    let tau = ctx.target.quad_a(&u);
    let a: Vec<f64> = xu.iter().map(|x| x - 1.0).collect();
    // delta_hat = sum_r h_r dy_r.
    let mut terms: Vec<f64> = (0..n).map(|w| -a[w] / s_c * dy_movers[w]).collect();
    terms.extend(stayer_dy.iter().map(|y| y / s_c));
    let delta = compensated_sum(&terms);
    let ns = stayer_dy.len();
    let stayer_variance_sum = if ns >= 2 {
        let s1 = compensated_sum(stayer_dy);
        let s2: f64 = compensated_sum(&stayer_dy.iter().map(|y| y * y).collect::<Vec<_>>());
        s2 - (s1 * s1 - s2) / (ns - 1) as f64
    } else {
        0.0
    };
    Ok(YearTerms {
        delta,
        s_c,
        a,
        r,
        tau,
        stayer_variance_sum,
        stayers: ns,
        solves: 2,
    })
}

/// Joint (fevc default) and fixed-offset points from the mover diagonals of a plan (exact or
/// projected: P_bar, B_hat and D = B_hat * mult / (1 - P_bar)); the joint ratio keeps the
/// plan's finite-projection multiplier. Returns (joint, fixed offset, plug-in); one solve.
pub fn joint_point(
    ctx: &KernelContext<'_>,
    terms: &YearTerms,
    p_diag: &[f64],
    b_diag: &[f64],
    d: &[f64],
    dy_movers: &[f64],
    stayer_dy: &[f64],
) -> Result<(f64, f64, f64)> {
    let n = dy_movers.len();
    let yp: Vec<f64> = dy_movers.iter().map(|y| y - terms.delta).collect();
    let mut ws = ctx.solver.workspace();
    let (py, psi) = ctx.apply_p(&yp, &mut ws)?;
    let plugin = ctx.target.quad_a(&psi);
    let sc = terms.s_c;
    let mut joint = Vec::with_capacity(n + stayer_dy.len());
    let mut fixed = Vec::with_capacity(n);
    for w in 0..n {
        let e = yp[w] - py[w];
        fixed.push(d[w] * yp[w] * e);
        let mult = if b_diag[w] != 0.0 {
            d[w] * (1.0 - p_diag[w]) / b_diag[w]
        } else {
            1.0
        };
        let a = terms.a[w];
        let bj = b_diag[w] + 2.0 * a * terms.r[w] / sc + terms.tau * a * a / (sc * sc);
        let mj = 1.0 - p_diag[w] - a * a / sc;
        if mj.is_nan() || mj <= 0.0 {
            return Err(BackendError::invalid(
                "split_nuisance",
                "a mover has no leave-one-out prediction in the joint design",
            ));
        }
        joint.push(bj * mult / mj * dy_movers[w] * e);
    }
    let ds = (terms.tau / (sc * sc)) / (1.0 - 1.0 / sc);
    for &y in stayer_dy {
        joint.push(ds * y * (y - terms.delta));
    }
    Ok((
        plugin - compensated_sum(&joint),
        plugin - compensated_sum(&fixed),
        plugin,
    ))
}
