"""KSS q = 1 inference with split-sample ingredients: exact identities and expectations."""

from __future__ import annotations

import sys
from pathlib import Path

import numpy as np
import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools" / "split_inference"))

import graph_reference as G  # noqa: E402
import oracle as O  # noqa: E402
import q1_reference as Q  # noqa: E402
from reference import SplitSupport, target_kernel  # noqa: E402


def bottleneck(seed: int, movers: int = 12, firms: int = 6, bridges: int = 3):
    rng = np.random.default_rng(seed)
    while True:
        g = G.random_mover_graph(rng, firms, movers, blocks=2, bridges=bridges, parallel_share=0.3)
        X = g.design()
        k = target_kernel(X, G.firm_variance_target(g, rng.integers(0, 4, firms) * 2.0))
        if np.diag(k.M).min() > 1e-6:
            break
    P1, P2, _ = G.split_support_from_graph(g)
    A = G.firm_variance_target(g, rng.integers(0, 4, firms) * 2.0)
    return g, X, A, SplitSupport(P1, P2), rng


@pytest.mark.parametrize("seed", [1, 2, 3])
def test_decomposition_is_an_identity(seed):
    g, X, A, sup, rng = bottleneck(seed)
    y = rng.normal(size=X.shape[0])
    est = Q.q1_estimate(y, X, A, sup)
    assert est.theta1 == pytest.approx(est.theta1_direct, rel=1e-9, abs=1e-12)
    lead = Q.leading_direction(X, A)
    assert np.sum(lead.w**2) == pytest.approx(1.0, rel=1e-10)
    # B = sum_l lambda_l w_l w_l' restricted to the leading term: B_1 = B - lambda_1 w w'.
    k = target_kernel(X, A)
    k1 = target_kernel(X, Q.remainder_target(X, A, lead))
    assert np.abs(k.B - k1.B - lead.lam[0] * np.outer(lead.w, lead.w)).max() < 1e-10


@pytest.mark.parametrize("seed", [4, 5, 6, 7])
def test_split_covariance_pieces_are_unbiased(seed):
    """Exact enumeration under skewed two-point noise: E[S11] = Sigma_11, E[S12] = Sigma_12
    (with and without one-prediction rows) and E[S22] >= Sigma_22 (Lemma 5)."""
    g, X, A, sup, rng = bottleneck(seed, movers=11, firms=5, bridges=2 + seed % 2)
    n = X.shape[0]
    assert n <= 16
    psi = rng.normal(0, 0.5, g.n_firms)
    mu = X @ psi + 0.1 * rng.normal(size=n) * 0  # exact means of the design
    v = rng.uniform(0.3, 1.5, n)
    p_low = rng.uniform(0.2, 0.8, n)
    truth = Q.q1_truth(mu, v, X, A)

    def stat(yy):
        out = np.empty((yy.shape[0], 3))
        for r, yv in enumerate(yy):
            s = Q.q1_estimate(yv, X, A, sup, center=0.0).sigma
            out[r] = (s[0, 0], s[0, 1], s[1, 1])
        return out

    ys, prob = O.enumerate_outcomes(mu, v, p_low)
    mean = prob @ stat(ys)
    sig = truth["sigma"]
    assert mean[0] == pytest.approx(sig[0, 0], rel=1e-9)
    # One-prediction rows enter with the inflated variance v + mu^2 (fixed center zero).
    vq = np.where(sup.missing, v + mu**2, v)
    k1 = target_kernel(X, Q.remainder_target(X, A, Q.leading_direction(X, A)))
    want = 2.0 * np.sum(Q.leading_direction(X, A).w * (k1.C @ mu) * vq)
    assert mean[1] == pytest.approx(want, rel=1e-8, abs=1e-12)
    if not sup.missing.any():
        assert want == pytest.approx(sig[0, 1], rel=1e-12)
    assert mean[2] >= sig[1, 1] * (1 - 1e-9)


def test_interval_reduces_to_normal_without_curvature():
    est = Q.Q1Estimate(theta=0, b=0.0, v_b=1.0, theta1=0.3, theta1_direct=0.3,
                       sigma=np.array([[1e-12, 0.0], [0.0, 0.04]]), lam1=1e-6)
    lo, hi = Q.q1_interval(est)
    assert lo == pytest.approx(0.3 - 1.96 * 0.2, abs=2e-3)
    assert hi == pytest.approx(0.3 + 1.96 * 0.2, abs=2e-3)


def test_critical_value_limits():
    assert Q.critical_value(0.0, 0.95) == pytest.approx(1.96, abs=0.02)
    assert Q.critical_value(1e6, 0.95) == pytest.approx(np.sqrt(5.991), abs=0.03)
