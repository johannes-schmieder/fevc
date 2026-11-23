"""Known-mean diagnostic of the two-period match bound (dense reference; small designs only).

Two unit-weight records per worker: record 2w at the first firm, 2w + 1 at the second. A
stayer's two records are one match, a mover's are two. For a match-hollow kernel C and
independent matches with means mu_g and covariances Omega_g, T = y'Cy has

    Var(T) = L + 2Q,   L = 4 sum_g (C mu)_g' Omega_g (C mu)_g,
                       Q = sum_{g != h} tr(C_gh Omega_h C_hg Omega_g),

for any error distribution: hollowness removes every third- and fourth-moment term. With the
true mean as predictor, U = 4 sum_g [(C y)_g'(y_g - mu_g)]^2 has E[U] = L + 4Q (the quadratic
term is counted twice), and Qhat = sum_g [(C e)_g' e_g]^2, e = y - mu, has E[Qhat] = Q.

Predictor variants of U = sum of the match terms 4 [(C y)_g' r_g]^2:
    known     r = y - mu;
    contrast  a mover record is predicted by its other record plus the true firm contrast,
              r_w1 = -r_w2 = e_w1 - e_w2; stayers by the known mean;
    fit       the feasible bound: whole-match leave-out fit for movers (r_w1 = -r_w2 = -rho,
              rho the leave-out residual of the wage change), a center for stayers;
    shrink    movers' fit blended with the center by w = fit_weight (1 - p)/((1 - p) + shrink p).

Worker-level max versions replace a mover's two match terms by

    4 max(l_1^2, l_2^2) (r_1^2 + r_2^2) / (1 + w^2),   l_t = (C y)_wt,

with w the fit weight (1 for contrast and fit, where this is 4 max(l_1^2, l_2^2) rho^2). If
C_{w1,w2} = 0, l_t uses no wage of the worker. Its residuals are r_t = e_t - w' e_s + (terms
free of the worker) with w' >= w (a coworker center excludes the worker; the grand mean puts
extra weight on the other record), so E[r_1^2 + r_2^2 | others] >= (1 + w^2)(s_1^2 + s_2^2)
with s_t^2 = Var(e_t), and the term's conditional expectation is at least
4 (l_1^2 s_1^2 + l_2^2 s_2^2), the known-mean term's: E[U_max] >= L + 4Q >= Var(T). The
within-worker coefficient is A_ww / 2, zero for the firm variance and the covariance; for the
worker variance and the sum on movers the max versions are diagnostics without this argument.
"""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np

from . import match_bounds as MB

__all__ = ["NAMES", "MAX_JUSTIFIED", "VARIANTS", "TwoPeriod", "Predictors", "two_period",
           "predictors", "omega_matrix", "within_worker", "moments", "statistics",
           "two_point_support"]

NAMES = ("firm_all", "sorting_all", "worker_movers", "firm_movers", "sorting_movers", "sum_movers")
MAX_JUSTIFIED = (True, True, False, True, True, False)
VARIANTS = ("known", "contrast", "fit", "shrink", "contrast_max", "fit_max", "shrink_max")


@dataclass
class TwoPeriod:
    mover: np.ndarray   # per worker
    firm: np.ndarray    # per record
    match: np.ndarray   # per record
    X: np.ndarray
    targets: list
    kernels: list


@dataclass
class Predictors:
    fit: np.ndarray     # residual operators R, (R y)_g = y_g - b_g
    shrink: np.ndarray
    weight: np.ndarray  # shrink fit weight per worker (movers)


def two_period(f1, f2) -> TwoPeriod:
    f1, f2 = np.asarray(f1), np.asarray(f2)
    n_w = len(f1)
    worker = np.repeat(np.arange(n_w), 2)
    firm = np.column_stack([f1, f2]).ravel()
    mover = f1 != f2
    rec = np.repeat(mover, 2)
    match = np.where(rec, np.arange(2 * n_w), 2 * worker)
    X, _, _ = MB.two_way_design(worker, firm)
    all_t = MB.component_targets(worker, firm)
    mov_t = MB.component_targets(worker, firm, rec)
    targets = [all_t["firm"], all_t["sorting"], mov_t["worker"], mov_t["firm"], mov_t["sorting"],
               mov_t["sum"]]
    return TwoPeriod(mover, firm, match, X, targets, [MB.kss_kernel(X, A) for A in targets])


def predictors(d: TwoPeriod, shrink=1.0, fit_weight=1.0, grand=False) -> Predictors:
    press, supported = MB.press_operator(d.X, d.match)
    center = MB.mean_operator(d.match) if grand else MB.mean_operator(d.match, d.firm)
    fit = MB.with_fallback(press, supported, center)
    rec = np.repeat(d.mover, 2)
    # A mover record has M_ii = (1 - p)/2, p the leave-out leverage of the wage change.
    M = np.eye(len(rec)) - d.X @ np.linalg.pinv(d.X)
    p = 1.0 - 2.0 * np.diag(M)[0::2]
    w = np.where(d.mover, fit_weight * (1.0 - p) / ((1.0 - p) + shrink * p), 1.0)
    wr = np.repeat(w, 2)[rec]
    out = fit.copy()
    out[rec] = wr[:, None] * press[rec] + (1.0 - wr)[:, None] * center[rec]
    assert MB.excludes_own_match(fit, d.match) and MB.excludes_own_match(out, d.match)
    return Predictors(fit, out, w)


