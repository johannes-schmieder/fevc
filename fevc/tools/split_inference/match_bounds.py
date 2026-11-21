"""Dense reference for match-independent variance bounds (development; small designs only).

Setting. Rows are wage records with mean X beta. Errors are independent across full
worker-firm matches g and arbitrarily dependent within a match (block covariance Omega_g).
A point estimate T = y'Cy of theta = beta'A beta is admissible for that structural target when

    X'CX = A            (signal identity: target and population weights), and
    C_gg = 0 for all g  (no product of two wages of one match),

because E[T] - mu'C mu = sum_g tr(C_gg Omega_g). For such C,

    Var(T) = 4 sum_g a_g' Omega_g a_g + 2 sum_{g != h} tr(C_gh Omega_h C_hg Omega_g),   a = C mu,

and for any predictions b_g built without a wage of match g,

    U = 4 sum_g [ (Cy)_g'(y_g - b_g) ]^2      has      E[U] >= Var(T).

For several admissible kernels and one common predictor, U_kl = sum_g s_gk s_gl with
s_gk = 2 (C_k y)_g'(y_g - b_g) satisfies E[U] - Cov(T) >= 0 (positive semidefinite).

sqrt(U) is an estimated conservative scale: conservative in expectation, which by itself does
not give confidence-interval coverage. The raw product of two prediction errors is not a bound
and is deliberately absent here.
"""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np

from .reference import pinv_sym, target_kernel

__all__ = [
    "two_way_design", "component_targets", "certify", "eligibility", "repair",
    "match_kernel", "press_operator", "mean_operator", "blend", "with_fallback",
    "excludes_own_match", "scores", "bound", "paired_bound", "true_covariance",
    "expected_bound", "expected_bias", "kss_kernel",
]


def two_way_design(worker, firm):
    """X = [worker dummies, firm dummies] for records with integer labels 0..W-1 and 0..J-1."""
    worker, firm = np.asarray(worker), np.asarray(firm)
    n, W, J = len(worker), int(worker.max()) + 1, int(firm.max()) + 1
    X = np.zeros((n, W + J))
    X[np.arange(n), worker] = 1.0
    X[np.arange(n), W + firm] = 1.0
    return X, W, J


def component_targets(worker, firm, population=None):
    """Target matrices for the record-weighted variances over `population` (boolean per record).

    worker: Var(alpha); firm: Var(psi); sorting: Cov(alpha, psi); sum: Var(alpha + psi).
    """
    X, W, _ = two_way_design(worker, firm)
    n = X.shape[0]
    pi = np.ones(n) if population is None else np.asarray(population, dtype=float)
    npop = pi.sum()
    center = (np.diag(pi) - np.outer(pi, pi) / npop) / npop
    person, firm_part = X.copy(), X.copy()
    person[:, W:] = 0.0
    firm_part[:, :W] = 0.0
    return {
        "worker": person.T @ center @ person,
        "firm": firm_part.T @ center @ firm_part,
        "sorting": (person.T @ center @ firm_part + firm_part.T @ center @ person) / 2.0,
        "sum": X.T @ center @ X,
    }


def _blocks(match):
    match = np.asarray(match)
    return [np.flatnonzero(match == g) for g in np.unique(match)]


@dataclass
class Certificate:
    signal_error: float    # max |X'CX - A|
    within_match: float    # max |C_il| over records i, l of one match (diagonal included)
    scale: float           # max |A|

    def passes(self, rtol: float = 1e-9) -> bool:
        tol = rtol * max(self.scale, 1e-300)
        return self.signal_error <= tol and self.within_match <= tol


def certify(C, X, A, match) -> Certificate:
    """The two identities that make y'Cy admissible for beta'A beta under match independence."""
    within = max(float(np.abs(C[np.ix_(g, g)]).max()) for g in _blocks(match))
    return Certificate(float(np.abs(X.T @ C @ X - A).max()), within, float(np.abs(A).max()))


def eligibility(X, A, match, rtol: float = 1e-9):
    """Exact existence test: a kernel with X'DX = A and D_gg = 0 exists iff N_g'A N_g = 0 for the
    coefficient directions N_g invisible outside each match (ker X_{-g} within the row space).

    Returns (eligible, worst |N_g'A N_g| relative to max |A|, offending match labels).
    """
    match = np.asarray(match)
    # Work in identified coordinates: an orthonormal basis of the row space of X.
    _, s, vt = np.linalg.svd(X, full_matrices=False)
    basis = vt[s > rtol * s.max()].T
    Xr, Ar = X @ basis, basis.T @ A @ basis
    scale = max(float(np.abs(A).max()), 1e-300)
    worst, bad = 0.0, []
    for label in np.unique(match):
        other = Xr[match != label]
        if other.shape[0] == 0:
            null = np.eye(Xr.shape[1])
        else:
            _, so, vo = np.linalg.svd(other, full_matrices=True)
            rank = int(np.sum(so > rtol * max(so.max(), 1e-300)))
            null = vo[rank:].T
        if null.size:
            value = float(np.abs(null.T @ Ar @ null).max())
            worst = max(worst, value / scale)
            if value > 1e-8 * scale:
                bad.append(label)
    return not bad, worst, bad


