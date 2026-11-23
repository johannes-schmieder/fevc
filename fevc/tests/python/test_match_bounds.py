"""Match-independent variance bounds: exact checks of the dense reference.

Errors are independent across full worker-firm matches and arbitrary within a match. The
examples of the 2026-11-21 memo are regression-pinned; the raw two-prediction product appears
only here, as a counterexample.
"""

from __future__ import annotations

import sys
from itertools import product
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))

from split_inference import match_bounds as MB  # noqa: E402
from split_inference import match_diagnostic as MD  # noqa: E402


def weighted_product(mu, c, v, r, s):
    """Gaussian E[4 sum_i (Cy)_i^2 (Ry)_i (Sy)_i] for independent records (memo script)."""
    m, a, b = c @ mu, r @ mu, s @ mu
    ll, ab = (c * c) @ v, (r * s) @ v
    la, lb = (c * r) @ v, (c * s) @ v
    return 4 * np.sum((m * m + ll) * (a * b + ab) + 2 * m * (a * lb + b * la) + 2 * la * lb)


def twenty_movers():
    rng = np.random.default_rng(20261121)
    edges = [(0, 1), (1, 2), (0, 2), (2, 3), (0, 3)]
    routes = [(a, b) if i % 2 == 0 else (b, a) for a, b in edges for i in range(4)]
    worker = np.repeat(np.arange(len(routes)), 2)
    firm = np.array([j for route in routes for j in route])
    X, _, _ = MB.two_way_design(worker, firm)
    beta = np.r_[rng.normal(0, 0.45, len(routes)), rng.normal(0, 0.25, 4)]
    v = rng.uniform(0.02, 0.08, len(worker))
    return worker, firm, X, beta, v


def two_period(routes, stayers_per_firm, firms):
    """Two records per worker; a stayer's two records form one match."""
    plan = list(routes) + [(f, f) for f in range(firms) for _ in range(stayers_per_firm)]
    worker = np.repeat(np.arange(len(plan)), 2)
    firm = np.array([j for route in plan for j in route])
    stayer = np.repeat([a == b for a, b in plan], 2)
    match = np.where(stayer, 2 * worker, np.arange(len(worker)))  # stayers share a label
    return worker, firm, match, ~stayer


RING = [(0, 1), (1, 2), (2, 3), (3, 0), (0, 2), (1, 3)]
ROUTES = [(a, b) if i % 2 == 0 else (b, a) for a, b in RING for i in range(3)]


def block_cov(match, rng, rho=0.8):
    """Heteroskedastic records with correlation rho inside every multi-record match."""
    n = len(match)
    sd = np.sqrt(rng.uniform(0.02, 0.08, n))
    corr = np.where(match[:, None] == match[None, :], rho, 0.0)
    np.fill_diagonal(corr, 1.0)
    return corr * np.outer(sd, sd)


def test_memo_twenty_mover_table_and_blend():
    worker, firm, X, beta, v = twenty_movers()
    match = np.arange(len(worker))
    mu, Omega = X @ beta, np.diag(v)
    press, supported = MB.press_operator(X, match)
    assert supported.all() and MB.excludes_own_match(press, match)
    grand = MB.mean_operator(match)
    assert MB.excludes_own_match(grand, match)
    want = {"worker": (3.88145, 12.85513), "firm": (2.87986, 6.25324),
            "sorting": (3.26877, 5.96806), "sum": (3.77252, 14.38462)}
    for name, A in MB.component_targets(worker, firm).items():
        C = MB.kss_kernel(X, A)
        assert MB.certify(C, X, A, match).passes()
        V = MB.true_covariance(mu, Omega, [C])[0, 0]
        got = [MB.expected_bound(mu, Omega, [C], R, match)[0, 0] / V for R in (press, grand)]
        np.testing.assert_allclose(got, want[name], atol=6e-6)
        assert min(got) >= 1.0
        if name == "worker":
            mixed = MB.blend(press, grand, 0.75)
            assert MB.excludes_own_match(mixed, match)
            np.testing.assert_allclose(
                MB.expected_bound(mu, Omega, [C], mixed, match)[0, 0] / V, 2.77581, atol=6e-6)


