"""Dense reference of the test of many linear restrictions (restriction_panel)."""
import sys
from itertools import product
from pathlib import Path

import numpy as np
import pytest
from scipy.stats import chi2, norm

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))

from split_inference import make_restriction_fixtures as MF  # noqa: E402
from split_inference import match_bounds as MB  # noqa: E402
from split_inference import panel_split as PS  # noqa: E402
from split_inference import restriction_panel as RP  # noqa: E402

NAMES = list(MF.PANELS)


@pytest.fixture(scope="module", params=NAMES)
def panel(request):
    d, rng = MF.design(request.param)
    res = RP.restriction(d)
    nets = [RP.network_of(res, restricted) for restricted in (False, True)]
    mu = MF.null_mean(d, rng)
    Y = mu + 0.2 * rng.standard_normal((6, d.units.n))
    return dict(name=request.param, d=d, res=res, nets=nets, mu=mu, Y=Y, rng=rng)


def test_projection_identities(panel):
    d, res = panel["d"], panel["res"]
    X, Q = d.matrix(), res.Q
    schur, rank = RP.schur_projection(X, RP.partition_matrix(d))
    assert rank == res.rank == np.linalg.matrix_rank(X) - np.linalg.matrix_rank(d.matrix(restricted=True))
    assert np.abs(schur - Q).max() < 1e-11
    assert np.abs(Q @ Q - Q).max() < 1e-11
    assert abs(np.trace(Q) - rank) < 1e-9
    assert np.diag(Q).min() > -1e-12 and (np.diag(res.PU) - np.diag(Q)).min() > -1e-12
    if panel["name"].startswith("groups"):
        shared = [len(set(d.level_group[d.level_firm == f])) == 2 for f in np.unique(d.level_firm)]
        assert rank == sum(shared) - 1


def test_two_forms_of_the_statistic(panel):
    res, Y = panel["res"], panel["Y"]
    quadratic = np.einsum("ri,ij,rj->r", Y, res.K, Y)
    np.testing.assert_allclose(RP.statistic(Y, res)["theta"], quadratic, rtol=1e-9, atol=1e-13)
    assert np.abs(np.diag(res.K)).max() == 0.0
    # The loads from solves of the two models.
    M = np.eye(len(res.K)) - res.PU
    for y in Y[:2]:
        loads = (res.Q @ y) / res.rank - (res.ratio * (M @ y) + M @ (res.ratio * y)) / 2
        np.testing.assert_allclose(res.K @ y, loads, atol=1e-13)
        fit = res.PR @ y
        np.testing.assert_allclose(res.K @ fit, -M @ (res.ratio * fit) / 2, atol=1e-13)


def test_unit_kernel_is_the_whole_match_record_kernel(panel):
    d, res = panel["d"], panel["res"]
    u = d.units
    X = d.matrix()[u.rec_unit] / np.sqrt(u.mass[u.rec_unit])[:, None]
    R = RP.partition_matrix(d)
    sinv = RP.pinv_sym(X.T @ X)
    A = R.T @ RP.pinv_sym(R @ sinv @ R.T) @ R / res.rank
    record, obstruction = MB.match_kernel(X, A, u.rec_unit)
    assert obstruction < 1e-9
    E = np.zeros((len(u.rec_unit), u.n))
    E[np.arange(len(E)), u.rec_unit] = 1.0 / np.sqrt(u.mass[u.rec_unit])
    assert np.abs(record - E @ res.K @ E.T).max() < 1e-10 * np.abs(res.K).max()


def test_two_match_workers_enter_through_their_contrast(panel):
    res, plan = panel["res"], panel["nets"][0].plan
    a, b = plan.cell_a, plan.cell_b
    size = np.abs(res.K).max()
    assert np.abs(res.K[a, b]).max() < 1e-11 * size
    assert np.abs(res.K[a] / plan.ka[:, None] - res.K[b] / plan.kb[:, None]).max() < 1e-10 * size
    for net in panel["nets"]:
        np.testing.assert_allclose(net.edges @ net.edges.T, np.eye(len(net.edges)), atol=1e-14)


