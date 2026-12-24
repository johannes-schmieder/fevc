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
from split_inference import panel_design as PD  # noqa: E402
from split_inference import panel_split as PS  # noqa: E402
from split_inference import restriction_null_dev as DEV  # noqa: E402
from split_inference import restriction_panel as RP  # noqa: E402

NAMES = [name for name in MF.PANELS if name not in (MF.CONTROLS, MF.BY_GROUP)]


@pytest.fixture(scope="module", params=NAMES)
def panel(request):
    d, rng = MF.design(request.param)
    res = RP.restriction(d)
    nets = [RP.network_of(res), DEV.restricted_network(res)]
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
    ours = RP.kss_variance(Y, res, net, pair_products=False, own_match="leave_out")
    theirs = PS.estimate(Y, res.K, net.plan, np.zeros(u.n), u.mass, changes=PS.Changes(res.K, net.plan, u),
                         left_out=(Y @ net.left_out.T, 1.0 - np.diag(res.PU)))
    size = ours["first_contrast"] + ours["first_split"] + ours["first_single"]
    assert not ours["first_stayer"].any()
    for mine, other in (("first_contrast", "first_D"), ("first_split", "first_E"), ("first_single", "first_N"),
                        ("pair", "pair"), ("estimate", "estimate"), ("bound", "conservative")):
        assert np.abs((ours[mine] - theirs[other]) / size).max() < 1e-10, mine


def test_terms_add_up(panel):
    for made in (False, True):
        t = RP.kss_variance(panel["Y"], panel["res"], panel["nets"][0], pair_products=made)
        np.testing.assert_allclose(t["pair"], 2 * (t["separable"] + t["dependence"] + t["correction"]), rtol=1e-12)
        first = t["first_contrast"] + t["first_split"] + t["first_single"] + t["first_stayer"]
        np.testing.assert_allclose(t["estimate"], first - t["pair"], atol=1e-14)


def test_estimates_that_are_not_positive_are_replaced(panel):
    res, net, d = panel["res"], panel["nets"][0], panel["d"]
    Y = panel["mu"] + np.random.RandomState(2).standard_normal((800, d.units.n)) ** 3
    t = RP.kss_variance(Y, res, net)
    first = t["first_contrast"] + t["first_split"] + t["first_single"]
    low = t["estimate"] <= 0
    assert (t["variance"] > 0).all() and np.array_equal(low, t["replaced"] > 0) and low.any()
    for value, flag in ((t["estimate"], 0), (first, 1), (t["bound"], 2)):
        np.testing.assert_array_equal(t["variance"][t["replaced"] == flag], value[t["replaced"] == flag])
    assert (first[t["replaced"] == 2] <= 0).all()


def test_the_average_over_choices_of_the_predictions(panel):
    """One choice, or equal ones, are kss_variance; the terms of several are means, and the variance is the mean
    of what each choice reports, its replacement of an estimate that is not positive included. Averaged
    before the replacement, a mean of positive and negative estimates can be far smaller."""
    res, net, d = panel["res"], panel["nets"][0], panel["d"]
    Y = panel["mu"] + np.random.RandomState(2).standard_normal((800, d.units.n)) ** 3
    nets = RP.choice_networks(res, 3, seed=5)
    assert np.array_equal(nets[0].P1, net.P1)
    assert not np.array_equal(nets[1].P1, net.P1) and not np.array_equal(nets[1].P1, nets[2].P1)
    one = RP.kss_variance(Y, res, net)
    for outs in ([one], [one, one]):
        for once in (False, True):
            same = RP.average_variance(outs, once)
            assert all(np.array_equal(same[k], one[k]) for k in one)
            assert np.array_equal(same["replaced_sets"], len(outs) * (one["replaced"] > 0))
    outs = [RP.kss_variance(Y, res, x) for x in nets]
    mean, once = RP.average_variance(outs), RP.average_variance(outs, once=True)
    np.testing.assert_allclose(mean["estimate"], np.mean([x["estimate"] for x in outs], axis=0))
    first = mean["first_contrast"] + mean["first_split"] + mean["first_single"]
    np.testing.assert_allclose(mean["estimate"], first - mean["pair"], atol=1e-12)
    np.testing.assert_allclose(mean["variance"], np.mean([x["variance"] for x in outs], axis=0))
    low = np.array([x["estimate"] <= 0 for x in outs])
    assert np.array_equal(mean["replaced_sets"], low.sum(axis=0)) and np.array_equal(mean["replaced"] > 0, low.any(axis=0))
    # Draws in which some of the choices are replaced and the mean of the estimates is positive.
    mixed = low.any(axis=0) & (once["estimate"] > 0)
    assert mixed.sum() > 5 and (mean["variance"][mixed] > once["variance"][mixed]).all()
    # Averaged first, the replacement takes the mean of the first terms.
    low = once["estimate"] <= 0
    assert low.any() and (once["variance"] > 0).all()
    np.testing.assert_allclose(once["variance"][low & (first > 0)], first[low & (first > 0)])


