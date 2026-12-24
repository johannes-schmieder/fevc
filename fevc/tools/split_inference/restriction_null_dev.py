"""DEVELOPMENT ONLY, not part of the package's test: a variance under H0 for `restriction_panel`.

    V = 4 sum_i (K mu)_i^2 s_i + 2 sum_{i != l} K_il^2 s_i s_l   with K mu estimated under H0,

with leave-out products from the network of the restricted model. It is not offered to users. It is
no standard error away from H0. Neither the normal nor the chi-square reference has a justification
for it: rare one-sided shocks give large rejection rates under H0. Its power can tend to zero when one
firm's deviation grows. No controls.

Load. Under H0 M_R mu = 0 for M_R = I - P_R, so H = L - diag(L_ii / M_R,ii) M_R with L = K P_R has
H mu = K mu, and H_ii = 0. The load of an edge then does not contain the edge's own error. The load L does,
and its product with a skewed error can cancel most of the variance.

Pairs. For an edge with two disjoint predictions p1, p2 that do not use it, and z = m + e,
    E 4 (Hz)_i^2 (z_i - p1'z)(z_i - p2'z)
        = 4 (Hm)_i^2 s_i + 4 sum_j H_ij^2 s_i s_j + 8 (sum_j H_ij p1_j s_j)(sum_k H_ik p2_k s_k),
so the pair coefficients are C o C * 2 - 4 H o H - 8 (H o P1)'(H o P2). For an edge with one squared
leave-out residual only 4 H_ij^2 is taken off, which leaves the mean at or above the target.
"""
from __future__ import annotations

import numpy as np
from scipy.special import gammaincc

from . import restriction_panel as RP

__all__ = ["restricted_network", "HollowLoad", "chi2_p_value"]


def restricted_network(res: RP.Restriction) -> RP.Pass:
    if not res.partition:
        raise ValueError("a general restriction has no network of the restricted model")
    if res.controls is not None:
        raise ValueError("the variance under H0 is for models without controls")
    return RP.Pass(res.design.restricted_units(), res.design.matrix(restricted=True), res.PR)


class HollowLoad:
    def __init__(self, res: RP.Restriction, network: RP.Pass):
        E, two = network.edges, network.two[:, None]
        self.network = network
        self.C = C = E @ res.K @ E.T
        np.fill_diagonal(C, 0.0)
        PR = E @ res.PR @ E.T
        L, M = C @ PR, np.eye(len(E)) - PR
        self.H = H = L - (np.diag(L) / np.diag(M))[:, None] * M
        np.fill_diagonal(H, 0.0)
        cross = (H * network.P1 * two).T @ (H * network.P2 * two)
        self.pairs = 2.0 * C**2 - 4.0 * H**2 - 4.0 * (cross + cross.T)
        self.pairs = (self.pairs + self.pairs.T) / 2.0
        np.fill_diagonal(self.pairs, 0.0)

    def variance(self, Y, own_contrast: bool = True) -> np.ndarray:
        net = self.network
        Z, e1, e2, alone = net.residuals(np.atleast_2d(Y), own_contrast, own_match="leave_out")
        square = np.where(net.two, e1 * e2, alone**2)
        return (4.0 * np.sum((Z @ self.H.T) ** 2 * square, axis=1)
                - RP._pair_sum(-self.pairs, net, Z, e1, e2, True))

    def expected(self, mu, v, third=None, fourth=None) -> dict:
        """Exact expectation under H0 (own_contrast False), as `RP.expected_variance`; `first` is the
        excess of the edges with one prediction."""
        net, H = self.network, self.H
        m, s, m3, m4 = RP._edge_moments(net.edges, mu, v, third, fourth)
        g = H @ m
        true = 4.0 * g**2 @ s + 2.0 * s @ self.C**2 @ s
        # E (g + h'e)^2 (p'e)^2, p the prediction of the leave-out residual.
        p = np.where(net.two[:, None], 0.0, net.alone @ net.edges.T)
        np.fill_diagonal(p, 0.0)
        excess = 4.0 * np.sum(g**2 * (p**2 @ s) + 2.0 * g * ((H * p**2) @ m3) + (H**2 * p**2) @ (m4 - 3.0 * s**2)
                              + (H**2 @ s) * (p**2 @ s) + 2.0 * ((H * p) @ s) ** 2)
        _, dropped, centred = RP._expected_pairs(-self.pairs, net, m, s, True)
        return {"true": float(true), "variance": float(true + excess + dropped + centred),
                "first": float(excess), "dropped": dropped, "centred": centred}


def chi2_p_value(theta, variance, rank: int) -> np.ndarray:
    """Upper tail of (chi2_r - r) / sqrt(2r) at theta / sqrt(variance)."""
    theta, variance = np.broadcast_arrays(np.asarray(theta, float), np.asarray(variance, float))
    z = theta / np.sqrt(np.where(variance > 0, variance, np.nan))
    return gammaincc(rank / 2.0, np.maximum(rank + z * np.sqrt(2.0 * rank), 0.0) / 2.0)
