"""Independent oracles for the split-sample reference (NumPy only).

* ``enumerate_moments`` computes exact expectations under independent two-point noise by
  enumerating every outcome vector, so no Monte Carlo error enters. The two-point laws can be
  skewed, which exercises the third-moment cancellations behind each unbiased pair case.
* ``pair_product_scalar`` re-implements the supplement's six-case rule one pair at a time on
  Python sets, without the vectorised masks of ``reference.variance_estimate``.
* ``min_cut_after_removal`` is an exhaustive cut oracle for the number of edge-disjoint paths.
"""

from __future__ import annotations

from itertools import combinations, product

import numpy as np


def two_point_law(v: np.ndarray, p_low: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """Mean-zero two-point laws with variance v: value lo w.p. p_low, hi otherwise."""
    lo = -np.sqrt(v * (1.0 - p_low) / p_low)
    hi = np.sqrt(v * p_low / (1.0 - p_low))
    return lo, hi, p_low


def enumerate_outcomes(mu: np.ndarray, v: np.ndarray, p_low: np.ndarray):
    """All 2^n outcome vectors y = mu + eps and their probabilities."""
    n = len(mu)
    if n > 16:
        raise ValueError("enumeration is limited to 16 rows")
    lo, hi, p = two_point_law(v, p_low)
    bits = np.array(list(product((0, 1), repeat=n)), dtype=bool)
    eps = np.where(bits, hi[None, :], lo[None, :])
    prob = np.prod(np.where(bits, (1.0 - p)[None, :], p[None, :]), axis=1)
    return mu[None, :] + eps, prob


def enumerate_moments(stat, mu, v, p_low):
    """Exact mean and variance of stat(y) (vectorised over rows of y)."""
    y, prob = enumerate_outcomes(mu, v, p_low)
    values = stat(y)
    mean = float(prob @ values)
    var = float(prob @ (values - mean) ** 2)
    return mean, var


def support_sets(P: np.ndarray) -> list[set[int]]:
    return [set(np.flatnonzero(row).tolist()) for row in P]


def pair_product_scalar(y, i, l, P1, P2, Ct, center):
    """Supplement Section 3 pair product for one ordered pair, written directly on sets."""
    S1, S2 = support_sets(P1), support_sets(P2)
    Q = [len(s) == 0 for s in S2]

    def pred(k, s):
        return float((P1 if s == 1 else P2)[k] @ y)

    def lo_index(k, other):  # which prediction of k excludes `other`
        return 2 if other in S1[k] else 1

    def lo_support(k, other):
        return S2[k] if lo_index(k, other) == 2 else S1[k]

    def lo_value(k, other):
        return y[k] * (y[k] - pred(k, lo_index(k, other)))

    def split(k):
        return (y[k] - pred(k, 1)) * (y[k] - pred(k, 2))

    def sq(k):
        return (y[k] - center) ** 2

    Qil = Q[i] and l in S1[i]
    Qli = Q[l] and i in S1[l]
    disjoint = not (lo_support(i, l) & lo_support(l, i))
    l_outside_i = l not in S1[i] and l not in S2[i]
    i_outside_l = i not in S1[l] and i not in S2[l]
    negative = Ct[i, l] < 0
    if disjoint and not Qil and not Qli:
        return 1, lo_value(i, l) * lo_value(l, i)
    if l_outside_i and not Q[i] and not Qli:
        return 2, split(i) * lo_value(l, i)
    if i_outside_l and not Q[l] and not Qil:
        return 3, lo_value(i, l) * split(l)
    if not Qil:
        return 4, lo_value(i, l) * sq(l) * negative
    if not Qli:
        return 5, sq(i) * lo_value(l, i) * negative
    return 6, sq(i) * sq(l) * negative


def variance_estimate_scalar(y, C, P1, P2, Ct, center=None):
    """Loop implementation of the supplement estimator V_2 for one outcome vector."""
    n = len(y)
    b = float(np.mean(y)) if center is None else float(center)
    Q = ~(P2 != 0).any(axis=1)
    cy = C @ y
    total = 0.0
    for i in range(n):
        if Q[i]:
            s = (y[i] - b) ** 2
        else:
            s = (y[i] - P1[i] @ y) * (y[i] - P2[i] @ y)
        total += 4.0 * cy[i] ** 2 * s
    for i in range(n):
        for l in range(n):
            if i != l:
                total -= 2.0 * Ct[i, l] * pair_product_scalar(y, i, l, P1, P2, Ct, b)[1]
    return total


def min_cut_after_removal(edges, focal: int) -> int:
    """Exhaustive s-t min cut between the endpoints of `focal` with that edge removed."""
    s, t = edges[focal]
    nodes = sorted({a for e in edges for a in e})
    others = [a for a in nodes if a not in (s, t)]
    best = len(edges)
    for size in range(len(others) + 1):
        for chosen in combinations(others, size):
            cut = {s, *chosen}
            crossing = sum((a in cut) != (b in cut) for k, (a, b) in enumerate(edges)
                           if k != focal)
            best = min(best, crossing)
    return best
