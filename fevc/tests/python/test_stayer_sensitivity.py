"""Dense reference of the sensitivity diagnostics for units without two predictions."""
import sys
from pathlib import Path

import numpy as np
import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))

from split_inference import panel_design as PD  # noqa: E402
from split_inference import panel_split as PS  # noqa: E402
from split_inference import stayer_sensitivity as SS  # noqa: E402

S2 = 0.04


def build(w, f):
    units = PS.collapse(w, f)
    X, targets, kernels, P = PS.design(w, f, units)
    plan = PS.build_plan(units, X, P)
    return units, X, targets, kernels, P, plan


@pytest.fixture(scope="module")
def panel():
    """Sparse enough for movers with one prediction, with stayers of two to six records."""
    w, f, rng = PD.synthetic_panel(3, 90, 22)
    units, X, targets, kernels, P, plan = build(w, f)
    alpha, psi = 0.3 * rng.standard_normal(w.max() + 1), 0.15 * rng.standard_normal(f.max() + 1)
    mu = (alpha[units.worker] + psi[units.firm]) * np.sqrt(units.mass)
    alone = units.mover & np.isin(plan.cls, ("M2n", "M3n"))
    assert alone.sum() >= 5 and len({len(g) for g in PS.stayer_groups(units)}) >= 3
    return dict(w=w, f=f, units=units, targets=targets, kernels=kernels, P=P, plan=plan, mu=mu, alone=alone)


def left_out(P, Y):
    maker = 1.0 - np.diag(P)
    return (Y - Y @ P) / maker, maker


def constant(value, lengths, R=1):
    """Averages over donors at known variances: one record has the variance `value`."""
    one = np.full(R, value)
    return SS.Lengths(one, one, {n: one / n for n in {1, *lengths}}, {n: n for n in {1, *lengths}}, {}, 99)


def test_with_the_true_variance_the_imputed_part_has_the_mean_of_the_first_term(panel):
    """Independent records with one variance: over the units with an imputed variance the expectation is
    4 sum E[(Cy)_i^2] s^2, exactly, since the part is then a quadratic form in the outcomes."""
    units, plan, mu, n = panel["units"], panel["plan"], panel["mu"], panel["units"].n
    size = {len(g) for g in PS.stayer_groups(units)}
    Y = np.vstack([mu, mu + np.eye(n), mu - np.eye(n)])
    own = panel["alone"] | ~units.mover
    for k in ("firm", "sum"):
        C = panel["kernels"][k]
        changes = PS.Changes(C, plan, units) if k == "firm" else None

        def first(value):
            # Without a pair term the value is the first term.
            return SS.imputed_variance(Y, C, plan, units, left_out(panel["P"], Y), constant(value, size, len(Y)),
                                       np.full(len(Y), -1e3), changes=changes)[0] - 1e3

        part = first(2 * S2) - first(S2)
        mean = part[0] + 0.5 * S2 * np.sum(part[1:n + 1] + part[n + 1:] - 2 * part[0])
        target = 4 * S2 * np.sum((C @ mu)[own] ** 2 + S2 * np.sum(C[own] ** 2, axis=1))
        assert target > 0 and abs(mean / target - 1) < 1e-7, k


def test_with_estimated_variances_the_mean_differs_by_what_donors_and_loads_share(panel):
    """With normal errors E[(a'y)^2 (b'y)(c'y)] = E[(a'y)^2] b'Wc + 2 (a'Wb)(a'Wc) for residuals b'y and c'y
    of mean zero. The second part has either sign; it is the gap to the first-term target."""
    units, plan, mu, n = panel["units"], panel["plan"], panel["mu"], panel["units"].n
    C, a = panel["kernels"]["sum"], np.flatnonzero(panel["alone"])
    e, rows = np.eye(n), []
    for u in np.flatnonzero(units.mover & (plan.kind == "E")):
        rows.append((e[u] - plan.P1[u], e[u] - plan.P2[u]))
    for c in np.flatnonzero(plan.cell_two & units.mover[plan.cell_a]):
        q = plan.ka[c] * e[plan.cell_a[c]] + plan.kb[c] * e[plan.cell_b[c]]
        rows.append((q - plan.PI1[c], q - plan.PI2[c]))
    B1, B2 = (np.array(x) for x in zip(*rows))
    assert np.allclose(np.sum(B1 * B2, axis=1), 1.0) and np.abs(B1 @ mu).max() < 1e-9
    square = np.sum((C[a] @ mu) ** 2 + S2 * np.sum(C[a] ** 2, axis=1))
    shared = 2 * S2**2 * np.sum((C[a] @ B1.T) * (C[a] @ B2.T)) / len(rows)
    exact = 4 * (S2 * square + shared)
    Y = mu + np.sqrt(S2) * np.random.RandomState(4).standard_normal((40000, n))
    d = SS.donors(Y, plan, units, np.zeros_like(Y))
    assert len(d.size) == len(rows)
    draws = 4 * d.product.mean(axis=1) * np.sum((Y @ C[:, a]) ** 2, axis=1)
    assert abs(draws.mean() - exact) < 4 * draws.std() / 200
    assert 0 < abs(shared / (S2 * square)) < 0.1