def repair(C, X, match, rtol: float = 1e-10):
    """Whole-match correction of a kernel with the right signal (X'CX = A) but C_gg != 0.

    D_g = (I + Q_g) C_gg M_g^+, Q_g = I - M_g M_g^+, C* = C - (DM + MD')/2. Then X'C*X = X'CX and
    C*_gg = Q_g C_gg Q_g, the obstruction of the eligibility test. Returns (C*, max |C*_gg|).
    """
    n = X.shape[0]
    M = np.eye(n) - X @ pinv_sym(X.T @ X) @ X.T
    D = np.zeros((n, n))
    for g in _blocks(match):
        Mg, Cg = M[np.ix_(g, g)], C[np.ix_(g, g)]
        # Eigenvalues of M_gg lie in [0, 1]: an absolute cutoff separates the lost rank.
        lam, V = np.linalg.eigh(Mg)
        keep = lam > rtol
        Mp = (V[:, keep] / lam[keep]) @ V[:, keep].T
        Q = np.eye(len(g)) - V[:, keep] @ V[:, keep].T
        D[np.ix_(g, g)] = (np.eye(len(g)) + Q) @ Cg @ Mp
    out = C - (D @ M + M @ D.T) / 2.0
    out = (out + out.T) / 2.0
    obstruction = max(float(np.abs(out[np.ix_(g, g)]).max()) for g in _blocks(match))
    return out, obstruction


def match_kernel(X, A, match, rtol: float = 1e-10):
    """Whole-match leave-out kernel D = B - (KM + MK)/2 with (K_g M_gg + M_gg K_g)/2 = B_gg.

    Zero-over-zero entries are set to zero; a nonzero-over-zero entry is the obstruction
    (returned as the second value, relative to max |B|).
    """
    n = X.shape[0]
    sinv = pinv_sym(X.T @ X)
    P = X @ sinv @ X.T
    M = np.eye(n) - P
    B = X @ sinv @ A @ sinv @ X.T
    B = (B + B.T) / 2.0
    K = np.zeros((n, n))
    obstruction = 0.0
    scale = max(float(np.abs(B).max()), 1e-300)
    for g in _blocks(match):
        lam, V = np.linalg.eigh(M[np.ix_(g, g)])
        Bt = V.T @ B[np.ix_(g, g)] @ V
        den = (lam[:, None] + lam[None, :]) / 2.0
        ok = den > rtol
        Kt = np.where(ok, Bt / np.where(ok, den, 1.0), 0.0)
        if (~ok).any():
            obstruction = max(obstruction, float(np.abs(Bt[~ok]).max()) / scale)
        K[np.ix_(g, g)] = V @ Kt @ V.T
    D = B - (K @ M + M @ K) / 2.0
    return (D + D.T) / 2.0, obstruction


# --------------------------------------------------------------------------------------------
# Predictors, written as residual operators R with (Ry)_g = y_g - b_g and b_g free of y_g.
# --------------------------------------------------------------------------------------------

def press_operator(X, match, rtol: float = 1e-10):
    """Whole-match leave-out fit: (I - H_gg)^{-1} e_g. Returns (R, supported flag per record);
    rows of matches whose deletion loses rank for their own mean are zero and unsupported."""
    n = X.shape[0]
    M = np.eye(n) - X @ pinv_sym(X.T @ X) @ X.T
    R = np.zeros((n, n))
    supported = np.zeros(n, dtype=bool)
    for g in _blocks(match):
        Mg = M[np.ix_(g, g)]
        lam = np.linalg.eigvalsh(Mg)
        if lam.min() > rtol:
            R[g] = np.linalg.solve(Mg, M[g])
            supported[g] = True
    return R, supported


