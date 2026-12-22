// SPDX-License-Identifier: MIT

//! Leading firm direction of the person-year firm variance for KSS (2020, Section 6) q = 1
//! inference on the differenced mover design.
//!
//! With A = Phi'Phi, the nonzero eigenvalues of A v = lambda S v are those of the symmetric
//! J x J operator M = Phi S^+ Phi' (one Laplacian solve per application). A Lanczos iteration
//! with full reorthogonalization gives the top pair (theta, q); the direction is
//! v = S^+ Phi' q / sqrt(theta), so v'S v = 1 and A v = lambda S v with lambda = theta. KSS's
//! rule compares lambda_1^2 with sum_l lambda_l^2 = tr(M^2); the remainder tr(M_1^2) of the
//! deflated operator is estimated with Gaussian probes (the leading term is exact).
//! Nothing here depends on the outcome: the start vector is a fixed function of the firm index.

use rayon::prelude::*;

use super::kernel::{apply_x, Deflation, KernelContext};
use crate::error::{BackendError, ErrorCode, Result};

#[derive(Clone, Debug)]
pub struct LeadingFirm {
    pub deflation: Deflation,
    /// Second Ritz value (a lower bound for lambda_2).
    pub second: f64,
    /// Row weights w = X v (sum of squares one).
    pub w: Vec<f64>,
    /// ||M q - theta q|| / theta at the reported pair.
    pub residual: f64,
    pub steps: usize,
    /// Probe estimate of tr(M_1^2) = sum_{l >= 2} lambda_l^2 and its Monte Carlo SE.
    pub tail: f64,
    pub tail_mcse: f64,
    pub solves: usize,
}

