"""Milestone 1 checks of the dense split-sample reference against independent oracles."""

from __future__ import annotations

import sys
from itertools import product
from pathlib import Path

import numpy as np
import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))

from split_inference import graph_reference as G  # noqa: E402
from split_inference import oracle as O  # noqa: E402
from split_inference import reference as R  # noqa: E402


def graph_fixtures(seed: int, count: int, n_firms: int = 5, n_movers: int = 11):
    """Small leave-one-out connected mover graphs with their kernel and split supports."""
    rng = np.random.default_rng(seed)
    out = []
    while len(out) < count:
        g = G.random_mover_graph(rng, n_firms=n_firms, n_movers=n_movers, parallel_share=0.25)
        P1, P2, tel = G.split_support_from_graph(g)
        if (tel["paths"] == 0).any():
            continue  # a bridge mover has no leave-one-out prediction: outside the design
        X = g.design()
        A = G.firm_variance_target(g, stayer_years=rng.integers(0, 4, g.n_firms) * 2.0)
        try:
            k = R.target_kernel(X, A)
        except ValueError:
            continue
        sup = R.SplitSupport(P1, P2)
        sup.validate(X)
        mu = X @ rng.normal(size=g.n_firms)
        v = rng.uniform(0.3, 2.0, size=g.n_edges)
        p_low = rng.uniform(0.2, 0.8, size=g.n_edges)
        out.append((g, X, k, sup, mu, v, p_low))
    return out


FIXTURES = graph_fixtures(20261119, 12)


def test_fixtures_exercise_every_pair_case_and_missing_splits():
    counts = np.zeros(7, dtype=int)
    missing = 0
    for _, _, _, sup, *_ in FIXTURES:
        case = R.pair_cases(sup)
        counts += np.bincount(case.ravel(), minlength=7)
        missing += int(sup.missing.sum())
    assert missing > 0
    assert np.all(counts[1:] > 0), counts


@pytest.mark.parametrize("index", range(len(FIXTURES)))
def test_exact_expectation_and_variance_by_enumeration(index):
    g, X, k, sup, mu, v, p_low = FIXTURES[index]
    center = 0.3
    est_mean, _ = O.enumerate_moments(
        lambda y: R.variance_estimate(y, k.C, sup, center=center).estimate, mu, v, p_low)
    analytic = R.expected_estimate(k.C, sup, mu, v, center)
    assert est_mean == pytest.approx(analytic, rel=1e-10, abs=1e-12)
    th_mean, th_var = O.enumerate_moments(lambda y: R.theta_hat(y, k.C), mu, v, p_low)
    truth = R.true_variance(k.C, mu, v)
    assert th_var == pytest.approx(truth, rel=1e-10)
    # Point unbiasedness: E[y'Cy] = mu'B mu (the target) for hollow C.
    assert th_mean == pytest.approx(float(mu @ k.B @ mu), rel=1e-10, abs=1e-12)
    # The supplement's adjustment is conservative in expectation with a fixed center.
    assert analytic >= truth - 1e-12


def test_unbiased_when_every_pair_is_in_cases_one_to_three():
    """Repeated-cell design with cyclic peers: no sign branch, so E[V] equals the truth."""
    groups, size = 3, 4
    n = groups * size
    labels = np.arange(n) // size
    X = np.eye(groups)[labels]
    A = np.eye(groups) - np.ones((groups, groups)) / groups
    k = R.target_kernel(X, A)
    ids = np.arange(n)
    j1 = labels * size + (ids % size + 1) % size
    j2 = labels * size + (ids % size + 2) % size
    sup = R.SplitSupport(np.eye(n)[j1], np.eye(n)[j2])
    sup.validate(X)
    case = R.pair_cases(sup)
    assert case.max() <= 3
    rng = np.random.default_rng(5)
    mu = X @ np.array([-1.0, 0.5, 1.7])
    v = 0.4 + 0.09 * ids
    p_low = rng.uniform(0.25, 0.75, size=n)
    mean, _ = O.enumerate_moments(
        lambda y: R.variance_estimate(y, k.C, sup, center=0.0).estimate, mu, v, p_low)
    assert mean == pytest.approx(R.true_variance(k.C, mu, v), rel=1e-10)