def mean_operator(match, group=None):
    """Residual from the mean of the records outside the match (within `group` when given,
    e.g. the firm: a coworker mean). Records whose group has no outside record use the grand
    leave-match-out mean."""
    match = np.asarray(match)
    n = len(match)
    group = np.zeros(n, dtype=int) if group is None else np.asarray(group)
    R = np.eye(n)
    for i in range(n):
        donors = (group == group[i]) & (match != match[i])
        if not donors.any():
            donors = match != match[i]
        R[i, donors] -= 1.0 / donors.sum()
    return R


def blend(R_fit, R_center, weight: float):
    """Fixed blend of two out-of-match predictors (weight on the fit); valid for any fixed weight."""
    return weight * R_fit + (1.0 - weight) * R_center


def with_fallback(R, supported, R_fallback):
    out = R.copy()
    out[~supported] = R_fallback[~supported]
    return out


def excludes_own_match(R, match, atol: float = 1e-10) -> bool:
    """A predictor is admissible only if b_g uses no wage of g: R_gg = I on every match."""
    return all(np.abs(R[np.ix_(g, g)] - np.eye(len(g))).max() <= atol for g in _blocks(match))


# --------------------------------------------------------------------------------------------
# The bound
# --------------------------------------------------------------------------------------------

def scores(y, kernels, R, match):
    """s_gk = 2 (C_k y)_g'(Ry)_g, one row per match and one column per kernel."""
    r = R @ y
    blocks = _blocks(match)
    out = np.zeros((len(blocks), len(kernels)))
    for k, C in enumerate(kernels):
        load = C @ y
        for b, g in enumerate(blocks):
            out[b, k] = 2.0 * load[g] @ r[g]
    return out


def bound(y, kernels, R, match):
    """U = sum_g s_g s_g' (K x K); its diagonal holds the scalar bounds 4 sum_g [L_g'r_g]^2."""
    s = scores(y, kernels, R, match)
    return s.T @ s


def paired_bound(y, kernels, pairs, contrast_residual, eta: float = 1.0):
    """Refinement for workers with two distinct scalar matches a, b.

    pairs: array of (a, b) record indices; contrast_residual[p] = y_a - y_b - pi_p with pi_p
    built without either match. Returns sum_p (1+eta) u u' + (1+1/eta) v v' with
    u = (h_a + h_b) d, v = (h_b - h_a) d and h = C y; at eta = 1 it equals the whole-match bound
    on these records. eta must be fixed in advance or chosen without the pair.
    """
    pairs = np.asarray(pairs)
    d = np.asarray(contrast_residual)
    loads = np.stack([C @ y for C in kernels], axis=1)
    ha, hb = loads[pairs[:, 0]], loads[pairs[:, 1]]
    u, v = (ha + hb) * d[:, None], (hb - ha) * d[:, None]
    return (1.0 + eta) * (u.T @ u) + (1.0 + 1.0 / eta) * (v.T @ v)


# --------------------------------------------------------------------------------------------
# Exact moments (Gaussian errors with covariance Omega, block diagonal across matches)
# --------------------------------------------------------------------------------------------

def true_covariance(mu, Omega, kernels):
    """Cov(y'C_k y, y'C_l y). For match-hollow kernels this holds for any error distribution
    with block covariance Omega; otherwise it is the Gaussian value."""
    K = len(kernels)
    out = np.zeros((K, K))
    for k in range(K):
        for l in range(K):
            out[k, l] = 4.0 * (kernels[k] @ mu) @ Omega @ (kernels[l] @ mu) + 2.0 * np.trace(
                kernels[k] @ Omega @ kernels[l] @ Omega)
    return out


def expected_bias(Omega, C, match):
    """E[y'Cy] - mu'C mu = sum_g tr(C_gg Omega_g)."""
    return float(sum(np.trace(C[np.ix_(g, g)] @ Omega[np.ix_(g, g)]) for g in _blocks(match)))


def expected_bound(mu, Omega, kernels, R, match):
    """E[U] for Gaussian y ~ N(mu, Omega): each s_gk = y'Q_gk y is a quadratic form."""
    K = len(kernels)
    out = np.zeros((K, K))
    for g in _blocks(match):
        Q = []
        for C in kernels:
            q = 2.0 * C[:, g] @ R[g]
            Q.append((q + q.T) / 2.0)
        mean = [np.trace(q @ Omega) + mu @ q @ mu for q in Q]
        for k in range(K):
            for l in range(K):
                out[k, l] += mean[k] * mean[l] + 2.0 * np.trace(Q[k] @ Omega @ Q[l] @ Omega) \
                    + 4.0 * mu @ Q[k] @ Omega @ Q[l] @ mu
    return out


def kss_kernel(X, A):
    """Record-deletion KSS kernel (the usual levels point operator)."""
    return target_kernel(X, A).C
