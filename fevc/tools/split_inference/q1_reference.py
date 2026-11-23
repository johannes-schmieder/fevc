"""Dense reference for KSS (2020, Section 6) q = 1 inference with split-sample ingredients.

Notation of KSS: S = X'X, A~ = S^{-1/2} A S^{-1/2} with eigenvalues lambda_1, ..., ordered by
|lambda|, w_i = q_1'S^{-1/2} x_i the row weights of the leading direction (sum w_i^2 = 1) and
b_hat = sum_i w_i y_i. With B = X S^+ A S^+ X' = sum_l lambda_l w_l w_l', the estimate splits
exactly as

    theta_hat = lambda_1 (b_hat^2 - V_hat_b) + theta_hat_1,
    V_hat_b   = sum_i w_i^2 y_i (y_i - x_i'beta_hat_{-i}),

where theta_hat_1 = y'C_1 y is the leave-out estimate with target A_1 = A - lambda_1 S v v'S
(v = S^{-1/2} q_1), i.e. B_1 = B - lambda_1 w w'. The covariance of (b_hat, theta_hat_1) is

    Sigma_11 = sum_i w_i^2 sigma_i^2,
    Sigma_12 = 2 sum_i w_i (C_1 mu)_i sigma_i^2,
    Sigma_22 = 4 sum_i (C_1 mu)_i^2 sigma_i^2 + 2 sum_{i != l} C_1,il^2 sigma_i^2 sigma_l^2,

and KSS (eq. 55) estimate it by V_hat_b, 2 sum_i w_i (C_1 y)_i sigma~_i^2 with the cross-fit
product sigma~_i^2 = (y_i - yhat_i1)(y_i - yhat_i2), and Lemma 5 applied to C_1. The cross term
is exactly unbiased for a row with two disjoint predictions. A row with one prediction has no
unbiased variance product; as in the supplement's version of Lemma 5 (first term), it takes
the centered square (y_i - c)^2, c the outcome mean, in the cross term as well, so that all
three pieces treat such a row as having the inflated variance sigma_i^2 + (mu_i - c)^2.

The interval is the Andrews-Mikusheva image of the (b, theta_1) ellipse through
lambda_1 b^2 + theta_1, with KSS's curvature 2 |lambda_1| Sigma_11 / (Sigma_22 (1 - rho^2))^{1/2}
and the maximal-curvature critical value (the native implementation is
`component_inference::q1_critical_value` and `q1_am_interval`).
"""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np

from reference import SplitSupport, target_kernel, true_variance, variance_estimate


@dataclass
class Leading:
    lam: np.ndarray  # eigenvalues of A~ ordered by |lambda| (descending)
    v: np.ndarray  # coefficient-space leading vector, v'S v = 1
    w: np.ndarray  # row weights X v, sum w^2 = 1

    @property
    def share(self) -> float:
        """KSS's rule statistic lambda_1^2 / sum_l lambda_l^2 (q = 1 when at least 1/10)."""
        return float(self.lam[0] ** 2 / np.sum(self.lam**2))


def leading_direction(X: np.ndarray, A: np.ndarray, rtol: float = 1e-10) -> Leading:
    S = X.T @ X
    ev, V = np.linalg.eigh(S)
    keep = ev > rtol * max(ev.max(), 1.0)
    Sh = V[:, keep] / np.sqrt(ev[keep])
    At = Sh.T @ A @ Sh
    lam, Q = np.linalg.eigh(0.5 * (At + At.T))
    order = np.argsort(-np.abs(lam), kind="stable")
    lam, Q = lam[order], Q[:, order]
    v = Sh @ Q[:, 0]
    w = X @ v
    if w.sum() < 0:  # sign convention: the direction is defined up to sign
        v, w = -v, -w
    return Leading(lam=lam, v=v, w=w)


def remainder_target(X: np.ndarray, A: np.ndarray, lead: Leading) -> np.ndarray:
    sv = X.T @ X @ lead.v
    return A - lead.lam[0] * np.outer(sv, sv)


def row_variances(y: np.ndarray, sup: SplitSupport, center: float | None = None) -> np.ndarray:
    """sigma~_i^2 for rows with two predictions, (y_i - c)^2 for the others."""
    e1 = y - sup.P1 @ y
    e2 = y - sup.P2 @ y
    c = y.mean() if center is None else center
    return np.where(sup.missing, (y - c) ** 2, e1 * e2)