def test_paired_refinement_reduces_to_the_whole_match_bound_and_matches_the_memo():
    worker, firm, X, beta, v = twenty_movers()
    match = np.arange(len(worker))
    mu = X @ beta
    press, _ = MB.press_operator(X, match)
    left, right = np.arange(0, len(worker), 2), np.arange(1, len(worker), 2)
    rng = np.random.default_rng(3)
    y = mu + rng.normal(size=len(mu)) * np.sqrt(v)
    targets = MB.component_targets(worker, firm)
    kernels = [MB.kss_kernel(X, targets[k]) for k in ("worker", "firm", "sorting")]
    pairs = np.column_stack([left, right])
    d = (press @ y)[left]  # y_a - y_b - contrast predicted outside both matches
    np.testing.assert_allclose(MB.paired_bound(y, kernels, pairs, d, 1.0),
                               MB.bound(y, kernels, press, match), rtol=1e-10)
    # Exact expectations of the memo for the worker kernel at eta = 1, 1/2, 1/4.
    C = kernels[0]
    truth = MB.true_covariance(mu, np.diag(v), [C])[0, 0]
    pos = weighted_product(mu, C[left] + C[right], v, press[left], press[left]) / 4
    neg = weighted_product(mu, C[right] - C[left], v, press[left], press[left]) / 4
    got = [((1 + eta) * pos + (1 + 1 / eta) * neg) / truth for eta in (1.0, 0.5, 0.25)]
    np.testing.assert_allclose(got, [3.88145, 4.22759, 5.71715], atol=6e-6)


def test_raw_two_prediction_product_is_not_a_bound():
    # Five workers moving between A and B; disjoint mean-correct donors with large weights.
    worker = np.repeat(np.arange(5), 2)
    firm = np.tile([0, 1], 5)
    X, _, _ = MB.two_way_design(worker, firm)
    C = MB.kss_kernel(X, MB.component_targets(worker, firm)["worker"])
    delta = np.eye(10)[::2] - np.eye(10)[1::2]
    d1, d2 = np.zeros_like(C), np.zeros_like(C)
    for w in range(5):
        p1, p2 = delta[(w + 1) % 5], delta[(w + 2) % 5]
        if w == 0:
            p1, p2 = 11 * delta[1] - 10 * delta[2], -9 * delta[3] + 10 * delta[4]
        d1[2 * w], d2[2 * w] = delta[w] - p1, delta[w] - p2
        d1[2 * w + 1], d2[2 * w + 1] = -d1[2 * w], -d2[2 * w]
    y = np.zeros((16, 10))
    y[:, [0, 1, 2, 6]] = list(product((-1, 1), repeat=4))
    load = y @ C
    r1, r2 = y @ d1.T, y @ d2.T
    truth = np.var(np.sum(load * y, axis=1))
    raw = np.mean(4 * np.sum(load**2 * r1 * r2, axis=1))
    safe = np.mean(4 * np.sum(load**2 * ((r1 + r2) / 2) ** 2, axis=1))
    np.testing.assert_allclose([truth, raw, safe], [0.0288, -0.0928, 2.8404], atol=1e-10)
    assert raw < 0 < truth <= safe

    # Ordinary unit-weight disjoint paths, worker-firm covariance, positive variances.
    edges = [(0, 1), (1, 2), (1, 2), (0, 2), (0, 2)]
    worker = np.repeat(np.arange(5), 2)
    firm = np.array([j for e in edges for j in e])
    X, _, _ = MB.two_way_design(worker, firm)
    C = MB.kss_kernel(X, MB.component_targets(worker, firm)["sorting"])
    d = np.eye(10)[::2] - np.eye(10)[1::2]
    p = [(d[3] - d[1], d[4] - d[2]), (-d[0] + d[3], d[2]), (-d[0] + d[3], d[1]),
         (d[0] + d[2], d[4]), (d[0] + d[2], d[3])]
    r, s = np.zeros_like(C), np.zeros_like(C)
    for w, (a, b) in enumerate(p):
        r[2 * w], s[2 * w] = d[w] - a, d[w] - b
        r[2 * w + 1], s[2 * w + 1] = -r[2 * w], -s[2 * w]
    v = np.full(10, 1e-4)
    v[[2, 7]] = 1
    V = 2 * np.sum(C * C * np.outer(v, v))
    raw = weighted_product(np.zeros(10), C, v, r, s)
    np.testing.assert_allclose([V, raw], [1.55631461e-6, -7.9471654e-6], rtol=1e-8)