def test_estimate_a_equals_panel_split(panel):
    res, net, Y, u = panel["res"], panel["nets"][0], panel["Y"], panel["d"].units
    ours = RP.kss_variance(Y, res, net, pair_products=False)
    theirs = PS.estimate(Y, res.K, net.plan, np.zeros(u.n), u.mass, changes=PS.Changes(res.K, net.plan, u),
                         left_out=(Y @ net.left_out.T, 1.0 - np.diag(res.PU)))
    size = ours["first_contrast"] + ours["first_split"] + ours["first_single"]
    for mine, other in (("first_contrast", "first_D"), ("first_split", "first_E"), ("first_single", "first_N"),
                        ("pair", "pair"), ("variance", "estimate"), ("bound", "conservative")):
        assert np.abs((ours[mine] - theirs[other]) / size).max() < 1e-10, mine


def test_terms_add_up(panel):
    res, (free, tied), Y = panel["res"], panel["nets"], panel["Y"]
    for made in (False, True):
        t = RP.kss_variance(Y, res, free, pair_products=made)
        np.testing.assert_allclose(t["pair"], 2 * (t["separable"] + t["dependence"] + t["correction"]), rtol=1e-12)
        np.testing.assert_allclose(t["variance"], t["first_contrast"] + t["first_split"] + t["first_single"] - t["pair"], atol=1e-14)
    t = RP.null_variance(Y, res, tied)
    np.testing.assert_allclose(t["variance"], t["linear_contrast"] + t["linear_split"] + t["linear_single"]
                               + 2 * (t["separable"] + t["correction"]), rtol=1e-12)


def test_restricted_predictions_hold_under_the_null_only(panel):
    d, (free, tied), mu = panel["d"], panel["nets"], panel["mu"]
    z = tied.edges @ mu
    assert np.abs(tied.P1 @ z - z).max() < 1e-10
    assert np.abs((tied.P2 @ z - z)[tied.two]).max() < 1e-10
    away = d.matrix() @ panel["rng"].standard_normal(d.workers + d.levels)
    z = free.edges @ away
    assert np.abs(free.P1 @ z - z).max() < 1e-9
    assert np.abs(tied.P1 @ (tied.edges @ away) - tied.edges @ away).max() > 0.1


def test_stayers_have_zero_rows():
    d, _ = MF.design("groups_six_years", stayers=True)
    res = RP.restriction(d)
    still = ~d.units.mover
    assert still.sum() > 50
    assert max(np.abs(res.Q[still]).max(), np.abs(res.K[still]).max()) < 1e-12
    without = RP.restriction(MF.design("groups_six_years")[0])
    assert res.rank == without.rank
    np.testing.assert_allclose(res.K[np.ix_(~still, ~still)], without.K, atol=1e-12)


def test_general_restrictions(panel):
    d, rng = panel["d"], np.random.RandomState(3)
    part = RP._parts(d.units)
    rows = []
    for i in range(4):
        levels = rng.choice(np.flatnonzero(part == rng.choice(part)), 3, replace=False)
        weight = rng.standard_normal(3)
        rows.append(dict(zip(levels, weight - weight.mean())))
    triplets = [(i, level, w) for i, row in enumerate(rows) for level, w in row.items()]
    R = RP.sparse_restriction(d, triplets)
    Q, rank = RP.schur_projection(d.matrix(), R)
    redundant = np.vstack([1e4 * R[::-1], R[0] - 3 * R[1]])
    again, same = RP.schur_projection(d.matrix(), redundant)
    assert rank == same == np.linalg.matrix_rank(R)
    assert np.abs(Q - again).max() < 1e-9
    res = RP.restriction(d, R)
    Y = panel["Y"]
    np.testing.assert_allclose(RP.statistic(Y, res)["theta"], np.einsum("ri,ij,rj->r", Y, res.K, Y), atol=1e-12)
    assert np.isfinite(RP.kss_variance(Y, res, panel["nets"][0])["variance"]).all()
    with pytest.raises(ValueError, match="no network"):
        RP.network_of(res, True)