@dataclass
class Q1Estimate:
    theta: float
    b: float
    v_b: float
    theta1: float
    theta1_direct: float
    sigma: np.ndarray  # [[S11, S12], [S12, S22]] (estimates)
    lam1: float


def q1_estimate(y: np.ndarray, X: np.ndarray, A: np.ndarray, sup: SplitSupport,
                rule: str = "published", center: float | None = None) -> Q1Estimate:
    k = target_kernel(X, A)
    lead = leading_direction(X, A)
    k1 = target_kernel(X, remainder_target(X, A, lead))
    w = lead.w
    theta = float(y @ k.C @ y)
    b = float(w @ y)
    my = k.M @ y
    v_b = float(np.sum(w**2 * y * my / np.diag(k.M)))
    lam1 = float(lead.lam[0])
    theta1 = theta - lam1 * (b * b - v_b)
    theta1_direct = float(y @ k1.C @ y)
    c1y = k1.C @ y
    s12 = 2.0 * np.sum(w * c1y * row_variances(y, sup, center))
    s22 = float(variance_estimate(y, k1.C, sup, center=center, rule=rule).estimate[0])
    return Q1Estimate(theta=theta, b=b, v_b=v_b, theta1=theta1, theta1_direct=theta1_direct,
                      sigma=np.array([[v_b, s12], [s12, s22]]), lam1=lam1)


def q1_truth(mu: np.ndarray, v: np.ndarray, X: np.ndarray, A: np.ndarray) -> dict:
    lead = leading_direction(X, A)
    k1 = target_kernel(X, remainder_target(X, A, lead))
    w = lead.w
    c1m = k1.C @ mu
    s11 = float(np.sum(w**2 * v))
    s12 = float(2.0 * np.sum(w * c1m * v))
    s22 = true_variance(k1.C, mu, v)
    beta = np.linalg.lstsq(X, mu, rcond=None)[0]
    return {"lam": lead.lam, "share": lead.share, "b": float(w @ mu),
            "theta": float(beta @ A @ beta), "theta1": float(mu @ k1.C @ mu),
            "sigma": np.array([[s11, s12], [s12, s22]])}


def curvature(lam1: float, sigma: np.ndarray) -> float:
    s11, s12, s22 = sigma[0, 0], sigma[0, 1], sigma[1, 1]
    rho2 = s12 * s12 / (s11 * s22)
    return float(2.0 * abs(lam1) * s11 / np.sqrt(s22 * (1.0 - rho2)))


def critical_value(kappa: float, level: float, draws: int = 100_000, seed: int = 7) -> float:
    rng = np.random.default_rng(seed)
    a = np.abs(rng.standard_normal(draws))
    b = np.abs(rng.standard_normal(draws))
    if kappa <= 1e-10:
        value = a
    else:
        inv = 1.0 / kappa
        value = (a * a + b * b + 2.0 * a * inv) / (np.sqrt(b * b + (a + inv) ** 2) + inv)
    return float(np.sort(value)[int(np.ceil(level * draws)) - 1])


def am_interval(center: np.ndarray, sigma: np.ndarray, radius: float, lam1: float,
                grid: int = 20_000) -> tuple[float, float]:
    """Range of lam1 b^2 + theta_1 over the ellipse {x: (x - c)'Sigma^{-1}(x - c) <= r^2}."""
    root = np.linalg.cholesky(sigma)
    t = np.linspace(0.0, 2.0 * np.pi, grid, endpoint=False)
    pts = center[:, None] + radius * root @ np.vstack([np.cos(t), np.sin(t)])
    values = lam1 * pts[0] ** 2 + pts[1]
    return float(values.min()), float(values.max())


def q1_interval(est: Q1Estimate, level: float = 0.95, draws: int = 100_000,
                seed: int = 7) -> tuple[float, float] | None:
    sig = est.sigma
    if not (sig[0, 0] > 0 and sig[1, 1] > 0) or sig[0, 1] ** 2 >= sig[0, 0] * sig[1, 1]:
        return None
    kappa = curvature(est.lam1, sig)
    radius = critical_value(kappa, level, draws, seed)
    return am_interval(np.array([est.b, est.theta1]), sig, radius, est.lam1)
