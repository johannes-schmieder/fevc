"""Dense statistical reference for the KSS split-sample variance estimator (NumPy only).

This module is the Milestone 1 reference of the split-sample inference plan. It is deliberately
dense and literal: every matrix is formed explicitly, and the pair estimator follows the case
list of Kline, Saggio and Soelvsten (2020, Section 5.2, Lemma 5) with the adjustment for rows
lacking a second split prediction from the online supplement (Section 3, Lemma 3.1). It shares
no code with the package and is meant for designs with at most a few hundred rows.

Notation (KSS): y = X beta + eps with independent rows, S = X'X, P = X S^+ X', M = I - P,
B = X S^+ A S^+ X' for a symmetric target A, D_ii = B_ii / M_ii, and the hollow kernel
C = B - (D M + M D) / 2, so that the leave-out estimate is y'Cy. Row i has split predictions
P1[i] @ y and P2[i] @ y of x_i'beta. A row whose second prediction is identically zero is a
"missing split" row (Q_i = 1 in the supplement).

Convention: the paper's conditions "P_{il,1} + P_{il,2} = 0" are read as support conditions
(l is in neither prediction of i). With disjoint supports and nonzero path weights the two
readings agree; with general signed weights an accidental zero sum would otherwise be
misclassified as an independent pair.
"""

from __future__ import annotations

from dataclasses import dataclass, field

import numpy as np

SUPPORT_TOL = 0.0  # weights are exact design constants; any nonzero entry is in the support


def pinv_sym(s: np.ndarray, rtol: float = 1e-10) -> np.ndarray:
    """Moore-Penrose inverse of a symmetric PSD matrix through its eigendecomposition."""
    w, v = np.linalg.eigh(s)
    keep = w > rtol * max(w.max(), 1.0)
    return (v[:, keep] / w[keep]) @ v[:, keep].T


@dataclass
class Kernel:
    """Dense leave-out kernel for one symmetric target."""

    P: np.ndarray
    M: np.ndarray
    B: np.ndarray
    D: np.ndarray
    C: np.ndarray

    @property
    def n(self) -> int:
        return self.C.shape[0]


def hollow_kernel(P: np.ndarray, B: np.ndarray, leverage_margin: float = 1e-9) -> Kernel:
    """KSS kernel C = B - (DM + MD)/2 from the hat matrix and target matrix B."""
    n = P.shape[0]
    M = np.eye(n) - P
    m = np.diag(M)
    if np.any(m <= leverage_margin):
        bad = np.flatnonzero(m <= leverage_margin)
        raise ValueError(f"rows without a leave-one-out prediction (M_ii <= margin): {bad[:10]}")
    d = np.diag(B) / m
    C = B - 0.5 * (d[:, None] * M + M * d[None, :])
    C = 0.5 * (C + C.T)
    np.fill_diagonal(C, 0.0)  # exact algebraically; removes rounding only
    return Kernel(P=P, M=M, B=B, D=d, C=C)


def target_kernel(X: np.ndarray, A: np.ndarray, leverage_margin: float = 1e-9) -> Kernel:
    """Kernel for the quadratic form beta'A beta in identified coordinates."""
    sinv = pinv_sym(X.T @ X)
    P = X @ sinv @ X.T
    B = X @ sinv @ A @ sinv @ X.T
    return hollow_kernel(P, 0.5 * (B + B.T), leverage_margin)


@dataclass
class RestrictionKernel(Kernel):
    Q: np.ndarray = field(default_factory=lambda: np.zeros((0, 0)))
    rank: int = 0
    nested_max_diff: float = np.nan