@pytest.mark.parametrize("skewed", [False, True], ids=["even", "skewed"])
def test_the_average_over_choices_is_large_enough(skewed):
    """All outcomes of the two-point errors of test_exact_expectations: the mean of the reported variance is the
    mean over the choices of what each reports alone, and not below the variance of the statistic. Averaged
    before the replacement it is smaller."""
    d = tiny(2)
    res = RP.restriction(d)
    nets = RP.choice_networks(res, 4, seed=3)
    n, m, rng = d.units.n, len(nets[0].edges), np.random.RandomState(1)
    share = 0.2 if skewed else 0.5
    points = np.array([np.sqrt((1 - share) / share), -np.sqrt(share / (1 - share))])
    draws = np.array(list(product((0, 1), repeat=m)))
    weight = np.prod(np.where(draws == 0, share, 1 - share), axis=1)
    sd = 0.2 * np.exp(0.3 * rng.standard_normal(m))
    Y = MF.null_mean(d, rng) + (points[draws] * sd) @ nets[0].edges
    true = weight @ RP.statistic(Y, res)["theta"] ** 2
    outs = [RP.kss_variance(Y, res, net) for net in nets]
    each = [weight @ out["estimate"] / true for out in outs]
    mean = RP.average_variance(outs)
    assert n > m and np.isclose(weight @ mean["estimate"] / true, np.mean(each)) and min(each) >= 1.0 - 1e-10
    alone = [weight @ out["variance"] / true for out in outs]
    assert np.isclose(weight @ mean["variance"] / true, np.mean(alone), rtol=1e-12) and min(alone) >= 1.0
    once = weight @ RP.average_variance(outs, once=True)["variance"] / true
    assert 1.0 <= once < np.mean(alone)


def test_the_design_ratio_is_that_of_the_average():
    """The ratio of one choice does not serve for the average: it differs between the choices."""
    _, _, _, res = MF.concentrated(firms=3)
    nets = RP.choice_networks(res, 3, seed=1)
    each = [RP.design_ratio(res, net) for net in nets]
    assert np.isclose(RP.design_ratio(res, [nets[0], nets[0]]), each[0]) and max(each) - min(each) > 0.05
    Y = np.random.RandomState(4).standard_normal((60000, len(res.PU)))
    known = RP.dataclasses.replace(res, controls=RP.dataclasses.replace(
        res.controls, coefficient=np.zeros_like(res.controls.coefficient)))
    mean = [np.mean([RP.kss_variance(Y, r, net, own_contrast=False)["estimate"].mean() for net in nets])
            for r in (res, known)]
    assert abs(mean[0] / mean[1] - RP.design_ratio(res, nets)) < 0.02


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
        DEV.restricted_network(res)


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


def test_p_values():
    assert np.isclose(RP.p_value(0.4, 0.04), norm.sf(2.0))
    assert np.isnan(RP.p_value([0.4, 0.4], [0.0, -1.0])).all()
    assert np.isclose(DEV.chi2_p_value(0.4, 0.04, 30), chi2.sf(30 + 2 * np.sqrt(60), 30))
    assert DEV.chi2_p_value(-9.0, 1.0, 4) == 1.0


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


def four_firms():
    """A cycle of four two-match workers with one class of two firms: outside it the restricted
    network is a triangle, in which a match has one prediction."""
    firm = np.array([0, 1, 1, 2, 2, 3, 3, 0])
    return RP.equal_within(np.repeat(np.arange(4), 2), firm, np.array([0, 0, 1, 2])[firm])


@pytest.mark.parametrize("build, skewed", [(lambda: tiny(1), False), (lambda: tiny(1), True), (lambda: tiny(2), False),
                                           (lambda: tiny(2), True), (four_firms, True)],
                         ids=["one", "one-skewed", "two", "two-skewed", "triangle-skewed"])