@pytest.mark.parametrize("index", range(len(FIXTURES)))
def test_vectorised_estimator_matches_scalar_set_implementation(index):
    g, X, k, sup, mu, v, _ = FIXTURES[index]
    rng = np.random.default_rng(index)
    Ct = R.ctilde(k.C, sup)
    for _ in range(3):
        y = mu + rng.normal(size=len(mu)) * np.sqrt(v)
        for center in (None, 0.7):
            vec = R.variance_estimate(y, k.C, sup, center=center).estimate[0]
            scal = O.variance_estimate_scalar(y, k.C, sup.P1, sup.P2, Ct, center=center)
            assert vec == pytest.approx(scal, rel=1e-12, abs=1e-12)


@pytest.mark.parametrize("index", range(len(FIXTURES)))
def test_pair_sum_decomposition_is_exact(index):
    g, X, k, sup, mu, v, _ = FIXTURES[index]
    y = mu + np.random.default_rng(100 + index).normal(size=len(mu)) * np.sqrt(v)
    d = R.pair_sum_decomposition(y, k.C, sup)
    assert d["direct"] == pytest.approx(d["bulk"] + d["h_term"] + d["addback"],
                                        rel=1e-12, abs=1e-12)


def test_two_witnesses_match_exhaustive_cuts():
    rng = np.random.default_rng(119)
    calls = 0
    for _ in range(60):
        n_firms = 6
        tails, heads = [], []
        for _ in range(10):
            a, b = rng.choice(n_firms, 2, replace=False)
            tails.append(a)
            heads.append(b)
        g = G.MoverGraph(np.array(tails), np.array(heads), n_firms)
        edges = list(zip(tails, heads))
        for focal in range(len(edges)):
            paths, _ = G.two_witnesses(g, focal)
            assert len(paths) == min(2, O.min_cut_after_removal(edges, focal))
            used = [key for p in paths for key, _ in p]
            assert focal not in used and len(used) == len(set(used))
            for p in paths:  # each path telescopes to the focal contrast
                contrast = np.zeros(n_firms)
                for key, sign in p:
                    contrast[heads[key]] += sign
                    contrast[tails[key]] -= sign
                target = np.zeros(n_firms)
                target[heads[focal]] += 1
                target[tails[focal]] -= 1
                assert np.array_equal(contrast, target)
            calls += 1
    assert calls == 600


def test_residual_rerouting_finds_second_path_greedy_deletion_misses():
    edges = [(0, 1), (1, 2), (2, 7), (1, 3), (3, 4), (4, 7), (0, 5), (5, 6), (6, 2), (0, 7)]
    g = G.MoverGraph(np.array([a for a, _ in edges]), np.array([b for _, b in edges]), 8)
    paths, _ = G.two_witnesses(g, len(edges) - 1)
    assert len(paths) == 2