def test_three_groups():
    # Firms 0-1 shared by groups 0 and 1, 2-3 by 1 and 2, 4-5 by 0 and 2: only the gaps' sum is tied
    # beyond the three differences between shared firms.
    worker, firm, group = [], [], []
    for g, own in enumerate(((0, 1, 4, 5), (0, 1, 2, 3), (2, 3, 4, 5))):
        for a, b in [(x, y) for i, x in enumerate(own) for y in own[i + 1:]]:
            w = max(worker, default=-1) + 1
            worker, firm, group = worker + [w, w], firm + [a, b], group + [g, g]
    d = RP.equal_groups(worker, firm, group)
    res = RP.restriction(d)
    Q, rank = RP.schur_projection(d.matrix(), RP.partition_matrix(d))
    assert rank == res.rank == 4
    assert np.abs(Q - res.Q).max() < 1e-12


def test_refusals():
    worker, firm = np.repeat(np.arange(6), 2), np.array([0, 1, 0, 1, 1, 2, 1, 2, 0, 2, 0, 2])
    group = np.repeat([0, 1, 0, 1, 0, 1], 2)
    with pytest.raises(ValueError, match="constant within worker"):
        RP.equal_groups(worker, firm, np.arange(12) % 2)
    with pytest.raises(ValueError, match="one value"):
        RP.equal_groups(worker, firm, np.zeros(12, int))
    with pytest.raises(ValueError, match="constant within firm"):
        RP.equal_within(worker, firm, np.arange(12))
    with pytest.raises(ValueError, match="restricts nothing"):
        RP.equal_within(worker, firm, firm)
    with pytest.raises(ValueError, match="group 1 has no movers"):
        RP.equal_groups(worker, firm, np.repeat([0, 0, 0, 1, 0, 0], 2))
    # The two groups share one firm only.
    with pytest.raises(ValueError, match="restricts nothing"):
        RP.equal_groups(worker, np.where(group == 1, np.where(firm == 0, 0, firm + 2), firm), group)
    d = RP.equal_groups(worker, firm, group)
    one, other = np.flatnonzero(d.level_firm == 0)
    with pytest.raises(ValueError, match="not estimable"):
        RP.sparse_restriction(d, [(0, one, 1.0), (0, other, -1.0)])
    with pytest.raises(ValueError, match="calibration"):
        RP.p_value(1.0, 1.0, 5, "t")


def test_p_values():
    assert np.isclose(RP.p_value(0.4, 0.04, 30), norm.sf(2.0))
    assert np.isclose(RP.p_value(0.4, 0.04, 30, "chi2"), chi2.sf(30 + 2 * np.sqrt(60), 30))
    assert RP.p_value(-9.0, 1.0, 4, "chi2") == 1.0
    assert np.isnan(RP.p_value([0.4, 0.4], [0.0, -1.0], 30)).all()


def test_projected_ratios(panel):
    res, rng = panel["res"], np.random.RandomState(5)
    n, sets, p = len(res.K), 40, 100
    errors, ranks = [], []
    for _ in range(sets):
        ratio, rank = RP.projected_ratios(res, rng.choice([-1.0, 1.0], (n, p)))
        # Offset of the statistic under H0 with equal variances, in units of 1 / rank.
        errors.append(np.sum(ratio * (1.0 - np.diag(res.PU))) - 1.0)
        ranks.append(rank)
    assert abs(np.mean(ranks) / res.rank - 1.0) < 4 * np.sqrt(2.0 / (sets * p * res.rank))
    # Without the scaling to the rank the offset would have a standard deviation of sqrt(2 r / p) / r.
    assert np.sqrt(np.mean(np.square(errors))) < 0.6 * np.sqrt(2.0 / (p * res.rank))