def restriction_kernel(X: np.ndarray, R: np.ndarray, rtol: float = 1e-10,
                       leverage_margin: float = 1e-9) -> RestrictionKernel:
    """Kernel of the KSS many-restriction statistic for H0: R beta = 0 (Remark 6).

    A = R'(R S^+ R')^+ R / r, so B = Q / r with Q = P - P_R the projection onto the part of the
    fit removed by the restriction. Q is computed two ways (Schur and nested fit) and their
    difference is returned for the caller to check.
    """
    S = X.T @ X
    sinv = pinv_sym(S, rtol)
    # Estimability: R must annihilate the unidentified directions of X.
    w, v = np.linalg.eigh(S)
    null = v[:, w <= rtol * max(w.max(), 1.0)]
    if null.size and np.abs(R @ null).max() > 1e-8 * max(1.0, np.abs(R).max()):
        raise ValueError("restriction is not estimable: R does not annihilate null(X)")
    G = R @ sinv @ R.T
    gw = np.linalg.eigvalsh(G)
    rank = int(np.sum(gw > rtol * max(gw.max(), 1e-300)))
    if rank == 0:
        raise ValueError("restriction has rank zero on the identified coefficients")
    W = X @ sinv @ R.T
    Q = W @ pinv_sym(G, rtol) @ W.T
    # Nested fit: projection onto the column space of X restricted to null(R).
    rw, rv = np.linalg.eigh(R.T @ R)
    nullR = rv[:, rw <= rtol * max(rw.max(), 1.0)]
    XR = X @ nullR
    PR = XR @ pinv_sym(XR.T @ XR, rtol) @ XR.T
    P = X @ sinv @ X.T
    Q_nested = P - PR
    base = hollow_kernel(P, Q / rank, leverage_margin)
    return RestrictionKernel(P=base.P, M=base.M, B=base.B, D=base.D, C=base.C, Q=Q, rank=rank,
                             nested_max_diff=float(np.abs(Q - Q_nested).max()))


# --------------------------------------------------------------------------------------------
# Split supports
# --------------------------------------------------------------------------------------------


@dataclass
class SplitSupport:
    """Two design-only predictions per row, stored as dense weight matrices."""

    P1: np.ndarray
    P2: np.ndarray

    def __post_init__(self) -> None:
        self.P1 = np.asarray(self.P1, dtype=float)
        self.P2 = np.asarray(self.P2, dtype=float)
        self.S1 = self.P1 != SUPPORT_TOL
        self.S2 = self.P2 != SUPPORT_TOL
        self.missing = ~self.S2.any(axis=1)  # Q_i of the supplement
        if np.any(~self.S1.any(axis=1)):
            bad = np.flatnonzero(~self.S1.any(axis=1))
            raise ValueError(f"rows without a first split prediction: {bad[:10]}")

    @property
    def n(self) -> int:
        return self.P1.shape[0]

    def validate(self, X: np.ndarray, tol: float = 1e-10) -> dict:
        """Check unbiasedness P_s X = X, zero own weight and disjoint supports."""
        n = self.n
        own = max(np.abs(np.diag(self.P1)).max(), np.abs(np.diag(self.P2)).max())
        overlap = int(np.sum(self.S1 & self.S2))
        e1 = np.abs(self.P1 @ X - X).max()
        sup2 = ~self.missing
        e2 = np.abs((self.P2 @ X - X)[sup2]).max() if sup2.any() else 0.0
        if own > 0 or overlap or e1 > tol or e2 > tol:
            raise ValueError(f"invalid split support: own={own}, overlap={overlap}, "
                             f"unbiasedness errors {e1:.3g}, {e2:.3g}")
        return {
            "rows": n,
            "missing_second": int(self.missing.sum()),
            "max_row_abs_sum": float(max(np.abs(self.P1).sum(1).max(),
                                         np.abs(self.P2).sum(1).max())),
            "max_column_load": float(max(np.abs(self.P1).sum(0).max(),
                                         np.abs(self.P2).sum(0).max())),
            "norm2_P1": float(np.linalg.norm(self.P1, 2)),
            "norm2_P2": float(np.linalg.norm(self.P2, 2)),
        }

    def leave_out_choice(self) -> np.ndarray:
        """use2[i, l] is True when the prediction of i that excludes l is the second one."""
        return self.S1.copy()

    def leave_out_support(self) -> np.ndarray:
        """Boolean array [i, l, m]: m is in the support of the prediction of i excluding l."""
        use2 = self.leave_out_choice()
        return np.where(use2[:, :, None], self.S2[:, None, :], self.S1[:, None, :])


def ctilde(C: np.ndarray, sup: SplitSupport) -> np.ndarray:
    """C~_il = C_il^2 + 2 sum_m C_mi C_ml (P_mi,1 P_ml,2 + P_mi,2 P_ml,1)."""
    H1 = C * sup.P1
    H2 = C * sup.P2
    return C * C + 2.0 * (H1.T @ H2 + H2.T @ H1)


# Pair cases of the supplement (cases 1-3 of the paper are cases 1-3 here).
CASE_LABELS = {
    1: "independent leave-out products",
    2: "split product of i times leave-out of l",
    3: "leave-out of i times split product of l",
    4: "leave-out of i times centred square of l (sign branch)",
    5: "centred square of i times leave-out of l (sign branch)",
    6: "centred squares of both (sign branch)",
}


RULES = ("published", "mixed")