def two_group_design(seed: int = 3):
    """Two groups sharing firms 0-3; group 2 also uses firm 4. Equal schedules under H0."""
    rng = np.random.default_rng(seed)
    blocks = []
    for firms, n_movers in ((range(4), 9), (range(5), 11)):
        J = len(firms)
        rows = []
        for i in range(n_movers):
            a, b = (i % J, (i + 1 + i // J) % J) if i < 2 * J else rng.choice(J, 2, replace=False)
            if a == b:
                b = (a + 1) % J
            r = np.zeros(J)
            r[b] += 1
            r[a] -= 1
            rows.append(r)
        blocks.append(np.array(rows))
    X = np.zeros((sum(b.shape[0] for b in blocks), 9))
    X[: blocks[0].shape[0], :4] = blocks[0]
    X[blocks[0].shape[0]:, 4:] = blocks[1]
    # (psi1_f - psi1_0) - (psi2_f - psi2_0) = 0 for shared firms f = 1, 2, 3.
    Rm = np.zeros((3, 9))
    for f in range(1, 4):
        Rm[f - 1, f], Rm[f - 1, 0] = 1, -1
        Rm[f - 1, 4 + f], Rm[f - 1, 4] = -1, 1
    return X, Rm


def test_restriction_kernel_two_routes_and_null_algebra():
    X, Rm = two_group_design()
    k = R.restriction_kernel(X, Rm)
    assert k.rank == 3
    assert k.nested_max_diff < 1e-12
    assert np.abs(k.Q @ k.Q - k.Q).max() < 1e-12
    assert np.trace(k.Q) == pytest.approx(3.0)
    assert np.all(np.diag(k.Q) <= np.diag(k.P) + 1e-12)
    assert np.abs(np.diag(k.C)).max() == 0.0
    rng = np.random.default_rng(8)
    psi = rng.normal(size=4)
    beta = np.concatenate([psi, psi + 0.0, [rng.normal()]]) + np.r_[np.zeros(4), 2.0 * np.ones(5)]
    mu = X @ beta  # group 2 shifted by a constant: still in H0
    assert np.abs(Rm @ beta).max() < 1e-12
    assert np.abs(k.B @ mu).max() < 1e-12
    assert np.abs(k.C @ mu).max() > 1e-6  # C mu = -M D mu / 2 survives under the null
    y = mu + rng.normal(size=(50, len(mu)))
    assert np.allclose(R.restriction_statistic(y, k), R.theta_hat(y, k.C), atol=1e-12)


def test_restriction_kernel_rejects_nonestimable_rows():
    X, Rm = two_group_design()
    bad = np.zeros((1, 9))
    bad[0, 1] = 1.0  # a single anchored firm effect is not identified in differences
    with pytest.raises(ValueError):
        R.restriction_kernel(X, bad)


def test_restriction_invariant_to_row_scaling_order_and_redundancy():
    X, Rm = two_group_design()
    base = R.restriction_kernel(X, Rm)
    alt = np.vstack([3.0 * Rm[2], -Rm[0], Rm[1], Rm[0] + Rm[1]])  # redundant fourth row
    k = R.restriction_kernel(X, alt)
    assert k.rank == base.rank
    assert np.abs(k.C - base.C).max() < 1e-12


def rademacher_columns(n: int) -> np.ndarray:
    return np.array(list(product((-1.0, 1.0), repeat=n))).T


def test_trace_estimators_are_exactly_unbiased_and_strata_dominate():
    rng = np.random.default_rng(93817)
    n = 8
    Z = rademacher_columns(n)
    for _ in range(5):
        C = rng.normal(size=(n, n))
        C = (C + C.T) / 2
        np.fill_diagonal(C, 0.0)
        a = rng.normal(size=n)
        exact = R.bulk_exact(C, a)
        two = R.bulk_two_application(C, a, Z)
        assert two.mean() == pytest.approx(exact, rel=1e-12)
        # Each stratum is enumerated separately (outer weights stay the signed a).
        plus = R.bulk_signed_strata(C, a, Z, 0 * Z)
        minus = R.bulk_signed_strata(C, a, 0 * Z, Z)
        both = R.bulk_signed_strata(C, a, Z, Z[:, ::-1])
        assert both.mean() == pytest.approx(exact, rel=1e-12)
        assert plus.mean() + minus.mean() == pytest.approx(exact, rel=1e-12)
        # One draw per stratum (two applications) against one two-application draw.
        assert plus.var() + minus.var() <= two.var() * (1 + 1e-12)


@pytest.mark.parametrize("index", range(len(FIXTURES)))
def test_rerouted_sign_branch_pairs_are_unbiased_by_enumeration(index):
    """Experimental third predictions: every rerouted pair product is unbiased for v_i v_l."""
    g, X, k, sup, mu, v, p_low = FIXTURES[index]
    case = R.pair_cases(sup)
    third = G.third_predictions(g, sup, case)
    for (i, l), (row, w) in third.items():
        assert abs((w @ X) - X[row]).max() < 1e-12 and w[row] == 0 and w[i if row == l else l] == 0
    center = 0.3
    mean, _ = O.enumerate_moments(
        lambda y: R.variance_estimate(y, k.C, sup, center=center, third=third).estimate,
        mu, v, p_low)
    assert mean == pytest.approx(R.expected_estimate(k.C, sup, mu, v, center, third=third),
                                 rel=1e-10, abs=1e-12)
    truth = R.true_variance(k.C, mu, v)
    published = R.expected_estimate(k.C, sup, mu, v, center)
    assert truth - 1e-12 <= R.expected_estimate(k.C, sup, mu, v, center, third=third)
    assert R.expected_estimate(k.C, sup, mu, v, center, third=third) <= published + 1e-12


def restriction_fixtures(seed: int, count: int):
    """Mover graphs with a rank-two contrast restriction kernel (two firm-effect differences)."""
    rng = np.random.default_rng(seed)
    out = []
    while len(out) < count:
        g = G.random_mover_graph(rng, n_firms=6, n_movers=12, parallel_share=0.25)
        P1, P2, tel = G.split_support_from_graph(g)
        if (tel["paths"] == 0).any():
            continue
        X = g.design()
        Rm = np.zeros((2, 6))
        Rm[0, 0], Rm[0, 1], Rm[1, 2], Rm[1, 3] = 1, -1, 1, -1
        try:
            k = R.restriction_kernel(X, Rm)
        except ValueError:
            continue
        sup = R.SplitSupport(P1, P2)
        mu = X @ rng.normal(size=6)
        v = rng.uniform(0.3, 2.0, size=g.n_edges)
        p_low = rng.uniform(0.2, 0.8, size=g.n_edges)
        out.append((g, X, k, sup, mu, v, p_low))
    return out


ALL_FIXTURES = FIXTURES + restriction_fixtures(20261123, 6)


def test_mixed_rule_fixtures_have_one_split_rows_and_rule_differences():
    differ = 0
    missing = 0
    for _, _, _, sup, *_ in ALL_FIXTURES:
        differ += int(np.sum(R.pair_cases(sup, "mixed") != R.pair_cases(sup, "published")))
        missing += int(sup.missing.sum())
    assert differ > 0 and missing > 0


@pytest.mark.parametrize("index", range(len(ALL_FIXTURES)))
def test_mixed_rule_exact_expectation_by_enumeration(index):
    """Kline's ordering on fully split pairs, supplement elsewhere: exact moments."""
    g, X, k, sup, mu, v, p_low = ALL_FIXTURES[index]
    center = 0.3
    mean, _ = O.enumerate_moments(
        lambda y: R.variance_estimate(y, k.C, sup, center=center, rule="mixed").estimate,
        mu, v, p_low)
    mixed = R.expected_estimate(k.C, sup, mu, v, center, rule="mixed")
    assert mean == pytest.approx(mixed, rel=1e-10, abs=1e-12)
    # Same conservative set on fully split pairs, same supplement elsewhere: equal expectations.
    published = R.expected_estimate(k.C, sup, mu, v, center)
    assert mixed == pytest.approx(published, rel=1e-12, abs=1e-14)
    assert mixed >= R.true_variance(k.C, mu, v) - 1e-12


@pytest.mark.parametrize("index", range(len(ALL_FIXTURES)))
def test_mixed_rule_every_unbiased_pair_product_by_enumeration(index):
    """Pair by pair: every case 1-3 product under the mixed rule has mean v_i v_l."""
    g, X, k, sup, mu, v, p_low = ALL_FIXTURES[index]
    case = R.pair_cases(sup, "mixed")
    Ct = R.ctilde(k.C, sup)
    y, prob = O.enumerate_outcomes(mu, v, p_low)
    worst = 0.0
    for i in range(sup.n):
        for l in range(sup.n):
            if i == l or case[i, l] > 3:
                continue
            # A unit C~ isolates the product; the scalar oracle picks the product by case.
            vals = np.array([_mixed_product(row, i, l, sup, case, Ct) for row in y])
            worst = max(worst, abs(prob @ vals - v[i] * v[l]))
    assert worst < 1e-12


def _mixed_product(y, i, l, sup, case, Ct):
    p1, p2 = sup.P1 @ y, sup.P2 @ y
    a1, a2 = y * (y - p1), y * (y - p2)
    split = (y - p1) * (y - p2)
    lo_i = a2[i] if sup.S1[i, l] else a1[i]
    lo_l = a2[l] if sup.S1[l, i] else a1[l]
    c = case[i, l]
    return {1: lo_i * lo_l, 2: split[i] * lo_l, 3: lo_i * split[l]}[c]


@pytest.mark.parametrize("index", range(len(ALL_FIXTURES)))
def test_mixed_rule_sparse_decomposition_matches_dense(index):
    g, X, k, sup, mu, v, _ = ALL_FIXTURES[index]
    rng = np.random.default_rng(300 + index)
    for _ in range(3):
        y = mu + rng.normal(size=len(mu)) * np.sqrt(v)
        for rule in R.RULES:
            d = R.pair_sum_decomposition(y, k.C, sup, rule=rule)
            assert d["direct"] == pytest.approx(d["bulk"] + d["h_term"] + d["addback"],
                                                rel=1e-11, abs=1e-12)
            dense = R.variance_estimate(y, k.C, sup, rule=rule)
            assert dense.first_term[0] - 2 * d["direct"] == pytest.approx(dense.estimate[0],
                                                                          rel=1e-11, abs=1e-12)


def test_mixed_rule_frame_is_inclusion_pairs_for_fully_split_rows():
    for _, _, k, sup, mu, v, _ in ALL_FIXTURES:
        y = mu + np.sqrt(v)
        d = R.pair_sum_decomposition(y, k.C, sup, rule="mixed")
        F = ~sup.missing
        inc = (sup.S1 | sup.S2)
        inc = inc | inc.T
        FF = F[:, None] & F[None, :]
        np.fill_diagonal(FF, False)
        case = R.pair_cases(sup, "mixed")
        ff_exceptional = FF & ~((case == 2) & ~sup.S1.T)
        assert not np.any(ff_exceptional & ~inc)


def dyad_fixtures(seed: int, count: int):
    rng = np.random.default_rng(seed)
    out = []
    while len(out) < count:
        base = G.random_mover_graph(rng, n_firms=5, n_movers=6, parallel_share=0.0)
        tails, heads = [], []
        for a, b in zip(base.tail.tolist(), base.head.tolist()):
            for _ in range(int(rng.integers(1, 4))):  # multiplicity 1-3, random orientation
                if rng.random() < 0.5:
                    tails.append(a)
                    heads.append(b)
                else:
                    tails.append(b)
                    heads.append(a)
        if len(tails) > 13:
            continue
        g = G.MoverGraph(np.array(tails), np.array(heads), 5)
        _, _, tel = G.split_support_from_graph(g)
        if (tel["paths"] == 0).any():
            continue
        P1, P2 = G.dyad_split_support(g)
        X = g.design()
        sup = R.SplitSupport(P1, P2)
        sup.validate(X)
        assert np.array_equal((~sup.missing).astype(int) + 1, tel["paths"])
        A = G.firm_variance_target(g)
        try:
            k = R.target_kernel(X, A)
        except ValueError:
            continue
        mu = X @ rng.normal(size=5)
        v = rng.uniform(0.3, 2.0, size=g.n_edges)
        p_low = rng.uniform(0.2, 0.8, size=g.n_edges)
        out.append((g, X, k, sup, mu, v, p_low))
    return out


DYAD_FIXTURES = dyad_fixtures(20261124, 6)


@pytest.mark.parametrize("index", range(len(DYAD_FIXTURES)))
def test_dyad_paths_mixed_rule_exact_expectation(index):
    """Repeated-dyad witnesses keep the mixed rule's exact moments under skewed noise."""
    g, X, k, sup, mu, v, p_low = DYAD_FIXTURES[index]
    mean, _ = O.enumerate_moments(
        lambda y: R.variance_estimate(y, k.C, sup, center=0.3, rule="mixed").estimate, mu, v, p_low)
    assert mean == pytest.approx(R.expected_estimate(k.C, sup, mu, v, 0.3, rule="mixed"),
                                 rel=1e-10, abs=1e-12)
    # Same-dyad entries of the exact hollow kernel: C_ij = +-D_i for distinct parallel workers.
    key = [tuple(sorted(e)) for e in zip(g.tail.tolist(), g.head.tolist())]
    for i in range(g.n_edges):
        for j in range(g.n_edges):
            if i != j and key[i] == key[j]:
                s = 1.0 if g.tail[i] == g.tail[j] else -1.0
                assert k.C[i, j] == pytest.approx(s * k.D[i], rel=1e-9, abs=1e-12)


def test_same_dyad_entry_gap_equals_diagonal_error_under_projected_D():
    """With exact P, B and a projected ratio D_hat (equal within a dyad), the same-dyad entry of
    C = B - (D_hat M + M D_hat)/2 is +-(D_hat + C_ii), so reusing +-D_hat misses |B_ii - M_ii D_hat|."""
    rng = np.random.default_rng(7)
    g, X, k, *_ = DYAD_FIXTURES[0]
    key = [tuple(sorted(e)) for e in zip(g.tail.tolist(), g.head.tolist())]
    noise = {kk: 1 + 0.1 * rng.normal() for kk in set(key)}
    Dh = k.D * np.array([noise[kk] for kk in key])
    C = k.B - 0.5 * (Dh[:, None] * k.M + k.M * Dh[None, :])
    checked = 0
    for i in range(g.n_edges):
        for j in range(g.n_edges):
            if i != j and key[i] == key[j]:
                s = 1.0 if g.tail[i] == g.tail[j] else -1.0
                gap = abs(C[i, j] - s * Dh[i])
                assert gap == pytest.approx(abs(k.B[i, i] - k.M[i, i] * Dh[i]), rel=1e-9, abs=1e-14)
                assert C[i, j] == pytest.approx(s * (Dh[i] + C[i, i]), rel=1e-9, abs=1e-14)
                checked += 1
    assert checked > 0


def test_averaged_multi_path_supports_are_valid_and_unbiased():
    """Averaged predictions keep P_s X = X, zero own weight and disjoint supports, and the
    split estimate keeps E[V-hat] >= V with the exact expectation matching simulation."""
    from split_inference import graph_reference as G
    from split_inference import reference as R

    rng = np.random.default_rng(41)
    g = G.random_mover_graph(rng, n_firms=6, n_movers=24, parallel_share=0.3)
    P1, P2 = G.split_support_multi(g, 5)
    X = g.design()
    sup = R.SplitSupport(P1, P2)
    sup.validate(X)
    assert (np.abs(P1[P1 != 0]) < 1).any()
    A = G.firm_variance_target(g)
    k = R.target_kernel(X, A)
    mu = X @ rng.normal(size=g.n_firms)
    v = rng.uniform(0.3, 1.5, size=g.n_edges)
    truth = R.true_variance(k.C, mu, v)
    expected = R.expected_estimate(k.C, sup, mu, v, float(mu.mean()))
    assert expected >= truth - 1e-12
    draws = mu + rng.normal(size=(40000, g.n_edges)) * np.sqrt(v)
    est = R.variance_estimate(draws, k.C, sup, center=float(mu.mean())).estimate
    assert abs(est.mean() - expected) < 4 * est.std() / np.sqrt(len(est))
