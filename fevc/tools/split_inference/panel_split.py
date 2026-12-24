"""Dense reference: split-sample variance of the four components on a general panel
(development; small designs only).

Units are the deletion units of fevc's default point estimator: a mover's whole worker-firm
match, collapsed to its mean with mass f (its number of records), and each record of a stayer.
Errors are independent across units. In scaled coordinates (y_u = sqrt(f_u) * mean_u,
x_u = sqrt(f_u) * [worker dummy, firm dummy]) this is the setting of Kline, Saggio and Soelvsten
(2020): independent heteroskedastic rows, least squares, and a hollow kernel C with
theta_hat = y'Cy, so

    V = 4 sum_i (C mu)_i^2 v_i + 2 sum_{i != l} C_il^2 v_i v_l.

The estimator is KSS's Lemma 5 with the supplement's rules for rows without a second split
prediction, on these units, with two changes to the first term only:

  * a two-unit worker (a mover with two matches, a stayer with two records) enters through the
    contrast q = k_a y_a + k_b y_b, which is free of the worker effect and has two predictions
    from disjoint sets of other workers. tau~ = (q - p1)(q - p2) is unbiased for
    tau = k_a^2 v_a + k_b^2 v_b; neither v_a nor v_b is identified. Since
    m_a^2 v_a + m_b^2 v_b <= max(m_a^2 / k_a^2, m_b^2 / k_b^2) tau, the pair contributes
    max_x [4 (Cy)_x^2 tau~ / k_x^2 - D_x], D_x the split-dependence correction of branch x.
    Where C joins the two units its bound needs zero third moments and a fourth-moment
    condition; estimate(twomatch="bound") takes the two units one by one instead, each with the
    square of its own leave-out residual, and needs neither;
  * any other row with one prediction contributes 4 (Cy)_i^2 (y_i - p_i)^2 instead of the
    centred square.

Pair products are KSS's: every unit with a prediction has an unbiased leave-out product
y_i (y_i - p_i), also the units of a two-unit worker, so the pair term needs no new rule.

A record of a stayer with three or more records takes, in place of the two predictions of one
split of the other records, the mean of the residuals and of their product over every split of
the others into groups of ceil(m/2) and floor(m/2) records (StayerSplits): the estimate does not
depend on the order of the records. Its leave-out residual is then the one from the mean of all
the others, which every pair of records of one stayer shares, so these pairs take no leave-out
product (with products made for a pair, see estimate's reroute). rule "kss" keeps the single
split of the plan.

A stayer can also enter as one block (stayer_deviations, the blocks argument of estimate): the
movers' part of the estimate, with every record of a stayer dropped from it, plus one square per
stayer that bounds what the stayer adds to the variance under any dependence of its records.

With controls (record_design, record_terms, the shift and within arguments of estimate) the
outcomes enter net of the fitted controls and of their mean, and the loads of the first term are
the record loads of fevc's own point estimate, which vary within a match. The expectation bound
is proved for known control coefficients and fixed load shifts only. The fit of the controls
removes its projection from every residual, so the estimate can be too small when a control has
high leverage on a unit's predictions; efron_stein_bound is the bound that holds with fitted
controls.
"""

from __future__ import annotations

from collections import deque
from dataclasses import dataclass, field
from itertools import combinations

import numpy as np
from scipy.sparse import csr_matrix

from . import match_bounds as MB
from .reference import SplitSupport, ctilde, pinv_sym, target_kernel, variance_estimate

__all__ = ["Units", "collapse", "design", "fevc_kernel", "Records", "record_design",
           "joint_ratios", "joint_blocks", "joint_loads", "record_terms",
           "replacement_changes", "efron_stein_bound", "joint_pair_kernel", "lift_contrasts",
           "varying_units", "stayer_groups",
           "stayer_deviations", "stayer_deviations_controls", "block_kernel",
           "coefficients_without_worker", "contrast_choice", "contrast_without_worker", "StayerSplits",
           "Plan", "build_plan", "choice_plans", "pair_cases_fast", "residuals", "estimate",
           "average_estimates", "reported_variance", "joint_direction", "score_products", "score_remainder_kernel",
           "leading_matrix", "true_variance", "second_order_terms", "COMPONENTS"]

COMPONENTS = ("firm", "sorting", "worker", "sum")
ZERO_TOL = 1e-10          # a within-pair coefficient below this share of max |C| is zero


@dataclass
class Units:
    worker: np.ndarray      # unit -> worker
    firm: np.ndarray        # unit -> firm
    mass: np.ndarray        # records in the unit
    mover: np.ndarray       # unit is a collapsed mover match
    rec_unit: np.ndarray    # record -> unit

    @property
    def n(self) -> int:
        return len(self.worker)