def pair_cases(sup: SplitSupport, rule: str = "published") -> np.ndarray:
    """Case number (1-6) for every ordered pair i != l; zero on the diagonal.

    rule="published" is the supplement's ordering (KSS Lemma 5 when no row is missing a split).
    rule="mixed" applies Kline's ordering to pairs of fully split rows: s_i x sigma_{l,-i}
    (case 2) whenever l is on neither path of i, else sigma_{i,-l} x s_l (case 3) when i is on
    neither path of l, else the two avoiding single predictions (case 1) if their supports are
    disjoint, else the conservative case 4. Pairs involving a one-split row keep the supplement.
    The product formulas of cases 1-4 are the same under both rules.
    """
    if rule not in RULES:
        raise ValueError(f"unknown pair rule {rule}")
    n = sup.n
    S1, S2, Q = sup.S1, sup.S2, sup.missing
    in_i = S1 | S2  # in_i[i, l]: l is in a prediction of i
    Qil = S1 & Q[:, None]  # l is in the only prediction of i
    lo = sup.leave_out_support()
    shared = np.einsum("ilm,lim->il", lo.astype(np.int64), lo.astype(np.int64)) > 0
    case = np.zeros((n, n), dtype=np.int8)
    full = ~Q
    for i in range(n):
        for l in range(n):
            if i == l:
                continue
            if rule == "mixed" and full[i] and full[l]:
                if not in_i[i, l]:
                    case[i, l] = 2
                elif not in_i[l, i]:
                    case[i, l] = 3
                elif not shared[i, l]:
                    case[i, l] = 1
                else:
                    case[i, l] = 4
                continue
            if not shared[i, l] and not Qil[i, l] and not Qil[l, i]:
                case[i, l] = 1
            elif not in_i[i, l] and not Q[i] and not Qil[l, i]:
                case[i, l] = 2
            elif not in_i[l, i] and not Q[l] and not Qil[i, l]:
                case[i, l] = 3
            elif not Qil[i, l]:
                case[i, l] = 4
            elif not Qil[l, i]:
                case[i, l] = 5
            else:
                case[i, l] = 6
    return case


@dataclass
class VarianceResult:
    estimate: np.ndarray  # (R,)
    first_term: np.ndarray
    pair_term: np.ndarray
    pair_term_by_case: dict
    case_counts: dict
    missing_share: float
    sign_branch_share: float


def _residual_products(y: np.ndarray, sup: SplitSupport, center):
    e1 = y - y @ sup.P1.T
    e2 = y - y @ sup.P2.T
    a1 = y * e1  # sigma^2_{i,-l} when l is not in the first prediction
    a2 = y * e2
    split = e1 * e2
    if center is None:
        c = y.mean(axis=1, keepdims=True)
    else:
        c = np.broadcast_to(np.asarray(center, dtype=float), (y.shape[0], 1))
    sq = (y - c) ** 2
    return a1, a2, split, sq


def variance_estimate(y: np.ndarray, C: np.ndarray, sup: SplitSupport, center=None,
                      Ct: np.ndarray | None = None, case: np.ndarray | None = None,
                      third: dict | None = None, rule: str = "published") -> VarianceResult:
    """Supplement estimator V_2 (equals Lemma 5's V when no row lacks a second split).

    y has shape (R, n): R outcome vectors are evaluated at once. center=None uses the sample
    mean, as in KSS; a number gives a design-fixed center (used by the exact oracle).
    """
    y = np.atleast_2d(np.asarray(y, dtype=float))
    n = sup.n
    if Ct is None:
        Ct = ctilde(C, sup)
    if case is None:
        case = pair_cases(sup, rule)
    a1, a2, split, sq = _residual_products(y, sup, center)
    Q = sup.missing
    s2 = np.where(Q[None, :], sq, split)
    cy = y @ C.T
    first = 4.0 * np.sum(cy**2 * s2, axis=1)
    use2 = sup.leave_out_choice()
    # lo[r, i, l] = sigma^2_{i,-l}
    lo = np.where(use2[None, :, :], a2[:, :, None], a1[:, :, None])
    neg = Ct < 0
    prod = np.zeros((y.shape[0], n, n))
    m1 = case == 1
    prod += m1 * lo * np.transpose(lo, (0, 2, 1))
    m2 = case == 2
    prod += m2 * split[:, :, None] * np.transpose(lo, (0, 2, 1))
    m3 = case == 3
    prod += m3 * lo * split[:, None, :]
    m4 = (case == 4) & neg
    prod += m4 * lo * sq[:, None, :]
    m5 = (case == 5) & neg
    prod += m5 * sq[:, :, None] * np.transpose(lo, (0, 2, 1))
    m6 = (case == 6) & neg
    prod += m6 * sq[:, :, None] * sq[:, None, :]
    case = case.copy()
    for (i, l), (row, w) in (third or {}).items():
        # Experimental rerouting: one row of the pair uses a pair-specific third prediction.
        other = l if row == i else i
        lo_other = lo[:, other, row]
        s3 = y[:, row] * (y[:, row] - y @ w)
        prod[:, i, l] = lo_other * s3
        case[i, l] = 7
    contrib = Ct[None, :, :] * prod
    by_case = {k: 2.0 * np.sum(contrib * (case == k)[None], axis=(1, 2)) for k in range(1, 8)}
    pair = sum(by_case.values())
    off = ~np.eye(n, dtype=bool)
    counts = {k: int(np.sum(case[off] == k)) for k in range(1, 8)}
    return VarianceResult(
        estimate=first - pair, first_term=first, pair_term=pair, pair_term_by_case=by_case,
        case_counts=counts, missing_share=float(Q.mean()),
        sign_branch_share=float(np.mean(case[off] >= 4)),
    )