def test_two_period_points_are_admissible_with_correlated_stayer_wages():
    worker, firm, match, mover = two_period(ROUTES, 3, 4)
    X, _, _ = MB.two_way_design(worker, firm)
    rng = np.random.default_rng(11)
    Omega = block_cov(match, rng)
    stayer_rows = np.flatnonzero(~mover)
    a, b = stayer_rows[0], stayer_rows[1]
    for population, label in ((None, "all"), (mover, "movers")):
        targets = MB.component_targets(worker, firm, population)
        for name, A in targets.items():
            C = MB.kss_kernel(X, A)
            cert = MB.certify(C, X, A, match)
            assert cert.signal_error <= 1e-12
            # Two unit-weight records per worker: the within-worker coefficient is A_ww / 2.
            w = worker[a]
            np.testing.assert_allclose(2 * C[a, b], A[w, w], atol=1e-14)
            needs_stayer_square = name in ("worker", "sum") and label == "all"
            assert cert.passes() == (not needs_stayer_square), (name, label)
            ok, _, bad = MB.eligibility(X, A, match)
            assert ok == (not needs_stayer_square)
            bias = MB.expected_bias(Omega, C, match)
            if needs_stayer_square:
                assert bias > 1e-6 and len(bad) == len(stayer_rows) // 2
            else:
                assert abs(bias) < 1e-15


def test_bound_dominates_the_joint_covariance_with_one_common_predictor():
    worker, firm, match, mover = two_period(ROUTES, 3, 4)
    X, W, _ = MB.two_way_design(worker, firm)
    rng = np.random.default_rng(12)
    Omega = block_cov(match, rng)
    mu = X @ np.r_[rng.normal(0, 0.45, W), rng.normal(0, 0.25, 4)]
    press, supported = MB.press_operator(X, match)
    assert supported[mover].all() and not supported[~mover].any()  # stayers: singular deletion
    for center in (MB.mean_operator(match, firm), MB.mean_operator(match)):
        R = MB.with_fallback(press, supported, center)
        assert MB.excludes_own_match(R, match)
        for population, names in ((mover, ("worker", "firm", "sorting")), (None, ("firm", "sorting"))):
            targets = MB.component_targets(worker, firm, population)
            kernels = [MB.kss_kernel(X, targets[k]) for k in names]
            cov = MB.true_covariance(mu, Omega, kernels)
            EU = MB.expected_bound(mu, Omega, kernels, R, match)
            assert np.linalg.eigvalsh(EU - cov).min() >= -1e-12 * np.abs(cov).max()
            assert (np.diag(EU) >= np.diag(cov)).all()
            if len(names) == 3:
                # Variance of the sum through the joint contrast on the same population.
                c = np.array([1.0, 1.0, 2.0])
                total = MB.kss_kernel(X, targets["sum"])
                np.testing.assert_allclose(total, kernels[0] + kernels[1] + 2 * kernels[2], atol=1e-13)
                np.testing.assert_allclose(c @ EU @ c, MB.expected_bound(mu, Omega, [total], R, match)[0, 0],
                                           rtol=1e-9)
                assert c @ EU @ c >= c @ cov @ c


def test_press_operator_is_the_whole_match_leave_out_fit():
    rng = np.random.default_rng(5)
    # Movers with repeated records per match (unequal lengths).
    worker, firm, match = [], [], []
    label = 0
    for w, (a, b) in enumerate(ROUTES):
        for j, reps in ((a, 1 + w % 3), (b, 2)):
            worker += [w] * reps
            firm += [j] * reps
            match += [label] * reps
            label += 1
    worker, firm, match = map(np.array, (worker, firm, match))
    X, _, _ = MB.two_way_design(worker, firm)
    y = rng.normal(size=len(worker))
    R, supported = MB.press_operator(X, match)
    assert supported.all()
    r = R @ y
    for g in np.unique(match):
        own = match == g
        coef = np.linalg.pinv(X[~own]) @ y[~own]
        np.testing.assert_allclose(r[own], y[own] - X[own] @ coef, atol=1e-9)