def collapse(worker_rec, firm_rec) -> Units:
    """Mover matches collapse to one unit; each stayer record is a unit. Labels 0..W-1, 0..J-1."""
    w, f = np.asarray(worker_rec), np.asarray(firm_rec)
    J = int(f.max()) + 1
    key = w.astype(np.int64) * J + f
    nmatch = np.bincount(np.unique(key) // J, minlength=int(w.max()) + 1)
    mover_rec = nmatch[w] >= 2
    # Unit label: the match for movers, the record for stayers.
    lab = np.where(mover_rec, key, key.max() + 1 + np.arange(len(w)))
    uniq, rec_unit = np.unique(lab, return_inverse=True)
    n = len(uniq)
    uw, uf = np.zeros(n, np.int64), np.zeros(n, np.int64)
    uw[rec_unit], uf[rec_unit] = w, f
    um = np.zeros(n, bool)
    um[rec_unit] = mover_rec
    return Units(uw, uf, np.bincount(rec_unit, minlength=n).astype(float), um, rec_unit)


def design(worker_rec, firm_rec, units: Units):
    """Scaled design, record-weighted targets and the leave-one-unit-out kernels."""
    W, J = int(units.worker.max()) + 1, int(units.firm.max()) + 1
    root = np.sqrt(units.mass)
    X = np.zeros((units.n, W + J))
    X[np.arange(units.n), units.worker] = root
    X[np.arange(units.n), W + units.firm] = root
    targets = MB.component_targets(worker_rec, firm_rec, None)
    kernels = {k: target_kernel(X, targets[k]).C for k in COMPONENTS}
    P = X @ pinv_sym(X.T @ X) @ X.T
    return X, targets, kernels, P


# --------------------------------------------------------------------------------------------
# Controls: record-level kernels of fevc's point estimate and the inputs they add
# --------------------------------------------------------------------------------------------

def fevc_kernel(X, A, unit, center: bool = True):
    """Record-level kernel C of fevc's exact point estimate, theta_hat = y'Cy.

    theta_hat = beta_hat'A beta_hat - sum_g z_g' B_gg M_gg^{-1} e_g, with e = My the full-sample
    residual, g the deletion units and z the outcome of the correction: y itself, or y minus its
    sample mean (centering(mean), the default). X is the record design, with controls if any
    (nuisance(joint)); A is zero on the controls. Without centring C has zero blocks on the
    units; with it the blocks are of order 1/N.
    """
    N = X.shape[0]
    sinv = pinv_sym(X.T @ X)
    Mx = np.eye(N) - X @ sinv @ X.T
    B = X @ sinv @ A @ sinv @ X.T
    B = (B + B.T) / 2.0
    DM = np.zeros((N, N))
    size = np.bincount(unit)
    single = np.flatnonzero(size[unit] == 1)
    DM[single] = (np.diag(B)[single] / np.diag(Mx)[single])[:, None] * Mx[single]
    for g in np.flatnonzero(size > 1):
        idx = np.flatnonzero(unit == g)
        DM[idx] = B[np.ix_(idx, idx)] @ np.linalg.solve(Mx[np.ix_(idx, idx)], Mx[idx])
    if center:
        DM -= DM.sum(axis=0)[None, :] / N
    return B - (DM + DM.T) / 2.0


@dataclass
class Records:
    """Record-level objects of a model with controls Z (records x p)."""
    E: np.ndarray           # (N, n): scaled unit sums, y_unit = E'y
    Z: np.ndarray
    H: np.ndarray           # (N, p): delta_hat = H'y, the joint least-squares control coefficients
    kernels: dict           # component -> record kernel of the reported estimate
    ZMZ: np.ndarray = None  # (p, p): Z'MZ, M the residual maker of the two-way design
    R: np.ndarray = None    # (N, N): leave-one-unit-out residuals of the joint fit, r = Ry
    X0: np.ndarray = None   # (N, W + J): the two-way record design
    targets: dict = None    # component -> target matrix on the two-way coefficients

    def control_projection(self, V):
        """P V for P = MZ (Z'MZ)^{-1} Z'M, the fit of the controls net of the two-way effects."""
        return self.H @ (self.ZMZ @ (self.H.T @ V))


def record_design(worker_rec, firm_rec, units: Units, Z, targets, nuisance: str = "joint",
                  center: bool = True) -> Records:
    """Kernels of fevc's point estimate with controls, and the control-coefficient weights.

    nuisance "joint": the controls are in the design of every leave-out fit (fevc's default).
    "fixedoffset": the two-way estimate of y - Z delta_hat with delta_hat held fixed.
    """
    Xr, _, _ = MB.two_way_design(worker_rec, firm_rec)
    N, p = Z.shape
    E = np.zeros((N, units.n))
    E[np.arange(N), units.rec_unit] = 1.0 / np.sqrt(units.mass[units.rec_unit])
    MZ = Z - Xr @ (pinv_sym(Xr.T @ Xr) @ (Xr.T @ Z))
    ZMZ = Z.T @ MZ
    H = MZ @ np.linalg.inv(ZMZ)
    kernels = {}
    XJ = np.hstack([Xr, Z])
    MJ = np.eye(N) - XJ @ pinv_sym(XJ.T @ XJ) @ XJ.T
    R = np.zeros((N, N))
    size = np.bincount(units.rec_unit)
    single = np.flatnonzero(size[units.rec_unit] == 1)
    R[single] = MJ[single] / np.diag(MJ)[single][:, None]
    for g in np.flatnonzero(size > 1):
        idx = np.flatnonzero(units.rec_unit == g)
        R[idx] = np.linalg.solve(MJ[np.ix_(idx, idx)], MJ[idx])
    if nuisance == "joint":
        for k in COMPONENTS:
            AJ = np.zeros((XJ.shape[1], XJ.shape[1]))
            AJ[: Xr.shape[1], : Xr.shape[1]] = targets[k]
            kernels[k] = fevc_kernel(XJ, AJ, units.rec_unit, center)
    elif nuisance == "fixedoffset":
        NZ = np.eye(N) - Z @ H.T
        for k in COMPONENTS:
            kernels[k] = NZ.T @ fevc_kernel(Xr, targets[k], units.rec_unit, center) @ NZ
    else:
        raise ValueError(f"unknown nuisance {nuisance}")
    return Records(E, Z, H, kernels, ZMZ, R, Xr, targets)


def joint_ratios(rec: Records, units: Units):
    """Ratios of fevc's joint estimate by unit: the sum of the joint B_rr over the unit's records times
    c'(M_gg)^{-1} c, with M the joint residual maker, g the unit's records and c = 1 / sqrt(f) on
    them. For a unit of one record this is B_ii / M_ii. The native pass takes its loads from these
    ratios on the units within which no control varies; on the others the correction is a matrix,
    not a multiple of c c' (joint_blocks)."""
    Xr, N = rec.X0, rec.Z.shape[0]
    XJ = np.hstack([Xr, rec.Z])
    SJ = pinv_sym(XJ.T @ XJ)
    MJ = np.eye(N) - XJ @ SJ @ XJ.T
    out = {}
    for k in COMPONENTS:
        AJ = np.zeros((XJ.shape[1], XJ.shape[1]))
        AJ[: Xr.shape[1], : Xr.shape[1]] = rec.targets[k]
        diag = np.einsum("ij,jk,ik->i", XJ @ SJ, AJ, XJ @ SJ)
        ratio = np.zeros(units.n)
        for g in range(units.n):
            idx = np.flatnonzero(units.rec_unit == g)
            c = np.full(len(idx), 1.0 / np.sqrt(len(idx)))
            ratio[g] = diag[idx].sum() * (c @ np.linalg.solve(MJ[np.ix_(idx, idx)], c))
        out[k] = ratio
    return out


def joint_blocks(rec: Records, units: Units):
    """The matrices D of fevc's joint correction, sum_g z_g' D_gg e_g with e the joint residuals and z
    the correction outcome: D_gg = B_gg M_gg^{-1} on the records g of every unit, B and M those of the
    joint fit, zero between units. Where a control varies within a unit D_gg is not symmetric. For a
    unit within which none varies it acts on the unit sum as r c c', r the unit's joint_ratios."""
    Xr, N = rec.X0, rec.Z.shape[0]
    XJ = np.hstack([Xr, rec.Z])
    SJ = pinv_sym(XJ.T @ XJ)
    MJ = np.eye(N) - XJ @ SJ @ XJ.T
    members = [np.flatnonzero(units.rec_unit == g) for g in range(units.n)]
    out = {}
    for k in COMPONENTS:
        half = (XJ @ SJ)[:, : Xr.shape[1]]
        out[k] = np.zeros((N, N))
        for idx in members:
            block = np.ix_(idx, idx)
            out[k][block] = np.linalg.solve(MJ[block], half[idx] @ rec.targets[k] @ half[idx].T).T
    return out


def joint_loads(Yrec, rec: Records, k, D, center: bool = True):
    """Record loads C y of fevc's joint estimate with the matrix D of its correction (joint_blocks),
    for outcome rows Yrec (R, N).

    With R = I - Z H' (R y = y - Z delta_hat), M_J = M_0 R the joint residual maker and B_0 the
    two-way plug-in matrix,
        C y = R'B_0 R y - (1/2) c(D M_J y) - (1/2) M_J D' c(y),
    c the centring of the correction outcome (fevc's centering(mean); none without it): the
    derivative of the estimate, by record. The loads of the fixed-offset estimate, R'C_0 R y, lack the
    last term's part along the fitted controls, -(1/2) M_J D' c(Z delta_hat), and the
    difference between the joint and the two-way corrections. With blocks r c c' from one ratio per
    unit in place of D, as the native pass had them until December 21, 2026, the loads are not those of
    the estimate where a control varies within a unit.
    """
    Yrec = np.atleast_2d(Yrec)
    Xr, Z, N = rec.X0, rec.Z, rec.Z.shape[0]
    S0 = pinv_sym(Xr.T @ Xr)
    B0 = Xr @ S0 @ rec.targets[k] @ S0 @ Xr.T
    M0 = np.eye(N) - Xr @ S0 @ Xr.T
    R = np.eye(N) - Z @ rec.H.T
    MJ = M0 @ R
    cen = (lambda V: V - V.mean(axis=1, keepdims=True)) if center else (lambda V: V)
    return Yrec @ R.T @ B0 @ R - 0.5 * cen(Yrec @ MJ.T @ D.T) - 0.5 * cen(Yrec) @ D @ MJ.T


def replacement_changes(Yrec, C, rec: Records, unit):
    """F_i = 2 r_i'(Cy)_i - r_i' C_ii r_i by draw and unit, with r_i the residual of unit i from the
    joint fit without unit i: the change of y'Cy when the records of unit i are replaced by that
    fit. Half of it is the number whose fourfold square a flagged unit enters with (estimate's
    bound). For the joint estimate C_ii holds the centring of the correction outcome only, and the
    native pass has the same number; for the fixed-offset estimate C_ii is of the order of the
    controls' leverage on the unit, and the native pass leaves it out, with the residual from the fit
    at the full-sample coefficients."""
    Yrec = np.atleast_2d(Yrec)
    res = Yrec @ rec.R.T
    block = C * (unit[:, None] == unit[None, :])
    member = rec.E != 0
    return 2.0 * ((res * (Yrec @ C)) @ member) - ((res @ block) * res) @ member


def efron_stein_bound(Yrec, C, rec: Records, unit):
    """sum_i F_i^2 with F_i the replacement_changes. By the Efron-Stein inequality
    E[sum_i F_i^2] >= Var(y'Cy) for independent units, with fitted controls, the sample-mean centre
    and any errors (the fallback on every unit; it is loose).
    """
    return np.sum(replacement_changes(Yrec, C, rec, unit) ** 2, axis=1)


def record_terms(Yrec, loads, rec: Records, center=0.0, delta=None):
    """Unit-level inputs of estimate() from record-level outcomes Yrec (R, N).

    The outcomes enter net of the controls and of a centre: yt = y - Z delta_hat - center
    (delta given: that value instead of the estimate; center "sample": the mean of
    y - Z delta_hat over the records of each draw, fevc's centre). The leave-out products
    y_i (y_i - prediction) are unbiased at any level of the outcome, but their variance grows
    with it, so the centre matters. loads (R, N) are the record loads (Cy)_r
    of the reported estimate. For unit u with records r,
        sum_r loads_r (yt_r - prediction) = a_u (yt_u - yhat_u) + w_u,
    in scaled unit coordinates, with a_u = sum_r loads_r / sqrt(f_u) and
    w_u = sum_r loads_r (yt_r - unit mean of yt). Returns (Y_unit, a, w).
    """
    Yrec = np.atleast_2d(Yrec)
    d = Yrec @ rec.H if delta is None else np.broadcast_to(delta, (Yrec.shape[0], rec.Z.shape[1]))
    Yt = Yrec - d @ rec.Z.T
    Yt = Yt - (Yt.mean(axis=1, keepdims=True) if isinstance(center, str) else center)
    Yu = Yt @ rec.E
    dev = Yt - Yu @ rec.E.T
    return Yu, loads @ rec.E, (loads * dev) @ (rec.E != 0)


def joint_pair_kernel(rec: Records, units: Units, plan: Plan, k, C):
    """The kernel between two units of the reported estimate with controls, E'C_f E with E the scaled unit
    sums and C_f the record kernel. The entries between the two units of a two-unit worker and between two
    stayers' records are those of the two-way kernel C: the rules for these rest on them, and the pair of the
    two matches of a worker has no product. So is the diagonal."""
    joint = rec.E.T @ rec.kernels[k] @ rec.E
    keep = np.eye(units.n, dtype=bool) | (~units.mover[:, None] & ~units.mover[None, :])
    keep[plan.cell_a, plan.cell_b] = keep[plan.cell_b, plan.cell_a] = True
    return np.where(keep, C, (joint + joint.T) / 2.0)


def lift_contrasts(C, plan: Plan):
    """The kernel L C L' with L the projection of the two units of every cell on their contrast: what the
    wage changes of Changes see of C, entry by entry. For the two-way kernel of the firm variance it is C."""
    L = np.eye(len(C))
    for a, b, ka, kb in zip(plan.cell_a, plan.cell_b, plan.ka, plan.kb):
        L[np.ix_([a, b], [a, b])] = np.outer([ka, kb], [ka, kb])
    return L @ C @ L.T


def varying_units(units: Units, Z):
    """Units within which a control takes more than one value over the records."""
    Z = np.asarray(Z, dtype=float).reshape(len(units.rec_unit), -1)
    first = np.full(units.n, -1)
    first[units.rec_unit[::-1]] = np.arange(len(units.rec_unit))[::-1]
    out = np.zeros(units.n, bool)
    np.logical_or.at(out, units.rec_unit, (Z != Z[first[units.rec_unit]]).any(axis=1))
    return out


def stayer_groups(units: Units):
    """The units (records) of every stayer, by worker."""
    st = np.flatnonzero(~units.mover)
    return [st[units.worker[st] == g] for g in np.unique(units.worker[st])]


def stayer_deviations(units: Units, residual, alpha):
    """Deviations d = y_g - b_g of the stayers' records from their centres, for rows of full-sample
    residuals (R, n) and of fitted worker effects by worker (R, W); zero for the movers' units.

    The centre of a record is its fitted value with the stayer's own worker effect replaced by the
    record-weighted mean of the worker effects of all other workers, so
        d_r = residual_r + alpha_g - (mean of alpha over the records of the other workers).
    The two-way fit takes the firm effects and the other workers' effects from the other records
    only, so without controls the centre is free of the stayer's outcomes. Fitted controls are not:
    with them use stayer_deviations_controls.
    """
    residual, alpha = np.atleast_2d(residual), np.atleast_2d(alpha)
    out = np.zeros_like(residual)
    N = units.mass.sum()
    total = alpha[:, units.worker] @ units.mass
    for g in stayer_groups(units):
        a, m = alpha[:, units.worker[g[0]]], len(g)
        out[:, g] = residual[:, g] + (a - (total - m * a) / (N - m))[:, None]
    return out


def stayer_deviations_controls(units: Units, Yrec, rec: Records, tol: float = 1e-8):
    """stayer_deviations with controls: the centre comes from the joint fit without the stayer, for
    record outcomes Yrec (R, N). Returns the deviations (R, n) and which stayers took the fallback.

    The two-way fit takes from a stayer its own effect only, so its rows of the residualized
    controls Zt = M_0 Z are its controls net of their means, the other rows do not depend on it,
    and the coefficients without it are a downdate by its rows,
        delta_g = delta - (Z'M_0 Z - Zt_g'Zt_g)^{-1} Zt_g'e_g,    e the joint residual.
    The deviations are then those of stayer_deviations for the two-way fit of y - Z delta_g. Where
    the fit without the stayer does not identify the controls (the smallest eigenvalue of
    I - S^{-1/2} Zt_g'Zt_g S^{-1/2}, S = Z'M_0 Z, below tol), the centre is the mean outcome of all
    other records.
    """
    Yrec = np.atleast_2d(Yrec)
    N, X = Yrec.shape[1], rec.X0
    W = int(units.worker.max()) + 1
    fit = pinv_sym(X.T @ X) @ X.T
    Zt = rec.H @ rec.ZMZ
    gamma, beta = fit @ rec.Z, Yrec @ fit.T
    worker = units.worker[units.rec_unit]
    count = np.bincount(worker, minlength=W).astype(float)
    delta = Yrec @ rec.H
    two_way = Yrec - beta @ X.T                        # M_0 y
    e = two_way - delta @ Zt.T
    root = np.linalg.inv(np.linalg.cholesky(rec.ZMZ))
    out, fallback = np.zeros((Yrec.shape[0], units.n)), []
    for g in stayer_groups(units):
        r = np.array([np.flatnonzero(units.rec_unit == u)[0] for u in g])
        w, m = worker[r[0]], len(r)
        z = Zt[r]
        fallback.append(bool(np.linalg.eigvalsh(np.eye(z.shape[1]) - root @ z.T @ z @ root.T)[0] < tol))
        if fallback[-1]:
            out[:, g] = Yrec[:, r] - ((Yrec.sum(axis=1) - Yrec[:, r].sum(axis=1)) / (N - m))[:, None]
            continue
        moved = delta - e[:, r] @ z @ np.linalg.inv(rec.ZMZ - z.T @ z)
        own = count.copy()
        own[w] = 0.0
        level = beta[:, w] - beta[:, :W] @ own / (N - m)
        level_z = gamma[w] - own @ gamma[:W] / (N - m)
        out[:, g] = two_way[:, r] + level[:, None] - moved @ (z + level_z).T
    return out, np.array(fallback)


def coefficients_without_worker(units: Units, plan: Plan, Yrec, rec: Records, maker, tol: float = 1e-8):
    """delta_hat less the control coefficients of the joint fit without the worker's records, for the
    workers of the mover cells with one prediction: (R, cells, p), and which of them are defined.

    The records of a mover with two matches leave the cross product S = Z'M_0 Z as a downdate. The
    block of M_0 on them is the identity on deviations from the match means, and on the two scaled
    means k k' M_w with k = (k_a, k_b) and M_w = M_a + M_b (maker): the worker's own effect takes the
    rest. With z the controls net of the two-way effects, e the joint residuals, and z_c, e_c their
    contrasts,
        delta_hat - delta_w = (S - z_dev'z_dev - z_c z_c' / M_w)^{-1} (z_dev'e_dev + z_c e_c / M_w).
    Undefined where the other records do not identify the coefficients.
    """
    Yrec = np.atleast_2d(Yrec)
    X, E, member = rec.X0, rec.E, rec.E != 0
    Zt = rec.H @ rec.ZMZ
    delta = Yrec @ rec.H
    e = Yrec - (Yrec @ pinv_sym(X.T @ X).dot(X.T).T) @ X.T - delta @ Zt.T
    root = np.linalg.inv(np.linalg.cholesky(rec.ZMZ))
    p, nc = rec.Z.shape[1], len(plan.cell_a)
    out, defined = np.zeros((Yrec.shape[0], nc, p)), np.zeros(nc, bool)
    for c in np.flatnonzero(~plan.cell_two & units.mover[plan.cell_a]):
        a, b, k = plan.cell_a[c], plan.cell_b[c], np.array([plan.ka[c], plan.kb[c]])
        zc, ec = k @ (E[:, [a, b]].T @ Zt), (e @ E[:, [a, b]]) @ k
        S, score = rec.ZMZ - np.outer(zc, zc) / (maker[a] + maker[b]), np.outer(ec, zc) / (maker[a] + maker[b])
        for u in (a, b):
            r = np.flatnonzero(member[:, u])
            z, d = Zt[r] - Zt[r].mean(axis=0), e[:, r] - e[:, r].mean(axis=1, keepdims=True)
            S, score = S - z.T @ z, score + d @ z
        defined[c] = np.linalg.eigvalsh(root @ S @ root.T)[0] >= tol
        if defined[c]:
            out[:, c] = np.linalg.solve(S, score.T).T
    return out, defined


def contrast_choice(units: Units, plan: Plan, Y, maker, Zunit=None, moved=None, defined=None):
    """Which mover cells with one prediction take the square of the contrast itself: (R, cells).

    Y (R, n) holds the unit outcomes net of the controls at the full-sample coefficients, and the
    averages run over the cells with two predictions neither of which uses the cell (estimate's
    left_out). With fitted controls the cell's own outcome is still in these averages through the
    coefficients. Zunit (n, p), the controls summed to units as the outcomes, and moved, defined
    (coefficients_without_worker) put them at the coefficients of the fit without the cell's worker,
    so that the choice depends on the other workers' outcomes only. Where that fit does not identify
    the coefficients the leave-out residual is kept.
    """
    Y = np.atleast_2d(Y)
    a, b, mass = plan.cell_a, plan.cell_b, units.mass
    kappa2 = mass[a] * mass[b] / (mass[a] + mass[b])
    two = plan.cell_two & (plan.cls[a] == "M2y")
    K = np.zeros_like(plan.PI1)
    K[np.arange(len(a)), a], K[np.arange(len(a)), b] = plan.ka, plan.kb
    out = np.zeros((len(Y), len(a)), bool)
    for c in np.flatnonzero(~plan.cell_two & units.mover[a]):
        own = [a[c], b[c]]
        pool = two & ~(plan.PI1[:, own] != 0).any(axis=1) & ~(plan.PI2[:, own] != 0).any(axis=1)
        if not pool.any() or (defined is not None and not defined[c]):
            continue
        x = Y if moved is None else Y + moved[:, c] @ Zunit.T
        z = x @ K[pool].T
        split = (z - x @ plan.PI1[pool].T) * (z - x @ plan.PI2[pool].T)
        s2 = split.mean(axis=1)
        d2 = np.sum(z**2 - split, axis=1) / kappa2[pool].sum()
        out[:, c] = (s2 > 0) & (kappa2[c] * d2 < s2 * (1.0 / (maker[a[c]] + maker[b[c]]) - 1.0))
    return out


def contrast_without_worker(plan: Plan, Y, Zunit, moved):
    """The scaled contrast k_a y_a + k_b y_b of every cell net of the controls at the coefficients of the fit
    without its worker: (R, cells). Arguments as in contrast_choice. With q = k_a y_a + k_b y_b at the
    full-sample coefficients and z the same contrast of the controls it is q + z'moved."""
    K = np.zeros_like(plan.PI1)
    rows = np.arange(len(plan.cell_a))
    K[rows, plan.cell_a], K[rows, plan.cell_b] = plan.ka, plan.kb
    return np.atleast_2d(Y) @ K.T + np.einsum("rck,ck->rc", moved, K @ Zunit)


def block_kernel(units: Units, C):
    """The entries of a record kernel between the records of the stayers, by unit (zero elsewhere)."""
    record = np.full(units.n, -1)
    record[units.rec_unit] = np.arange(len(units.rec_unit))
    st = np.flatnonzero(~units.mover)
    out = np.zeros((units.n, units.n))
    out[np.ix_(st, st)] = C[np.ix_(record[st], record[st])]
    return out


# --------------------------------------------------------------------------------------------
# Predictions
# --------------------------------------------------------------------------------------------

def _paths(adj, s, t, banned, kmax=2):
    """Up to kmax edge-disjoint s-t paths in an undirected graph (unit capacities), by
    breadth-first augmentations in the residual graph. adj[x] = [(y, edge, direction)], with
    direction +1 when the edge is traversed in its stored orientation. Returns edge lists."""
    flow = {}
    for _ in range(kmax):
        prev = {s: None}
        queue = deque([s])
        while queue and t not in prev:
            x = queue.popleft()
            for y, e, d in adj[x]:
                if e in banned or y in prev or flow.get(e, 0) * d > 0:
                    continue
                prev[y] = (x, e, d)
                queue.append(y)
        if t not in prev:
            break
        y = t
        while prev[y] is not None:
            x, e, d = prev[y]
            flow[e] = flow.get(e, 0) + d
            y = x
    used = {e: v for e, v in flow.items() if v != 0}
    paths = []
    while True:
        x, path = s, []
        while x != t:
            step = next(((y, e) for y, e, d in adj[x] if used.get(e, 0) * d > 0), None)
            if step is None:
                break
            y, e = step
            used[e] = 0
            path.append(e)
            x = y
        if x != t or not path:
            break
        paths.append(path)
    return paths


@dataclass
class Plan:
    P1: np.ndarray                 # scaled first prediction of every unit
    P2: np.ndarray                 # scaled second prediction (zero row when missing)
    kind: np.ndarray               # per unit: "E" two predictions, "N" one, "D" in a two-unit cell
    cls: np.ndarray                # per unit: SR, S2, M2y, M2n, M3y, M3n
    cell_a: np.ndarray             # two-unit cells: units a, b, contrast coefficients, predictions
    cell_b: np.ndarray
    ka: np.ndarray
    kb: np.ndarray
    PI1: np.ndarray                # (cells, n) scaled contrast predictions
    PI2: np.ndarray
    cell_two: np.ndarray           # cell has two contrast predictions
    case: np.ndarray = field(default=None)
    use2: np.ndarray = field(default=None)
    set_sizes: np.ndarray = field(default=None)
    stayers: "StayerSplits" = field(default=None)


class StayerSplits:
    """Every balanced split of the other records of each record of a stayer with three or more.

    A record u with m others has the C(m, ceil(m/2)) splits into a group G1 of ceil(m/2) and a
    group G2 of floor(m/2) records; rows R1, R2 hold the means of the two groups as predictions.
    The record's residual is the mean over the splits of y_u - R1 y (that of R2 is the same),
    its product the mean of (y_u - R1 y)(y_u - R2 y), and its share of the corrected kernel C~
    the mean of 2 sum C_ui C_ul (R1_i R2_l + R2_i R1_l) over the splits.
    """

    def __init__(self, groups, n):
        owner, rows = [], ([], [])
        self.groups = [np.asarray(g, dtype=np.int64) for g in groups]
        for g in self.groups:
            for u in g:
                others = g[g != u]
                m = len(others)
                for first in combinations(range(m), (m + 1) // 2):
                    mask = np.zeros(m, bool)
                    mask[list(first)] = True
                    for row, members in zip(rows, (others[mask], others[~mask])):
                        x = np.zeros(n)
                        x[members] = 1.0 / len(members)
                        row.append(x)
                    owner.append(int(u))
        self.owner = np.array(owner, dtype=np.int64)
        self.R1 = np.array(rows[0]).reshape(-1, n)
        self.R2 = np.array(rows[1]).reshape(-1, n)
        self.count = np.bincount(self.owner, minlength=n).astype(float)
        self.same = np.zeros((n, n), bool)
        for g in self.groups:
            self.same[np.ix_(g, g)] = True
        np.fill_diagonal(self.same, False)

    def terms(self, y):
        """Mean residual d and mean residual product q of every record (zero elsewhere)."""
        e1 = y[self.owner] - self.R1 @ y
        e2 = y[self.owner] - self.R2 @ y
        n, count = len(y), np.maximum(self.count, 1.0)
        return (np.bincount(self.owner, weights=e1, minlength=n) / count,
                np.bincount(self.owner, weights=e1 * e2, minlength=n) / count)

    def ctilde(self, C):
        """The records' share of C~ = C**2 + 2 (H1'H2 + H2'H1), H_s = C * P_s, mean over splits."""
        weight = (1.0 / self.count[self.owner])[:, None]
        A1, A2 = C[self.owner] * self.R1, C[self.owner] * self.R2
        return 2.0 * (A1.T @ (weight * A2) + A2.T @ (weight * A1))

    def pair_products(self, y):
        """(i, l, product) for ordered pairs of records of a stayer with four or more: the mean over
        ordered pairs j != j' of the other records R of (y_i - y_j)(y_i - y_j') times
        y_l (y_l - mean of R), unbiased for the product of the two error variances."""
        out = []
        for g in self.groups:
            if len(g) < 4:
                continue
            for i in g:
                for l in g:
                    if i == l:
                        continue
                    rest = g[(g != i) & (g != l)]
                    diff = y[i] - y[rest]
                    r = len(rest)
                    q = (diff.sum() ** 2 - np.sum(diff**2)) / (r * (r - 1))
                    out.append((int(i), int(l), q * y[l] * (y[l] - y[rest].mean())))
        return out


def build_plan(units: Units, X: np.ndarray, P: np.ndarray, tol: float = 1e-8, kmax: int = 6,
               parallel: bool = True, cap: int = 60, pair_rule: str = "published", order=None) -> Plan:
    """Cells and design-only predictions.

    order: a number for every unit. The searches meet the units in this order, so it decides between
    paths of equal length and between parallel movers, and nothing else depends on it. Without it
    the order is that of the units (choice_plans has several).

    A prediction is the least-squares fit of its target on a set of other units; the two sets of
    a cell are disjoint. The sets are built from edge-disjoint paths in the bipartite graph of
    mover units (firms and workers as nodes), assigned alternately to the two sets, plus the
    unused workers who hold units at two consecutive firms of a path (kmax = 2 and
    parallel = False give single paths).
    """
    n, W, J = units.n, int(units.worker.max()) + 1, int(units.firm.max()) + 1
    adj = [[] for _ in range(J + W)]
    by_pair = {}
    ordered = np.flatnonzero(units.mover)
    if order is not None:
        ordered = ordered[np.argsort(np.asarray(order)[ordered], kind="stable")]
    for u in ordered:
        fj, wk = int(units.firm[u]), J + int(units.worker[u])
        adj[fj].append((wk, int(u), 1))
        adj[wk].append((fj, int(u), -1))
    for w in np.flatnonzero(np.bincount(units.worker[units.mover], minlength=W) >= 2):
        us = np.flatnonzero((units.worker == w) & units.mover)
        for i in range(len(us)):
            for j in range(i + 1, len(us)):
                key = tuple(sorted((int(units.firm[us[i]]), int(units.firm[us[j]]))))
                by_pair.setdefault(key, []).append((int(us[i]), int(us[j])))
    if order is not None:
        for pairs in by_pair.values():
            pairs.sort(key=lambda x: min(order[x[0]], order[x[1]]))
    P1, P2 = np.zeros((n, n)), np.zeros((n, n))
    kind = np.full(n, "N", dtype=object)
    cls = np.full(n, "", dtype=object)
    cells, sizes = [], []
    M = np.eye(n) - P

    def fit(target, members):
        """Least-squares weights on `members` that reproduce `target` (None if they cannot)."""
        members = np.array(sorted(members), dtype=np.int64)
        cols = np.flatnonzero(np.abs(X[members]).sum(axis=0) > 0)
        if np.abs(np.delete(target, cols)).max(initial=0.0) > 1e-12:
            return None
        w = np.linalg.lstsq(X[np.ix_(members, cols)].T, target[cols], rcond=None)[0]
        if np.abs(X[np.ix_(members, cols)].T @ w - target[cols]).max() > 1e-9:
            return None
        out = np.zeros(n)
        out[members] = w
        out[np.abs(out) < 1e-13] = 0.0
        return out

    def grow(paths, banned):
        """Two disjoint member sets from alternating paths, each widened by parallel movers."""
        sets = [set(), set()]
        for i, path in enumerate(paths):
            sets[i % 2].update(path)
        if parallel:
            used = set(banned) | sets[0] | sets[1]
            for i, path in enumerate(paths):
                firms = [int(units.firm[e]) for e in path]
                for f1, f2 in zip(firms[:-1], firms[1:]):
                    if f1 == f2:
                        continue
                    for u1, u2 in by_pair.get(tuple(sorted((f1, f2))), []):
                        if len(sets[i % 2]) >= cap:
                            break
                        if u1 in used or u2 in used:
                            continue
                        sets[i % 2].update((u1, u2))
                        used.update((u1, u2))
        return sets

    stayers = []
    for w in range(W):
        us = np.flatnonzero(units.worker == w)
        if not units.mover[us[0]]:
            if len(us) >= 3:
                stayers.append(us)
                for i, u in enumerate(us):
                    others = np.delete(us, i)
                    g1, g2 = others[0::2], others[1::2]
                    P1[u, g1] = 1.0 / len(g1)
                    P2[u, g2] = 1.0 / len(g2)
                    kind[u], cls[u] = "E", "SR"
            else:
                a, b = us
                cells.append((a, b, np.zeros(n), np.zeros(n), True))
                kind[us], cls[us] = "D", "S2"
            continue
        own = set(int(u) for u in us)
        if len(us) == 2:
            a, b = us
            fa, fb = units.mass[a], units.mass[b]
            ka, kb = np.sqrt(fb / (fa + fb)), -np.sqrt(fa / (fa + fb))
            target = ka * X[a] + kb * X[b]
            paths = _paths(adj, int(units.firm[a]), int(units.firm[b]), own, kmax)
            w1 = w2 = None
            if len(paths) >= 2:
                sets = grow(paths, own)
                w1, w2 = fit(target, sets[0]), fit(target, sets[1])
                sizes.append((len(sets[0]), len(sets[1])))
            if w1 is not None and w2 is not None:
                cells.append((a, b, w1, w2, True))
                cls[us] = "M2y"
            else:
                cells.append((a, b, None, None, False))
                cls[us] = "M2n"
            kind[us] = "D"
            continue
        for u in us:
            paths = _paths(adj, int(units.firm[u]), J + w, {int(u)}, 2)
            if not paths:
                raise ValueError("a mover unit without a leave-out prediction")
            if len(paths) == 2:
                # Each side: the worker's other unit at the end of its path, and firm-to-firm
                # paths from the unit's firm to that unit's firm that avoid the worker.
                sides = []
                used = set(own)
                for path in paths:
                    sides.append([path])
                    used.update(path)
                for _ in range(max(kmax // 2 - 1, 0)):
                    for sidx in (0, 1):
                        end_firm = int(units.firm[sides[sidx][0][-1]])
                        extra = _paths(adj, int(units.firm[u]), end_firm, used, 1)
                        if extra:
                            sides[sidx].append(extra[0])
                            used.update(extra[0])
                sets = [set(), set()]
                for sidx in (0, 1):
                    for path in sides[sidx]:
                        sets[sidx].update(path)
                if parallel:
                    taken = set(used)
                    for sidx in (0, 1):
                        for path in sides[sidx]:
                            firms = [int(units.firm[e]) for e in path]
                            for f1, f2 in zip(firms[:-1], firms[1:]):
                                if f1 == f2:
                                    continue
                                for u1, u2 in by_pair.get(tuple(sorted((f1, f2))), []):
                                    if len(sets[sidx]) >= cap:
                                        break
                                    if u1 in taken or u2 in taken:
                                        continue
                                    sets[sidx].update((u1, u2))
                                    taken.update((u1, u2))
                w1, w2 = fit(X[u], sets[0]), fit(X[u], sets[1])
                if w1 is not None and w2 is not None:
                    P1[u], P2[u] = w1, w2
                    kind[u], cls[u] = "E", "M3y"
                    sizes.append((len(sets[0]), len(sets[1])))
                    continue
            P1[u] = fit(X[u], set(paths[0]))
            cls[u] = "M3n"

    nc = len(cells)
    cell_a, cell_b = np.zeros(nc, np.int64), np.zeros(nc, np.int64)
    ka, kb = np.zeros(nc), np.zeros(nc)
    PI1, PI2 = np.zeros((nc, n)), np.zeros((nc, n))
    two = np.zeros(nc, bool)
    for c, (a, b, w1, w2, ok) in enumerate(cells):
        fa, fb = units.mass[a], units.mass[b]
        ka[c], kb[c] = np.sqrt(fb / (fa + fb)), -np.sqrt(fa / (fa + fb))
        cell_a[c], cell_b[c], two[c] = a, b, ok
        if ok:
            PI1[c], PI2[c] = w1, w2
        else:
            # One path only: the leave-worker-out least-squares prediction of the contrast.
            idx = np.array([a, b])
            k = np.array([ka[c], kb[c]])
            row = k @ np.linalg.pinv(M[np.ix_(idx, idx)], rcond=1e-9) @ M[idx]
            pred = -row
            pred[idx] = 0.0
            PI1[c] = PI2[c] = pred
        # Level predictions of the two units, for the leave-out products of the pair term.
        P1[a] = PI1[c] / ka[c]
        P1[a, b] = -kb[c] / ka[c]
        P1[b] = PI1[c] / kb[c]
        P1[b, a] = -ka[c] / kb[c]
    plan = Plan(P1, P2, kind, cls, cell_a, cell_b, ka, kb, PI1, PI2, two)
    plan.stayers = StayerSplits(stayers, n)
    plan.set_sizes = np.array(sizes, dtype=float).reshape(-1, 2)
    # Certificates: unbiased, no own weight, disjoint supports, contrast free of the units.
    S1, S2 = P1 != 0, P2 != 0
    has2 = S2.any(axis=1)
    err = [np.abs(P1 @ X - X).max(), np.abs((P2 @ X - X)[has2]).max() if has2.any() else 0.0,
           np.abs(np.diag(P1)).max(), np.abs(np.diag(P2)).max(), float((S1 & S2).sum())]
    if nc:
        K = np.zeros((nc, n))
        K[np.arange(nc), cell_a], K[np.arange(nc), cell_b] = ka, kb
        err += [np.abs(PI1 @ X - K @ X).max(), np.abs(PI2 @ X - K @ X).max(),
                np.abs(PI1[np.arange(nc), cell_a]).max(), np.abs(PI1[np.arange(nc), cell_b]).max(),
                float(((PI1 != 0) & (PI2 != 0))[two].sum())]
    if max(err) > tol:
        raise ValueError(f"invalid prediction plan: {err}")
    plan.case, plan.use2 = pair_cases_fast(S1, S2, pair_rule)
    return plan


def choice_plans(units: Units, X: np.ndarray, P: np.ndarray, count: int, seed: int = 0, **options):
    """`count` choices of the prediction sets: the plan of build_plan, and then its plans with the units
    in random orders. They depend on the design and on `seed` alone, never on the outcomes."""
    rng = np.random.RandomState(seed)
    return [build_plan(units, X, P, order=None if k == 0 else rng.permutation(units.n), **options)
            for k in range(count)]


def pair_cases_fast(S1: np.ndarray, S2: np.ndarray, rule: str = "published"):
    """Pair cases 1-6 of the supplement, vectorized (reference.pair_cases, both rules)."""
    n = S1.shape[0]
    Q = ~S2.any(axis=1)
    f1, f2 = S1.astype(np.float32), S2.astype(np.float32)
    o11, o12, o21, o22 = f1 @ f1.T > 0, f1 @ f2.T > 0, f2 @ f1.T > 0, f2 @ f2.T > 0
    use2 = S1.copy()                      # the prediction of i that excludes l is the second
    u, ut = use2, use2.T
    shared = np.where(u, np.where(ut, o22, o21), np.where(ut, o12, o11))
    in_i = S1 | S2
    Qil = S1 & Q[:, None]
    c1 = ~shared & ~Qil & ~Qil.T
    c2 = ~in_i & ~Q[:, None] & ~Qil.T
    c3 = ~in_i.T & ~Q[None, :] & ~Qil
    case = np.where(c1, 1, np.where(c2, 2, np.where(c3, 3, np.where(~Qil, 4, np.where(~Qil.T, 5, 6)))))
    if rule == "mixed":
        # Kline's ordering for pairs of rows with two predictions each.
        full = ~Q[:, None] & ~Q[None, :]
        mixed = np.where(~in_i, 2, np.where(~in_i.T, 3, np.where(~shared, 1, 4)))
        case = np.where(full, mixed, case)
    case = case.astype(np.int8)
    np.fill_diagonal(case, 0)
    return case, use2


# --------------------------------------------------------------------------------------------
# Estimator
# --------------------------------------------------------------------------------------------

def _cell_corrections(C, plan: Plan, mass, lam="exact"):
    """Flattened split-dependence corrections of the two-unit cells, per branch.

    In unit-mean coordinates the adjusted load of branch x is L_x = sqrt(f_x)(Cy)_x
    +/- Cbar (q - pbar)/2 (plus for a, minus for b), with Cbar the within-pair coefficient and
    pbar the mean of the two contrast predictions. Its noise is correlated with both prediction
    errors, which adds 8 sum_{l in S1, l' in S2} u1_l u2_l' v_l v_l' to E[4 L_x^2 tau~], with
    u_s,l = (sqrt(f_x) C_xl -/+ Cbar pi_s,l / (4 kappa)) pi_s,l / kappa in scaled coordinates.
    Returns index arrays (branch id, l, l', coefficient) for the products taken from the pair
    rules, and a dict of arrays for the Lambda products that have an exactly unbiased estimate.

    Lambda products (lam = "exact", the default). Each is sigma_i^2 sigma_l^2 with i a unit of the
    worker and l in one contrast set S_s. With t the other set, y_i (q - q_hat_t) / k_i is the
    leave-out product of i whose prediction avoids l. Times a product of l it is exactly unbiased
    (also for skewed errors) when
      * l has two predictions and both avoid the worker: times the split product of l;
      * l has one prediction that avoids the worker and shares no unit with S_t: times
        y_l (y_l - y_hat_l); for a unit of another two-unit worker either of its two contrast
        predictions may serve.
    Otherwise the product comes from the pair rules with the sign of its own coefficient
    (lam = "kss" uses those for every product).
    """
    bid, kk, ll, hh = [], [], [], []
    direct = {k: [] for k in ("bid", "coef", "unit", "k", "cell", "t", "l", "mode", "lcell", "lk", "lt")}
    cmax = float(np.abs(C).max())
    n = C.shape[0]
    S1b, S2b = plan.P1 != 0, plan.P2 != 0
    SET = (plan.PI1 != 0, plan.PI2 != 0)
    cell_of = np.full(n, -1)
    k_of = np.ones(n)
    nc_all = len(plan.cell_a)
    cell_of[plan.cell_a], cell_of[plan.cell_b] = np.arange(nc_all), np.arange(nc_all)
    k_of[plan.cell_a], k_of[plan.cell_b] = plan.ka, plan.kb

    def product_mode(l, a, b, St):
        """(mode, cell of l, k of l, prediction of l) of an exactly unbiased product, or mode 0."""
        if plan.kind[l] == "E":
            if not (S1b[l, a] or S1b[l, b] or S2b[l, a] or S2b[l, b]):
                return 1, 0, 1.0, 0
        elif plan.kind[l] == "D":
            v = cell_of[l]
            for tp in ((0, 1) if plan.cell_two[v] else (0,)):
                Sv = SET[tp][v]
                if not Sv[a] and not Sv[b] and not (Sv & St).any():
                    return 3, v, k_of[l], tp
        elif not (S1b[l, a] or S1b[l, b]) and not (S1b[l] & St).any():
            return 2, 0, 1.0, 0
        return 0, 0, 1.0, 0

    for c in np.flatnonzero(plan.cell_two):
        a, b = plan.cell_a[c], plan.cell_b[c]
        fa, fb = mass[a], mass[b]
        kappa = np.sqrt(fa * fb / (fa + fb))
        cbar = C[a, b] * np.sqrt(fa * fb)
        s1, s2 = np.flatnonzero(plan.PI1[c]), np.flatnonzero(plan.PI2[c])
        if not (len(s1) and len(s2)):
            continue
        for branch, (x, fx, sign) in enumerate(((a, fa, -1.0), (b, fb, 1.0))):
            u1 = (np.sqrt(fx) * C[x, s1] + sign * cbar * plan.PI1[c, s1] / (4 * kappa)) * plan.PI1[c, s1] / kappa
            u2 = (np.sqrt(fx) * C[x, s2] + sign * cbar * plan.PI2[c, s2] / (4 * kappa)) * plan.PI2[c, s2] / kappa
            H = 8.0 * np.outer(u1, u2)
            kk.append(np.repeat(s1, len(s2)))
            ll.append(np.tile(s2, len(s1)))
            hh.append(H.ravel())
            bid.append(np.full(H.size, 2 * c + branch))
            if lam in ("exact", "kss") and abs(C[a, b]) > ZERO_TOL * cmax:
                # The adjusted load also correlates with the contrast noise and with each
                # prediction error. In scaled coordinates this adds
                #   Lambda_x = (4/h^2) sum_l [h^2 (3 d a_l - d^2 p_l / 4) v_x v_l
                #                             + r^2 (-d a_l - d^2 p_l / 4) v_o v_l],
                # h = k_x, r = k_o, d = C_ab / (2 r), a_l = (C_xl + C_ab pi_l / (4 r)) pi_l,
                # p_l = pi_l^2, over the units l of both sets: products of two variances with
                # design coefficients, corrected like the dependence term.
                o = b if x == a else a
                h, r = (plan.ka[c], plan.kb[c]) if x == a else (plan.kb[c], plan.ka[c])
                d = C[a, b] / (2.0 * r)
                for s_index, (sidx, pi) in enumerate(((s1, plan.PI1[c, s1]), (s2, plan.PI2[c, s2]))):
                    al = (C[x, sidx] + C[a, b] * pi / (4.0 * r)) * pi
                    pl = pi**2
                    St = SET[1 - s_index][c]
                    modes = [product_mode(int(l), a, b, St) if lam == "exact" else (0, 0, 1.0, 0)
                             for l in sidx]
                    exact = np.array([m[0] > 0 for m in modes])
                    for unit, kunit, coef in ((x, h, 4.0 * (3.0 * d * al - d**2 * pl / 4.0)),
                                              (o, r, 4.0 * r**2 / h**2 * (-d * al - d**2 * pl / 4.0))):
                        if (~exact).any():
                            kk.append(np.full(int((~exact).sum()), unit))
                            ll.append(sidx[~exact])
                            hh.append(coef[~exact])
                            bid.append(np.full(int((~exact).sum()), 2 * c + branch))
                        for j in np.flatnonzero(exact):
                            mode, lcell, lk, lt = modes[j]
                            for key, val in (("bid", 2 * c + branch), ("coef", coef[j]), ("unit", unit),
                                             ("k", kunit), ("cell", c), ("t", 1 - s_index),
                                             ("l", int(sidx[j])), ("mode", mode), ("lcell", lcell),
                                             ("lk", lk), ("lt", lt)):
                                direct[key].append(val)
    direct = {k: np.array(v, dtype=float if k in ("coef", "k", "lk") else np.int64) for k, v in direct.items()}
    if not bid:
        z = np.zeros(0, np.int64)
        return z, z, z, np.zeros(0), direct
    return (np.concatenate(bid), np.concatenate(kk).astype(np.int64),
            np.concatenate(ll).astype(np.int64), np.concatenate(hh), direct)


class Reroute:
    """Predictions made for a pair of matches that use each other.

    The edges are the contrasts of two-match workers and the units of other workers. For edges e
    and f the product of the variances of their units is estimated by the product of two
    residuals of e, from disjoint predictions that avoid f, with the leave-out product of a unit
    of f whose prediction avoids e. It is unbiased whatever the predictions share, because no
    error enters both residuals of e. The prediction set of e that does not hold f is kept; the
    other one is replaced by up to two paths of the network that avoid f and the kept set.
    A two-match worker in the part of e gives the sum of its two variances only and enters with
    the smaller of its coefficients, so the estimate is at most the product's value in mean.
    """

    def __init__(self, units: Units, X, plan: Plan, paths: int = 2):
        self.units, self.X, self.plan, self.paths = units, X, plan, paths
        self.n, self.J, W = units.n, int(units.firm.max()) + 1, int(units.worker.max()) + 1
        self.adj = [[] for _ in range(self.J + W)]
        for u in np.flatnonzero(units.mover):
            fj, wk = int(units.firm[u]), self.J + int(units.worker[u])
            self.adj[fj].append((wk, int(u), 1))
            self.adj[wk].append((fj, int(u), -1))
        self.nc = nc = len(plan.cell_a)
        cell = np.full(self.n, -1)
        cell[plan.cell_a], cell[plan.cell_b] = np.arange(nc), np.arange(nc)
        self.edge = np.where(cell >= 0, cell, nc + np.arange(self.n))
        self.k = np.ones(self.n)
        self.k[plan.cell_a], self.k[plan.cell_b] = plan.ka, plan.kb
        self.memo = {}

    def own(self, e):
        return [int(self.plan.cell_a[e]), int(self.plan.cell_b[e])] if e < self.nc else [int(e - self.nc)]

    def rows(self, e):
        """Prediction rows of the edge, none for a missing second one."""
        if e < self.nc:
            return [self.plan.PI1[e], self.plan.PI2[e] if self.plan.cell_two[e] else None]
        u = e - self.nc
        return [self.plan.P1[u], self.plan.P2[u] if self.plan.kind[u] == "E" else None]

    def focal(self, e):
        out = np.zeros(self.n)
        out[self.own(e)] = self.k[self.own(e)]
        return out

    def residuals(self, e, f):
        """(two residual rows of e that avoid f or None, one residual row of e that avoids f or None)."""
        first, second = self.rows(e)
        other = self.own(f)
        in1 = bool(np.any(first[other] != 0))
        in2 = second is not None and bool(np.any(second[other] != 0))
        one = None if in1 and second is None else self.focal(e) - (second if in1 else first)
        if second is None:
            return None, one
        if not in1 and not in2:
            return (self.focal(e) - first, self.focal(e) - second), one
        kept = second if in1 else first
        own = self.own(e)
        banned = set(own) | set(other) | set(int(i) for i in np.flatnonzero(kept))
        end = int(self.units.firm[own[1]]) if len(own) == 2 else self.J + int(self.units.worker[own[0]])
        found = []
        for _ in range(self.paths):
            path = _paths(self.adj, int(self.units.firm[own[0]]), end, banned, 1)
            if not path:
                break
            found += path[0]
            banned |= set(path[0])
        if not found:
            return None, one
        target = self.focal(e) @ self.X
        members = np.array(sorted(found))
        w = np.linalg.lstsq(self.X[members].T, target, rcond=None)[0]
        if np.abs(self.X[members].T @ w - target).max() > 1e-9:
            raise ValueError("a rerouted prediction is not unbiased")
        row = np.zeros(self.n)
        row[members] = w
        return (self.focal(e) - kept, self.focal(e) - row), one

    def pair(self, e, f):
        """Options (edge with two residuals, other edge, residual rows, residual row of the other)."""
        key = (int(min(e, f)), int(max(e, f)))
        if key not in self.memo:
            res = {key[0]: self.residuals(*key), key[1]: self.residuals(key[1], key[0])}
            self.memo[key] = [(p, q, *res[p][0], res[q][1]) for p, q in (key, key[::-1])
                              if res[p][0] is not None and res[q][1] is not None]
        return self.memo[key]


class Changes:
    """Pair term of the firm variance in wage changes.

    The kernel of the firm variance sees a two-match worker only through the contrast of its two
    matches (Lemma 2 of the note). With the contrasts and the units of the other movers as the
    units, the design is KSS's first-difference design extended by the latter, and their pair term
    applies as written (`reference.variance_estimate`): no product contains a worker effect twice.
    Stayers have zero rows.
    """

    def __init__(self, C, plan: Plan, units: Units):
        n = units.n
        cells = np.flatnonzero(units.mover[plan.cell_a])
        rest = np.flatnonzero(units.mover & (plan.kind != "D"))
        a, b, m = plan.cell_a[cells], plan.cell_b[cells], len(cells)
        self.K = np.zeros((m + len(rest), n))
        self.K[np.arange(m), a], self.K[np.arange(m), b] = plan.ka[cells], plan.kb[cells]
        self.K[m + np.arange(len(rest)), rest] = 1.0
        self.C = self.K @ C @ self.K.T
        np.fill_diagonal(self.C, 0.0)

        def weights(contrast, unit, two):
            rows = np.vstack([contrast[cells], unit[rest]])
            rows = np.hstack([rows[:, a] / plan.ka[cells], rows[:, rest]])
            return np.where(two[:, None] & (np.abs(rows) > 1e-12), rows, 0.0)

        every = np.ones(len(self.K), bool)
        two = np.concatenate([plan.cell_two[cells], plan.kind[rest] == "E"])
        self.sup = SplitSupport(weights(plan.PI1, plan.P1, every), weights(plan.PI2, plan.P2, two))
        # First leave-out products spread over the units, for the separable sum: the product of a
        # contrast in equal parts on its two units, per unit of mass.
        self.spread = np.zeros((n, len(self.K)))
        kappa2 = units.mass[a] * units.mass[b] / (units.mass[a] + units.mass[b])
        self.spread[a, np.arange(m)] = units.mass[a] / (2.0 * kappa2)
        self.spread[b, np.arange(m)] = units.mass[b] / (2.0 * kappa2)
        self.spread[rest, m + np.arange(len(rest))] = 1.0

    def pair(self, Y, flagged=None):
        """Pair term; a unit that holds a flagged unit has no pairs."""
        C = self.C
        if flagged is not None and np.any(flagged):
            drop = (np.abs(self.K[:, flagged]) > 0).any(axis=1)
            C = np.where(drop[:, None] | drop[None, :], 0.0, C)
        return variance_estimate(np.atleast_2d(Y) @ self.K.T, C, self.sup, center=0.0).pair_term

    def first_products(self, y):
        z = self.K @ y
        return self.spread @ (z * (z - self.sup.P1 @ z))


class _Products:
    """sum of c (d1'y)(d2'y) y_v (r'y) / k_v over rows, by group."""

    def __init__(self, reroute: Reroute):
        self.r, self.rows = reroute, []

    def add(self, options, coef, group):
        for p, q, d1, d2, r in options:
            for v in self.r.own(q):
                c = min((coef.get((u, v), 0.0) + coef.get((v, u), 0.0)) / self.r.k[u] ** 2 for u in self.r.own(p))
                if c != 0.0:
                    self.rows.append((c / len(options) / self.r.k[v], d1, d2, r, v, group))

    def finish(self):
        if self.rows:
            c, d1, d2, r, v, g = zip(*self.rows)
            self.flat = (np.array(c), csr_matrix(np.array(d1)), csr_matrix(np.array(d2)), csr_matrix(np.array(r)),
                         np.array(v), np.array(g))
        return self

    def total(self, y, size):
        if not self.rows:
            return np.zeros(size)
        c, d1, d2, r, v, g = self.flat
        return np.bincount(g, weights=c * (d1 @ y) * (d2 @ y) * y[v] * (r @ y), minlength=size)


def residuals(y, plan: Plan, rule: str = "max"):
    """Residuals e1, e2 of the two predictions of every unit and the split product, for one
    outcome row: for a record of a stayer with three or more records the means over its splits
    (StayerSplits), except under rule "kss"."""
    e1, e2 = y - plan.P1 @ y, y - plan.P2 @ y
    split = e1 * e2
    if rule != "kss" and plan.stayers is not None and len(plan.stayers.owner):
        d, q = plan.stayers.terms(y)
        sr = plan.stayers.count > 0
        e1[sr], e2[sr], split[sr] = d[sr], d[sr], q[sr]
    return e1, e2, split


def least_upper(A, B):
    """(A + B + |A - B|) / 2: the upper bound of two symmetric 2 x 2 matrices with least trace.
    A, B: (3, m) arrays of entries 11, 12, 22."""
    d11, d12, d22 = A - B
    det, trace = d11 * d22 - d12**2, d11 + d22
    spread = np.sqrt(np.maximum(trace**2 - 4 * det, 0.0))
    definite = (det >= 0) | (spread == 0)
    s = np.where(spread == 0, 1.0, spread)
    sign = np.where(trace >= 0, 1.0, -1.0)
    square = np.stack([d11**2 + d12**2, d12 * trace, d12**2 + d22**2])
    size = np.where(definite, sign * np.stack([d11, d12, d22]),
                    (square - det * np.array([[1.0], [0.0], [1.0]])) / s)
    return (A + B + size) / 2


def estimate(Y, C, plan: Plan, center, mass, rule: str = "max", adjust: bool = True,
             cover: bool = False, cell_pairs: bool = True, lam="exact", shift=None, within=None,
             branch: str = "max", reroute: Reroute = None, lead=None, changes: Changes = None,
             left_out=None, flagged=None, bound=None, blocks=None, block_kernel=None,
             twomatch: str = "symmetric", choice=None, varies=None, own_value=None, joint_left=None,
             pair_kernel=None):
    """Variance estimates for outcome rows Y (R, n), scaled coordinates.

    center: design-fixed centre per unit (scaled) for the centred squares of the sign branch;
    the expectation bound needs a centre that does not depend on the outcomes. "sample" uses the
    record-weighted sample mean of each draw instead (KSS's practice; an O(1/n) difference).
    rule: "max" (two-unit rule), "sum" (both units, no maximum), "kss" (the supplement as
    written: centred squares for every row without a second prediction).
    adjust: use the adjusted loads of the two-unit rule (the partner's level is replaced by the
    average of its own mean and the other unit's mean net of the predicted contrast); without
    it the loads are the realized (Cy)_x.
    twomatch: "symmetric" is the two-unit rule above, whose bound needs errors with zero third
    moments and a fourth-moment condition where C_ab != 0. "bound", the package's default, needs
    neither: with rule "max", the two units of every cell with C_ab != 0 enter the first term one by
    one with
        D_x^2,   D_x = 2 (a_x r_x + w_x) - C_xx r_x^2,
    r_x the residual of unit x from the fit without it (left_out; without it from its first
    prediction), the change of the statistic when y_x is replaced by its prediction (C_xx = 0 for
    exact kernels). Where the raw loads sqrt(f_x) a_x of the two units have one sign, only the
    larger of the two squares is kept: with d the residual of the contrast this is
    4 max(g^2, h^2) d^2 for 4 (g^2 + h^2) d^2, and the bound holds without a condition on the
    errors. Both squares stay for a cell with a unit within which a control varies (varies) and with
    lead. The cell then has no corrections of its own; its pairs with other units and
    the missing product of its own pair are as before. With lead the outer products of
    (lead_x r_x, D_x) take the place of the bound on the two branches.
    varies: (n,) booleans, the units within which a control varies (varying_units). None without
    within; with within and no varies every unit of two or more records counts as one.
    cover: add Cbar^2 tau~^2, which covers the within-pair product 4 Cbar^2 v_a v_b for any
    kurtosis.
    lam: the Lambda correction of the two-unit rule (the proved bound needs it): "exact" uses
    exactly unbiased products where they exist, "kss" the pair rules only, False leaves it out.
    cell_pairs: for a two-unit cell w = {a, b} and an outside unit l that is in neither contrast
    prediction of w and whose own prediction uses neither a nor b, tau~_w y_l (y_l - p_l) is
    unbiased for (k_a^2 v_a + k_b^2 v_b) v_l. The pairs (a, l) and (b, l) then enter the pair term
    through min(C~_al / k_a^2, C~_bl / k_b^2) tau~_w y_l (y_l - p_l), whose expectation is at
    most C~_al v_a v_l + C~_bl v_b v_l, unless both pairs already have independent leave-out
    products (case 1).
    shift, within: (R, n) arrays for a model with controls (record_terms). The load of unit i in
    the first term is a_i = (Cy)_i + shift_i, and within_i = w_i is the unit's load-weighted
    within-unit residual, which needs no prediction. With r_s the prediction residuals, a unit
    with two predictions contributes 4 (a r_1 + w)(a r_2 + w), a unit with one 4 (a r_1 + w)^2,
    and a two-unit worker its rule on the loads a_x plus
    sum_x [8 a_x w_x (q - q_bar) / k_x + 4 w_x^2]; (q - q_bar) / k_x has the error of unit x and
    is independent of the other unit's w. The pair term and the corrections are unchanged.
    branch: "max" takes the larger of the two branches of a cell; "load" takes the branch with
    the larger squared load, so that the noise of the contrast variance, which can be negative,
    does not enter through a maximum.
    left_out: (E, M) with E (R, n) the residuals of every unit from the least-squares fit without it
    and M (n,) the diagonal of the residual maker. Units with one prediction, and the bound on
    every unit, then use these residuals in place of the one prediction's; a cell of a mover with
    one prediction uses its contrast itself where (k^2) d^2 < s^2 (1 / (M_a + M_b) - 1), with s^2
    the mean split product of the movers' cells with two predictions and d^2 the mean square of
    their contrasts net of it, per unit of mass. The means for a cell run over the cells whose
    two predictions use neither of its units, so the choice depends on the other units only.
    choice: (R, cells) booleans from contrast_choice in place of that comparison: with fitted
    controls the outcomes here hold every unit's own through the coefficients.
    own_value: (R, cells) the scaled contrasts whose squares the cells of choice take, from
    contrast_without_worker: net of the controls at the coefficients of the fit without the worker. At
    the full-sample coefficients (own_value None) a control can take up the cell's own error, and
    the square need not have a mean of at least its variance.
    joint_left: (R, n) the leave-out residuals of the joint fit, (Y @ rec.R.T) @ rec.E for record
    outcomes Y, in place of left_out's for the units of movers with three or more matches. Those of left_out
    come from the two-way fit net of the controls at the full-sample coefficients.
    pair_kernel: (n, n) the kernel of the pair term and of the corrections for shared predictions in
    place of C: with controls joint_pair_kernel, the kernel whose loads the first term has. With C the first
    term supplies the pairs of one kernel and the pair term takes out those of another, which can be more. For
    the firm variance changes is built for it too.
    changes: the pair term of the firm variance in wage changes (class Changes, built for the same
    C). It holds the dependence terms of the cells, whose own corrections are then left out.
    flagged, bound: (n,) booleans and (R, n) numbers F for units on whose products the fitted
    controls have too much leverage (the two units of a two-unit cell together). Such a unit
    contributes 4 F^2 to the first term and to the conservative bound, in place of its part, and
    nothing to the pair term: its pairs and the corrections of its own first term are left out
    (rows and columns of C set to zero there).
    blocks: (R, n) deviations d of the stayers' records from their centres (stayer_deviations).
    Every stayer g is then one block: its records have no part in the first term, the pair term or
    the bound on every unit, and
        U_g = D_g^2,   D_g = 2 d_g'a_g - d_g'C_gg d_g,
    with a the loads, is added to all three ("stayers" holds the sum, "blocks" the stayers and
    "changes" their D_g). D_g is the change of the reported statistic when the stayer's outcomes
    are replaced by their centres, so by the Efron-Stein inequality the sum of the U_g has a mean
    of at least what the stayers add to the variance, whatever the dependence of the records of
    one stayer. That needs a centre free of all of the stayer's outcomes and, in C_gg, the kernel
    of the statistic whose loads are a: with controls that is block_kernel (block_kernel()), not
    the two-way C. With lead the outer products of (w_g'd_g, D_g) are added to the two matrices.
    reroute: products made for the pair (class Reroute) in place of the rules for pairs without
    an unbiased product, and for two records of a stayer with four or more records
    (StayerSplits.pair_products).
    lead: unit weights w of a leading direction, with C the kernel of the remainder. Adds
    s11 = Var(w'y) and s12 = Cov(w'y, y'Cy): a unit with two predictions enters with its residual
    product, a cell with the bound (A + B + |A - B|)/2 on the two branches as 2 x 2 matrices, the
    corrections in their 22 entries, measured in units of the two standard deviations; the 22
    entry of that bound replaces the first term above. f11, f12, f22 are sums with unadjusted loads
    and one squared residual per unit, and no pair term: a positive semidefinite matrix for the
    draws whose estimate is not positive definite.
    Returns a dict of (R,) arrays: estimate, first-term pieces and the pair term.
    """
    Y = np.atleast_2d(np.asarray(Y, dtype=float))
    R, n = Y.shape
    load_shift = shift                 # `shift` is reused below for the adjusted loads of a cell
    sample_center = isinstance(center, str) and center == "sample"
    P1, P2, case, use2 = plan.P1, plan.P2, plan.case, plan.use2
    sup_like = type("S", (), {"P1": P1, "P2": P2})
    fl = np.zeros(n, bool) if flagged is None else np.asarray(flagged, bool)
    if twomatch not in ("symmetric", "bound") or (twomatch == "bound" and rule != "max"):
        raise ValueError("twomatch is symmetric or, with rule max, bound")
    if varies is None:
        varies = np.zeros(n, bool) if within is None else np.asarray(mass) > 1.5
    vary = np.asarray(varies, bool)
    if fl.any() and (lead is not None or rule == "kss"):
        raise ValueError("flagged units need rule max or sum and no leading direction")
    stayer_blocks = []
    if blocks is not None:
        # The records of a stayer in blocks are units without a part of their own.
        if rule == "kss":
            raise ValueError("stayers in blocks need rule max or sum")
        blocks = np.atleast_2d(blocks)
        stayer = np.isin(plan.cls, ("SR", "S2"))
        two = plan.cls[plan.cell_a] == "S2"
        stayer_blocks = list(plan.stayers.groups) + [np.array(g) for g in zip(plan.cell_a[two], plan.cell_b[two])]
        CB = C if block_kernel is None else block_kernel
        bound = np.where(stayer, 0.0, 0.0 if bound is None else bound) * np.ones((R, 1))
        fl = fl | stayer
    # The kernel of the pair term: no pair of a flagged unit, and no correction of its own term.
    CP = C if pair_kernel is None else pair_kernel
    if np.abs((CP - C)[plan.cell_a, plan.cell_b]).max(initial=0.0) > 0:
        raise ValueError("the pair kernel must keep the entries of the two units of a cell")
    Cp = np.where(fl[:, None] | fl[None, :], 0.0, CP) if fl.any() else CP
    stayers = plan.stayers if rule != "kss" and plan.stayers is not None and len(plan.stayers.owner) else None
    if stayers is not None:
        # The records' splits enter C~ as their mean.
        own = stayers.count > 0
        Ct = ctilde(Cp, type("S", (), {"P1": np.where(own[:, None], 0.0, P1),
                                       "P2": np.where(own[:, None], 0.0, P2)})) + stayers.ctilde(Cp)
    else:
        Ct = ctilde(Cp, sup_like)
    neg = Ct < 0
    isE = plan.kind == "E"
    isN = plan.kind == "N"
    isD = plan.kind == "D"
    a, b, ka, kb = plan.cell_a, plan.cell_b, plan.ka, plan.kb
    nc = len(a)
    bid, kk, ll, hh, direct = _cell_corrections(CP, plan, mass, lam)
    pair_changes = None
    if changes is not None:
        bid, kk, ll, hh = bid[:0], kk[:0], ll[:0], hh[:0]
        pair_changes = changes.pair(Y, fl)
    if nc:
        sa, sb = np.sqrt(mass[a]), np.sqrt(mass[b])
        kappa = np.sqrt(mass[a] * mass[b] / (mass[a] + mass[b]))
        cbar = C[a, b] * sa * sb
        one_path_level = ~plan.cell_two & (np.abs(C[a, b]) > ZERO_TOL * np.abs(C).max())
        # Cells whose two units enter the first term one by one, with their own replacements.
        single = (np.abs(C[a, b]) > ZERO_TOL * np.abs(C).max()) & (twomatch == "bound")
    unb = case[kk, ll] <= 3 if len(kk) else np.zeros(0, bool)
    Ct_pub, coef = Ct, None
    if nc and cell_pairs and rule != "kss":
        S1 = P1 != 0
        cell_of = np.full(n, -1)
        cell_of[a], cell_of[b] = np.arange(nc), np.arange(nc)
        elig = ~((plan.PI1 != 0) | (plan.PI2 != 0)) & ~S1[:, a].T & ~S1[:, b].T
        elig &= plan.cell_two[:, None]
        elig &= ~((cell_of[None, :] >= 0) & (cell_of[None, :] <= np.arange(nc)[:, None]))
        elig &= ~((case[a, :] == 1) & (case[b, :] == 1))
        coef = 4.0 * np.minimum(Ct[a, :] / ka[:, None] ** 2, Ct[b, :] / kb[:, None] ** 2) * elig
        repl = np.zeros((n, n), bool)
        cc, lidx = np.nonzero(elig)
        repl[a[cc], lidx] = repl[lidx, a[cc]] = repl[b[cc], lidx] = repl[lidx, b[cc]] = True
        Ct_pub = Ct * ~repl
    keep_d = np.ones(len(kk), bool)
    pair_own = cell_own = None
    if reroute is not None:
        mover = reroute.units.mover
        done = np.zeros((n, n), bool) if not (nc and cell_pairs and rule != "kss") else repl
        pair_own, cell_own = _Products(reroute), _Products(reroute)
        groups = {}
        for i, l in zip(*np.nonzero(np.triu((case >= 4) & ~done & mover[:, None] & mover[None, :], 1))):
            e, f = reroute.edge[i], reroute.edge[l]
            if e != f:
                groups.setdefault((min(e, f), max(e, f)), []).append((i, l))
        for (e, f), members in groups.items():
            options = reroute.pair(e, f)
            if options:
                pair_own.add(options, {(i, l): 4.0 * Ct[i, l] for i, l in members}, 0)
                for i, l in members:
                    done[i, l] = done[l, i] = True
        Ct_pub = Ct * ~done
        groups = {}
        for j in np.flatnonzero(~unb):
            e, f = reroute.edge[kk[j]], reroute.edge[ll[j]]
            if e != f and mover[kk[j]] and mover[ll[j]]:
                groups.setdefault((bid[j], min(e, f), max(e, f)), []).append(j)
        for (g, e, f), members in groups.items():
            options = reroute.pair(e, f)
            if options:
                coefs = {}
                for j in members:
                    key = (int(kk[j]), int(ll[j]))
                    coefs[key] = coefs.get(key, 0.0) + hh[j]
                    keep_d[j] = False
                cell_own.add(options, coefs, g)
        pair_own.finish()
        cell_own.finish()
    if stayers is not None:
        # Two records of one stayer share every other record in their leave-out products.
        Ct_pub = Ct_pub * ~stayers.same
    if left_out is not None and nc:
        # Cells of movers with two predictions that neither prediction of cell c draws on.
        movers_two = plan.cell_two & (plan.cls[a] == "M2y")
        uses = lambda PI: (PI[:, a] != 0) | (PI[:, b] != 0)      # [c', c]: c' uses a unit of c
        pool = (movers_two[:, None] & ~uses(plan.PI1) & ~uses(plan.PI2)).T.astype(float)
    exact_share = len(direct["bid"]) / max(len(direct["bid"]) + int(np.sum(kk < 0)) + len(kk), 1)
    out = {k: np.zeros(R) for k in ("estimate", "first_E", "first_N", "first_D", "pair",
                                    "branch_a_share", "first_D_raw", "first_D_unbiased_only",
                                    "pair_unbiased", "pair_addback", "conservative", "stayers", "g11", "g12", "s11", "s12", "f11", "f12", "f22")}
    out["blocks"], out["changes"] = stayer_blocks, np.zeros((R, len(stayer_blocks)))
    out["own_square"] = np.zeros((R, nc), bool)      # the cells that enter with the contrast itself
    m1, m2, m3 = case == 1, case == 2, case == 3
    m4, m5, m6 = (case == 4), (case == 5), (case == 6)
    for r in range(R):
        y = Y[r]
        cy = C @ y
        if load_shift is not None:
            cy = cy + load_shift[r]
        wi = None if within is None else within[r]
        e1, e2, split = residuals(y, plan, rule)
        a1, a2 = y * e1, y * e2
        cen = np.sqrt(mass) * float(np.sqrt(mass) @ y / mass.sum()) if sample_center else center
        sq = (y - cen) ** 2
        lo = np.where(use2, a2[:, None], a1[:, None])
        prod = m1 * lo * lo.T + m2 * split[:, None] * lo.T + m3 * lo * split[None, :]
        up = m4 * lo * sq[None, :] + m5 * sq[:, None] * lo.T + m6 * sq[:, None] * sq[None, :]
        pair_u, pair_a = 2.0 * np.sum(Ct_pub * prod), 2.0 * np.sum(Ct_pub * neg * up)
        if coef is not None:
            dd1 = (ka * y[a] + kb * y[b]) - plan.PI1 @ y
            dd2 = (ka * y[a] + kb * y[b]) - plan.PI2 @ y
            pair_u += float((dd1 * dd2) @ (coef @ a1))
        if pair_own is not None:
            pair_u += pair_own.total(y, 1)[0]
            if stayers is not None:
                pair_u += 2.0 * sum(Ct[i, l] * x for i, l, x in stayers.pair_products(y))
        pair = pair_u + pair_a
        if pair_changes is not None:
            pair = float(pair_changes[r])
        out["pair_unbiased"][r], out["pair_addback"][r] = pair_u, pair_a
        # One residual per unit and per cell (scaled contrast) for the squares without a split.
        alone, alone_cell = e1, (ka * y[a] + kb * y[b]) - plan.PI1 @ y if nc else None
        if left_out is not None:
            alone, M = left_out[0][r], left_out[1]
            if nc:
                z = ka * y[a] + kb * y[b]
                alone_cell = kappa * alone[a] / sa
                split_cell = (z - plan.PI1 @ y) * (z - plan.PI2 @ y)
                count = pool.sum(axis=1)
                s2 = (pool @ split_cell) / np.maximum(count, 1)
                d2 = (pool @ z**2 - pool @ split_cell) / np.maximum(pool @ kappa**2, 1e-300)
                own = ~plan.cell_two & (count > 0) & (s2 > 0) & (kappa**2 * d2 < s2 * (1.0 / (M[a] + M[b]) - 1.0))
                if choice is not None:
                    own = ~plan.cell_two & choice[r]
                out["own_square"][r] = own
                alone_cell = np.where(own, z if own_value is None else own_value[r], alone_cell)
            if joint_left is not None:
                alone = np.where(np.isin(plan.cls, ("M3y", "M3n")), joint_left[r], alone)
        F2 = 4.0 * bound[r] ** 2 if fl.any() else None
        termE = 4.0 * cy**2 * split
        if wi is not None:
            termE = termE + 4.0 * (cy * wi * (e1 + e2) + wi**2)
        fE = float(np.sum(np.where(fl, F2, termE)[isE])) if fl.any() else float(np.sum(termE[isE]))
        if rule == "kss":
            fN = 4.0 * np.sum(cy[~isE] ** 2 * sq[~isE])
            if wi is not None:
                fN += 4.0 * np.sum(2.0 * cy[~isE] * wi[~isE] * (y - cen)[~isE] + wi[~isE] ** 2)
            fD, share = 0.0, np.nan
        else:
            termN = 4.0 * cy**2 * alone**2
            if wi is not None:
                termN = termN + 4.0 * (2.0 * cy * wi * alone + wi**2)
            fN = float(np.sum(np.where(fl, F2, termN)[isN])) if fl.any() else float(np.sum(termN[isN]))
            fD, share = 0.0, np.nan
            if nc:
                q = ka * y[a] + kb * y[b]
                d1, d2 = q - plan.PI1 @ y, q - plan.PI2 @ y
                # Unit-mean contrast variance.
                tau = np.where(plan.cell_two, d1 * d2, alone_cell**2) / kappa**2
                shift = cbar * (d1 + d2) / (4.0 * kappa) if adjust else 0.0
                Ua, Ub = 4.0 * (sa * cy[a] + shift) ** 2 * tau, 4.0 * (sb * cy[b] - shift) ** 2 * tau
                # One contrast prediction and C_ab != 0: the two units keep their own squared
                # single-prediction residuals (valid by conditioning on the other units).
                va, vb = mass[a] * (alone_cell / kappa) ** 2, mass[b] * (alone_cell / kappa) ** 2
                unit_level = 4.0 * cy[a] ** 2 * va + 4.0 * cy[b] ** 2 * vb
                Ua = np.where(one_path_level, unit_level, Ua)
                Ub = np.where(one_path_level, unit_level, Ub)
                out["first_D_raw"][r] = float(np.sum(np.maximum(Ua, Ub)))
                if len(direct["bid"]):
                    dres = np.stack([d1, d2])
                    lo_focal = y[direct["unit"]] * dres[direct["t"], direct["cell"]] / direct["k"]
                    lo_other = np.where(direct["mode"] == 1, split[direct["l"]], np.where(
                        direct["mode"] == 2, a1[direct["l"]],
                        y[direct["l"]] * dres[direct["lt"], direct["lcell"]] / direct["lk"]))
                    Dx = np.bincount(direct["bid"], weights=direct["coef"] * lo_focal * lo_other, minlength=2 * nc)
                    Ua, Ub = Ua - Dx[0::2], Ub - Dx[1::2]
                if len(kk):
                    Du = np.bincount(bid, weights=hh * np.where(unb, prod[kk, ll], 0.0), minlength=2 * nc)
                    out["first_D_unbiased_only"][r] = float(np.sum(np.maximum(Ua - Du[0::2], Ub - Du[1::2])))
                    vals = hh * keep_d * np.where(unb, prod[kk, ll], np.where(hh < 0, up[kk, ll], 0.0))
                    D = np.bincount(bid, weights=vals, minlength=2 * nc)
                    if cell_own is not None:
                        D += cell_own.total(y, 2 * nc)
                    Ua, Ub = Ua - D[0::2], Ub - D[1::2]
                extra = cbar**2 * tau**2 if cover else np.zeros(nc)
                if wi is not None:
                    qres = np.where(plan.cell_two, (d1 + d2) / 2.0, alone_cell)
                    extra = extra + (8.0 * qres * (cy[a] * wi[a] / ka + cy[b] * wi[b] / kb)
                                     + 4.0 * (wi[a] ** 2 + wi[b] ** 2))
                if single.any():
                    ra, rb = alone_cell / ka, alone_cell / kb
                    wa, wb = (0.0, 0.0) if wi is None else (wi[a], wi[b])
                    Da = 2.0 * (cy[a] * ra + wa) - C[a, a] * ra**2
                    Db = 2.0 * (cy[b] * rb + wb) - C[b, b] * rb**2
                    # The larger square alone where the two raw loads have one sign: the residuals of
                    # the two units have opposite signs, and so do the changes.
                    drop = (Da * Db < 0.0) & ~(vary[a] | vary[b]) if lead is None else np.zeros(nc, bool)
                    kept = np.where(drop, np.maximum(Da**2, Db**2), Da**2 + Db**2)
                    Ua, Ub = (np.where(single, kept, x) for x in (Ua, Ub))
                    extra = np.where(single, 0.0, extra)
                # A flagged cell: its two units' bounds and nothing else.
                cell = fl[a] | fl[b]
                total = (lambda x: float(np.sum(np.where(cell, F2[a] + F2[b], x + extra)))) if fl.any() \
                    else (lambda x: float(np.sum(x + extra)))
                La, Lb = sa * cy[a] + shift, sb * cy[b] - shift
                if rule == "max" and (branch == "load" or lead is not None):
                    by_load = np.where(La**2 >= Lb**2, Ua, Ub) if branch == "load" else np.maximum(Ua, Ub)
                    first = np.where(one_path_level & ~single, unit_level, by_load)
                    if lead is not None:
                        size = np.abs(y * e1)
                        c = np.sqrt(np.sum(lead**2 * size) / np.sum(4.0 * cy**2 * size))
                        G = [(sa * lead[a], 2 * c * La), (sb * lead[b], 2 * c * Lb)]
                        A, B = (np.stack([g * g, g * h, h * h]) for g, h in G)
                        if branch == "load":
                            # The bound on the loads, with the corrections of the chosen branch.
                            N = least_upper(A, B) * tau
                            N[2] += c**2 * (by_load - 4.0 * np.maximum(La**2, Lb**2) * tau)
                        else:
                            # The bound on the two branches with their corrections.
                            A, B = A * tau, B * tau
                            A[2], B[2] = c**2 * Ua, c**2 * Ub
                            N = least_upper(A, B)
                        first = np.where(one_path_level | single, first, N[2] / c**2)
                        if single.any():
                            score = (lead[a] * ra, lead[b] * rb)
                            out["s11"][r] += float(np.sum((score[0] ** 2 + score[1] ** 2)[single & ~cell]))
                            out["s12"][r] += float(np.sum((score[0] * Da + score[1] * Db)[single & ~cell]))
                        raw = [(sa * lead[a], 2 * c * sa * cy[a]), (sb * lead[b], 2 * c * sb * cy[b])]
                        A, B = (np.stack([g * g, g * h, h * h]) for g, h in raw)
                        joined = np.abs(C[a, b]) > ZERO_TOL * np.abs(C).max()
                        square_bound = np.where(joined, A + B, least_upper(A, B)) * (alone_cell / kappa) ** 2
                        for name, entry, scale in (("f11", 0, 1.0), ("f12", 1, 1 / c), ("f22", 2, 1 / c**2)):
                            out[name][r] += scale * float(np.sum(square_bound[entry][~cell]))
                        out["s11"][r] += float(np.sum(np.where(
                            one_path_level, lead[a] ** 2 * va + lead[b] ** 2 * vb, N[0])[~cell & ~single]))
                        out["s12"][r] += float(np.sum(np.where(
                            one_path_level, 2 * lead[a] * cy[a] * va + 2 * lead[b] * cy[b] * vb, N[1] / c)[~cell & ~single]))
                    fD = total(first)
                    share = float(np.mean(La**2 >= Lb**2))
                elif rule == "max":
                    fD = total(np.maximum(Ua, Ub))
                    share = float(np.mean(Ua >= Ub))
                elif rule == "sum":
                    fD = total(Ua + Ub)
                else:
                    raise ValueError(f"unknown rule {rule}")
        termC = 4.0 * cy**2 * alone**2
        if wi is not None:
            termC = termC + 4.0 * (2.0 * cy * wi * alone + wi**2)
        if fl.any():
            termC = np.where(fl, F2, termC)
        cons = float(np.sum(termC[~isD]))
        if nc:
            # Unit by unit where the kernel joins the two units of a cell.
            dc = alone_cell
            joined = np.abs(C[a, b]) > ZERO_TOL * np.abs(C).max()
            ga, gb = 4.0 * (sa * cy[a]) ** 2, 4.0 * (sb * cy[b]) ** 2
            # With within-match terms only the two complete squares are nonnegative.
            if wi is not None:
                joined = joined | (wi[a] != 0) | (wi[b] != 0)
            termD = np.where(joined, ga + gb, np.maximum(ga, gb)) * (dc / kappa) ** 2
            if wi is not None:
                termD = termD + (8.0 * dc * (cy[a] * wi[a] / ka + cy[b] * wi[b] / kb)
                                 + 4.0 * (wi[a] ** 2 + wi[b] ** 2))
            if fl.any():
                termD = np.where(fl[a] | fl[b], F2[a] + F2[b], termD)
            cons += float(np.sum(termD))
        out["conservative"][r] = cons
        if lead is not None:
            square = np.where(fl, 0.0, np.where(isE, split, np.where(isN, alone**2, 0.0)))
            out["s11"][r] += float(np.sum(lead**2 * square))
            out["s12"][r] += float(np.sum(2.0 * lead * cy * square))
            square = np.where(isD | fl, 0.0, alone**2)
            out["f11"][r] += float(np.sum(lead**2 * square))
            out["f12"][r] += float(np.sum(2.0 * lead * cy * square))
            out["f22"][r] += float(np.sum(4.0 * cy**2 * square))
        for j, g in enumerate(stayer_blocks):
            d = blocks[r, g]
            change = float(2.0 * d @ cy[g] - d @ CB[np.ix_(g, g)] @ d)
            out["stayers"][r] += change**2
            out["changes"][r, j] = change
            if lead is not None:
                score = float(lead[g] @ d)
                for name, x in (("g11", score**2), ("g12", score * change), ("s11", score**2), ("s12", score * change),
                                ("f11", score**2), ("f12", score * change), ("f22", change**2)):
                    out[name][r] += x
        out["conservative"][r] += out["stayers"][r]
        out["first_E"][r], out["first_N"][r], out["first_D"][r] = fE, fN, fD
        out["pair"][r], out["branch_a_share"][r] = pair, share
        out["estimate"][r] = fE + fN + fD + out["stayers"][r] - pair
    return out


def average_estimates(outs):
    """The estimate from several choices of the prediction sets, given that of `estimate` for each, with
    everything that rests on a choice (reroute, changes, own_value, flags) made for that choice.

    V_k, F_k and B_k, the estimate, its first term and the bound on every unit, are complete for every
    choice k: predictions, residuals and products are never averaged. Each V_k is y -> a number whose
    mean is at least the variance, and so is every V_k's mean over the choices, which are fixed
    given the design. reported_variance then replaces once, by the means of F_k and of B_k: every
    replacement can only raise a value, so either order of averaging and replacing keeps the
    inequality; replacing once usually has the smaller mean. The stayers' squares are the same for all k.
    With lead the 11, 12 and 22 entries of the estimate and of the bound are averaged likewise and
    leading_matrix decides once; the direction and its sign must be one for all k.
    """
    if not outs or any(set(out) != set(outs[0]) for out in outs):
        raise ValueError("the estimates of the choices must hold the same terms")
    for key in ("stayers", "changes"):
        if any(not np.array_equal(out[key], outs[0][key]) for out in outs):
            raise ValueError("the stayers' squares do not depend on the prediction sets")
    if len(outs) == 1:
        return outs[0]
    return {key: outs[0][key] if key == "blocks" else np.mean([out[key] for out in outs], axis=0)
            for key in outs[0]}


def reported_variance(out):
    """The variances the command reports for the estimates of `estimate` and what replaced them: 0 the
    estimate, 1 its first term where it is not positive, 2 the bound on every unit where that is not
    positive either.

    With the stayers as blocks the rule looks at the movers' part alone, and the stayers' squares are
    added to what it gives. The movers' part estimates the variance given the stayers; the squares
    are no evidence about it and would hide a value that is not positive.
    """
    movers = out["estimate"] - out["stayers"]
    first = out["first_E"] + out["first_N"] + out["first_D"]
    code = np.where(movers > 0, 0, np.where(first > 0, 1, 2))
    bound = out["conservative"] - out["stayers"]
    return np.choose(code, [movers, first, bound]) + out["stayers"], code


def joint_direction(rec: Records, k):
    """The eigenvalues of the plug-in matrix of component k with fitted controls, R'B_0 R with
    R = I - Z H', by magnitude, and the unit weights w of the leading one: the score is a'y with a = R'w
    on the records, a of length one, and the remainder's matrix R'(B_0 - lambda w w')R.

    For the sum the eigenvalues are 1/N but for as many as there are controls, and those are 1/N times the
    eigenvalues of (Z'M_0 Z)^{-1} Z'(I - 11'/N) Z.
    """
    N, S0 = len(rec.Z), pinv_sym(rec.X0.T @ rec.X0)
    B0 = rec.X0 @ S0 @ rec.targets[k] @ S0 @ rec.X0.T
    R = np.eye(N) - rec.Z @ rec.H.T
    B = R.T @ B0 @ R
    lam, V = np.linalg.eigh((B + B.T) / 2.0)
    order = np.argsort(-np.abs(lam))
    lam, a = lam[order], V[:, order[0]]
    return lam, rec.E.T @ (B0 @ (R @ a)) / lam[0]


def score_products(rec: Records, units: Units, w, center: bool = True):
    """The leave-out variance of the leading score w'(y - Z delta_hat) with the controls fitted jointly.

    w holds the direction's weights by unit. The score is a'y with a = R'w, R = I - Z H'. Its variance
    is the sum over the units g of a_g'Omega_g a_g, and the fit without the unit gives
        V = sum_g [a_g'(y_g - (Z_g - mean Z) delta_(-g))] [a_g'r_g],
    r_g the residuals of the unit from the joint fit without it, delta_(-g) the control coefficients
    of that fit, delta_hat - (Z'M_0 Z)^{-1} (M_0 Z)_g'r_g. The controls stand less their means over the
    records, so V does not change when a constant is added to one. The outcomes are net of their mean
    with center (the correction outcome of the point estimate). Raw outcomes in the first factor would
    make V unbiased, with the level of the controls' part as noise; net of the controls both
    factors hold an error of the fit without the unit, and V has a mean slightly off the variance.
    Returns (P, Q), units by records, with V = sum_g (P y)_g (Q y)_g.
    """
    N, p = rec.Z.shape
    member = (rec.E != 0).astype(float)
    R = np.eye(N) - rec.Z @ rec.H.T
    a = R.T @ (rec.E @ w)
    Z = rec.Z - rec.Z.mean(axis=0)
    net = np.eye(N) - Z @ rec.H.T
    net = net - net.mean(axis=0) if center else net
    Q = member.T @ (a[:, None] * rec.R)
    # sum over the unit's records of a_r Z_r (Z'M_0 Z)^{-1} times (M_0 Z)_g'r_g.
    left = (member.T @ (a[:, None] * Z)) @ np.linalg.inv(rec.ZMZ)
    MZ = rec.H @ rec.ZMZ
    P = member.T @ (a[:, None] * net)
    for j in range(p):
        P += left[:, j][:, None] * (member.T @ (MZ[:, j][:, None] * rec.R))
    return P, Q


def score_remainder_kernel(C, rec: Records, units: Units, w, value, products):
    """The record kernel of the remainder of the q = 1 interval, y'Cy - value ((a'y)^2 - V), for the
    kernel C of the joint estimate and the products of score_products."""
    a = (np.eye(len(rec.Z)) - rec.H @ rec.Z.T) @ (rec.E @ w)
    form = products[0].T @ products[1]
    return C - value * (np.outer(a, a) - (form + form.T) / 2.0)


def leading_matrix(out, leave_out, tol: float = 1e-8):
    """The matrix (11, 12, 22) of the leading score and the remainder that the q = 1 interval uses, for
    the estimates of `estimate` with lead, and which it is: 0 the estimate with the leave-out variance
    `leave_out` of the score in its 11 entry (with the controls fitted jointly that of score_products,
    over the movers' units where the stayers are blocks), 1 the estimate, 2 the bound, the last two with the 11
    entry raised to `leave_out`. The first that is positive definite is taken, judged for the movers' part
    alone (leave_out is theirs); the stayers' outer products are added afterwards."""
    stayers = np.stack([out["g11"], out["g12"], out["stayers"]])
    estimate = np.stack([out["s11"], out["s12"], out["estimate"]]) - stayers
    bound = np.stack([out["f11"], out["f12"], out["f22"]]) - stayers

    def definite(m):
        with np.errstate(divide="ignore", invalid="ignore"):
            return (m[0] > 0) & (m[2] > 0) & (1.0 - m[1] ** 2 / (m[0] * m[2]) > tol)

    mixed = np.stack([leave_out + 0.0 * estimate[0], estimate[1], estimate[2]])
    code = np.where(definite(mixed), 0, np.where(definite(estimate), 1, 2))
    raised = [np.stack([np.fmax(m[0], leave_out), m[1], m[2]]) for m in (estimate, bound)]
    return np.where(code == 0, mixed, np.where(code == 1, raised[0], raised[1])) + stayers, code


def true_variance(C, mu, v):
    cm = C @ mu
    lin = 4.0 * cm**2 * v
    quad = 2.0 * float(np.sum(C**2 * np.outer(v, v)))
    return float(lin.sum() + quad), lin, quad


def second_order_terms(C, plan: Plan, v):
    """Exact sizes of the uncorrected second-order term of the two-unit rule (Lambda) and of the
    corrected split-dependence term, summed over cells as max over branches of absolute values.

    For branch x (other unit o) of a cell with two contrast predictions,
        b_s = sum_{l in S_s} (C_xl + C_ab pi_s,l / (4 k_o)) pi_s,l v_l,   W_s = sum_l pi_s,l^2 v_l,
        Lambda = 4 C_ab / (k_x^2 k_o) [ (b_1 + b_2)(3 k_x^2 v_x - k_o^2 v_o) / 2
                                        - C_ab tau (W_1 + W_2) / (16 k_o) ],
        dependence = 8 b_1 b_2 / k_x^2.
    """
    lam = dep = 0.0
    for c in np.flatnonzero(plan.cell_two):
        a, b = plan.cell_a[c], plan.cell_b[c]
        tau = plan.ka[c] ** 2 * v[a] + plan.kb[c] ** 2 * v[b]
        best_l = best_d = 0.0
        for x, o, kx, ko in ((a, b, plan.ka[c], plan.kb[c]), (b, a, plan.kb[c], plan.ka[c])):
            bs, ws = [], []
            for pi in (plan.PI1[c], plan.PI2[c]):
                bs.append(float(np.sum((C[x] + C[a, b] * pi / (4 * ko)) * pi * v)))
                ws.append(float(np.sum(pi**2 * v)))
            L = 4 * C[a, b] / (kx**2 * ko) * ((bs[0] + bs[1]) * (3 * kx**2 * v[x] - ko**2 * v[o]) / 2
                                              - C[a, b] * tau * (ws[0] + ws[1]) / (16 * ko))
            best_l, best_d = max(best_l, abs(L)), max(best_d, abs(8 * bs[0] * bs[1] / kx**2))
        lam += best_l
        dep += best_d
    return lam, dep