@pytest.mark.parametrize("design", ["independent", "ar", "shock"])
def test_donor_averages_are_unbiased_for_any_dependence_within_a_match(panel, design):
    """v(n) and m from the exact expectations of the donors' products and sums of squares."""
    units, plan, N = panel["units"], panel["plan"], len(panel["w"])
    W = np.zeros((N, N))
    for u in range(units.n):
        r = np.flatnonzero(units.rec_unit == u)
        gap = np.abs(np.subtract.outer(r, r))
        W[np.ix_(r, r)] = S2 * {"independent": gap == 0, "ar": 0.6**gap, "shock": 0.5 + 0.5 * (gap == 0)}[design]
    # E of a quadratic form at mean zero, by evaluating it on the columns of a root of W.
    Yrec = np.linalg.cholesky(W).T
    E = np.zeros((N, units.n))
    E[np.arange(N), units.rec_unit] = 1 / np.sqrt(units.mass[units.rec_unit])
    d = SS.donors(Yrec @ E, plan, units, SS.within_squares(Yrec, units))
    v = E.T @ W @ E
    for j, (a, b) in enumerate(d.units):
        want = v[a, a]
        if b >= 0:
            fa, fb = units.mass[a], units.mass[b]
            want = (fb * v[a, a] + fa * v[b, b]) / (fa + fb)
        assert np.isclose(d.product[:, j].sum(), want)
        assert np.isclose(d.record[:, j].sum(), S2)
        assert d.size[j] == (units.mass[a] if b < 0 or units.mass[a] == units.mass[b] else 0)
    assert (d.size == 0).any() and len(set(d.size)) > 3


def test_lengths_without_enough_donors_take_the_nearest_shorter_one():
    size = np.array([1] * 4 + [3] * 5 + [4] * 2 + [0] * 3)
    d = SS.Donors(np.arange(14.0)[None] + 1, size, np.full((1, 14), 0.5), np.zeros((14, 2), int))
    x = SS.by_length(d, [2, 3, 6], least=4)
    assert x.source == {1: 1, 2: 1, 3: 3, 6: 3} and x.count[4] == 2
    assert x.mean[2][0] == 2.5 and x.mean[6][0] == x.mean[3][0] == 7 / 3
    x = SS.by_length(d, [2, 3], least=5)
    assert x.source == {1: 0, 2: 0, 3: 3} and x.mean[1][0] == x.mean[2][0] == 0.5
    assert SS.by_length(d, [2], least=15) is None