def test_fine_deletion_bias_and_whole_match_repair():
    worker, firm, X0, beta, v = twenty_movers()
    n0 = len(worker)
    worker2, firm2, match = np.repeat(worker, 2), np.repeat(firm, 2), np.repeat(np.arange(n0), 2)
    X, _, _ = MB.two_way_design(worker2, firm2)
    Omega = np.kron(np.diag(v), np.ones((2, 2)))  # both copies share the match shock
    want_bias = {"worker": 0.01735618, "firm": 0.00397183, "sorting": -0.00140019, "sum": 0.01852762}
    for name, A in MB.component_targets(worker2, firm2).items():
        C = MB.kss_kernel(X, A)
        cert = MB.certify(C, X, A, match)
        assert cert.signal_error <= 1e-12 and not cert.passes()
        np.testing.assert_allclose(MB.expected_bias(Omega, C, match), want_bias[name], atol=1e-8)
        assert MB.eligibility(X, A, match)[0]
        fixed, obstruction = MB.repair(C, X, match)
        assert obstruction <= 1e-12 and MB.certify(fixed, X, A, match).passes()
        assert abs(MB.expected_bias(Omega, fixed, match)) < 1e-14
        direct, obstruction = MB.match_kernel(X, A, match)
        assert obstruction <= 1e-10 and MB.certify(direct, X, A, match).passes()


def test_unsupported_targets_are_reported_not_repaired():
    # A single-match worker next to two movers; then the same worker with one mover only.
    for records, sorting_ok in (([(0, 0), (1, 0), (1, 1), (2, 0), (2, 1)], True),
                                ([(0, 0), (1, 0), (1, 1)], False)):
        worker = np.array([w for w, _ in records])
        firm = np.array([j for _, j in records])
        match = np.arange(len(records))
        X, _, _ = MB.two_way_design(worker, firm)
        targets = MB.component_targets(worker, firm)
        for name, allowed in (("worker", False), ("sum", False), ("sorting", sorting_ok)):
            ok, worst, bad = MB.eligibility(X, targets[name], match)
            assert ok == allowed, (name, records)
            _, obstruction = MB.match_kernel(X, targets[name], match)
            assert (obstruction <= 1e-10) == allowed
            if allowed:
                D, _ = MB.match_kernel(X, targets[name], match)
                assert MB.certify(D, X, targets[name], match).passes()
            else:
                assert worst > 1e-6 and len(bad) >= 1


def test_eligibility_agrees_with_both_constructions_on_random_designs():
    rng = np.random.default_rng(77)
    seen = {True: 0, False: 0}
    for _ in range(60):
        W, J = 7, 4
        rows = []
        for w in range(W):
            firms = rng.choice(J, size=rng.integers(1, 4), replace=False)
            for j in firms:
                rows += [(w, j)] * int(rng.integers(1, 3))
        worker = np.array([r[0] for r in rows])
        firm = np.array([r[1] for r in rows])
        if len(np.unique(firm)) < J:
            continue
        _, match = np.unique(worker * J + firm, return_inverse=True)
        X, _, _ = MB.two_way_design(worker, firm)
        for name, A in MB.component_targets(worker, firm).items():
            ok, _, _ = MB.eligibility(X, A, match)
            D, obstruction = MB.match_kernel(X, A, match)
            assert ok == (obstruction <= 1e-9), name
            fixed, left = MB.repair(MB.kss_kernel(X, A) if _hollow_ok(X) else D, X, match)
            assert ok == (left <= 1e-9 * max(np.abs(A).max(), 1e-300) + 1e-12), name
            if ok:
                assert MB.certify(D, X, A, match).passes(1e-8)
            seen[ok] += 1
    assert seen[True] > 20 and seen[False] > 20, seen


def _hollow_ok(X):
    """Record-deletion KSS needs every record leverage below one."""
    P = X @ np.linalg.pinv(X)
    return np.diag(P).max() < 1 - 1e-9