impl LeadingFirm {
    /// KSS's statistic lambda_1^2 / sum_l lambda_l^2 (q = 1 when at least 1/10).
    pub fn share(&self) -> f64 {
        let l2 = self.deflation.lambda * self.deflation.lambda;
        l2 / (l2 + self.tail.max(0.0))
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Eigen-decomposition of a small symmetric matrix by cyclic Jacobi rotations.
pub(crate) fn jacobi_eigen(a: &[f64], n: usize) -> (Vec<f64>, Vec<f64>) {
    let mut a = a.to_vec();
    let mut v = vec![0.0; n * n];
    for i in 0..n {
        v[i * n + i] = 1.0;
    }
    for _sweep in 0..100 {
        let off: f64 = (0..n)
            .flat_map(|i| (0..n).filter(move |&j| j != i).map(move |j| (i, j)))
            .map(|(i, j)| a[i * n + j] * a[i * n + j])
            .sum();
        let scale: f64 = (0..n).map(|i| a[i * n + i] * a[i * n + i]).sum::<f64>();
        if off <= 1e-30 * scale.max(1e-300) {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                let apq = a[p * n + q];
                if apq.abs() < 1e-300 {
                    continue;
                }
                let theta = (a[q * n + q] - a[p * n + p]) / (2.0 * apq);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let t = if theta == 0.0 { 1.0 } else { t };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..n {
                    let akp = a[k * n + p];
                    let akq = a[k * n + q];
                    a[k * n + p] = c * akp - s * akq;
                    a[k * n + q] = s * akp + c * akq;
                }
                for k in 0..n {
                    let apk = a[p * n + k];
                    let aqk = a[q * n + k];
                    a[p * n + k] = c * apk - s * aqk;
                    a[q * n + k] = s * apk + c * aqk;
                }
                for k in 0..n {
                    let vkp = v[k * n + p];
                    let vkq = v[k * n + q];
                    v[k * n + p] = c * vkp - s * vkq;
                    v[k * n + q] = s * vkp + c * vkq;
                }
            }
        }
    }
    ((0..n).map(|i| a[i * n + i]).collect(), v)
}

fn unit_draw(seed: u64, probe: u64, index: u64) -> f64 {
    let bits = |salt: u64| {
        let mut z = seed
            ^ probe.wrapping_mul(0xBF58_476D_1CE4_E5B9)
            ^ index.wrapping_mul(0x94D0_49BB_1331_11EB)
            ^ salt;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((z >> 11) as f64 + 0.5) / (1_u64 << 53) as f64
    };
    let (u, v) = (bits(0x71A3), bits(0x2C4D));
    (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
}

/// Leading direction by Lanczos (at most `max_steps` solves, stopped at relative residual
/// `tolerance`) and the probe estimate of the remaining squared spectrum (`probes` solves).
pub fn leading_firm_direction(
    ctx: &KernelContext<'_>,
    max_steps: usize,
    tolerance: f64,
    probes: usize,
    seed: u64,
) -> Result<LeadingFirm> {
    if ctx.target.deflation().is_some() || max_steps < 2 {
        return Err(BackendError::invalid(
            "split_q1",
            "the leading direction needs the undeflated target and at least two steps",
        ));
    }
    let j = ctx.solver.n_firms();
    let mut ws = ctx.solver.workspace();
    let mut solves = 0;
    let apply = |x: &[f64], ws: &mut cmg::PcgWorkspace| -> Result<Vec<f64>> {
        let (u, _) = ctx.solver.solve(&ctx.target.factor_t(x), ws)?;
        Ok(ctx.target.factor(&u))
    };
    // Outcome-free start: a fixed pseudo-random vector over the firm index.
    let mut q0: Vec<f64> = (0..j)
        .map(|f| unit_draw(0x51F1_17ED, 0, f as u64))
        .collect();
    let nrm = dot(&q0, &q0).sqrt();
    q0.iter_mut().for_each(|x| *x /= nrm);
    let mut basis: Vec<Vec<f64>> = vec![q0];
    let (mut alpha, mut beta): (Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new());
    let mut best = (0.0, Vec::new(), f64::INFINITY, 0.0);
    for step in 0..max_steps.min(j) {
        let mut z = apply(&basis[step], &mut ws)?;
        solves += 1;
        let a = dot(&z, &basis[step]);
        alpha.push(a);
        for b in &basis {
            let c = dot(&z, b);
            z.iter_mut().zip(b).for_each(|(x, y)| *x -= c * y);
        }
        for b in &basis {
            let c = dot(&z, b);
            z.iter_mut().zip(b).for_each(|(x, y)| *x -= c * y);
        }
        let bnext = dot(&z, &z).sqrt();
        let m = alpha.len();
        let mut t = vec![0.0; m * m];
        for i in 0..m {
            t[i * m + i] = alpha[i];
            if i + 1 < m {
                t[i * m + i + 1] = beta[i];
                t[(i + 1) * m + i] = beta[i];
            }
        }
        let (vals, vecs) = jacobi_eigen(&t, m);
        let mut order: Vec<usize> = (0..m).collect();
        order.sort_by(|&x, &y| vals[y].abs().total_cmp(&vals[x].abs()));
        let top = order[0];
        let theta = vals[top];
        let residual = (bnext * vecs[(m - 1) * m + top]).abs() / theta.abs().max(1e-300);
        let second = if m > 1 { vals[order[1]] } else { 0.0 };
        let coef: Vec<f64> = (0..m).map(|i| vecs[i * m + top]).collect();
        best = (theta, coef, residual, second);
        if residual <= tolerance || bnext <= 1e-14 * theta.abs() {
            break;
        }
        beta.push(bnext);
        basis.push(z.iter().map(|x| x / bnext).collect());
    }
    let (theta, coef, residual, second) = best;
    if !theta.is_finite() || theta <= 0.0 {
        return Err(BackendError::new(
            ErrorCode::InvalidInput,
            "split_q1",
            "the firm-variance target has no positive leading eigenvalue",
        ));
    }
    let mut q = vec![0.0; j];
    for (c, b) in coef.iter().zip(&basis) {
        q.iter_mut().zip(b).for_each(|(x, y)| *x += c * y);
    }
    let nq = dot(&q, &q).sqrt();
    q.iter_mut().for_each(|x| *x /= nq);
    let (u, _) = ctx.solver.solve(&ctx.target.factor_t(&q), &mut ws)?;
    solves += 1;
    let scale = theta.sqrt().recip();
    let v: Vec<f64> = u.iter().map(|x| x * scale).collect();
    // Sign convention: the weights sum to a nonnegative value. S v = X'(X v).
    let w0 = apply_x(ctx.tail, ctx.head, &v);
    let sign = if w0.iter().sum::<f64>() < 0.0 {
        -1.0
    } else {
        1.0
    };
    let w: Vec<f64> = w0.iter().map(|x| sign * x).collect();
    let sv = super::kernel::apply_xt(ctx.tail, ctx.head, &w, j);
    let deflation = Deflation {
        lambda: theta,
        v: v.iter().map(|x| sign * x).collect(),
        sv,
    };
    // tr(M_1^2) = E || M_1 g ||^2 with M_1 = (I - q q') M (I - q q').
    let vals: Vec<f64> = (0..probes)
        .into_par_iter()
        .map_init(
            || ctx.solver.workspace(),
            |ws, p| -> Result<f64> {
                let mut g: Vec<f64> = (0..j)
                    .map(|f| unit_draw(seed, p as u64 + 1, f as u64))
                    .collect();
                let c = dot(&g, &q);
                g.iter_mut().zip(&q).for_each(|(x, y)| *x -= c * y);
                let (u, _) = ctx.solver.solve(&ctx.target.factor_t(&g), ws)?;
                let mut mg = ctx.target.factor(&u);
                let c = dot(&mg, &q);
                mg.iter_mut().zip(&q).for_each(|(x, y)| *x -= c * y);
                Ok(dot(&mg, &mg))
            },
        )
        .collect::<Result<_>>()?;
    solves += probes;
    let k = probes.max(1) as f64;
    let tail = vals.iter().sum::<f64>() / k;
    let tail_mcse = if probes > 1 {
        (vals.iter().map(|x| (x - tail) * (x - tail)).sum::<f64>() / ((k - 1.0) * k)).sqrt()
    } else {
        f64::NAN
    };
    Ok(LeadingFirm {
        deflation,
        second,
        w,
        residual,
        steps: alpha.len(),
        tail,
        tail_mcse,
        solves,
    })
}

#[derive(Clone, Copy, Debug)]
pub struct Q1Options {
    pub max_steps: usize,
    pub tolerance: f64,
    /// Probes of the remaining squared spectrum tr(M_1^2).
    pub probes: usize,
    pub seed: u64,
    /// Draws of the simulated Andrews-Mikusheva critical value.
    pub simulations: u32,
    /// KSS's threshold on lambda_1^2 / sum_l lambda_l^2 for reporting the q = 1 interval.
    pub threshold: f64,
}

impl Default for Q1Options {
    fn default() -> Self {
        Self {
            max_steps: 60,
            tolerance: 1e-8,
            probes: 64,
            seed: 20261122,
            simulations: 100_000,
            threshold: 0.1,
        }
    }
}

/// The q = 1 decomposition, its split-sample covariance and the interval.
#[derive(Clone, Debug, Default)]
pub struct Q1Output {
    pub lambda: f64,
    pub second: f64,
    pub share: f64,
    pub tail: f64,
    pub tail_mcse: f64,
    pub residual: f64,
    pub steps: usize,
    pub b: f64,
    pub v_b: f64,
    /// theta_hat_1 = y'C_1 y (remainder kernel) and |theta - lambda (b^2 - V_b) - theta_1|.
    pub theta1: f64,
    pub identity_error: f64,
    /// Sigma_11, Sigma_12, Sigma_22 as reported (after the year term and any replacement).
    pub sigma: [f64; 3],
    /// The remainder's split estimate before replacement, and the replacement code
    /// (0 none, 1 first term, 2 comparator).
    pub s22_raw: f64,
    pub fallback: u8,
    pub curvature: f64,
    pub critical: f64,
    pub lower: f64,
    pub upper: f64,
    /// 0 computed; 1 Sigma_11 <= 0; 2 Sigma_22 <= 0; 3 |rho| >= 1; 4 interval failure.
    pub status: u8,
    /// Whether KSS's rule reports the q = 1 interval (share at least the threshold).
    pub selected: bool,
    pub solves: usize,
    pub seconds: f64,
    /// KSS's Lindeberg statistic max_i w_i^2.
    pub max_w2: f64,
}

/// Assemble the q = 1 interval from the fixed-offset evaluation of C (`result`, the plan's
/// diagonals) and of the deflated kernel C_1 (`result1`), both on the outcome `dy`.
#[allow(clippy::too_many_arguments)]
pub fn assemble_q1(
    ctx: &KernelContext<'_>,
    lead: &LeadingFirm,
    plan_d: &[f64],
    plan_b: &[f64],
    dy: &[f64],
    s: &[f64],
    theta: f64,
    result1: &super::estimator::SplitResult,
    year: Option<&super::nuisance::YearTerms>,
    fallback: bool,
    alpha: f64,
    options: Q1Options,
) -> Result<Q1Output> {
    use crate::parallel::compensated_sum;
    let lambda = lead.deflation.lambda;
    let w = &lead.w;
    let n = dy.len();
    let mut ws = ctx.solver.workspace();
    let (py, _) = ctx.apply_p(dy, &mut ws)?;
    let b = compensated_sum(&(0..n).map(|i| w[i] * dy[i]).collect::<Vec<_>>());
    // V_hat_b = sum_i w_i^2 y_i (My)_i / M_ii with the plan's leave-out ratio D_i / B_ii.
    let v_b = compensated_sum(
        &(0..n)
            .map(|i| {
                let ratio = if plan_b[i] != 0.0 {
                    plan_d[i] / plan_b[i]
                } else {
                    0.0
                };
                w[i] * w[i] * ratio * dy[i] * (dy[i] - py[i])
            })
            .collect::<Vec<_>>(),
    );
    let theta1 = result1.theta;
    let identity_error = (theta - lambda * (b * b - v_b) - theta1).abs();
    let c1y = &result1.cy;
    let mut s11 = v_b;
    let mut s12 = 2.0 * compensated_sum(&(0..n).map(|i| w[i] * c1y[i] * s[i]).collect::<Vec<_>>());
    let s22_raw = result1.variance;
    let (mut first, mut comparator) = (result1.first, result1.comparator);
    let mut s22 = s22_raw;
    if let Some(t) = year {
        let vd = t.var_delta(s);
        let gb = -w.iter().sum::<f64>();
        let cb = t.cov_delta(w, s);
        let g1 = -2.0 * compensated_sum(c1y);
        let c1 = 2.0 * t.cov_delta(c1y, s);
        s11 += gb * gb * vd + 2.0 * gb * cb;
        s12 += gb * g1 * vd + cb * g1 + gb * c1;
        let add = g1 * g1 * vd + 2.0 * g1 * c1;
        s22 += add;
        first += add;
        comparator += add;
    }
    let mut code = 0;
    if fallback && (s22.is_nan() || s22 <= 0.0) {
        if first > 0.0 {
            s22 = first;
            code = 1;
        } else {
            s22 = comparator;
            code = 2;
        }
    }
    let mut out = Q1Output {
        lambda,
        second: lead.second,
        share: lead.share(),
        tail: lead.tail,
        tail_mcse: lead.tail_mcse,
        residual: lead.residual,
        steps: lead.steps,
        b,
        v_b,
        theta1,
        identity_error,
        sigma: [s11, s12, s22],
        s22_raw,
        fallback: code,
        curvature: f64::NAN,
        critical: f64::NAN,
        lower: f64::NAN,
        upper: f64::NAN,
        status: 0,
        selected: lead.share() >= options.threshold,
        solves: lead.solves + 1,
        seconds: 0.0,
        max_w2: w.iter().map(|x| x * x).fold(0.0, f64::max),
    };
    if s11.is_nan() || s11 <= 0.0 {
        out.status = 1;
        return Ok(out);
    }
    if s22.is_nan() || s22 <= 0.0 {
        out.status = 2;
        return Ok(out);
    }
    let rho2 = s12 * s12 / (s11 * s22);
    if rho2.is_nan() || rho2 >= 1.0 {
        out.status = 3;
        return Ok(out);
    }
    out.curvature = 2.0 * lambda.abs() * s11 / (s22 * (1.0 - rho2)).sqrt();
    let critical = crate::component_inference::q1_critical_value(
        options.seed,
        1,
        out.curvature,
        1.0 - alpha,
        options.simulations,
    )?;
    out.critical = critical;
    match crate::component_inference::q1_am_interval(
        [b, theta1],
        [s11, s12, s12, s22],
        critical,
        lambda,
    ) {
        Ok(iv) => {
            out.lower = iv[0];
            out.upper = iv[1];
        }
        Err(_) => out.status = 4,
    }
    Ok(out)
}