def test_values_that_cannot_be_formed_are_withheld(panel):
    units, plan, mu = panel["units"], panel["plan"], panel["mu"][None]
    C, L = panel["kernels"]["sum"], left_out(panel["P"], panel["mu"][None])
    size = {len(g) for g in PS.stayer_groups(units)}
    run = lambda lengths, pair, **x: [float(v[0]) for v in SS.imputed_variance(mu, C, plan, units, L, lengths, pair, **x)]
    good = constant(S2, size)
    first = run(good, np.zeros(1))
    assert first[0] > 0 and first[1:] == [SS.GIVEN, 0]
    # Not positive: the first term, unless that is not positive either.
    assert run(good, np.array([2 * first[0]])) == [first[0], SS.GIVEN, 1]
    assert run(None, np.zeros(1))[1] == SS.FEW_DONORS
    assert run(constant(-S2, size), np.zeros(1))[1] == SS.NOT_POSITIVE
    # One of the averages alone: that of the movers' units, of a stayer's length, of one record.
    for unit, length, one in ((-1, 1, 1), (1, -1, 1), (1, 1, -1)):
        mean = {n: v * (one if n == 1 else length) for n, v in good.mean.items()}
        assert run(SS.Lengths(unit * good.unit, good.record, mean, good.source, {}, 99), np.zeros(1))[1] == SS.NOT_POSITIVE
    value, status, replaced = run(good, np.zeros(1), flagged=np.ones(units.n, bool), bound=np.zeros((1, units.n)), beside=1)
    assert np.isnan(value) and status == SS.NO_FIRST_TERM and replaced == 0
    k, q, n = np.full(2, 0.01), np.zeros((1, 2)), np.array([2, 2])
    point = lambda x: SS.point_estimates(1.0, k, q, n, q, x)
    away = SS.Lengths(good.unit, good.record, {1: good.record, 2: good.record}, {1: 1, 2: 1}, {}, 99)
    estimate, low, high, status = point(away)["length"]
    assert np.isnan(estimate[0]) and status[0] == SS.RANGE_ONLY
    assert np.allclose([low[0], high[0]], [1 - 0.02 * S2, 1 - 0.01 * S2])
    assert point(constant(-S2, [2]))["length"][3][0] == point(constant(-S2, [2]))["record"][3][0] == SS.NOT_POSITIVE
    assert point(None)["record"][3][0] == SS.FEW_DONORS
    assert SS.point_estimates(1.0, k[:0], q[:, :0], n[:0], q[:, :0], good)["length"][3][0] == SS.NO_STAYERS


def covariances(groups, N, rng, diagonal):
    """A covariance matrix for every stayer with the variance `diagonal` for each record."""
    out = np.zeros((N, N))
    for g in groups:
        A = rng.standard_normal((len(g), len(g))) + 0.8
        A = A @ A.T
        out[np.ix_(g, g)] = diagonal * A / np.sqrt(np.outer(np.diag(A), np.diag(A)))
    return out


@pytest.mark.parametrize("nuisance", [None, "joint", "fixedoffset"])
def test_the_corrections_are_the_bias_of_the_stayers_under_any_covariance(panel, nuisance):
    """tr(C_gg W) by brute force against m k - E q, and with v the true variance of the mean against the
    version "length"; for the kernels without controls and with year dummies."""
    w, f, units = panel["w"], panel["f"], panel["units"]
    N, rng = len(w), np.random.RandomState(8)
    groups = [np.array([np.flatnonzero(units.rec_unit == u)[0] for u in g]) for g in PS.stayer_groups(units)]
    size = np.array([len(g) for g in groups])
    if nuisance:
        w1, f1, year, _ = PD.synthetic_panel_years(3, 90, 22)
        assert (w1 == w).all() and (f1 == f).all()
        Z = np.column_stack([year == t for t in range(1, 6)]).astype(float)
        kernels = PS.record_design(w, f, units, Z, panel["targets"], nuisance).kernels
    else:
        E = np.zeros((N, units.n))
        E[np.arange(N), units.rec_unit] = 1 / np.sqrt(units.mass[units.rec_unit])
        kernels = {k: E @ panel["kernels"][k] @ E.T for k in PS.COMPONENTS}
    W = covariances(groups, N, rng, S2)
    root = np.linalg.cholesky(W + 1e-12 * np.eye(N)).T
    weight = size / N * (1 - size / N)
    for k in PS.COMPONENTS:
        C = kernels[k]
        bias = np.array([np.sum(C[np.ix_(g, g)] * W[np.ix_(g, g)]) for g in groups])
        one, q = SS.stayer_forms(root, C, groups)
        q = q.sum(axis=0)                            # its expectation
        assert np.allclose(one, weight if k in ("worker", "sum") else 0.0, atol=1e-12)
        assert np.allclose(S2 * one - q, bias, atol=1e-11)
        if k not in ("worker", "sum"):
            assert np.abs(bias).max() < (1e-12 if nuisance is None else 1e-4)
            continue
        assert np.abs(bias).max() > 1e-6
        if nuisance is None:
            s2 = np.array([np.sum(np.var(root[:, g], axis=1, ddof=1)) for g in groups])
            assert np.allclose(q, weight * s2)
        # The estimates themselves, stayer by stayer, at the true variance of the match mean.
        for j, g in enumerate(groups):
            v = W[np.ix_(g, g)].mean()
            spread = np.sum((root[:, g] - root[:, g].mean(axis=1, keepdims=True)) ** 2)
            lengths = SS.Lengths(None, np.array([S2]), {len(g): np.array([v])}, {len(g): len(g)}, {}, 99)
            got = SS.point_estimates(bias[j], one[[j]], q[[j]][None], size[[j]], np.array([[spread]]), lengths)
            assert abs(got["record"][0][0]) < 1e-11 and abs(got["length"][0][0]) < 1e-11