def test_weak_direction_keeps_the_bound_but_not_coverage():
    # Two firm blocks joined by two movers: one quadratic direction dominates.
    block = [(0, 1), (1, 2), (2, 0)]
    routes = [(a, b) for a, b in block for _ in range(3)] + [(a + 3, b + 3) for a, b in block for _ in range(3)]
    routes += [(0, 3), (4, 1)]
    worker, firm, match, mover = two_period(routes, 2, 6)
    X, W, J = MB.two_way_design(worker, firm)
    rng = np.random.default_rng(21)
    Omega = block_cov(match, rng)
    mu = X @ np.r_[rng.normal(0, 0.45, W), rng.normal(0, 0.25, J)]
    press, supported = MB.press_operator(X, match)
    R = MB.with_fallback(press, supported, MB.mean_operator(match, firm))
    targets = MB.component_targets(worker, firm)
    for name in ("firm", "sorting"):
        C = MB.kss_kernel(X, targets[name])
        assert MB.certify(C, X, targets[name], match).passes()
        V = MB.true_covariance(mu, Omega, [C])[0, 0]
        assert MB.expected_bound(mu, Omega, [C], R, match)[0, 0] >= V

    # Conservative in expectation is not coverage: T = Y1 Y2 with Y ~ N(1, 1), zero centers.
    # U = 2 T^2 has E[U] = 8 >= Var(T) = 3, yet T +- 1.96 sqrt(U) covers theta = 1 only 71.7%.
    grid = np.linspace(-9.0, 11.0, 4001)
    w = np.exp(-0.5 * (grid - 1.0) ** 2)
    w /= w.sum()
    T = np.outer(grid, grid)
    covered = np.abs(T - 1.0) <= 1.959963984540054 * np.sqrt(2.0) * np.abs(T)
    assert abs(float(w @ covered @ w) - 0.7171) < 2e-3


def test_public_settings_keep_the_signal_but_not_always_hollowness():
    """Audit of actual point operators (see match_audit.py): which settings stay admissible."""
    from split_inference import match_audit as AU

    rows = {name: {label: (sig, within, bias) for label, sig, within, bias in table}
            for name, table in AU.audit(1).items()}
    for name, table in rows.items():
        # The signal identity survives every setting.
        assert all(sig <= 1e-9 for sig, _, _ in table.values()), name
        # Exact uncentered and a jointly estimated year control are match-hollow.
        for label in ("none (exact, uncentered)", "joint year control", "copies, whole-match repair"):
            assert table[label][1] <= 1e-12 and abs(table[label][2]) <= 1e-12, (name, label)
        # A fixed offset, projected leverages and frequency copies are not.
        for label in ("fixed year offset", "projections (200), RMS over seeds",
                      "copies (weight 2 on one mover record)"):
            assert table[label][1] > 1e-3, (name, label)
            assert abs(table[label][2]) < 0.05, (name, label)  # small here; not a general bound
    # Default centering leaves the two-period firm variance unchanged (the correction weight
    # is constant within a worker) and is not exactly hollow for the covariance.
    assert rows["firm"]["centering(mean)"][1] <= 1e-12
    assert 1e-8 < rows["sorting"]["centering(mean)"][1] < 1e-3


DIAGNOSTIC_PLANS = {
    # 16 records each: every outcome of skewed two-point errors can be enumerated.
    "triangle": [(0, 1), (1, 0), (1, 2), (2, 1), (2, 0), (0, 2), (0, 0), (1, 1)],
    "ring": [(0, 1), (1, 2), (2, 3), (3, 0), (0, 2), (1, 1), (3, 3), (2, 2)],
}


def diagnostic_design(kind, seed=3, rho=0.7):
    """Shuffled plan, means X beta and heteroskedastic records, correlated within stayer matches."""
    rng = np.random.default_rng(seed)
    plan = [DIAGNOSTIC_PLANS[kind][i] for i in rng.permutation(len(DIAGNOSTIC_PLANS[kind]))]
    f1, f2 = np.array([a for a, _ in plan]), np.array([b for _, b in plan])
    d = MD.two_period(f1, f2)
    alpha, psi = rng.normal(0, 0.45, len(plan)), rng.normal(0, 0.25, f1.max() + 1)
    mu = np.column_stack([alpha + psi[f1], alpha + psi[f2]]).ravel()
    var1, var2 = rng.uniform(0.02, 0.08, len(plan)), rng.uniform(0.02, 0.08, len(plan))
    cov12 = np.where(d.mover, 0.0, rho * np.sqrt(var1 * var2))
    return d, mu, (var1, var2, cov12)