def true_variance(C: np.ndarray, mu: np.ndarray, v: np.ndarray) -> float:
    """Var(y'Cy) for hollow C and independent rows (any third or fourth moments)."""
    cm = C @ mu
    return float(4.0 * np.sum(cm**2 * v) + 2.0 * np.sum(C**2 * np.outer(v, v)))


def expected_estimate(C: np.ndarray, sup: SplitSupport, mu: np.ndarray, v: np.ndarray,
                      center: float, third: dict | None = None, rule: str = "published") -> float:
    """Exact E[V_2] for a design-fixed center, derived case by case (no Monte Carlo).

    With independent rows, E[sigma^2_{i,-l}] = v_i, E[split_i] = v_i and
    E[(y_l - b)^2] = v_l + (mu_l - b)^2; each case multiplies independent factors except the
    first term, whose expectation is V + 2 sum C~ v v on split rows (KSS, below Lemma 5).
    """
    n = len(mu)
    Ct = ctilde(C, sup)
    case = pair_cases(sup, rule)
    Q = sup.missing
    sqm = v + (mu - center) ** 2
    cm = C @ mu
    second = cm**2 + (C**2) @ v  # E[(Cy)_i^2]
    H1 = C * sup.P1
    H2 = C * sup.P2
    cross = 2.0 * np.einsum("ik,il,k,l->i", H1, H2, v, v)  # 2 sum_kl C_ik C_il P1_ik P2_il v v
    first = 4.0 * np.sum(np.where(Q, second * sqm, second * v + cross))
    expect = np.zeros((n, n))
    neg = Ct < 0
    vv = np.outer(v, v)
    expect[case <= 3] = vv[case <= 3]
    m4 = (case == 4) & neg
    expect[m4] = np.outer(v, sqm)[m4]
    m5 = (case == 5) & neg
    expect[m5] = np.outer(sqm, v)[m5]
    m6 = (case == 6) & neg
    expect[m6] = np.outer(sqm, sqm)[m6]
    for (i, l) in (third or {}):
        expect[i, l] = v[i] * v[l]
    np.fill_diagonal(expect, 0.0)
    return float(first - 2.0 * np.sum(Ct * expect))


def theta_hat(y: np.ndarray, C: np.ndarray) -> np.ndarray:
    y = np.atleast_2d(y)
    return np.sum(y * (y @ C.T), axis=1)


def restriction_statistic(y: np.ndarray, k: RestrictionKernel) -> np.ndarray:
    """(||Qy||^2 - sum_i Q_ii y_i (My)_i / M_ii) / r, the form computed from two fits."""
    y = np.atleast_2d(y)
    qy = y @ k.Q.T
    my = y @ k.M.T
    return (np.sum(qy**2, axis=1) - np.sum(np.diag(k.Q) * y * my / np.diag(k.M), axis=1)) / k.rank


def conservative_comparator(y: np.ndarray, C: np.ndarray, center=0.0) -> np.ndarray:
    """U = 4 sum_i (Cy)_i^2 (y_i - b_i)^2: one kernel application, no pair term."""
    y = np.atleast_2d(y)
    return 4.0 * np.sum((y @ C.T) ** 2 * (y - center) ** 2, axis=1)


# --------------------------------------------------------------------------------------------
# Trace estimators of the separable bulk sum  sum_{i != j} a_i a_j C_ij^2
# --------------------------------------------------------------------------------------------