def test_the_review_design_where_record_variances_transport_and_shorter_matches_do_not():
    """Thirty movers with one record at each of two firms, a stayer of two and one of three records whose
    records have the movers' variance on average and are correlated. Biases of the worker variance."""
    w = np.repeat(np.arange(32), [2] * 31 + [3])
    f = np.r_[np.tile([0, 1], 30), 0, 0, 1, 1, 1]
    units, _, _, kernels, _, plan = build(w, f)
    W = np.eye(65)
    W[60:62, 60:62] = [[1, 0.8], [0.8, 1]]
    W[62:, 62:] = [[1.2, 0.25, 0.3], [0.25, 0.6, -0.1], [0.3, -0.1, 1.2]]
    groups = [np.array([60, 61]), np.array([62, 63, 64])]
    C, root = kernels["worker"], np.linalg.cholesky(W).T
    d = SS.donors(root, plan, units, np.zeros_like(root))
    d = SS.Donors(*(x.sum(axis=0, keepdims=True) if x.ndim == 2 and len(x) == 65 else x
                    for x in (d.product, d.size, d.record)), d.units)
    lengths = SS.by_length(d, [2, 3])
    assert lengths.source == {1: 1, 2: 1, 3: 1} and np.isclose(lengths.record[0], 1)
    k, q = SS.stayer_forms(root, C, groups)
    spread = np.array([[np.sum((root[:, g] - root[:, g].mean(axis=1, keepdims=True)) ** 2) for g in groups]])
    reported = np.trace(C @ W)
    got = SS.point_estimates(reported, k, q.sum(axis=0)[None], np.array([2, 3]), spread, lengths)
    assert abs(reported - 0.03046) < 5e-6
    assert abs(got["length"][1][0] + 0.02793) < 5e-6 and got["length"][3][0] == SS.RANGE_ONLY
    # The two ends of the version without donors of its own length, and the truth between them.
    assert got["length"][2][0] > 0.01 and abs(got["record"][0][0]) < 1e-12


def test_the_review_design_with_comparable_donors_and_half_the_true_variance():
    """32 movers with two records at each of two firms and 192 stayers with two records; both records of
    every match have the same skewed error. Match-mean variances transport exactly, and the imputed
    variance of the sum has about 0.52 of the true variance: the squares of a stayer's outcomes also
    bring the third and fourth moments of its errors."""
    movers, stayers = 32, 192
    w = np.repeat(np.arange(movers + stayers), np.r_[np.full(movers, 4), np.full(stayers, 2)])
    f = np.r_[np.tile([0, 0, 1, 1], movers), np.arange(2 * stayers) // 2 % 2]
    units, _, _, kernels, P, plan = build(w, f)
    match = np.unique(w * 2 + f, return_inverse=True)[1]
    C, E = kernels["sum"], np.zeros((len(w), units.n))
    E[np.arange(len(w)), units.rec_unit] = 1 / np.sqrt(units.mass[units.rec_unit])
    L = np.eye(match.max() + 1)[match]
    K = L.T @ E @ C @ E.T @ L
    # Errors with variance one, third moment 4 and fourth moment 27 about a mean of zero.
    true = 2 * np.sum(K**2) + 24 * np.sum(np.diag(K) ** 2)
    assert abs(true - 0.0776561) < 1e-6
    draws = 400
    u = 2 * np.random.default_rng(59).gamma(0.25, size=(draws, L.shape[1])) - 0.5
    Yrec = u @ L.T
    Y = Yrec @ E
    out = PS.estimate(Y, C, plan, np.zeros(units.n), units.mass, left_out=left_out(P, Y), blocks=np.zeros_like(Y))
    lengths = SS.by_length(SS.donors(Y, plan, units, SS.within_squares(Yrec, units)), [2])
    assert lengths.source == {1: 0, 2: 2} and lengths.donors == movers
    value, status, _ = SS.imputed_variance(Y, C, plan, units, left_out(P, Y), lengths, out["pair"], beside=1)
    ratio = np.nan_to_num(value) / true
    assert (status == SS.GIVEN).mean() > 0.95
    assert abs(ratio.mean() - 0.52) < 3 * ratio.std() / np.sqrt(draws) + 0.02 and ratio.mean() < 0.7