def omega_matrix(mover, var1, var2, cov12):
    """Record covariance: a stayer's two records covary within the match, a mover's do not."""
    mover = np.asarray(mover)
    if np.any(np.asarray(cov12)[mover] != 0.0):
        raise ValueError("a mover's two records are two independent matches")
    n_w = len(mover)
    om = np.zeros((2 * n_w, 2 * n_w))
    i = 2 * np.arange(n_w)
    om[i, i], om[i + 1, i + 1] = var1, var2
    om[i, i + 1] = om[i + 1, i] = cov12
    return om


def within_worker(C):
    """C_{w1,w2} for every worker."""
    i = np.arange(0, C.shape[0], 2)
    return C[i, i + 1]


def _blocks(d: TwoPeriod):
    """Matches with their records and a mover flag."""
    for w, m in enumerate(d.mover):
        if m:
            yield [2 * w], True
            yield [2 * w + 1], True
        else:
            yield [2 * w, 2 * w + 1], False


def moments(d: TwoPeriod, mu, Omega):
    """Per kernel: theta = mu'C mu and L, Q split as (mover matches, stayer matches)."""
    out = {}
    for name, C in zip(NAMES, d.kernels):
        a = C @ mu
        G = C @ Omega @ C
        L, Q = np.zeros(2), np.zeros(2)
        for g, mov in _blocks(d):
            part = 0 if mov else 1
            Og, Cg = Omega[np.ix_(g, g)], C[np.ix_(g, g)]
            L[part] += 4.0 * a[g] @ Og @ a[g]
            # (C Omega C)_gg minus the own-block term: sum_{h != g} C_gh Omega_h C_hg.
            Q[part] += np.trace((G[np.ix_(g, g)] - Cg @ Og @ Cg) @ Og)
        out[name] = {"theta": float(mu @ a), "L": L, "Q": Q}
    return out


def _parts(s, mover):
    """(mover, stayer) parts of sum_g (sum_{i in g} s_i)^2 for record values s (draws x records)."""
    s1, s2 = s[:, 0::2], s[:, 1::2]
    return (np.sum((s1**2 + s2**2)[:, mover], axis=1),
            np.sum(((s1 + s2) ** 2)[:, ~mover], axis=1))


def statistics(d: TwoPeriod, pred: Predictors, Y, mu):
    """Per draw (rows of Y) and kernel: T, Qhat and U for every variant, as (mover, stayer)."""
    Y = np.atleast_2d(Y)
    E = Y - mu
    contrast = E.copy()
    contrast[:, 0::2] = np.where(d.mover, E[:, 0::2] - E[:, 1::2], E[:, 0::2])
    contrast[:, 1::2] = np.where(d.mover, E[:, 1::2] - E[:, 0::2], E[:, 1::2])
    resid = {"known": E, "contrast": contrast, "fit": Y @ pred.fit.T, "shrink": Y @ pred.shrink.T}
    weight = {"contrast": 1.0, "fit": 1.0, "shrink": pred.weight[d.mover]}
    out = {}
    for name, C in zip(NAMES, d.kernels):
        load = Y @ C
        res = {"T": np.sum(load * Y, axis=1), "Qhat": _parts((E @ C) * E, d.mover), "U": {}}
        big = np.maximum(load[:, 0::2] ** 2, load[:, 1::2] ** 2)[:, d.mover]
        for v, r in resid.items():
            mov, stay = _parts(load * r, d.mover)
            res["U"][v] = (4.0 * mov, 4.0 * stay)
            if v != "known":
                rr = (r[:, 0::2] ** 2 + r[:, 1::2] ** 2)[:, d.mover]
                res["U"][v + "_max"] = (np.sum(4.0 * big * rr / (1.0 + weight[v] ** 2), axis=1),
                                        4.0 * stay)
        out[name] = res
    return out


def two_point_support(mover, mu, var1, var2, cov12, p=0.3):
    """Every outcome y = mu + e with independent matches and skewed two-point shocks (value
    sqrt((1 - p)/p) with probability p, else -sqrt(p/(1 - p)): mean 0, variance 1). A stayer's
    records are chol(Omega_w) z with two shocks, a mover's take one shock each.
    Returns (Y, probabilities) over all 2^records outcomes."""
    mover = np.asarray(mover)
    n = 2 * len(mover)
    hi, lo = np.sqrt((1.0 - p) / p), -np.sqrt(p / (1.0 - p))
    bits = (np.arange(2**n)[:, None] >> np.arange(n)[None, :]) & 1
    Z = np.where(bits == 1, hi, lo)
    prob = np.prod(np.where(bits == 1, p, 1.0 - p), axis=1)
    s1 = np.sqrt(var1)
    lower = np.where(mover, 0.0, np.asarray(cov12) / np.where(s1 > 0, s1, 1.0))
    s2 = np.sqrt(np.asarray(var2) - lower**2)
    E = np.empty_like(Z)
    E[:, 0::2] = s1 * Z[:, 0::2]
    E[:, 1::2] = lower * Z[:, 0::2] + s2 * Z[:, 1::2]
    return mu + E, prob