def test_within_worker_coefficient_is_half_the_worker_target():
    plans = [DIAGNOSTIC_PLANS["triangle"], DIAGNOSTIC_PLANS["ring"],
             list(ROUTES) + [(f, f) for f in range(4) for _ in range(3)]]
    for plan in plans:
        d = MD.two_period([a for a, _ in plan], [b for _, b in plan])
        for name, C, A, justified in zip(MD.NAMES, d.kernels, d.targets, MD.MAX_JUSTIFIED):
            c12 = MD.within_worker(C)
            np.testing.assert_allclose(2 * c12, np.diag(A)[:len(plan)], atol=1e-13)
            if justified:  # firm variance and covariance: zero on every worker
                assert np.abs(c12).max() <= 1e-13, name
            else:  # worker variance and sum on movers: nonzero on movers, zero on stayers
                assert np.abs(c12[d.mover]).min() > 1e-3, name
                assert np.abs(c12[~d.mover]).max() <= 1e-13, name


def test_known_mean_moments_are_exact_under_skewed_two_point_errors():
    for kind in DIAGNOSTIC_PLANS:
        d, mu, om = diagnostic_design(kind)
        Omega = MD.omega_matrix(d.mover, *om)
        Y, prob = MD.two_point_support(d.mover, mu, *om)
        E = Y - mu
        np.testing.assert_allclose(prob @ E, 0.0, atol=1e-13)
        np.testing.assert_allclose((E * prob[:, None]).T @ E, Omega, atol=1e-13)
        assert abs(prob @ E[:, 0] ** 3) > 1e-4  # skewed: third moments do not enter
        mom = MD.moments(d, mu, Omega)
        stats = MD.statistics(d, MD.predictors(d), Y, mu)
        for name in MD.NAMES:
            m, s = mom[name], stats[name]
            V = m["L"].sum() + 2 * m["Q"].sum()
            assert m["Q"].sum() > 0.02 * V
            ET = prob @ s["T"]
            assert abs(ET - m["theta"]) <= 1e-10 * np.sqrt(V), name
            np.testing.assert_allclose(prob @ (s["T"] - ET) ** 2, V, rtol=1e-10)
            for part in (0, 1):
                np.testing.assert_allclose(prob @ s["Qhat"][part], m["Q"][part], atol=1e-12 * V)
                np.testing.assert_allclose(prob @ s["U"]["known"][part],
                                           m["L"][part] + 4 * m["Q"][part], atol=1e-12 * V)


def test_worker_level_max_bound_dominates_the_known_mean_bound_when_c12_vanishes():
    settings = (("triangle", 0.5, False), ("ring", 0.5, False), ("ring", 0.25, True))
    for kind, shrink, grand in settings:
        d, mu, om = diagnostic_design(kind)
        Y, prob = MD.two_point_support(d.mover, mu, *om)
        mom = MD.moments(d, mu, MD.omega_matrix(d.mover, *om))
        stats = MD.statistics(d, MD.predictors(d, shrink=shrink, grand=grand), Y, mu)
        for name, justified in zip(MD.NAMES, MD.MAX_JUSTIFIED):
            m, U = mom[name], stats[name]["U"]
            known = m["L"].sum() + 4 * m["Q"].sum()
            EU = {v: prob @ (a + b) for v, (a, b) in U.items()}
            # Any predictor free of the match, on a match-hollow kernel.
            for v in ("contrast", "fit", "shrink"):
                assert EU[v] >= known * (1 - 1e-12), (kind, name, v)
            if justified:
                for v in ("contrast_max", "fit_max", "shrink_max"):
                    assert EU[v] >= known * (1 - 1e-12), (kind, name, v)
            # Fit weight 1: the max term never exceeds the mover's two match terms.
            for v in ("contrast", "fit"):
                assert (U[v + "_max"][0] <= U[v][0] * (1 + 1e-12)).all()
            for v in ("contrast", "fit", "shrink"):
                np.testing.assert_array_equal(U[v + "_max"][1], U[v][1])
        # Firm variance: a mover's loads are l and -l, so the max version with the true contrast
        # is the known-mean bound in expectation: the inequality is tight.
        for name in ("firm_all", "firm_movers"):
            U = stats[name]["U"]
            np.testing.assert_allclose(prob @ sum(U["contrast_max"]), prob @ sum(U["known"]),
                                       rtol=1e-10)