def test_exact_expectations(build, skewed):
    """All outcomes of two-point errors. With one worker per pair every match has one prediction in
    its own group and two in the restricted network; with two workers it has two in both."""
    d = build()
    res = RP.restriction(d)
    free, tied = RP.network_of(res), DEV.restricted_network(res)
    if d.levels == 6:
        assert free.two.all() == (len(free.edges) == 12) and tied.two.all()
    else:
        assert not free.two.any() and tied.two.sum() == 1
    n, m, rng = d.units.n, len(free.edges), np.random.RandomState(len(free.edges) // 6)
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
    hollow = DEV.HollowLoad(res, tied)
    exact = {k: RP.expected_variance(res, free, mu, v, m3, m4, pair_products=k == "B") for k in "AB"}
    exact["null"] = hollow.expected(mu, v, m3, m4)
    true = exact["A"]["true"]
    assert abs(exact["null"]["true"] - true) < 1e-10 * true
    assert abs(mean(theta)) < 1e-12 * np.sqrt(true) + 1e-15
    assert abs(mean(theta**2) / true - 1.0) < 1e-10

    estimates = {k: RP.kss_variance(Y, res, free, pair_products=k == "B", own_contrast=False)["estimate"] for k in "AB"}
    estimates["null"] = hollow.variance(Y, own_contrast=False)
    for k, estimate in estimates.items():
        e = exact[k]
        assert abs(mean(estimate) - e["variance"]) < 1e-9 * true, k
        assert abs(e["variance"] - e["true"] - e["first"] - e["dropped"] - e["centred"]) < 1e-9 * true
        assert e["dropped"] >= 0 and e["centred"] >= 0
    assert exact["B"]["dropped"] <= exact["A"]["dropped"] + 1e-15
    # An edge with two predictions adds nothing to the first term, for any skewness.
    if free.two.all():
        assert max(abs(exact[k]["first"]) for k in "AB") < 1e-10 * true
    if tied.two.all():
        assert exact["null"]["first"] == 0.0
    else:
        assert exact["null"]["first"] > 0.0


@pytest.mark.parametrize("null", [True, False], ids=["null", "alternative"])
def test_squares_of_a_match_with_one_prediction_are_enough_on_average(null):
    """Two workers at three firms and one at the first two of them, with matches of one to three records:
    the matches at the third firm have one prediction. All outcomes of rare one-sided shocks to the eight
    matches. The mean of every square is the match's part of the variance and what the centre leaves, for
    worker effects of any size."""
    match = np.repeat(np.arange(8), [1, 3, 2, 2, 1, 3, 1, 2])
    worker, firm = np.array([0, 0, 0, 1, 1, 1, 2, 2])[match], np.array([0, 1, 2, 0, 1, 2, 0, 1])[match]
    d = RP.equal_within(worker, firm, 0 * firm)
    res, u = RP.restriction(d), d.units
    net = RP.network_of(res)
    single = np.flatnonzero(~net.two)
    unit = np.argmax(net.edges[single], axis=1)
    assert u.n == 8 and (single >= net.contrasts).all() and len(single) == 2
    share, sd = 0.02, 0.3 * np.linspace(0.8, 1.2, 8)
    draws = np.array(list(product((0, 1), repeat=8)))
    weight = np.prod(np.where(draws == 1, share, 1 - share), axis=1)
    errors = np.where(draws == 1, np.sqrt((1 - share) / share), -np.sqrt(share / (1 - share))) * sd
    level = np.array([0.0, 0.0, 0.0] if null else [0.0, 0.1, 0.25])[d.level_firm[u.firm]]
    deviation = net.others()[single] @ net.edges
    for size in (1.0, 30.0):
        mu = np.sqrt(u.mass) * (size * np.array([0.3, -0.2, 0.1])[u.worker] + level)
        Y = mu + errors
        load = (Y @ res.K[:, unit]) ** 2
        part = 4.0 * weight @ load @ sd[unit] ** 2
        mean = {x: weight @ RP.kss_variance(Y, res, net, own_match=x)["first_single"]
                for x in ("leave_out", "others", "choice")}
        # What is left beside the match's own error does not depend on it.
        rest = Y @ deviation.T - errors[:, unit]
        assert np.isclose(mean["others"], part + 4.0 * weight @ np.sum(load * rest**2, axis=1))
        assert min(mean.values()) > part
        assert mean["others"] < mean["leave_out"]
    # The deviation is that from the mean of the worker's other records.
    y = np.random.RandomState(1).standard_normal(8)
    for row, i in zip(deviation, unit):
        others = (u.worker == u.worker[i]) & (np.arange(8) != i)
        centre = np.sum(np.sqrt(u.mass[others]) * y[others]) / u.mass[others].sum()
        assert np.isclose(row @ y, y[i] - np.sqrt(u.mass[i]) * centre)


def test_the_choice_of_the_square_does_not_use_the_match():
    d, rng = MF.design("thin")
    res = RP.restriction(d)
    net = RP.network_of(res)
    single = np.flatnonzero(~net.two)
    single = single[single >= net.contrasts]
    # Firm effects from none to large ones: the deviation at the one end, the leave-out residual at the other.
    kept = {0.0: [], 0.2: [], 5.0: []}
    for size in 5 * list(kept):
        y = 0.2 * rng.standard_normal(d.units.n) + d.matrix() @ np.concatenate(
            [rng.standard_normal(d.workers), size * rng.standard_normal(d.levels)])
        square = {x: net.residuals(y[None], own_match=x)[3][0] for x in ("leave_out", "others", "choice")}
        deviation = square["choice"] == square["others"]
        kept[size].append(deviation[single].mean())
        assert np.array_equal(deviation[single], (square["choice"] != square["leave_out"])[single])
        for e in single:
            # Another outcome of the match moves its residual one for one and not the choice.
            for shift in (-40.0, 3.0):
                moved = net.residuals((y + shift * net.edges[e])[None], own_match="choice")[3][0]
                assert abs(moved[e] - square["choice"][e] - shift) < 1e-10
        # Nor does the level of any worker matter for the squares of the matches.
        levels = d.matrix()[:, :d.workers] @ (50.0 * rng.standard_normal(d.workers))
        moved = net.residuals((y + levels)[None], own_match="choice")[3][0]
        np.testing.assert_allclose(moved[single], square["choice"][single], atol=1e-10)
    assert np.mean(kept[0.0]) > 0.7 and np.mean(kept[5.0]) == 0.0


def test_squares_with_controls_take_the_records_of_the_match():
    d, _, _, res = MF.with_years(MF.BY_GROUP)
    net, u, c = RP.network_of(res), d.units, res.controls
    y = np.random.RandomState(3).standard_normal(len(c.Z))
    found = RP.kss_variance(y, res, net, own_match="others")["first_single"][0]
    records, slopes = res.K @ y, y @ c.coefficient
    net_of = y - c.Z @ slopes
    total = 0.0
    for e in np.flatnonzero(~net.two):
        if e < net.contrasts:
            continue
        i = int(np.argmax(net.edges[e]))
        own, same = u.rec_unit == i, u.worker[u.rec_unit] == u.worker[i]
        total += (2.0 * records[own] @ (net_of[own] - net_of[same & ~own].mean())) ** 2
    assert total > 0 and np.isclose(found, total)


def test_hollow_load_keeps_a_skewed_error_out_of_its_own_weight():
    """One rare shock per leaf of a star, on which the load K P_R y estimates 12 per cent of the variance."""
    leaves, movers, p = 4, 3, 0.1
    worker, firm, group = [], [], []
    for leaf, g, k in product(range(leaves), range(2), range(movers)):
        w = max(worker, default=-1) + 1
        records = 1 + (k == 0)
        worker += [w] * 2 * records
        firm += [0] * records + [leaf + 1] * records
        group += [g] * 2 * records
    d = RP.equal_groups(worker, firm, group)
    res, u = RP.restriction(d), d.units
    net = DEV.restricted_network(res)
    hub = np.flatnonzero((d.level_firm[u.firm] == 0) & (u.mass == 2) & (d.level_group[u.firm] == 0))
    mu = np.where(d.level_firm[u.firm] == 0, -0.228125, 0.0) * np.sqrt(u.mass)
    states = np.array(list(product((0.0, 1.0), repeat=leaves)))
    weight = np.prod(np.where(states == 1, p, 1 - p), axis=1)
    Y = np.tile(mu, (len(states), 1))
    Y[:, hub] += (states - p) * np.sqrt(2.0)
    variance = weight @ RP.statistic(Y, res)["theta"] ** 2
    assert abs(weight @ DEV.HollowLoad(res, net).variance(Y) / variance - 1.0) < 1e-10
    Z, e1, e2, _ = net.residuals(Y)
    loads = Y @ res.PR @ res.K @ net.edges.T
    assert net.two.all() and weight @ np.sum(4 * loads**2 * e1 * e2, axis=1) < 0.13 * variance


def compare(new, path):
    old = path.read_text().splitlines()
    assert len(new) == len(old)
    for a, b in zip(new, old):
        x, y = (np.array(line.split(), dtype=float) for line in (a, b))
        np.testing.assert_allclose(x, y, rtol=1e-8, atol=1e-9 * max(1e-3, np.abs(y).max(initial=0.0)))


def test_committed_fixtures(panel):
    path = MF.OUT / f"{panel['name']}.txt"
    if not path.exists():
        pytest.skip("fixtures not installed")
    compare(MF.fixture(panel["name"])[0], path)


@pytest.mark.parametrize("name", [MF.CONTROLS, MF.BY_GROUP, MF.CONCENTRATED])
def test_committed_controls_fixture(name):
    path = MF.OUT / f"{name}.txt"
    if not path.exists():
        pytest.skip("fixtures not installed")
    compare(MF.fixture(name)[0], path)


# --------------------------------------------------------------------------------------------
# Sample, rank and validation
# --------------------------------------------------------------------------------------------

def movers(pairs):
    """One record in each of the two matches of workers 0, 1, ..."""
    return np.repeat(np.arange(len(pairs)), 2), np.ravel(pairs)


def test_components_are_ranked_by_firms_then_records():
    worker, firm = movers([(0, 1), (1, 2), (2, 0)] + [(3, 4)] * 4)
    d = RP.equal_within(worker, firm, np.zeros_like(firm))
    assert set(d.level_firm) == {0, 1, 2} and RP.rank_by_counting(d) == 2
    worker, firm = movers([(0, 1)] * 3 + [(2, 3)] * 4)
    assert set(RP.equal_within(worker, firm, np.zeros_like(firm)).level_firm) == {2, 3}
    worker, firm = movers([(0, 1)] * 3 + [(2, 3)] * 3)
    with pytest.raises(ValueError, match="tie"):
        RP.equal_within(worker, firm, np.zeros_like(firm))


def test_cut_workers_leave_with_all_matches():
    # A worker with a third match that is a bridge.
    worker, firm = np.array([0, 0, 0, 1, 1, 2, 2]), np.array([0, 1, 2, 0, 1, 0, 1])
    assert PD.select_sample(worker, firm).tolist() == [True, True, False] + [True] * 4
    assert RP.select_production(worker, firm).tolist() == [False] * 3 + [True] * 4
    # A worker with two matches into each of two parts: a cut vertex without a bridge.
    extra, at = movers([(0, 1), (1, 2), (2, 0), (0, 1), (3, 4), (3, 4)])
    worker, firm = np.concatenate([[0] * 4, extra + 1]), np.concatenate([[0, 1, 3, 4], at])
    assert PD.select_sample(worker, firm)[:4].all()
    keep = RP.select_production(worker, firm)
    assert not keep[:4].any() and set(firm[keep]) == {0, 1, 2}


def test_row_scale_does_not_change_the_restrictions():
    d, _ = MF.design("groups_six_years")
    X, R = d.matrix(), RP.partition_matrix(d)
    Q, rank = RP.schur_projection(X, R)
    rng = np.random.RandomState(1)
    scaled = [R * 10.0 ** rng.uniform(-9, 9, (len(R), 1)) for _ in range(3)]
    for rows in scaled + [np.vstack([R, 1e-7 * R[:3], R[0] - R[1]])]:
        again, same = RP.schur_projection(X, rows)
        assert same == rank and np.abs(again - Q).max() < 1e-9
    nearly = R[0] + 1e-5 * R[1]
    with pytest.raises(ValueError, match="not determined"):
        RP.schur_projection(X, np.vstack([R[:1], nearly, R[2:]]))


@pytest.mark.parametrize("bad, message", [
    ([(0, -1, 1.0), (0, 0, -1.0)], "not a firm level"), ([(0, 999, 1.0), (0, 0, -1.0)], "not a firm level"),
    ([(0, 1.5, 1.0), (0, 0, -1.0)], "not a firm level"), ([(0, 1, np.nan), (0, 0, -1.0)], "not finite"),
    ([(0, 1, 1.0), (0, 1, -1.0)], "no weight"), ([], "no restriction")])
def test_invalid_restrictions_are_refused(bad, message):
    d, _ = MF.design("classes")
    with pytest.raises(ValueError, match=message):
        RP.sparse_restriction(d, bad)


def test_one_class_leaves_the_worker_effects():
    worker, firm = MF.panel(np.random.RandomState(8), 90, 8, 6)
    d = RP.equal_within(worker, firm, np.zeros_like(firm), stayers=False)
    res, u = RP.restriction(d), d.units
    assert np.bincount(u.worker).max() > 2 and d.restricted_levels == 1 and res.rank == d.levels - 1
    W = (u.worker[:, None] == np.arange(d.workers)) * np.sqrt(u.mass)[:, None]
    assert np.abs(res.PR - W @ np.linalg.inv(W.T @ W) @ W.T).max() < 1e-12
    rng = np.random.RandomState(0)
    Y = W @ rng.standard_normal(d.workers) + 0.1 * rng.standard_normal((5, u.n))
    assert (RP.kss_variance(Y, res, RP.network_of(res))["variance"] > 0).all()
    assert np.isfinite(DEV.HollowLoad(res, DEV.restricted_network(res)).variance(Y)).all()


def test_rank_of_three_groups_with_different_overlaps():
    sets = [(0, 1, 2, 4, 5), (0, 1, 2, 3), (2, 3, 4, 5, 6)]
    pairs = [[(a, b) for i, a in enumerate(own) for b in own[i + 1:]] * 2 for own in sets]
    worker, firm = movers(sum(pairs, []))
    group = np.repeat(np.repeat(np.arange(3), [len(x) for x in pairs]), 2)
    d = RP.equal_groups(worker, firm, group)
    res = RP.restriction(d)
    assert res.rank == np.linalg.matrix_rank(d.matrix()) - np.linalg.matrix_rank(d.matrix(True)) == 14 - 7 - 3 + 1
    # One firm is common to all groups, which would give rank zero.
    assert set.intersection(*map(set, sets)) == {2}


def test_worker_effects_enter_through_three_matches_only():
    d, _ = MF.design("groups_six_years")
    KW, two = RP.restriction(d).K @ d.matrix()[:, :d.workers], np.bincount(d.units.worker) == 2
    assert np.abs(KW[:, two]).max() < 1e-14 < 1e-3 < np.abs(KW[:, ~two]).max()


def test_projected_ratios_keep_worker_effects_out(panel):
    d, res = panel["d"], panel["res"]
    rng, two = np.random.RandomState(4), np.bincount(d.units.worker) == 2
    ratio, _ = RP.projected_ratios(res, rng.choice([-1.0, 1.0], (d.units.n, 200)))
    M = np.eye(d.units.n) - res.PU
    assert np.abs(M @ (ratio[:, None] * d.matrix()[:, :d.workers][:, two])).max() < 1e-13


def test_projected_ratios_have_little_bias():
    # Two movers per leaf: with common probes and no correction the sum below is off by 0.0047.
    worker = np.repeat(np.arange(24), 2)
    firm = np.stack([np.zeros(24, int), 1 + np.arange(24) // 2], axis=1).ravel()
    res, rng = RP.restriction(RP.equal_within(worker, firm, 0 * firm)), np.random.RandomState(6)
    off = [RP.projected_ratios(res, rng.choice([-1.0, 1.0], (48, 200)))[0] @ (1.0 - np.diag(res.PU)) - 1.0
           for _ in range(4000)]
    assert abs(np.mean(off)) < 3 * np.std(off) / np.sqrt(4000) and np.std(off) / np.sqrt(4000) < 0.0005


# --------------------------------------------------------------------------------------------
# Controls in both fits
# --------------------------------------------------------------------------------------------

def test_no_variation_in_the_controls_gives_the_model_without():
    d, rng = MF.design("groups_six_years", stayers=True)
    plain, joint = RP.restriction(d), RP.restriction(d, controls=np.full((len(d.keep), 1), 7.0))
    assert joint.rank == plain.rank
    unit = joint.controls.unit
    Y = unit @ MF.null_mean(d, rng) + 0.2 * rng.standard_normal((5, len(unit)))
    np.testing.assert_allclose(RP.statistic(Y, joint)["theta"], RP.statistic(Y @ unit, plain)["theta"], atol=1e-12)
    net = RP.network_of(plain)
    a, b = RP.kss_variance(Y, joint, net), RP.kss_variance(Y @ unit, plain, net)
    for k in ("first_contrast", "first_split", "first_single", "pair", "variance", "bound"):
        np.testing.assert_allclose(a[k], b[k], rtol=1e-8, atol=1e-12, err_msg=k)


def test_joint_statistic_is_centred_for_any_coefficients():
    d, rng, year, res = MF.with_years()
    c, u, n = res.controls, d.units, len(year)
    X = [np.hstack([c.unit @ d.matrix(r), MF.dummies(year)]) for r in (False, True)]
    assert res.rank == np.linalg.matrix_rank(X[0]) - np.linalg.matrix_rank(X[1])
    np.testing.assert_allclose(res.PU, X[0] @ np.linalg.pinv(X[0]), atol=1e-10)
    np.testing.assert_allclose(res.PR, X[1] @ np.linalg.pinv(X[1]), atol=1e-10)
    # theta = y'Ky with zero blocks before the kernel sets them to zero: the mean of the errors' part
    # vanishes for any variances that are block diagonal by unit.
    M = np.eye(n) - res.PU
    raw = res.Q / res.rank - (res.D @ M + M @ res.D.T) / 2
    np.testing.assert_allclose(raw, res.K, atol=1e-14)
    # The mean under H0, for coefficients of any size.
    for scale in (0.0, 1.0, 100.0):
        delta = scale * rng.standard_normal(year.max())
        mu = c.unit @ MF.null_mean(d, rng) + MF.dummies(year) @ delta
        assert abs(mu @ res.K @ mu) < 1e-12 * max(1.0, scale**2)
        assert abs(RP.statistic(mu, res)["theta"][0]) < 1e-12 * max(1.0, scale**2)
        # Load of the mean under H0: the correction only.
        np.testing.assert_allclose(res.K @ mu, -M @ (res.D.T @ mu) / 2, atol=1e-12 * max(1.0, scale))
    # A record's leave-out residual is that of the joint fit without its block, for a stayer up to the
    # level, which no other record identifies.
    y = rng.standard_normal(n)
    assert len(np.unique(c.block)) == u.mover.sum() + len(np.unique(u.worker[~u.mover]))
    for g in (c.block[0], c.block[np.argmax(u.mass[u.rec_unit])], c.block[-1]):
        own = c.block == g
        beta = np.linalg.lstsq(X[0][~own], y[~own], rcond=None)[0]
        left = y[own] - X[0][own] @ beta
        left -= 0.0 if g < u.n else left.mean()
        np.testing.assert_allclose((c.left_out @ y)[own], left, atol=1e-9)


def record_kernel(res, block):
    """The kernel with a leave-out correction by `block`, a label per record, from the two joint fits."""
    M, D = np.eye(len(block)) - res.PU, np.zeros_like(res.PU)
    for g in np.unique(block):
        i = np.ix_(*[np.flatnonzero(block == g)] * 2)
        D[i] = res.Q[i] @ np.linalg.inv(M[i]) / res.rank
    return res.Q / res.rank - (D @ M + M @ D.T) / 2


def stayers_by_record(d):
    u = d.units
    return np.where(u.mover[u.rec_unit], u.rec_unit, u.n + np.arange(len(u.rec_unit)))


def test_dependence_within_a_stayer_does_not_move_the_mean():
    """A hub and three firms, each with 24 movers from the hub and four stayers with two early and two
    late records, a control for early and late at every firm, and all firm effects equal. With a unit for
    every record of a stayer a correlation rho of the errors within early and within late gives the
    statistic the mean 12/11 rho."""
    worker, firm, late = [], [], []
    for j in range(3):
        for k in range(28):
            w = max(worker, default=-1) + 1
            rows = [0, 1] if k < 24 else [0, 0, 1, 1]
            worker, late = worker + [w] * len(rows), late + rows
            firm += [0, j + 1] if k < 24 else [j + 1] * 4
    worker, firm, late = map(np.array, (worker, firm, late))
    d = RP.equal_within(worker, firm, 0 * firm)
    Z = np.stack([late * (worker // 28 == j) for j in range(3)], axis=1)
    res = RP.restriction(d, controls=Z)
    owner, phase, still = worker[d.order], late[d.order], np.bincount(worker)[worker[d.order]] == 4
    together = (owner[:, None] == owner[None, :]) & still[:, None]
    paired = together & (phase[:, None] == phase[None, :]) & ~np.eye(len(owner), dtype=bool)
    by_record = record_kernel(res, stayers_by_record(d))
    assert np.isclose(np.sum(by_record[paired]), 12 / 11)
    assert res.rank == 3 and np.abs(res.K[together]).max() == 0.0
    # Zero without setting it to zero, for any covariance within the stayers.
    M = np.eye(len(owner)) - res.PU
    assert np.abs((res.Q / res.rank - (res.D @ M + M @ res.D.T) / 2)[together]).max() < 1e-14
    # The leave-out residuals are those of the fit without the worker, up to the worker's level.
    y = np.random.RandomState(1).standard_normal(len(owner))
    own = owner == owner[still][0]
    X = np.hstack([res.controls.unit @ d.matrix(), Z[d.order]])
    beta = np.linalg.lstsq(X[~own], y[~own], rcond=None)[0]
    left = y[own] - X[own] @ beta
    np.testing.assert_allclose((res.controls.left_out @ y)[own], left - left.mean(), atol=1e-10)


def test_one_block_per_stayer_changes_stayers_with_three_records_only():
    rng = np.random.RandomState(2)
    worker, firm = MF.panel(rng, 80, 6, 6)
    still = np.bincount(np.unique(np.stack([worker, firm]), axis=1)[0])[worker] == 1
    position = np.arange(len(worker)) - np.searchsorted(worker, worker)
    controls = rng.standard_normal((len(worker), 2))
    for most in (2, 6):
        rows = ~still | (position < most)
        d = RP.equal_within(worker[rows], firm[rows], 0 * firm[rows])
        res = RP.restriction(d, controls=controls[rows])
        gap = np.abs(res.K - record_kernel(res, stayers_by_record(d))).max() / np.abs(res.K).max()
        assert gap < 1e-9 if most == 2 else gap > 1e-6


def test_a_control_that_rests_on_one_stayer_is_refused():
    d, _ = MF.design("groups_six_years", stayers=True)
    u, n = d.units, len(d.keep)
    size = np.bincount(u.worker[~u.mover])
    one = np.zeros(n)
    own = d.order[np.flatnonzero(u.worker[u.rec_unit] == np.argmax(size))]
    one[own] = np.arange(len(own))
    with pytest.raises(ValueError, match="rests on one stayer"):
        RP.restriction(d, controls=one)
    # The same control with some variation elsewhere.
    one[d.order[:4]] = [1.0, -1.0, 0.5, 2.0]
    assert RP.restriction(d, controls=one).rank == RP.restriction(d).rank


def test_fitted_coefficients_can_make_the_variance_too_small():
    """The mean of the estimate over its mean with known coefficients, which is the variance or more. The
    native calculation finds 45/68 for the fixture by simulation."""
    for signs, expected in (((1, 1, -1, -1), 45 / 68), ((1, -1, 1, -1), 16 / 17)):
        _, _, _, res = MF.concentrated(signs, firms=3)
        net = RP.network_of(res)
        assert net.two.all() and np.isclose(RP.control_share(res), 0.25)
        assert np.isclose(RP.design_ratio(res, net), expected)
    # The rule for the mean of the form, against draws; ordinary controls take next to nothing.
    Y = np.random.RandomState(4).standard_normal((40000, len(res.PU)))
    exact = 2 * np.sum(res.K**2) * 17 / 12 * expected
    assert abs(RP.kss_variance(Y, res, net, own_contrast=False)["estimate"].mean() / exact - 1) < 0.05
    for name in (MF.CONTROLS, MF.BY_GROUP):
        assert RP.control_share(MF.with_years(name)[3]) < 0.1


def test_partialling_out_first_is_not_centred():
    """One control in a star of 12 firms with 8 movers each: with the control partialled out of the
    outcome the mean under H0 is 2/3 of the standard deviation or more, in the joint form it is zero."""
    leaves, movers_each = 12, 8
    n = leaves * movers_each
    worker = np.repeat(np.arange(n), 2)
    firm = np.stack([np.zeros(n, int), 1 + np.arange(n) // movers_each], axis=1).ravel()
    d = RP.equal_within(worker, firm, 0 * firm)
    plain = RP.restriction(d)
    E = RP.network_of(plain).edges
    between = E.T @ np.repeat((-1.0) ** np.arange(leaves), movers_each) / np.sqrt(n)
    noise = E.T @ np.tile((-1.0) ** np.arange(movers_each), leaves) / np.sqrt(n)
    x = noise + 2.0 * between
    away = np.eye(2 * n) - np.outer(x, noise)
    first = away.T @ plain.K @ away
    assert np.isclose(np.trace(first), 4 / 12 + 1 / 84)
    assert np.trace(first) > 0.45 * np.sqrt(2 * np.sum(first**2))
    order = np.empty(2 * n, int)
    order[d.order] = np.arange(2 * n)
    joint = RP.restriction(d, controls=x[order])
    assert joint.rank == 12
    rng = np.random.RandomState(3)
    Y = rng.standard_normal((4000, 2 * n)) + 50.0 * x
    theta = RP.statistic(Y, joint)["theta"]
    sd = np.sqrt(2 * np.sum(joint.K**2))
    assert abs(theta.mean()) < 4 * sd / np.sqrt(4000) and abs(theta.std() / sd - 1) < 0.06
    t = RP.kss_variance(Y, joint, RP.network_of(joint))
    assert 0.9 < t["estimate"].mean() / sd**2 < 1.25
    assert np.mean(RP.p_value(theta, t["variance"]) < 0.05) < 0.04


def test_rank_with_controls_that_the_levels_absorb():
    d, rng = MF.design("groups_six_years", stayers=True)
    plain = RP.restriction(d)
    # Constant within unrestricted firm level, not within restricted level: takes one restriction away.
    value = rng.standard_normal(d.levels)
    x = np.zeros(len(d.keep))
    x[d.order] = value[d.units.firm[d.units.rec_unit]]
    joint = RP.restriction(d, controls=x)
    assert joint.rank == plain.rank - 1
    # Nearly so: the joint rank is not determined.
    with pytest.raises(ValueError, match="not determined"):
        RP.restriction(d, controls=x + 1e-4 * rng.standard_normal(len(x)))
    # Redundant and rescaled controls change nothing.
    z = rng.standard_normal((len(x), 2))
    one = RP.restriction(d, controls=z)
    two = RP.restriction(d, controls=np.hstack([1e6 * z[:, :1] + 2000.0, z[:, 1:], z.sum(axis=1, keepdims=True)]))
    assert one.rank == two.rank == plain.rank and np.abs(one.K - two.K).max() < 1e-10


def test_refusals_with_controls():
    d, _ = MF.design("groups_six_years", stayers=True)
    n = len(d.keep)
    with pytest.raises(ValueError, match="one finite row"):
        RP.restriction(d, controls=np.zeros(n - 1))
    with pytest.raises(ValueError, match="one finite row"):
        RP.restriction(d, controls=np.full(n, np.nan))
    with pytest.raises(ValueError, match="need a restricted model"):
        RP.restriction(d, RP.partition_matrix(d), controls=np.zeros(n))
    # A dummy for one match of a mover.
    match = np.zeros(n)
    match[d.order[d.units.rec_unit == int(np.flatnonzero(d.units.mover)[0])]] = 1.0
    with pytest.raises(ValueError, match="no prediction"):
        RP.restriction(d, controls=match)
    joint = RP.restriction(d, controls=np.random.RandomState(0).standard_normal(n))
    with pytest.raises(ValueError, match="without controls"):
        RP.projected_ratios(joint, np.ones((d.units.n, 4)))
    with pytest.raises(ValueError, match="without controls"):
        DEV.restricted_network(joint)