def bulk_exact(C: np.ndarray, a: np.ndarray) -> float:
    W = C * C
    np.fill_diagonal(W, 0.0)
    return float(a @ W @ a)


def bulk_two_application(C: np.ndarray, a: np.ndarray, z: np.ndarray) -> np.ndarray:
    """(Cz)' diag(a) C (a * z) for each Rademacher column z[:, r]."""
    cz = C @ z
    caz = C @ (a[:, None] * z)
    return np.sum(cz * a[:, None] * caz, axis=0)


def bulk_signed_strata(C: np.ndarray, a: np.ndarray, zp: np.ndarray, zm: np.ndarray
                       ) -> np.ndarray:
    """Signed-stratum estimator: s * sum_i a_i (C (sqrt(a_s) * z))_i^2 summed over s = +,-.

    zp and zm are independent Rademacher matrices with equal column counts (one draw per
    stratum per replicate). Unbiased for a'(C o C)a; with exact hollow C this is the bulk sum.
    """
    ap = np.sqrt(np.maximum(a, 0.0))
    am = np.sqrt(np.maximum(-a, 0.0))
    up = C @ (ap[:, None] * zp)
    um = C @ (am[:, None] * zm)
    return np.sum(a[:, None] * up**2, axis=0) - np.sum(a[:, None] * um**2, axis=0)


def pair_sum_decomposition(y: np.ndarray, C: np.ndarray, sup: SplitSupport, center=None,
                           rule: str = "published") -> dict:
    """Split sum_{i != l} C~_il pi_il into a separable bulk and an exceptional add-back.

    With a_i = y_i (y_i - P1[i] y), pi_il = a_i a_l except on the exceptional set E of pairs
    that are not in case 1 or where one row lies in the other's first prediction. Then

        sum C~ pi = sum_{i != l} C_il^2 a_i a_l + 4 (H1 a)'(H2 a) + sum_E C~_il (pi_il - a_i a_l),

    the identity used by the scalable route (bulk by trace estimation, H terms along paths,
    E by inverted support lists). Returns every term for one outcome vector.
    """
    y = np.asarray(y, dtype=float)
    Ct = ctilde(C, sup)
    case = pair_cases(sup, rule)
    a1, a2, split, sq = (arr[0] for arr in _residual_products(y[None, :], sup, center))
    a = a1
    use2 = sup.leave_out_choice()
    lo = np.where(use2, a2[:, None], a1[:, None])
    neg = Ct < 0
    pi = np.zeros_like(C)
    pi += (case == 1) * lo * lo.T
    pi += (case == 2) * split[:, None] * lo.T
    pi += (case == 3) * lo * split[None, :]
    pi += ((case == 4) & neg) * lo * sq[None, :]
    pi += ((case == 5) & neg) * sq[:, None] * lo.T
    pi += ((case == 6) & neg) * sq[:, None] * sq[None, :]
    np.fill_diagonal(pi, 0.0)
    off = ~np.eye(sup.n, dtype=bool)
    H1, H2 = C * sup.P1, C * sup.P2
    if rule == "published":
        E = ((case != 1) | sup.S1 | sup.S1.T) & off
        default = np.outer(a, a)
        bulk = bulk_exact(C, a)
        h_term = 4.0 * float((H1 @ a) @ (H2 @ a))
    else:
        # Default product: s_i a_l for two fully split rows, a_i a_l otherwise. With
        # g = F s + Q a it is separable in the inner weight: sum_l a_l [F_l g_i + Q_l a_i].
        F = ~sup.missing
        FF = F[:, None] & F[None, :]
        E = ((FF & ~((case == 2) & ~sup.S1.T)) | (~FF & ((case != 1) | sup.S1 | sup.S1.T))) & off
        default = np.where(FF, np.outer(split, a), np.outer(a, a))
        g = np.where(F, split, a)
        fa, qa = np.where(F, a, 0.0), np.where(F, 0.0, a)
        W = C * C
        np.fill_diagonal(W, 0.0)
        bulk = float(g @ W @ fa + a @ W @ qa)
        h_term = 2.0 * float((H1 @ g) @ (H2 @ fa) + (H2 @ g) @ (H1 @ fa)
                             + (H1 @ a) @ (H2 @ qa) + (H2 @ a) @ (H1 @ qa))
    addback = float(np.sum((Ct * (pi - default))[E]))
    return {
        "direct": float(np.sum(Ct * pi)),
        "bulk": bulk,
        "h_term": h_term,
        "addback": addback,
        "exceptional_pairs": int(E.sum()),
        "exceptional_unordered": int(np.sum(np.triu(E | E.T))),
        "a": a,
    }