def tiny(copies):
    """Two groups on three firms: `copies` two-match workers per pair of firms and group."""
    worker, firm, group = [], [], []
    for g, (a, b), _ in product((0, 1), ((0, 1), (1, 2), (0, 2)), range(copies)):
        w = max(worker, default=-1) + 1
        records = 1 + w % 2
        worker += [w] * (records + 1)
        firm += [a] * records + [b]
        group += [g] * (records + 1)
    return RP.equal_groups(worker, firm, group)


@pytest.mark.parametrize("copies, skewed", [(1, False), (1, True), (2, False), (2, True)])
def test_exact_expectations(copies, skewed):
    """All outcomes of two-point errors. With one worker per pair every match has one prediction in
    its own group and two in the restricted network; with two workers it has two in both."""
    d = tiny(copies)
    res = RP.restriction(d)
    free, tied = (RP.network_of(res, restricted) for restricted in (False, True))
    assert free.two.all() == (copies == 2) and tied.two.all()
    n, m, rng = d.units.n, len(free.edges), np.random.RandomState(copies)
    mu = MF.null_mean(d, rng)
    share = 0.2 if skewed else 0.5
    points = np.array([np.sqrt((1 - share) / share), -np.sqrt(share / (1 - share))])
    # Everything depends on a two-match worker through the contrast, so the errors are drawn there:
    # unit errors in proportion to the contrast, for which the moments of the contrast are given.
    draws = np.array(list(product((0, 1), repeat=m)))
    weight = np.prod(np.where(draws == 0, share, 1 - share), axis=1)
    sd = 0.2 * np.exp(0.3 * rng.standard_normal(m))
    Y = mu + (points[draws] * sd) @ free.edges
    mean = lambda x: float(weight @ x)
    theta = RP.statistic(Y, res)["theta"]

    E = free.edges
    third, fourth = weight @ points[draws[:, 0]] ** 3, weight @ points[draws[:, 0]] ** 4
    # Unit moments that give the contrasts these moments, with all of the error on the first unit.
    first = np.argmax(E, axis=1)
    size = E[np.arange(m), first]
    v, m3, m4 = np.zeros(n), np.zeros(n), np.zeros(n)
    v[first], m3[first], m4[first] = sd**2 / size**2, third * sd**3 / size**3, fourth * sd**4 / size**4
    exact = {k: RP.expected_variance(res, tied if k == "D" else free, mu, v, m3, m4, k) for k in "ABD"}
    true = exact["A"]["true"]
    assert abs(mean(theta)) < 1e-12 * np.sqrt(true) + 1e-15
    assert abs(mean(theta**2) / true - 1.0) < 1e-10

    estimates = {"A": RP.kss_variance(Y, res, free, pair_products=False, own_contrast=False)["variance"],
                 "B": RP.kss_variance(Y, res, free, own_contrast=False)["variance"],
                 "D": RP.null_variance(Y, res, tied, own_contrast=False)["variance"]}
    for k, estimate in estimates.items():
        e = exact[k]
        assert abs(mean(estimate) - e["variance"]) < 1e-9 * true, k
        assert abs(e["variance"] - e["true"] - e["first"] - e["dropped"] - e["centred"]) < 1e-9 * true
        assert e["dropped"] >= 0 and e["centred"] >= 0
    assert exact["B"]["dropped"] <= exact["A"]["dropped"] + 1e-15
    if copies == 2:
        # With two predictions everywhere the first term of A and B adds nothing.
        assert max(abs(exact[k]["first"]) for k in "AB") < 1e-10 * true


def test_committed_fixtures(panel):
    path = MF.OUT / f"{panel['name']}.txt"
    if not path.exists():
        pytest.skip("fixtures not installed")
    new, *_ = MF.fixture(panel["name"])
    old = path.read_text().splitlines()
    assert len(new) == len(old)
    for a, b in zip(new, old):
        x, y = (np.array(line.split(), dtype=float) for line in (a, b))
        np.testing.assert_allclose(x, y, rtol=1e-8, atol=1e-9 * max(1e-3, np.abs(y).max(initial=0.0)))
