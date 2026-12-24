"""Dense reference of the split-sample variance on a general panel (panel_split)."""
import sys
from pathlib import Path

import numpy as np
import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))

from split_inference import match_bounds as MB  # noqa: E402
from split_inference import panel_design as PD  # noqa: E402
from split_inference import panel_split as PS  # noqa: E402
from split_inference import reference as REF  # noqa: E402


@pytest.fixture(scope="module")
def panel():
    w, f, rng = PD.synthetic_panel(5, 90, 8)
    units = PS.collapse(w, f)
    X, targets, kernels, P = PS.design(w, f, units)
    plan = PS.build_plan(units, X, P)
    root = np.sqrt(units.mass)
    psi = 0.15 * rng.standard_normal(f.max() + 1)
    alpha = 0.30 * rng.standard_normal(w.max() + 1)
    mu = (alpha[units.worker] + psi[units.firm]) * root
    s2 = 0.03 * np.exp(0.5 * rng.standard_normal(units.n) - 0.125)
    v = units.mass * np.where(units.mover, s2 * (0.6 + 0.4 / units.mass), s2)
    return dict(w=w, f=f, units=units, X=X, targets=targets, kernels=kernels, P=P, plan=plan,
                mu=mu, v=v, rng=rng, root=root)


def test_every_class_is_present_and_certified(panel):
    cls = set(panel["plan"].cls.tolist())
    assert {"SR", "M2y", "M3y"} <= cls
    # build_plan raises unless every prediction is unbiased, excludes its own units and the
    # two supports of a cell are disjoint; repeat the central identities here.
    plan, X = panel["plan"], panel["X"]
    assert np.abs(plan.P1 @ X - X).max() < 1e-8
    K = np.zeros_like(plan.PI1)
    idx = np.arange(len(plan.cell_a))
    K[idx, plan.cell_a], K[idx, plan.cell_b] = plan.ka, plan.kb
    assert np.abs(plan.PI1 @ X - K @ X).max() < 1e-8
    assert np.abs((K @ X)[:, : panel["w"].max() + 1]).max() < 1e-12   # contrasts hold no worker effect


def test_unit_kernel_is_the_whole_match_record_kernel(panel):
    units, rng = panel["units"], np.random.RandomState(1)
    Xr, _, _ = MB.two_way_design(panel["w"], panel["f"])
    yr = rng.standard_normal(len(panel["w"]))
    ybar = np.bincount(units.rec_unit, weights=yr, minlength=units.n) / units.mass
    for k in PS.COMPONENTS:
        Cr, obstruction = MB.match_kernel(Xr, panel["targets"][k], units.rec_unit)
        assert obstruction < 1e-9
        t_rec = yr @ Cr @ yr
        t_unit = (panel["root"] * ybar) @ panel["kernels"][k] @ (panel["root"] * ybar)
        assert abs(t_rec - t_unit) <= 1e-9 * max(abs(t_rec), 1e-12)


@pytest.mark.parametrize("rule", ["published", "mixed"])
def test_pair_cases_match_the_reference(panel, rule):
    plan = panel["plan"]
    sup = REF.SplitSupport.__new__(REF.SplitSupport)
    sup.P1, sup.P2 = plan.P1, plan.P2
    sup.S1, sup.S2 = plan.P1 != 0, plan.P2 != 0
    sup.missing = ~sup.S2.any(axis=1)
    case, _ = PS.pair_cases_fast(sup.S1, sup.S2, rule)
    assert (case == REF.pair_cases(sup, rule)).all()


def test_supplement_rule_reproduces_the_reference_estimator(panel):
    plan, rng = panel["plan"], np.random.RandomState(2)
    sup = REF.SplitSupport.__new__(REF.SplitSupport)
    sup.P1, sup.P2 = plan.P1, plan.P2
    sup.S1, sup.S2 = plan.P1 != 0, plan.P2 != 0
    sup.missing = ~sup.S2.any(axis=1)
    Y = panel["mu"] + np.sqrt(panel["v"]) * rng.standard_normal((3, panel["units"].n))
    for k in PS.COMPONENTS:
        C = panel["kernels"][k]
        mine = PS.estimate(Y, C, plan, np.zeros(panel["units"].n), panel["units"].mass, rule="kss")
        ref = REF.variance_estimate(Y, C, sup, center=0.0)
        assert np.allclose(mine["estimate"], ref.estimate, rtol=1e-9, atol=1e-14)


def test_within_pair_coefficient_and_branch_loads(panel):
    plan, mu = panel["plan"], panel["mu"]
    a, b = plan.cell_a, plan.cell_b
    scale = {k: np.abs(panel["kernels"][k]).max() for k in PS.COMPONENTS}
    # Firm variance and covariance: no product of the two units of a two-unit worker.
    for k in ("firm", "sorting"):
        assert np.abs(panel["kernels"][k][a, b]).max() < 1e-10 * scale[k]
    for k in ("worker", "sum"):
        assert np.abs(panel["kernels"][k][a, b]).max() > 1e-3 * scale[k]
    # Firm variance loads on a two-unit worker through its contrast only: equal branches.
    m = panel["kernels"]["firm"] @ mu
    assert np.abs(np.abs(m[a] / plan.ka) - np.abs(m[b] / plan.kb)).max() < 1e-10 * np.abs(m).max()


def test_two_unit_rule_is_exact_for_the_firm_variance_first_term(panel):
    # With equal branches the maximum is vacuous: max and sum rules differ by exactly one copy.
    plan, rng = panel["plan"], np.random.RandomState(3)
    Y = panel["mu"] + np.sqrt(panel["v"]) * rng.standard_normal((2, panel["units"].n))
    C, mass = panel["kernels"]["firm"], panel["units"].mass
    zero = np.zeros(panel["units"].n)
    mx = PS.estimate(Y, C, plan, zero, mass, rule="max")
    sm = PS.estimate(Y, C, plan, zero, mass, rule="sum")
    assert np.allclose(sm["first_D"], 2.0 * mx["first_D"], rtol=1e-8)


def test_conservative_in_expectation_gaussian(panel):
    # Monte Carlo smoke test with a wide margin (the simulation records hold the precise runs).
    plan, units = panel["plan"], panel["units"]
    rng = np.random.RandomState(4)
    Y = panel["mu"] + np.sqrt(panel["v"]) * rng.standard_normal((600, units.n))
    center = panel["root"] * float(np.sum(panel["mu"] * panel["root"]) / units.mass.sum())
    for k in PS.COMPONENTS:
        C = panel["kernels"][k]
        V, _, _ = PS.true_variance(C, panel["mu"], panel["v"])
        T = np.einsum("ri,ij,rj->r", Y, C, Y)
        assert abs(T.var(ddof=1) / V - 1.0) < 0.25
        est = PS.estimate(Y, C, plan, center, units.mass)["estimate"]
        mcse = est.std(ddof=1) / np.sqrt(len(est))
        assert est.mean() + 3.0 * mcse >= V


def _stayer_groups(plan):
    return [g for g in plan.stayers.groups if len(g) >= 3]


def test_stayer_records_take_the_mean_over_all_balanced_splits(panel):
    # The residual is the one from the mean of the other m records, the product the unbiased
    # estimate d^2 - S / (m (m - 1)) of the record's variance, and C~ between two records of one
    # stayer C^2 (1 + 4 / (n - 1)).
    plan, rng = panel["plan"], np.random.RandomState(12)
    groups = _stayer_groups(plan)
    assert {3, 4, 6} <= {len(g) for g in groups}
    y = rng.standard_normal(panel["units"].n)
    e1, e2, split = PS.residuals(y, plan)
    C = panel["kernels"]["worker"]
    for g in groups:
        for u in g:
            others = y[g[g != u]]
            m = len(others)
            d = y[u] - others.mean()
            assert np.isclose(e1[u], d) and np.isclose(e2[u], d)
            assert np.isclose(split[u], d**2 - np.sum((others - others.mean()) ** 2) / (m * (m - 1)))
    share = plan.stayers.ctilde(C)
    for g in groups:
        i, l = g[0], g[1]
        assert np.isclose(C[i, l] ** 2 + share[i, l], C[i, l] ** 2 * (1 + 4 / (len(g) - 1)), rtol=1e-10)


def test_the_order_of_a_stayers_records_changes_nothing(panel):
    # A stayer's records are interchangeable in the design: permuting their outcomes changes no
    # term of the estimate.
    plan, units, rng = panel["plan"], panel["units"], np.random.RandomState(13)
    Y = panel["mu"] + np.sqrt(panel["v"]) * rng.standard_normal((2, units.n))
    order = np.arange(units.n)
    for w in np.unique(units.worker[~units.mover]):
        g = np.flatnonzero(units.worker == w)
        order[g] = rng.permutation(g)
    zero = np.zeros(units.n)
    for k in PS.COMPONENTS:
        C = panel["kernels"][k]
        base = PS.estimate(Y, C, plan, zero, units.mass)
        moved = PS.estimate(Y[:, order], C, plan, zero, units.mass)
        for key in ("estimate", "first_E", "pair", "conservative"):
            assert np.allclose(moved[key], base[key], rtol=1e-10, atol=1e-14), (k, key)


def test_stayer_pair_products_are_unbiased():
    # Exact expectation over three-point errors (mean zero, unequal variances, skewed) of the
    # product for two records of a stayer with four and with five records.
    from itertools import product
    support = np.array([-1.0, 0.5, 2.0])
    prob = np.array([0.5, 0.3, 0.2])
    mean = support @ prob
    support = support - mean
    var = (support**2) @ prob
    for size in (4, 5):
        scale = np.linspace(0.5, 1.5, size)
        splits = PS.StayerSplits([np.arange(size)], size)
        total = {}
        for draw in product(range(3), repeat=size):
            weight = np.prod(prob[list(draw)])
            y = 3.0 + scale * support[list(draw)]
            for i, l, x in splits.pair_products(y):
                total[i, l] = total.get((i, l), 0.0) + weight * x
        for (i, l), value in total.items():
            assert np.isclose(value, scale[i] ** 2 * scale[l] ** 2 * var**2, rtol=1e-10), (size, i, l)


def test_a_contrast_with_one_prediction_keeps_the_bound():
    # Four two-match workers at firms AB, BC, AC, AC with 1, 1, 3 and 1 records per match: AB and
    # BC have one prediction, through the AC workers, whose predictions in turn hold AB. Exact
    # expectation over the four equiprobable outcomes: with the square chosen from averages over
    # all contrasts the firm-variance estimate fell short of the true variance (52.27 against
    # 54.63); with averages over the contrasts that do not use AB it may not.
    size = [1, 1, 3, 1]
    w = np.repeat(np.arange(4), np.array(size) * 2)
    f = np.repeat([0, 1, 1, 2, 0, 2, 0, 2], np.repeat(size, 2))
    units = PS.collapse(w, f)
    X, _, kernels, P = PS.design(w, f, units)
    plan = PS.build_plan(units, X, P)
    assert (~plan.cell_two).sum() == 2
    C, maker = kernels["firm"], 1.0 - np.diag(P)
    est, point = [], []
    for a in (2.0, 10.0):
        for x in (1.0, 11.0):
            y = np.array([a, 0.0, 0.0, 0.0, x, 0.0, 6.0, 0.0]) * np.sqrt(units.mass)
            out = PS.estimate(y, C, plan, np.zeros(units.n), units.mass, changes=PS.Changes(C, plan, units),
                              left_out=(((y - P @ y) / maker)[None], maker))
            est.append(out["estimate"][0])
            point.append(y @ C @ y)
    assert np.mean(est) >= np.var(point)


def test_a_flagged_unit_has_no_pair_products(panel):
    # A flagged unit contributes 4 F^2 and nothing to the pair term. With every unit flagged the
    # pair term vanishes and the estimate is the sum of the bounds; flagging some units leaves the
    # first terms of the others unchanged.
    plan, units, rng = panel["plan"], panel["units"], np.random.RandomState(14)
    Y = panel["mu"] + np.sqrt(panel["v"]) * rng.standard_normal((2, units.n))
    F = rng.standard_normal((2, units.n))
    zero = np.zeros(units.n)
    for k in PS.COMPONENTS:
        C = panel["kernels"][k]
        changes = PS.Changes(C, plan, units) if k == "firm" else None
        out = PS.estimate(Y, C, plan, zero, units.mass, changes=changes, flagged=np.ones(units.n, bool), bound=F)
        assert np.all(out["pair"] == 0.0), k
        assert np.allclose(out["estimate"], 4.0 * np.sum(F**2, axis=1), rtol=1e-12)
        assert np.allclose(out["conservative"], 4.0 * np.sum(F**2, axis=1), rtol=1e-12)
        some = np.zeros(units.n, bool)
        some[np.flatnonzero(plan.kind == "E")[::4]] = True
        base = PS.estimate(Y, C, plan, zero, units.mass, changes=changes)
        part = PS.estimate(Y, C, plan, zero, units.mass, changes=changes, flagged=some, bound=F)
        assert np.allclose(part["first_N"], base["first_N"], rtol=1e-12)
        assert not np.allclose(part["pair"], base["pair"])


# --------------------------------------------------------------------------------------------
# Controls
# --------------------------------------------------------------------------------------------

@pytest.fixture(scope="module")
def controls():
    w, f, year, rng = PD.synthetic_panel_years(5, 90, 8)
    units = PS.collapse(w, f)
    X, targets, kernels, P = PS.design(w, f, units)
    plan = PS.build_plan(units, X, P)
    N, T = len(w), int(year.max()) + 1
    Z = np.zeros((N, T - 1))
    Z[np.arange(N), np.maximum(year - 1, 0)] = year > 0
    Xr, nw, nf = MB.two_way_design(w, f)
    psi = 0.15 * rng.standard_normal(nf)
    alpha = 0.30 * rng.standard_normal(nw)
    delta = 0.1 * np.arange(1, T)
    s2 = 0.03 * np.exp(0.5 * rng.standard_normal(units.n) - 0.125)
    ru = units.rec_unit
    Om = np.where(ru[:, None] == ru[None, :], 0.6 * s2[ru][:, None], 0.0)
    Om[np.arange(N), np.arange(N)] = s2[ru]
    return dict(w=w, f=f, units=units, targets=targets, kernels=kernels, plan=plan, Z=Z, Xr=Xr,
                alpha=alpha, psi=psi, delta=delta, mu0=alpha[w] + psi[f], s2=s2, Om=Om)


def test_record_kernel_without_controls_is_the_unit_kernel(controls):
    c = controls
    rec = PS.record_design(c["w"], c["f"], c["units"], c["Z"], c["targets"])
    for k in PS.COMPONENTS:
        Cr = PS.fevc_kernel(c["Xr"], c["targets"][k], c["units"].rec_unit, center=False)
        assert np.abs(Cr - rec.E @ c["kernels"][k] @ rec.E.T).max() < 1e-10 * np.abs(Cr).max()


def test_joint_kernel_is_unbiased_and_zero_on_the_units(controls):
    c = controls
    XJ = np.hstack([c["Xr"], c["Z"]])
    q = c["Xr"].shape[1]
    ru = c["units"].rec_unit
    for k in PS.COMPONENTS:
        AJ = np.zeros((XJ.shape[1], XJ.shape[1]))
        AJ[:q, :q] = c["targets"][k]
        C = PS.fevc_kernel(XJ, AJ, ru, center=False)
        scale = np.abs(C).max()
        assert np.abs(XJ.T @ C @ XJ - AJ).max() < 1e-9 * np.abs(AJ).max()
        assert np.abs(C[ru[:, None] == ru[None, :]]).max() < 1e-10 * scale
        # Centring the correction outcome leaves the mean of the estimate and adds blocks of
        # order 1/N: the bias under the true covariance is negligible against the deviation.
        Cc = PS.fevc_kernel(XJ, AJ, ru, center=True)
        mu = c["mu0"] + 7.0 + c["Z"] @ c["delta"]
        assert abs(mu @ Cc @ mu - mu @ C @ mu) < 1e-9 * abs(mu @ C @ mu) + 1e-12
        sd = np.sqrt(4 * (Cc @ mu) @ c["Om"] @ (Cc @ mu) + 2 * np.sum((Cc @ c["Om"]) * (Cc @ c["Om"]).T))
        assert abs(np.trace(Cc @ c["Om"])) < 0.01 * sd
        # A wage level changes the loads of the uncentred estimate and not of the centred one.
        assert np.abs(Cc @ (mu + 3.0) - Cc @ mu).max() < 1e-9 * np.abs(Cc @ mu).max()
        assert np.abs(C @ (mu + 3.0) - C @ mu).max() > 1e-3 * np.abs(C @ mu).max()


def test_fixed_offset_loads_are_the_two_way_loads_net_of_the_control_fit(controls):
    c = controls
    rec = PS.record_design(c["w"], c["f"], c["units"], c["Z"], c["targets"], "fixedoffset", center=False)
    assert np.abs(rec.H.T @ c["Xr"]).max() < 1e-10 and np.abs(rec.H.T @ c["Z"] - np.eye(c["Z"].shape[1])).max() < 1e-10
    mu = c["mu0"] + c["Z"] @ c["delta"]
    for k in PS.COMPONENTS:
        m0 = rec.E @ (c["kernels"][k] @ (rec.E.T @ c["mu0"]))
        expect = m0 - rec.H @ (c["Z"].T @ m0)
        assert np.abs(rec.kernels[k] @ mu - expect).max() < 1e-9 * np.abs(expect).max()


def test_record_terms_split_the_load_weighted_residual(controls):
    c, rng = controls, np.random.RandomState(7)
    units, plan = c["units"], c["plan"]
    rec = PS.record_design(c["w"], c["f"], units, c["Z"], c["targets"])
    N = len(c["w"])
    Y = c["mu0"] + c["Z"] @ c["delta"] + 0.2 * rng.standard_normal((2, N))
    loads = rng.standard_normal((2, N))
    Yu, a, wi = PS.record_terms(Y, loads, rec, center="sample")
    Yt = Y - (Y @ rec.H) @ c["Z"].T
    Yt = Yt - Yt.mean(axis=1, keepdims=True)
    root = np.sqrt(units.mass)
    for P in (plan.P1, plan.P2):
        pred = Yu @ P.T                                   # scaled predictions of every unit
        direct = (loads * (Yt - (pred / root)[:, units.rec_unit])) @ (rec.E != 0)
        assert np.allclose(direct, a * (Yu - pred) + wi, rtol=1e-9, atol=1e-12)
    # Without within-unit variation of the loads the within term vanishes.
    flat = (rng.standard_normal((2, units.n)) / root)[:, units.rec_unit]
    assert np.abs(PS.record_terms(Y, flat, rec, center="sample")[2]).max() < 1e-12


def test_zero_shift_and_within_change_nothing(controls):
    c, rng = controls, np.random.RandomState(8)
    units, plan = c["units"], c["plan"]
    Y = rng.standard_normal((2, units.n))
    zero = np.zeros((2, units.n))
    for k in PS.COMPONENTS:
        base = PS.estimate(Y, c["kernels"][k], plan, np.zeros(units.n), units.mass)
        same = PS.estimate(Y, c["kernels"][k], plan, np.zeros(units.n), units.mass, shift=zero, within=zero)
        assert all(np.array_equal(base[key], same[key], equal_nan=True) for key in base)


def test_controls_conservative_in_expectation_gaussian(controls):
    # Year effects as large as the firm effects, a wage level, fevc's joint point estimate.
    c, rng = controls, np.random.RandomState(9)
    units, plan = c["units"], c["plan"]
    rec = PS.record_design(c["w"], c["f"], units, c["Z"], c["targets"])
    mu = c["mu0"] + 7.0 + c["Z"] @ c["delta"]
    N = len(c["w"])
    Y = mu + rng.standard_normal((600, N)) @ np.linalg.cholesky(c["Om"]).T
    gam = np.concatenate([c["alpha"], c["psi"]])
    for k in PS.COMPONENTS:
        C, CJ = c["kernels"][k], rec.kernels[k]
        V = 4 * (CJ @ mu) @ c["Om"] @ (CJ @ mu) + 2 * np.sum((CJ @ c["Om"]) * (CJ @ c["Om"]).T)
        T = np.einsum("ri,ij,rj->r", Y, CJ, Y)
        assert abs(T.mean() - gam @ c["targets"][k] @ gam) < 4.0 * np.sqrt(V / len(T))
        assert abs(T.var(ddof=1) / V - 1.0) < 0.25
        Yu, a, wi = PS.record_terms(Y, Y @ CJ, rec, center="sample")
        est = PS.estimate(Yu, C, plan, "sample", units.mass, shift=a - Yu @ C, within=wi)["estimate"]
        mcse = est.std(ddof=1) / np.sqrt(len(est))
        assert est.mean() + 3.0 * mcse >= V


def test_fitted_controls_remove_their_projection_from_every_residual(controls):
    # A prediction residual of the wage net of the fitted controls is v'(I - P) eps, with v the
    # contrast of the unit's records against its predictors and P the fit of the controls net of
    # the two-way effects: the control fit absorbs part of the errors.
    c, rng = controls, np.random.RandomState(10)
    units, plan = c["units"], c["plan"]
    rec = PS.record_design(c["w"], c["f"], units, c["Z"], c["targets"])
    N = len(c["w"])
    eps = 0.2 * rng.standard_normal((1, N))
    Y = c["mu0"] + 3.0 + c["Z"] @ c["delta"] + eps
    Yu = PS.record_terms(Y, np.zeros((1, N)), rec, center="sample")[0]
    P = rec.control_projection(np.eye(N))
    assert np.abs(P @ P - P).max() < 1e-10 and abs(np.trace(P) - c["Z"].shape[1]) < 1e-9
    for Ps, has in ((plan.P1, np.ones(units.n, bool)), (plan.P2, plan.kind == "E")):
        V = (rec.E @ (np.eye(units.n) - Ps).T)[:, has]
        assert np.abs(c["Xr"].T @ V).max() < 1e-8                  # contrasts annihilate the design
        assert np.allclose((Yu @ (np.eye(units.n) - Ps).T)[:, has], eps @ (V - P @ V), rtol=1e-8, atol=1e-10)


def test_efron_stein_bound_is_the_replacement_square_and_covers_the_variance(controls):
    c, rng = controls, np.random.RandomState(11)
    units = c["units"]
    rec = PS.record_design(c["w"], c["f"], units, c["Z"], c["targets"])
    N, ru = len(c["w"]), units.rec_unit
    mu = c["mu0"] + 7.0 + c["Z"] @ c["delta"]
    Y = mu + rng.standard_normal((500, N)) @ np.linalg.cholesky(c["Om"]).T
    XJ = np.hstack([c["Xr"], c["Z"]])
    CJ = rec.kernels["sum"]
    # F_i is the change of y'Cy when unit i's records are replaced by the fit without unit i.
    y, total = Y[0], 0.0
    for g in range(units.n):
        idx, rest = np.flatnonzero(ru == g), np.flatnonzero(ru != g)
        beta = np.linalg.lstsq(XJ[rest], y[rest], rcond=None)[0]
        z = y.copy()
        z[idx] = XJ[idx] @ beta
        total += (y @ CJ @ y - z @ CJ @ z) ** 2
    assert np.isclose(PS.efron_stein_bound(y, CJ, rec, ru)[0], total, rtol=1e-7)
    for k in PS.COMPONENTS:
        CJ = rec.kernels[k]
        V = 4 * (CJ @ mu) @ c["Om"] @ (CJ @ mu) + 2 * np.sum((CJ @ c["Om"]) * (CJ @ c["Om"]).T)
        U = PS.efron_stein_bound(Y, CJ, rec, ru)
        assert U.mean() - 3.0 * U.std(ddof=1) / np.sqrt(len(U)) >= V


def _finding_three():
    """The outside review's case of finding 3: three AB movers and two stayers at A, two records
    each, one control; every unit is one record."""
    w = np.array([0, 0, 1, 1, 2, 2, 3, 3, 4, 4])
    f = np.array([0, 1, 0, 1, 0, 1, 0, 0, 0, 0])
    z = np.array([1, -1, 2, -2, -3, 3, 1, -1, 1, -1.0])
    units = PS.collapse(w, f)
    targets = PS.design(w, f, units)[1]
    return w, f, z, units, targets


@pytest.mark.parametrize("center", [True, False])
def test_joint_loads_are_the_joint_kernel_on_units_of_one_record(center):
    # With one record per unit the loads from the two-way objects and the joint blocks, one ratio per
    # unit, are those of fevc's joint kernel, built with the controls in every deleted fit; the loads
    # of the fixed-offset estimate are not.
    w, f, z, units, targets = _finding_three()
    rec = PS.record_design(w, f, units, z[:, None], targets, "joint", center=center)
    fo = PS.record_design(w, f, units, z[:, None], targets, "fixedoffset", center=center)
    ratio, blocks = PS.joint_ratios(rec, units), PS.joint_blocks(rec, units)
    Y = 2.0 + 3.0 * z + np.random.RandomState(15).standard_normal((3, len(w)))
    for k in PS.COMPONENTS:
        exact = Y @ rec.kernels[k]
        scale = np.abs(exact).max()
        assert np.abs(blocks[k] - np.diag(ratio[k][units.rec_unit])).max() < 1e-10 * np.abs(ratio[k]).max(), k
        assert np.abs(PS.joint_loads(Y, rec, k, blocks[k], center) - exact).max() < 1e-10 * scale, k
        assert np.abs(Y @ fo.kernels[k] - exact).max() > 0.3 * scale, k


def _reported_joint_estimate(w, f, Z, targets, unit, center):
    """fevc's joint point estimate as a function of the outcome, component by component, from least
    squares alone: beta'A beta - sum_g z_g'B_gg (y_g - fit of g without g), z the outcome, centred or
    not. No residual maker and no block inverse enters."""
    W, J = int(w.max()) + 1, int(f.max()) + 1
    X = np.hstack([np.eye(W)[w], np.eye(J)[f], Z])
    full = np.linalg.pinv(X)
    left = np.zeros((len(w), len(w)))
    for g in np.unique(unit):
        own, rest = unit == g, unit != g
        left[np.ix_(own, rest)] = X[own] @ np.linalg.pinv(X[rest])
    out = {}
    for k in PS.COMPONENTS:
        A = np.zeros((X.shape[1], X.shape[1]))
        A[: W + J, : W + J] = targets[k]
        B = full.T @ A @ full * (unit[:, None] == unit[None, :])

        def estimate(y, A=A, B=B):
            beta = full @ y
            return beta @ A @ beta - (y - y.mean() if center else y) @ B @ (y - left @ y)
        out[k] = estimate
    return out


@pytest.mark.parametrize("center", [True, False])
def test_joint_loads_are_the_derivative_of_the_reported_estimate(center):
    # Controls that vary across the records of a match, matches of two to four records. The estimate is
    # a quadratic form, so half its symmetric difference in a record's outcome is that record's load.
    # The loads from one ratio per match are not.
    w = np.repeat(np.arange(9), [5, 4, 6, 4, 5, 4, 4, 3, 2])
    f = np.array([0, 0, 0, 1, 1, 1, 1, 2, 2, 0, 0, 0, 0, 2, 2, 0, 0, 1, 1, 1, 1, 2, 2, 2,
                  0, 0, 2, 2, 0, 1, 1, 1, 1, 1, 1, 2, 2])
    rng = np.random.RandomState(16)
    Z = np.column_stack([rng.standard_normal(len(w)), np.arange(len(w)) % 3 == 1])
    units = PS.collapse(w, f)
    targets = PS.design(w, f, units)[1]
    rec = PS.record_design(w, f, units, Z, targets, "joint", center=center)
    ratio, blocks = PS.joint_ratios(rec, units), PS.joint_blocks(rec, units)
    estimates = _reported_joint_estimate(w, f, Z, targets, units.rec_unit, center)
    y = 1.0 + Z @ [0.5, -1.0] + 0.3 * rng.standard_normal(len(w))
    step = np.eye(len(w))
    for k in PS.COMPONENTS:
        literal = np.array([(estimates[k](y + e) - estimates[k](y - e)) / 4.0 for e in step])
        scale = np.abs(literal).max()
        assert np.abs(PS.joint_loads(y, rec, k, blocks[k], center)[0] - literal).max() < 1e-10 * scale, k
        assert np.abs(rec.kernels[k] @ y - literal).max() < 1e-10 * scale, k
        scalar = PS.joint_loads(y, rec, k, rec.E @ np.diag(ratio[k]) @ rec.E.T, center)[0]
        assert np.abs(scalar - literal).max() > 0.01 * scale, k


def test_joint_loads_with_controls_that_vary_within_a_match(controls):
    # Year dummies vary across the records of a match. One ratio per unit, as the native pass had
    # until the second outside review, describes the correction of the unit sum alone: its loads are
    # within 2 per cent of the joint kernel's and have its sum of squares within 1 per cent. The
    # fixed-offset loads lack the part along the fitted controls.
    c = controls
    units = c["units"]
    rec = PS.record_design(c["w"], c["f"], units, c["Z"], c["targets"])
    fo = PS.record_design(c["w"], c["f"], units, c["Z"], c["targets"], "fixedoffset")
    ratio, blocks = PS.joint_ratios(rec, units), PS.joint_blocks(rec, units)
    mu = c["mu0"] + 7.0 + c["Z"] @ (3.0 * c["delta"])
    for k in PS.COMPONENTS:
        exact = rec.kernels[k] @ mu
        scale = np.abs(exact).max()
        assert np.abs(PS.joint_loads(mu, rec, k, blocks[k])[0] - exact).max() < 1e-10 * scale, k
        scalar = PS.joint_loads(mu, rec, k, rec.E @ np.diag(ratio[k]) @ rec.E.T)[0]
        assert 1e-4 * scale < np.abs(scalar - exact).max() < 0.02 * scale, k
        assert abs(scalar @ scalar / (exact @ exact) - 1.0) < 0.01, k
        assert np.abs(fo.kernels[k] @ mu - exact).max() > 0.2 * scale, k


def test_the_outside_reviews_three_workers_get_the_loads_of_their_estimate():
    # Records AABB, a control of a worker-specific offset 1, 0, -1 plus (1, -1, 1, -1), wages 5 z and a
    # shock (S, -S) on the middle worker's records at A. The joint worker variance is -S/9 plus a
    # constant, and every unit takes its bound 4 F^2. One ratio per match gives an eighth of the truth.
    w, f = np.repeat(np.arange(3), 4), np.tile([0, 0, 1, 1], 3)
    z = np.repeat([1.0, 0.0, -1.0], 4) + np.tile([1.0, -1.0], 6)
    units = PS.collapse(w, f)
    targets = PS.design(w, f, units)[1]
    rec = PS.record_design(w, f, units, z[:, None], targets)
    shock = np.zeros(12)
    shock[4:6] = [1.0, -1.0]
    Y = 5.0 * z + np.array([[-1.0], [1.0]]) * shock
    T = np.sum(Y * (Y @ rec.kernels["worker"]), axis=1)
    assert np.isclose((T[0] - T[1]) ** 2 / 4.0, 1.0 / 81.0)
    ratio, blocks = PS.joint_ratios(rec, units)["worker"], PS.joint_blocks(rec, units)["worker"]
    member, left = rec.E != 0, Y @ rec.R.T
    bound = lambda D: 4.0 * np.sum(((PS.joint_loads(Y, rec, "worker", D) * left) @ member) ** 2, axis=1)
    assert np.allclose(bound(rec.E @ np.diag(ratio) @ rec.E.T), 0.00164609, atol=1e-8)
    assert np.allclose(np.sort(bound(blocks)), [0.0133333, 0.0141235], atol=1e-7)


@pytest.mark.parametrize("center", [True, False])
def test_the_variance_of_a_score_is_that_of_the_fits_without_each_unit(center):
    # Controls that vary across the records of a match. By unit g: the weights of the score times the
    # outcomes net of the controls, less their means, at the coefficients of the fit without g, and the
    # weights times the residuals of that fit, from least squares.
    w = np.repeat(np.arange(9), [5, 4, 6, 4, 5, 4, 4, 3, 2])
    f = np.array([0, 0, 0, 1, 1, 1, 1, 2, 2, 0, 0, 0, 0, 2, 2, 0, 0, 1, 1, 1, 1, 2, 2, 2,
                  0, 0, 2, 2, 0, 1, 1, 1, 1, 1, 1, 2, 2])
    rng = np.random.RandomState(17)
    Z = np.column_stack([rng.standard_normal(len(w)), np.arange(len(w)) % 3 == 1])
    units = PS.collapse(w, f)
    targets = PS.design(w, f, units)[1]
    rec = PS.record_design(w, f, units, Z, targets, "joint", center=center)
    y = 1.0 + Z @ [0.5, -1.0] + 0.3 * rng.standard_normal(len(w))
    direction = rng.standard_normal(units.n)
    # Like a leading direction, whose records' weights sum to zero.
    root = np.sqrt(units.mass)
    direction -= root * (root @ direction) / units.mass.sum()
    P, Q = PS.score_products(rec, units, direction, center)
    X = np.hstack([np.eye(9)[w], np.eye(3)[f], Z])
    delta = np.linalg.pinv(X)[-2:]                              # the coefficients as forms in y
    score = rec.E @ direction - delta.T @ (Z.T @ (rec.E @ direction))
    mean, centred = y.mean() if center else 0.0, Z - Z.mean(axis=0)
    for g in range(units.n):
        own = units.rec_unit == g
        beta = np.linalg.pinv(X[~own]) @ y[~own]
        assert np.isclose(P[g] @ y, score[own] @ (y[own] - centred[own] @ beta[-2:] - mean), rtol=1e-9, atol=1e-11)
        assert np.isclose(Q[g] @ y, score[own] @ (y[own] - X[own] @ beta), rtol=1e-9, atol=1e-11)
    # The remainder's kernel gives the estimate less the recentred square.
    C = PS.score_remainder_kernel(rec.kernels["firm"], rec, units, direction, 0.7, (P, Q))
    want = y @ rec.kernels["firm"] @ y - 0.7 * ((score @ y) ** 2 - np.sum((P @ y) * (Q @ y)))
    assert np.abs(C - C.T).max() < 1e-12 and np.isclose(y @ C @ y, want, rtol=1e-10)
    # Another origin of the controls changes nothing.
    moved = PS.record_design(w, f, units, Z + [30.0, -4.0], targets, "joint", center=center)
    for a, b in zip((P, Q), PS.score_products(moved, units, direction, center)):
        assert np.abs(a - b).max() < 1e-8


@pytest.mark.parametrize("k, count, before, after", [(32, 1, 4.958333, 5.042105), (32, 48, 3.0, 9.0),
                                                     (8, 12, 3.0, 9.0)])
def test_the_outside_reviews_score_has_a_leave_out_variance_not_below_its_own(k, count, before, after):
    # k movers between firms A and B, k between B and C, 3k stayers with two records, standard normal
    # errors: with the controls the score has the variance 5. They load on the leading direction, and
    # `count` groups of them take up the stayers' residual variation. The two-way geometry falls short
    # by the share that they take; the fit without the unit adds that share.
    w = np.repeat(np.arange(5 * k), 2)
    f = np.repeat([[0, 1], [1, 2], [0, 0], [2, 2]], [k, k, 3 * k // 2, 3 * k // 2], axis=0).ravel()
    sign, size = np.tile([1.0, -1.0], 5 * k), 3 * k // count
    Z = np.zeros((10 * k, count))
    Z[:4 * k] = 2.0 * sign[:4 * k, None] / np.sqrt(4 * k * count)
    Z[np.arange(4 * k, 10 * k), np.arange(6 * k) // (2 * size)] = sign[4 * k:] / np.sqrt(2 * size)
    units = PS.collapse(w, f)
    X, targets, _, P0 = PS.design(w, f, units)
    rec = PS.record_design(w, f, units, Z, targets)
    direction = np.where(np.arange(10 * k) < 4 * k, sign, 0.0) / np.sqrt(4 * k)
    a = rec.E @ direction - rec.H @ (Z.T @ (rec.E @ direction))
    assert np.isclose(a @ a, 5.0)
    P, Q = PS.score_products(rec, units, direction)
    assert np.isclose(np.sum(P * Q), after, atol=1e-6)
    # Until December 22, 2026: the squared weights times the leave-out products of the two-way fit.
    net = np.eye(10 * k) - Z @ rec.H.T
    M = np.eye(units.n) - P0
    left = (M @ rec.E.T @ net) / np.diag(M)[:, None]
    old = np.sum((rec.E.T @ a)[:, None] ** 2 * (rec.E.T @ (net - net.mean(axis=0))) * left)
    assert np.isclose(old, before, atol=1e-6)


def test_the_direction_beside_controls_is_that_of_the_estimate():
    # Two periods, a year dummy and a square of age, which the worker effect takes but for its change
    # over a year. The sum has one large eigenvalue; without the controls they are all equal.
    rng = np.random.RandomState(23)
    first = rng.randint(0, 6, 60)
    second = np.where(np.arange(60) < 40, (first + rng.randint(1, 6, 60)) % 6, first)
    w, f = np.repeat(np.arange(60), 2), np.stack([first, second], axis=1).ravel()
    year = np.tile([0.0, 1.0], 60)
    age = (np.repeat(rng.uniform(25, 55, 60), 2) + year - 40.0) / 10.0
    Z = np.column_stack([year, age**2])
    units = PS.collapse(w, f)
    targets = PS.design(w, f, units)[1]
    rec = PS.record_design(w, f, units, Z, targets)
    N = len(w)
    for k in PS.COMPONENTS:
        lam, direction = PS.joint_direction(rec, k)
        a = rec.E @ direction - rec.H @ (Z.T @ (rec.E @ direction))
        assert np.isclose(a @ a, 1.0, rtol=1e-9)
        # The plug-in estimate less the leading square has the remaining eigenvalues.
        y = rng.standard_normal(N)
        beta = np.linalg.pinv(np.hstack([rec.X0, Z])) @ y
        plug = beta[: rec.X0.shape[1]] @ targets[k] @ beta[: rec.X0.shape[1]]
        B = np.linalg.pinv(np.hstack([rec.X0, Z]))[: rec.X0.shape[1]]
        rest = np.linalg.eigvalsh(B.T @ targets[k] @ B - lam[0] * np.outer(a, a))
        assert np.isclose(np.abs(rest).max(), abs(lam[1]), rtol=1e-7)
        assert np.isclose(plug, y @ (B.T @ targets[k] @ B) @ y, rtol=1e-9)
    inflation = np.linalg.eigvals(np.linalg.solve(rec.ZMZ, Z.T @ (Z - Z.mean(axis=0)))).real
    lam = PS.joint_direction(rec, "sum")[0]
    assert np.allclose(np.sort(lam * N)[::-1][:2], np.sort(inflation)[::-1], rtol=1e-8)
    assert np.allclose(lam[2:60] * N, 1.0, rtol=1e-8) and inflation.max() > 20.0


def _flagged_example(nuisance):
    """The outside review's two examples of a flagged unit's bound: three workers with one record at
    every firm, one control and one stochastic wage, y plus 1 with probability 1 - p, less p / (1 - p)."""
    if nuisance == "joint":
        J, z, noisy, p = 3, np.array([1.0, -1, -1, 3, -2, 3, 1, 1, 3]), 4, 0.01
        mu = np.repeat([0.0, -0.005, 0.471], 3) + np.tile([0.0, 0.088, 0.0], 3) - 0.235 * z
    else:
        J, z, noisy, p = 2, np.array([2.0, -2, -0.9, 0.9, -1.1, 1.1]), 0, 0.5
        mu = np.tile([1.0, -1.0], 3)
    w, f = np.repeat(np.arange(3), J), np.tile(np.arange(J), 3)
    Y = mu + np.array([[1.0], [-p / (1.0 - p)]]) * np.eye(3 * J)[noisy]
    return w, f, z, Y, np.array([p, 1.0 - p])


@pytest.mark.parametrize("nuisance, before, after", [("joint", 0.30905, 1.26717), ("fixedoffset", 0.01025, 2.03213)])
def test_a_flagged_unit_enters_with_the_change_of_the_estimate(nuisance, before, after):
    # Every unit of either example is flagged. `before` leaves out the kernel within a unit; for the
    # fixed offset it also takes the residual of the unit from the fit at the full-sample coefficients,
    # as the native pass does under nuisance(fixedoffset), where this limit stays.
    w, f, z, Y, prob = _flagged_example(nuisance)
    units = PS.collapse(w, f)
    X, targets, kernels, P = PS.design(w, f, units)
    rec = PS.record_design(w, f, units, z[:, None], targets, nuisance)
    C, n = rec.kernels["firm"], units.n
    T = np.sum(Y * (Y @ C), axis=1)
    variance = prob @ (T - prob @ T) ** 2
    changes = PS.replacement_changes(Y, C, rec, units.rec_unit)
    XJ = np.hstack([rec.X0, rec.Z])
    for y, change in zip(Y, changes):
        for u in range(n):
            rest = np.arange(n) != u
            swapped = y.copy()
            swapped[u] = XJ[u] @ np.linalg.pinv(XJ[rest]) @ y[rest]
            assert np.isclose(change[u], y @ C @ y - swapped @ C @ swapped, atol=1e-12)
    residual = Y @ rec.R.T
    if nuisance == "fixedoffset":
        net = Y - Y @ rec.H @ rec.Z.T
        residual = (net - net @ P.T) / (1.0 - np.diag(P))
    plan = PS.build_plan(units, X, P)
    Yu, load, within = PS.record_terms(Y, Y @ C, rec, center="sample")
    ratio = []
    for bound in ((Y @ C) * residual, changes / 2.0):
        out = PS.estimate(Yu, kernels["firm"], plan, np.zeros(n), units.mass, shift=load - Yu @ kernels["firm"],
                          within=within, changes=PS.Changes(kernels["firm"], plan, units),
                          flagged=np.ones(n, bool), bound=bound)
        ratio.append(prob @ out["estimate"] / variance)
    assert np.allclose(ratio, [before, after], atol=6e-6)


def test_the_bound_of_the_joint_estimate_moves_with_the_fitted_controls():
    # The case of finding 3 with y = d z + standard normal errors: the joint firm-variance
    # estimate has variance 0.080752 + 0.40400331 d^2. The native pass flags every unit of this
    # case for the controls' leverage, so its estimate is 4 sum_i F_i^2 with F_i the unit's load
    # times its leave-out residual. Its exact expectation is at least the variance of every
    # component for d = 0, 1, 3, 10 with the joint loads; with the fixed-offset loads, which do
    # not depend on d, it falls short for large d.
    w, f, z, units, targets = _finding_three()
    rec = PS.record_design(w, f, units, z[:, None], targets, "joint")
    fo = PS.record_design(w, f, units, z[:, None], targets, "fixedoffset")
    blocks = PS.joint_blocks(rec, units)

    def expected_bound(A, mu):
        # E[(a'y)^2 (b'y)^2] for y ~ N(mu, I), a and b the rows of A and of the leave-out map.
        B = rec.R
        al, be = A @ mu, B @ mu
        aa, bb, ab = np.sum(A * A, 1), np.sum(B * B, 1), np.sum(A * B, 1)
        return 4.0 * np.sum(al**2 * be**2 + al**2 * bb + be**2 * aa + 4 * al * be * ab + aa * bb + 2 * ab**2)

    CJ = rec.kernels["firm"]
    for d, truth in ((0.0, 0.080752), (10.0, 0.080752 + 0.40400331 * 100)):
        assert np.isclose(2 * np.sum(CJ**2) + 4 * np.sum((CJ @ (d * z)) ** 2), truth, rtol=1e-6)
    for k in PS.COMPONENTS:
        CJ = rec.kernels[k]
        # The loads as the pass forms them are linear in y: their matrix, row by row.
        loads = PS.joint_loads(np.eye(len(w)), rec, k, blocks[k]).T
        assert np.abs(loads - CJ).max() < 1e-10 * np.abs(CJ).max()
        for d in (0.0, 1.0, 3.0, 10.0):
            mu = d * z
            V = 2 * np.sum(CJ**2) + 4 * np.sum((CJ @ mu) ** 2)
            assert expected_bound(loads, mu) >= V, (k, d)
        assert expected_bound(fo.kernels[k], 10.0 * z) < 0.1 * V, k


# --------------------------------------------------------------------------------------------
# Stayers as blocks
# --------------------------------------------------------------------------------------------

def _two_way_fit(panel, Y):
    """Rows of unit residuals and of fitted worker effects (by worker) of outcome rows Y."""
    X = panel["X"]
    G = REF.pinv_sym(X.T @ X) @ X.T
    beta = Y @ G.T
    return Y - beta @ X.T, beta[:, : int(panel["w"].max()) + 1]


def _block_estimate(panel, Y, k, blocks=True, **options):
    units, plan, C = panel["units"], panel["plan"], panel["kernels"][k]
    center = panel["root"] * float(np.sum(panel["mu"] * panel["root"]) / units.mass.sum())
    M = 1.0 - np.diag(panel["P"])
    residual, alpha = _two_way_fit(panel, Y)
    changes = PS.Changes(C, plan, units) if k == "firm" else None
    d = PS.stayer_deviations(units, residual, alpha) if blocks else None
    return PS.estimate(Y, C, plan, center, units.mass, changes=changes, left_out=(residual / M, M), blocks=d,
                       **options)


def test_a_stayers_centre_is_free_of_its_outcomes_and_its_square_is_a_replacement(panel):
    units, rng = panel["units"], np.random.RandomState(31)
    y = panel["mu"] + np.sqrt(panel["v"]) * rng.standard_normal(units.n)
    d = PS.stayer_deviations(units, *_two_way_fit(panel, y[None]))[0]
    assert not d[units.mover].any()
    groups = PS.stayer_groups(units)
    assert sum(len(g) for g in groups) == np.sum(~units.mover)
    # The centre: the firm effect plus the record-weighted mean of the other workers' effects.
    beta = REF.pinv_sym(panel["X"].T @ panel["X"]) @ panel["X"].T @ y
    W = int(panel["w"].max()) + 1
    for g in groups[::5]:
        others = panel["w"] != units.worker[g[0]]
        want = beta[W + units.firm[g]] + beta[panel["w"][others]].mean()
        assert np.allclose(y[g] - d[g], want, atol=1e-9)
        moved = y.copy()
        moved[g] += rng.standard_normal(len(g))
        again = PS.stayer_deviations(units, *_two_way_fit(panel, moved[None]))[0]
        assert np.allclose(moved[g] - again[g], y[g] - d[g], atol=1e-9)
    for k in PS.COMPONENTS:
        C = panel["kernels"][k]
        total = 0.0
        for g in groups:
            swapped = y.copy()
            swapped[g] -= d[g]
            total += (y @ C @ y - swapped @ C @ swapped) ** 2
        out = _block_estimate(panel, y[None], k)
        assert np.isclose(out["stayers"][0], total, rtol=1e-8, atol=1e-18)
        pieces = out["first_E"] + out["first_N"] + out["first_D"] + out["stayers"] - out["pair"]
        assert np.isclose(out["estimate"][0], pieces[0], rtol=1e-12)


def test_the_movers_part_beside_the_blocks_holds_no_stayer(panel):
    # Only the squares U_g see a change of the stayers' outcomes that leaves the movers' loads.
    units, plan, rng = panel["units"], panel["plan"], np.random.RandomState(32)
    y = panel["mu"] + np.sqrt(panel["v"]) * rng.standard_normal(units.n)
    zero = np.zeros(units.n)
    stayer = ~units.mover
    for k in PS.COMPONENTS:
        C = panel["kernels"][k]
        changes = PS.Changes(C, plan, units) if k == "firm" else None
        d = PS.stayer_deviations(units, *_two_way_fit(panel, y[None]))
        block = PS.estimate(y, C, plan, zero, units.mass, changes=changes, blocks=d)
        flagged = PS.estimate(y, C, plan, zero, units.mass, changes=changes, flagged=stayer,
                              bound=np.zeros((1, units.n)))
        for name in ("first_E", "first_N", "first_D", "pair"):
            assert block[name][0] == flagged[name][0]
        assert np.isclose(block["estimate"][0] - block["stayers"][0], flagged["estimate"][0], rtol=1e-9)
        assert np.isclose(block["conservative"][0] - block["stayers"][0], flagged["conservative"][0], rtol=1e-9)
        # Every pair of the movers' part taken over the movers alone.
        Cm = np.where(stayer[:, None] | stayer[None, :], 0.0, C)
        if k != "firm":
            alone = PS.estimate(y, Cm, plan, zero, units.mass, shift=((C - Cm) @ y)[None])
            assert np.isclose(alone["pair"][0], block["pair"][0], rtol=1e-8)


def _record_covariance(panel, design):
    """Covariance of the record errors, independent across matches: a, independent; b, first-order
    autoregression with coefficient 0.6 within a match; c, equal correlations of 0.5."""
    units = panel["units"]
    key = panel["w"].astype(np.int64) * (int(panel["f"].max()) + 1) + panel["f"]
    _, match = np.unique(key, return_inverse=True)
    variance = 0.03 * np.exp(0.5 * np.random.RandomState(7).standard_normal(match.max() + 1) - 0.125)
    omega = np.zeros((len(key), len(key)))
    for m in range(match.max() + 1):
        g = np.flatnonzero(match == m)
        gap = np.abs(np.subtract.outer(np.arange(len(g)), np.arange(len(g))))
        shape = {"a": gap == 0, "b": 0.6 ** gap, "c": np.where(gap == 0, 1.0, 0.5)}[design]
        omega[np.ix_(g, g)] = variance[m] * shape
    E = np.zeros((len(key), units.n))
    E[np.arange(len(key)), units.rec_unit] = 1.0 / panel["root"][units.rec_unit]
    return E.T @ omega @ E                                   # covariance of the scaled units


@pytest.mark.parametrize("design", ["a", "b"])
def test_the_square_of_a_stayer_has_its_analytic_mean_at_the_true_centre(panel, design):
    # E[(2 e'(Cy)_g - e'C_gg e)^2] for normal errors, and the Efron-Stein inequality over all matches.
    units, mu = panel["units"], panel["mu"]
    omega = _record_covariance(panel, design)
    rng = np.random.RandomState(33)
    e = rng.standard_normal((20000, units.n)) @ np.linalg.cholesky(omega).T
    Y = mu + e
    groups = PS.stayer_groups(units)
    d = np.where(units.mover, 0.0, e)
    C = panel["kernels"]["sum"]

    def analytic(g):
        rest = np.setdiff1d(np.arange(units.n), g)
        own, cross = omega[np.ix_(g, g)], C[np.ix_(g, rest)]
        a, M = 2.0 * C[g] @ mu, C[np.ix_(g, g)] @ own
        return a @ own @ a + 4.0 * np.trace(cross @ omega[np.ix_(rest, rest)] @ cross.T @ own) \
            + np.trace(M) ** 2 + 2.0 * np.trace(M @ M)

    load = Y @ C
    for g in groups[::4]:
        change = 2.0 * np.sum(d[:, g] * load[:, g], axis=1) - np.sum((d[:, g] @ C[np.ix_(g, g)]) * d[:, g], axis=1)
        square = change ** 2
        assert abs(square.mean() - analytic(g)) < 4.5 * square.std(ddof=1) / np.sqrt(len(square))
    # The estimate's own squares are these at the same deviations.
    out = PS.estimate(Y[:3], C, panel["plan"], np.zeros(units.n), units.mass, blocks=d[:3])
    want = [sum((2.0 * d[r, g] @ load[r, g] - d[r, g] @ C[np.ix_(g, g)] @ d[r, g]) ** 2 for g in groups)
            for r in range(3)]
    assert np.allclose(out["stayers"], want, rtol=1e-9)
    K = C @ omega
    variance = 4.0 * mu @ K @ C @ mu + 2.0 * np.sum(K * K.T)
    assert sum(analytic(g) for g in groups) + sum(analytic(np.array([u])) for u in np.flatnonzero(units.mover)) \
        >= variance


@pytest.mark.parametrize("design", ["a", "b", "c"])
def test_the_block_estimate_covers_the_variance_under_dependence_within_a_match(panel, design):
    units, mu = panel["units"], panel["mu"]
    omega = _record_covariance(panel, design)
    rng = np.random.RandomState(34)
    Y = mu + rng.standard_normal((300, units.n)) @ np.linalg.cholesky(omega).T
    for k in PS.COMPONENTS:
        K = panel["kernels"][k] @ omega
        variance = 4.0 * mu @ K @ panel["kernels"][k] @ mu + 2.0 * np.sum(K * K.T)
        block = _block_estimate(panel, Y, k)["estimate"]
        margin = 3.0 * block.std(ddof=1) / np.sqrt(len(block))
        if k in ("worker", "sum"):                           # the components with stayer entries
            assert block.mean() - margin >= variance
        else:
            assert block.mean() + margin >= variance
        if k == "firm":
            records = _block_estimate(panel, Y, k, blocks=False)["estimate"]
            assert np.allclose(records, block, rtol=1e-9)    # the firm variance has no stayer terms
        if k == "sum":
            records = _block_estimate(panel, Y, k, blocks=False)["estimate"]
            error = records.std(ddof=1) / np.sqrt(len(records))
            # Independent records: covered; dependent ones: the estimate falls short.
            assert (records.mean() + 3.0 * error >= variance) if design == "a" else \
                (records.mean() + 3.0 * error < variance)


def test_the_blocks_enter_the_leading_covariance_with_their_outer_products(panel):
    units, plan, rng = panel["units"], panel["plan"], np.random.RandomState(35)
    y = panel["mu"] + np.sqrt(panel["v"]) * rng.standard_normal(units.n)
    d = PS.stayer_deviations(units, *_two_way_fit(panel, y[None]))
    w = rng.standard_normal(units.n)
    C = panel["kernels"]["sum"]
    zero = np.zeros(units.n)
    out = PS.estimate(y, C, plan, zero, units.mass, lead=w, blocks=d)
    none = PS.estimate(y, C, plan, zero, units.mass, lead=w, blocks=0.0 * d)
    pairs = np.array([[w[g] @ d[0, g], 2.0 * d[0, g] @ (C @ y)[g] - d[0, g] @ C[np.ix_(g, g)] @ d[0, g]]
                      for g in PS.stayer_groups(units)])
    outer = pairs.T @ pairs
    for a, b, entry in (("s11", "f11", outer[0, 0]), ("s12", "f12", outer[0, 1]), ("estimate", "f22", outer[1, 1])):
        assert np.isclose(out[a][0] - none[a][0], entry, rtol=1e-8)
        assert np.isclose(out[b][0] - none[b][0], entry, rtol=1e-8)
    # The remaining part is the movers': the stayers' own loads and outcomes do not enter it.
    alone = np.where(units.mover, w, 0.0)
    again = PS.estimate(y, C, plan, zero, units.mass, lead=alone, blocks=0.0 * d)
    assert np.isclose(again["f11"][0], none["f11"][0], rtol=1e-12)


def _rerouted(reroute, plan, units):
    """Numbers of candidate pairs of mover units and of those that the rerouting carries."""
    pairs = {(min(e, f), max(e, f)) for i, l in zip(*np.nonzero(np.triu(plan.case >= 4, 1)))
             if units.mover[i] and units.mover[l]
             for e, f in [(reroute.edge[i], reroute.edge[l])] if e != f}
    return len(pairs), sum(bool(reroute.pair(e, f)) for e, f in pairs)


@pytest.mark.parametrize("small", [False, True])
def test_the_blocks_stay_the_stayers_when_products_are_made_for_pairs(panel, small):
    # Rerouting beside the blocks, with and without rerouted pairs: one square per stayer.
    if small:
        # Three movers between two firms and two stayers: no pair of units is rerouted.
        w, f = np.array([0, 0, 1, 1, 2, 2, 3, 3, 3, 4, 4]), np.array([0, 1, 0, 1, 0, 1, 0, 0, 0, 1, 1])
        units = PS.collapse(w, f)
        X, _, kernels, P = PS.design(w, f, units)
        plan = PS.build_plan(units, X, P)
        y = np.random.RandomState(41).standard_normal(units.n)
    else:
        units, X, kernels, plan = (panel[k] for k in ("units", "X", "kernels", "plan"))
        y = panel["mu"] + np.sqrt(panel["v"]) * np.random.RandomState(41).standard_normal(units.n)
    reroute = PS.Reroute(units, X, plan)
    assert (_rerouted(reroute, plan, units)[1] == 0) == small
    beta = y @ (REF.pinv_sym(X.T @ X) @ X.T).T
    d = PS.stayer_deviations(units, (y - X @ beta)[None], beta[None, : int(units.worker.max()) + 1])
    want = {tuple(g) for g in PS.stayer_groups(units)}
    C, zero = kernels["worker"], np.zeros(units.n)
    plain = PS.estimate(y, C, plan, zero, units.mass, blocks=d)
    out = PS.estimate(y, C, plan, zero, units.mass, blocks=d, reroute=reroute)
    for result in (plain, out):
        assert len(result["blocks"]) == len(want) and {tuple(sorted(g)) for g in result["blocks"]} == want
        for g, change in zip(result["blocks"], result["changes"][0]):
            swapped = y.copy()
            swapped[g] -= d[0, g]
            assert np.isclose(change, y @ C @ y - swapped @ C @ swapped, rtol=1e-7, atol=1e-12)
        assert np.isclose(result["stayers"][0], np.sum(result["changes"] ** 2), rtol=1e-12)
    if small:
        assert out["estimate"][0] == plain["estimate"][0]


def _block_inputs(c, rec, Y):
    """Inputs of estimate() with controls and the stayers as blocks: outcomes, options by component."""
    units = c["units"]
    d, fallback = PS.stayer_deviations_controls(units, Y, rec)

    def options(k):
        Yu, load, within = PS.record_terms(Y, Y @ rec.kernels[k], rec)
        return Yu, dict(shift=load - Yu @ c["kernels"][k], within=within, blocks=d,
                        block_kernel=PS.block_kernel(units, rec.kernels[k]))
    return d, fallback, options


@pytest.mark.parametrize("nuisance", ["joint", "fixedoffset"])
def test_with_controls_the_change_of_a_stayer_is_the_literal_replacement(controls, nuisance):
    c, units, N = controls, controls["units"], len(controls["w"])
    rec = PS.record_design(c["w"], c["f"], units, c["Z"], c["targets"], nuisance)
    rng = np.random.RandomState(42)
    y = c["mu0"] + c["Z"] @ c["delta"] + 0.2 * rng.standard_normal(N)
    d, fallback, options = _block_inputs(c, rec, y[None])
    assert not fallback.any() and not d[0, units.mover].any()
    records = [np.array([np.flatnonzero(units.rec_unit == u)[0] for u in g]) for g in PS.stayer_groups(units)]
    XJ, W, J = np.hstack([rec.X0, rec.Z]), int(c["w"].max()) + 1, int(c["f"].max()) + 1
    centre = {}
    for r in records:
        # The centre: the joint fit to all other records.
        rest = np.setdiff1d(np.arange(N), r)
        beta = REF.pinv_sym(XJ[rest].T @ XJ[rest]) @ XJ[rest].T @ y[rest]
        want = beta[c["w"][rest]].mean() + beta[W + c["f"][r]] + c["Z"][r] @ beta[W + J:]
        centre[r[0]] = want
        assert np.allclose(y[r] - d[0, units.rec_unit[r]], want, atol=1e-8)
        moved = y.copy()
        moved[r] += 5.0 * rng.standard_normal(len(r))
        again = PS.stayer_deviations_controls(units, moved, rec)[0][0]
        assert np.allclose(moved[r] - again[units.rec_unit[r]], want, atol=1e-8)
    for k in PS.COMPONENTS:
        Yu, terms = options(k)
        out = PS.estimate(Yu, c["kernels"][k], c["plan"], np.zeros(units.n), units.mass, **terms)
        T = lambda x: x @ rec.kernels[k] @ x                 # the reported statistic
        scale = abs(T(y))
        for g, change in zip(out["blocks"], out["changes"][0]):
            r = np.array([np.flatnonzero(units.rec_unit == u)[0] for u in np.sort(g)])
            swapped = y.copy()
            swapped[r] = centre[r[0]]
            assert abs(change - (T(y) - T(swapped))) < 1e-8 * scale, k


@pytest.mark.parametrize("nuisance", ["joint", "fixedoffset"])
@pytest.mark.parametrize("stayers", [1, 2, 20])
@pytest.mark.parametrize("external", [False, True])
def test_a_control_that_absorbs_a_stayers_shock_does_not_lower_the_bound(nuisance, stayers, external):
    # Three movers and stayers at the first firm; one stayer's shock runs along the control. A
    # centre from the fit with the stayer absorbs the shock (external False), and with a centre at
    # the mean the two-way block of the kernel misses the change of the joint estimate (True).
    w = np.r_[[0, 0, 1, 1, 2, 2], np.repeat(np.arange(3, stayers + 3), 3)]
    f = np.r_[[0, 1] * 3, [0] * 3 * stayers]
    units = PS.collapse(w, f)
    X, targets, kernels, P = PS.design(w, f, units)
    level, slope = 1.0 - 2.0 * f, np.array([-1.0, 0.0, 1.0])
    rec = PS.record_design(w, f, units, (level + np.r_[np.zeros(6), np.tile(slope, stayers)])[:, None],
                           targets, nuisance)
    C, shock = rec.kernels["firm"], np.r_[np.zeros(6), slope, np.zeros(3 * (stayers - 1))]
    size, s, p = 1.0, np.array([1.0, -2.0]), np.array([2.0, 1.0]) / 3
    if external:
        s, p = np.array([-1.0, 99.0]), np.array([99.0, 1.0]) / 100
        size = -98.0 * (shock @ C @ shock) / (level @ C @ shock)
    Y = size * level + s[:, None] * shock
    T = np.sum(Y * (Y @ C), axis=1)
    variance = p @ (T - p @ T) ** 2
    c = dict(units=units, kernels=kernels)
    _, fallback, options = _block_inputs(c, rec, Y)
    assert fallback.sum() == (stayers == 1)                  # alone it identifies the control
    Yu, terms = options("firm")
    plan = PS.build_plan(units, X, P)
    out = PS.estimate(Yu, kernels["firm"], plan, np.zeros(units.n), units.mass, **terms,
                      changes=PS.Changes(kernels["firm"], plan, units))
    assert p @ out["estimate"] >= variance > 0.0


def test_a_movers_part_that_is_not_positive_is_replaced_beside_the_blocks():
    # A sparse panel whose stayers' errors are correlated within a job. In some draws the movers' part
    # of the covariance's estimate is not positive while the stayers' squares make the sum positive.
    # The sum was reported then: less than the squares alone, and far too small.
    w, f, _ = PD.synthetic_panel(3, 90, 22)
    units = PS.collapse(w, f)
    X, _, kernels, P = PS.design(w, f, units)
    plan, maker, root = PS.build_plan(units, X, P), 1.0 - np.diag(P), np.sqrt(units.mass)
    rng, W, R = np.random.RandomState(9), int(w.max()) + 1, 120
    mu = (0.3 * rng.standard_normal(W)[units.worker] + 0.15 * rng.standard_normal(22)[units.firm]) * root
    e = rng.standard_normal((R, units.n)) * root ** 0.5
    for g in PS.stayer_groups(units):
        e[:, g] = np.sqrt(0.5) * (rng.standard_normal((R, 1)) + rng.standard_normal((R, len(g))))
    Y = mu + 0.17 * e
    residual = Y - Y @ P.T
    fit = REF.pinv_sym(X.T @ X) @ X.T
    d = PS.stayer_deviations(units, residual, (Y @ fit.T)[:, :W])
    lead = X[:, W:] @ fit[W:, 0]                             # a direction with weight on stayers too
    for k in ("sorting", "worker"):
        options = dict(left_out=(residual / maker, maker))
        out = PS.estimate(Y, kernels[k], plan, np.zeros(units.n), units.mass, blocks=d, **options)
        value, code = PS.reported_variance(out)
        movers = out["estimate"] - out["stayers"]
        first = out["first_E"] + out["first_N"] + out["first_D"] + out["stayers"]
        masked = (movers <= 0) & (out["estimate"] > 0)
        assert masked.sum() >= 2 and np.array_equal(code > 0, movers <= 0)
        assert np.array_equal(value[code == 0], movers[code == 0] + out["stayers"][code == 0])
        assert np.all(value[masked] >= first[masked]) and np.all(value >= out["stayers"])
        assert np.all(out["estimate"][masked] < out["stayers"][masked] + 1e-15)
        assert np.all(value[masked] > out["estimate"][masked])
        # Independent records have no squares, and the rule is the one before.
        records = PS.estimate(Y, kernels[k], plan, np.zeros(units.n), units.mass, **options)
        value, code = PS.reported_variance(records)
        first = records["first_E"] + records["first_N"] + records["first_D"]
        assert np.array_equal(value, np.where(records["estimate"] > 0, records["estimate"],
                                              np.where(first > 0, first, records["conservative"])))
        # The matrix with a leading score: judged for the movers' part, the stayers' part added.
        q = PS.estimate(Y, kernels[k], plan, np.zeros(units.n), units.mass, blocks=d, lead=lead, **options)
        leave_out = np.sum(np.where(units.mover, lead**2, 0.0) * Y * residual / maker, axis=1)
        matrix, code = PS.leading_matrix(q, leave_out)
        stayers = np.stack([q["g11"], q["g12"], q["stayers"]])
        assert np.all(code[q["estimate"] <= q["stayers"]] == 2) and (code == 2).any() and (code == 0).any()
        part = matrix - stayers
        assert np.all(part[0] >= -1e-12 * matrix[0]) and np.all(part[2] > 0)
        bound = code == 2
        assert np.allclose(matrix[1:, bound], np.stack([q["f12"], q["f22"]])[:, bound], rtol=1e-12)
        assert np.allclose(matrix[0, code == 0], (leave_out + q["g11"])[code == 0], rtol=1e-12)


# --------------------------------------------------------------------------------------------
# Two-match workers and two-record stayers without a condition on the errors' moments
# --------------------------------------------------------------------------------------------

class _Small:
    """A small panel from the firms of every worker, and its estimates under the package's rules."""

    def __init__(self, rows):
        w = np.repeat(np.arange(len(rows)), [len(r) for r in rows])
        self.units = units = PS.collapse(w, np.concatenate(rows))
        X, _, self.kernels, self.P = PS.design(w, np.concatenate(rows), units)
        self.plan = PS.build_plan(units, X, self.P)
        self.reroute = PS.Reroute(units, X, self.plan)
        self.fit = REF.pinv_sym(X.T @ X) @ X.T
        self.maker = 1.0 - np.diag(self.P)

    def estimate(self, Y, k, blocks=False, C=None, **options):
        units, residual = self.units, Y - Y @ self.P.T
        effect = (Y @ self.fit.T)[:, : int(units.worker.max()) + 1]
        return PS.estimate(Y, self.kernels[k] if C is None else C, self.plan, np.zeros(units.n), units.mass,
                           left_out=(residual / self.maker, self.maker), reroute=self.reroute,
                           blocks=PS.stayer_deviations(units, residual, effect) if blocks else None, **options)

    def law(self, seed):
        """Means, and all outcomes of independent two-point errors with their probabilities."""
        rng, units = np.random.RandomState(seed), self.units
        n = units.n
        p = np.where(rng.rand(n) < 0.3, 0.5, np.clip(1 / (1 + np.exp(1.8 * rng.standard_normal(n))), 0.02, 0.98))
        scale = np.exp(0.7 * rng.standard_normal(n))
        level = np.exp(rng.standard_normal())
        alpha = level * rng.standard_normal(units.worker.max() + 1)
        psi = 0.4 * level * rng.standard_normal(units.firm.max() + 1)
        root = np.sqrt(units.mass)
        mu = root * (alpha[units.worker] + psi[units.firm])
        mu -= root * (root @ mu) / units.mass.sum()
        S = np.array(np.meshgrid(*[[0.0, 1.0]] * n, indexing="ij")).reshape(n, -1).T
        return mu + scale * (S - p) / np.sqrt(p * (1 - p)), np.prod(np.where(S > 0, p, 1 - p), axis=1)


# Three laws each: those where the symmetric rule falls shortest among 400 seeds, and the one with the
# smallest ratio of the other rule.
_LAWS = {"movers": ([[0, 1]] * 4, (396, 58, 70)),
         "stayer of four": ([[0, 1]] * 3 + [[0] * 4], (335, 167, 74)),
         "stayers of two": ([[0, 1]] * 3 + [[0, 0], [1, 1]], (335, 167, 165))}


@pytest.mark.parametrize("name", list(_LAWS))
def test_the_rule_for_two_matches_needs_no_condition_on_the_errors(name):
    # The exact expectation over every outcome of independent two-point errors, skewed and symmetric,
    # with unequal variances and arbitrary means: at least the variance under "bound", with
    # independent records of a stayer and with blocks, and below it under "symmetric".
    rows, seeds = _LAWS[name]
    p = _Small(rows)
    for blocks in (False, True) if len(rows) > 3 and "stayer" in name else (False,):
        lowest = {"symmetric": np.inf, "bound": np.inf}
        for k in ("worker", "sum"):
            for seed in seeds:
                Y, prob = p.law(seed)
                T = np.sum((Y @ p.kernels[k]) * Y, axis=1)
                variance = prob @ (T - prob @ T) ** 2
                for rule in lowest:
                    ratio = prob @ p.estimate(Y, k, blocks, twomatch=rule)["estimate"] / variance
                    lowest[rule] = min(lowest[rule], ratio)
        assert lowest["symmetric"] < 0.8 and lowest["bound"] > 1.1, (blocks, lowest)


@pytest.mark.parametrize("q, larger, kept", [(0.1, 0.98987, 1.20614), (0.2, 0.95368, 1.40553)])
def test_the_larger_square_alone_is_kept_only_for_loads_of_one_sign(q, larger, kept):
    # Four movers (AB, ABC, ABC, BC) and errors in the first one's matches only, at zero and one less
    # their probabilities q and 1 - q; the other outcomes give the two loads the means C_ab and -C_ab.
    # The mean of the estimate over the variance of the sum is below one with the larger square of the two
    # matches in every outcome. The rule drops no square here, since the loads have opposite signs.
    rows = [[0, 1], [0, 1, 2], [0, 1, 2], [1, 2]]
    p = _Small(rows)
    X = PS.design(np.repeat(np.arange(4), [len(r) for r in rows]), np.concatenate(rows), p.units)[0]
    C = p.kernels["sum"]
    mu = X @ np.linalg.lstsq(C[[0, 1]] @ X, C[0, 1] * np.array([1.0, -1.0]), rcond=None)[0]
    Y = np.repeat(mu[None], 4, axis=0)
    Y[:, 0] += [-q, -q, 1 - q, 1 - q]
    Y[:, 1] += [q - 1, q, q - 1, q]
    prob = np.outer([1 - q, q], [q, 1 - q]).ravel()
    T = np.sum((Y @ C) * Y, axis=1)
    variance = prob @ (T - prob @ T) ** 2
    rule = p.estimate(Y, "sum", twomatch="bound")
    both = p.estimate(Y, "sum", twomatch="bound", varies=np.ones(p.units.n, bool))
    change = 2.0 * (Y @ C)[:, :2] * ((Y - Y @ p.P.T) / p.maker)[:, :2]
    least = both["estimate"] - np.min(change ** 2, axis=1)
    ratio = [prob @ x / variance for x in (least, rule["estimate"], both["estimate"])]
    assert np.allclose(ratio, [larger, kept, kept], atol=1e-5), ratio


def test_matches_within_which_a_control_varies_keep_both_squares():
    # Outcomes that move only within two matches of one worker, by the load w and independent signs: the
    # variance of the estimate is 8 w^2, the mean of the two squares, and the larger one alone wherever the
    # changes have opposite signs has the mean 6 w^2.
    p = _Small([[0, 0, 1, 1]] * 4)
    units, w = p.units, 0.3
    within = np.zeros((4, units.n))
    within[:, :2] = w * np.array([[1, 1], [1, -1], [-1, 1], [-1, -1]])
    zero = np.zeros((4, units.n))
    for varies, ratio in ((None, 1.0), (np.arange(units.n) == 1, 1.0), (np.zeros(units.n, bool), 0.75)):
        out = p.estimate(zero, "sum", twomatch="bound", within=within, varies=varies)
        assert np.isclose(out["estimate"].mean(), ratio * 8 * w ** 2, rtol=1e-12)
    Z = np.array([[0, 1, 1, 1] * 4, [2, 2, 5, 5] * 4]).T
    assert PS.varying_units(units, Z).tolist() == [True, False] * 4


# Weights on the worker variance, the firm variance and the covariance.
_COMBINATIONS = [(1.0, -1.0, 0.0), (1.0, 0.0, -4.0), (0.0, 1.0, -2.0), (0.0, 1.0, 3.0)]


@pytest.mark.parametrize("name", [*_LAWS, "three matches"])
def test_a_combination_of_the_components_has_the_rules_of_the_sum(name):
    # A linear combination of the components is one quadratic form with the combination of their
    # kernels. The exact expectation of its variance estimate over two-point errors, under either
    # rule for two matches and for the stayers, is at least the exact variance under "bound". A
    # combination without the worker variance joins no two matches of a worker: it has one rule, which
    # needs no condition on the errors. With it "symmetric" can fall short.
    rows, seeds = _LAWS.get(name, ([[0, 1]] * 2 + [[0, 1, 2], [1, 2]] + [[0, 0]], (3, 4, 5)))
    p, seeds = _Small(rows), seeds[:2]
    primitive = [p.kernels[k] for k in ("worker", "firm", "sorting")]
    lowest = {True: np.inf, False: np.inf}
    for blocks in (False, True):
        for weights in _COMBINATIONS:
            C = sum(w * K for w, K in zip(weights, primitive))
            for seed in seeds:
                Y, prob = p.law(seed)
                T = np.sum((Y @ C) * Y, axis=1)
                variance = prob @ (T - prob @ T) ** 2
                bound, symmetric = (prob @ p.estimate(Y, None, blocks, C=C, twomatch=rule)["estimate"] / variance
                                    for rule in ("bound", "symmetric"))
                assert bound >= 1.0 - 1e-10, (weights, blocks, seed, bound)
                joins = weights[0] != 0.0
                assert joins or bound == symmetric
                lowest[joins] = min(lowest[joins], symmetric)
    assert lowest[False] >= 1.0 - 1e-10
    assert name == "three matches" or lowest[True] < 0.8, lowest
    # And the combination (1, 1, 2) is the sum.
    assert np.allclose(sum(w * K for w, K in zip((1.0, 1.0, 2.0), primitive)), p.kernels["sum"], atol=1e-14)


def test_the_matrix_with_a_leading_score_needs_no_condition_either():
    # The same expectations for the covariance matrix of a score w'y and y'Cy: the mean of the
    # estimate less the matrix is positive semidefinite under "bound", not under "symmetric".
    p = _Small(_LAWS["stayers of two"][0])
    w = np.random.RandomState(3).standard_normal(p.units.n)
    lowest = {"symmetric": np.inf, "bound": np.inf}
    for k in ("worker", "sum"):
        for seed in (335, 167):
            Y, prob = p.law(seed)
            Z = np.stack([Y @ w, np.sum((Y @ p.kernels[k]) * Y, axis=1)])
            Z = Z - (Z @ prob)[:, None]
            truth = (Z * prob) @ Z.T
            scale = np.sqrt(np.diag(truth))
            for rule in lowest:
                out = p.estimate(Y, k, twomatch=rule, lead=w)
                mean = [prob @ out[x] for x in ("s11", "s12", "estimate")]
                excess = np.array([[mean[0], mean[1]], [mean[1], mean[2]]]) - truth
                lowest[rule] = min(lowest[rule], np.linalg.eigvalsh(excess / np.outer(scale, scale))[0])
                # The bound with one squared residual per unit has the same squares for these cells.
                assert np.all(out["f11"] * out["f22"] - out["f12"] ** 2 > -1e-9 * out["f11"] * out["f22"])
    assert lowest["bound"] > -1e-10 and lowest["symmetric"] < -0.1, lowest


def test_two_matches_enter_with_the_change_of_the_statistic():
    # Literal replacement of either match's outcome by its prediction from the fit without it, also
    # for a kernel with a diagonal; the pair term does not change with the rule.
    p = _Small([[0, 1, 1], [0, 0, 1], [0, 1], [0, 1, 1, 1]])
    rng = np.random.RandomState(6)
    y = rng.standard_normal(p.units.n)
    left = (y - p.P @ y) / p.maker
    dropped = 0
    for k in ("worker", "sum"):
        hollow = p.kernels[k]
        for C in (hollow, hollow + np.diag(0.3 * np.abs(hollow).max() * rng.standard_normal(p.units.n))):
            out = {rule: p.estimate(y[None], k, C=C, twomatch=rule) for rule in ("bound", "symmetric")}
            change = np.array([y @ C @ y - z @ C @ z for z in y - np.diag(left)])
            pairs = change[np.stack([p.plan.cell_a, p.plan.cell_b])]
            # Of two changes of opposite sign the larger square alone.
            square = np.where(np.prod(pairs, 0) < 0, np.max(pairs ** 2, 0), np.sum(pairs ** 2, 0))
            dropped += int(np.sum(np.prod(pairs, 0) < 0))
            assert np.isclose(out["bound"]["first_D"][0], np.sum(square), rtol=1e-10)
            both = p.estimate(y[None], k, C=C, twomatch="bound", varies=np.ones(p.units.n, bool))
            assert np.isclose(both["first_D"][0], np.sum(change ** 2), rtol=1e-10)
            assert out["bound"]["pair"][0] == out["symmetric"]["pair"][0]
    assert 0 < dropped < 4 * len(p.plan.cell_a), dropped
    # The firm variance has no entry between the two matches and one rule.
    out = [p.estimate(y[None], "firm", twomatch=rule)["estimate"][0] for rule in ("bound", "symmetric")]
    assert out[0] == out[1]
    with pytest.raises(ValueError, match="twomatch"):
        p.estimate(y[None], "sum", twomatch="independent")


@pytest.mark.parametrize("case", ["skewed movers", "two-point movers", "skewed stayers"])
def test_the_outside_reviews_two_match_counterexamples_are_covered(case):
    # 100 movers from A to B with errors skewed against the worker's level, or symmetric with two
    # points; and stayers with two records skewed against their level beside three movers without
    # error.
    rng, K = np.random.RandomState(5), 100
    side = np.repeat((-1.0) ** np.arange(K), 2)
    if case == "skewed stayers":
        p = _Small([[0, 1]] * 3 + [[0, 0]] * K)
        noise = np.concatenate([np.zeros(6), side])
    else:
        p, noise = _Small([[0, 1]] * K), side
    skewed = case != "two-point movers"
    Y = (2.0 * (rng.rand(60, len(noise)) < (0.125 if skewed else 0.5)) - (0.9 if skewed else 1.0)) * noise
    mu, v = -0.65 * noise * skewed, (0.4375 if skewed else 1.0) * noise ** 2
    variance = PS.true_variance(p.kernels["sum"], mu, v)[0]
    ratio = {rule: p.estimate(Y, "sum", twomatch=rule)["estimate"] / variance for rule in ("symmetric", "bound")}
    error = {rule: x.std(ddof=1) / np.sqrt(len(x)) for rule, x in ratio.items()}
    assert ratio["symmetric"].mean() + 4.0 * error["symmetric"] < 0.3
    assert ratio["bound"].mean() - 4.0 * error["bound"] > 2.5


# --------------------------------------------------------------------------------------------
# Several choices of the prediction sets, averaged
# --------------------------------------------------------------------------------------------

class _Choices(_Small):
    """The estimates of a small panel under several choices of the prediction sets."""

    def __init__(self, rows, count, seed=1):
        super().__init__(rows)
        w = np.repeat(np.arange(len(rows)), [len(r) for r in rows])
        self.X = PS.design(w, np.concatenate(rows), self.units)[0]
        self.plans = PS.choice_plans(self.units, self.X, self.P, count, seed)

    def estimates(self, Y, C, firm=False, blocks=False, plans=None, **options):
        units, residual = self.units, Y - Y @ self.P.T
        effect = (Y @ self.fit.T)[:, : int(units.worker.max()) + 1]
        return [PS.estimate(Y, C, plan, np.zeros(units.n), units.mass, left_out=(residual / self.maker, self.maker),
                            twomatch="bound", reroute=None if firm else PS.Reroute(units, self.X, plan),
                            changes=PS.Changes(C, plan, units) if firm else None,
                            blocks=PS.stayer_deviations(units, residual, effect) if blocks else None, **options)
                for plan in (self.plans if plans is None else plans)]


def _tied_panels():
    # Paths of equal length between A and B, and movers with three matches.
    return ([[0, 1]] * 3 + [[0, 2], [1, 2], [1, 2]], [[0, 1], [0, 1, 2], [0, 2], [1, 2], [0, 2]])


def test_the_first_choice_is_the_plan_and_equal_choices_change_nothing(panel):
    units, X, P = panel["units"], panel["X"], panel["P"]
    plans = PS.choice_plans(units, X, P, 3, seed=4)
    assert all(np.array_equal(getattr(plans[0], x), getattr(panel["plan"], x)) for x in ("P1", "P2", "PI1", "PI2", "case"))
    assert np.any(plans[1].P1 != plans[0].P1) and np.any(plans[2].P1 != plans[1].P1)
    again = PS.choice_plans(units, X, P, 3, seed=4)
    assert all(np.array_equal(a.P1, b.P1) for a, b in zip(plans, again))
    Y = panel["mu"] + np.sqrt(panel["v"]) * np.random.RandomState(8).standard_normal((3, units.n))
    residual, effect = Y - Y @ P.T, (Y @ (REF.pinv_sym(X.T @ X) @ X.T).T)[:, : int(units.worker.max()) + 1]
    lead = np.random.RandomState(3).standard_normal(units.n) / np.sqrt(units.n)
    for k in PS.COMPONENTS:
        for options in ({}, {"lead": lead}):
            one = PS.estimate(Y, panel["kernels"][k], plans[0], np.zeros(units.n), units.mass, twomatch="bound",
                              blocks=PS.stayer_deviations(units, residual, effect), **options)
            assert PS.average_estimates([one]) is one
            same = PS.average_estimates([one] * 4)
            for a, b in ((same, one), (same, PS.average_estimates([one]))):
                assert all(np.allclose(a[x], b[x], rtol=1e-14, atol=0) for x in a if x not in ("blocks", "branch_a_share"))
                assert np.allclose(PS.reported_variance(a)[0], PS.reported_variance(b)[0], rtol=1e-14)


@pytest.mark.parametrize("rows, blocks", [(_tied_panels()[0], False), (_tied_panels()[1], False),
                                          ([[0, 1]] * 2 + [[0, 1, 2], [1, 2]] + [[0, 0]], True)])
def test_the_average_over_choices_keeps_the_mean_and_replaces_less(rows, blocks):
    # Exact expectations over every outcome of independent two-point errors, for the four components and
    # two further combinations. The mean of the averaged estimate is the average of the means of the
    # choices, all at least the variance; what is reported replaces once and is never below the average.
    # In most cells its mean is below that of replacing for every choice; no inequality orders the two.
    p, lower = _Choices(rows, 3), []
    primitive = [p.kernels[k] for k in ("worker", "firm", "sorting")]
    kernels = dict(p.kernels, **{str(c): sum(a * K for a, K in zip(c, primitive)) for c in ((1.0, -1.0, 0.0), (0.0, 1.0, -2.0))})
    moved = 0.0
    for k, C in kernels.items():
        for seed in (0, 1):
            Y, prob = p.law(seed)
            T = np.sum((Y @ C) * Y, axis=1)
            variance = prob @ (T - prob @ T) ** 2
            outs = p.estimates(Y, C, k == "firm", blocks)
            raw = np.array([prob @ out["estimate"] for out in outs]) / variance
            each = np.array([prob @ PS.reported_variance(out)[0] for out in outs]) / variance
            mean = PS.average_estimates(outs)
            once = PS.reported_variance(mean)[0]
            assert np.isclose(prob @ mean["estimate"] / variance, raw.mean(), rtol=1e-12)
            assert raw.min() >= 1.0 - 1e-10, (k, seed, raw)
            assert np.all(once >= mean["estimate"] - 1e-12 * np.abs(mean["estimate"]))
            lower.append(prob @ once / variance <= each.mean() * (1.0 + 1e-12))
            moved = max(moved, np.ptp(raw))
    assert moved > 0.1 and np.mean(lower) >= 0.75, (moved, lower)


def test_the_averaged_matrix_of_a_leading_score_covers_every_combination():
    # The 11, 12 and 22 entries are averaged; every choice's mean less the true matrix is positive
    # semidefinite, and so is that of the average, which leading_matrix takes as one estimate.
    p = _Choices(_tied_panels()[0], 4)
    w = np.random.RandomState(3).standard_normal(p.units.n)
    for k in ("worker", "sum"):
        Y, prob = p.law(1)
        Z = np.stack([Y @ w, np.sum((Y @ p.kernels[k]) * Y, axis=1)])
        Z = Z - (Z @ prob)[:, None]
        truth, outs = (Z * prob) @ Z.T, p.estimates(Y, p.kernels[k], lead=w)
        scale, lowest = np.sqrt(np.diag(truth)), []
        for out in (*outs, PS.average_estimates(outs)):
            s11, s12, s22 = (prob @ out[x] for x in ("s11", "s12", "estimate"))
            lowest.append(np.linalg.eigvalsh((np.array([[s11, s12], [s12, s22]]) - truth) / np.outer(scale, scale))[0])
        assert min(lowest) > -1e-10 and lowest[-1] >= min(lowest[:-1]) - 1e-12, lowest
        mean = PS.average_estimates(outs)
        matrix, code = PS.leading_matrix(mean, np.mean([out["s11"] for out in outs], axis=0))
        assert set(code) <= {0, 1, 2} and np.allclose(matrix[2, code < 2], mean["estimate"][code < 2])
    with pytest.raises(ValueError, match="same terms"):
        PS.average_estimates([])


# --------------------------------------------------------------------------------------------
# The square of a contrast with one prediction, with fitted controls
# --------------------------------------------------------------------------------------------

def _clean_one_path(plan):
    """Zeros for the rounding noise of the dense one-prediction rows, which counts as support."""
    for c in np.flatnonzero(~plan.cell_two):
        plan.PI1[c] = plan.PI2[c] = np.where(np.abs(plan.PI1[c]) > 1e-10, plan.PI1[c], 0.0)
    return plan


def test_the_coefficients_without_a_worker_are_those_of_the_fit_to_the_others():
    # Year dummies, and a control drawn per record, that vary within matches on a sparse panel; the
    # downdate against the literal refit, and a choice that does not see the worker's outcomes.
    w, f, year, rng = PD.synthetic_panel_years(3, 90, 22)
    Z = np.column_stack([year == t for t in range(1, 6)] + [rng.standard_normal(len(w))]).astype(float)
    units = PS.collapse(w, f)
    X, targets, _, P = PS.design(w, f, units)
    plan, maker = _clean_one_path(PS.build_plan(units, X, P)), 1.0 - np.diag(P)
    rec = PS.record_design(w, f, units, Z, targets)
    XJ, p, Zu = np.hstack([rec.X0, Z]), Z.shape[1], rec.E.T @ Z
    one = np.flatnonzero(~plan.cell_two & units.mover[plan.cell_a])
    assert len(one) >= 4 and (units.mass[plan.cell_a[one]] > 1).any()

    def choice(y):
        moved, defined = PS.coefficients_without_worker(units, plan, y, rec, maker)
        assert defined[one].all()
        net = (y - Z @ (rec.H.T @ y)) @ rec.E
        return moved[0], PS.contrast_choice(units, plan, net, maker, Zu, moved, defined)[0]

    taken = []
    for draw in range(6):
        y = 0.3 * rng.standard_normal(len(w)) + 0.15 * rng.standard_normal(22)[f] + Z @ rng.standard_normal(p)
        moved, own = choice(y)
        taken += own[one].tolist()
        for k in one:
            rest = w != units.worker[plan.cell_a[k]]
            beta = np.linalg.lstsq(XJ[rest], y[rest], rcond=None)[0]
            assert np.allclose(y @ rec.H - moved[k], beta[-p:], atol=1e-8)
            other = y + np.where(rest, 0.0, 5.0 * rng.standard_normal(len(y)))
            again, same = choice(other)
            assert np.allclose(other @ rec.H - again[k], beta[-p:], atol=1e-8)
            assert same[k] == own[k]
    assert 0 < sum(taken) < len(taken)


def test_the_pair_term_beside_joint_loads_takes_out_no_more_than_they_hold():
    # The outside review's example: 100 movers between two firms, a control (s + 1/8)(1, -1) with s = -1 for the
    # first half and 1 for the others, and sign errors in one record of each of the last two. The first term
    # has the loads of the joint estimate; the pair term had the two-way kernel.
    M = 100
    w, f = np.repeat(np.arange(M), 2), np.tile([0, 1], M)
    units = PS.collapse(w, f)
    X, targets, kernels, P = PS.design(w, f, units)
    plan, maker, C = PS.build_plan(units, X, P), 1.0 - np.diag(P), kernels["firm"]
    Z = (np.repeat(np.where(np.arange(M) < M // 2, -0.875, 1.125), 2) * np.tile([1.0, -1.0], M))[:, None]
    rec = PS.record_design(w, f, units, Z, targets)
    Y = np.zeros((4, 2 * M))
    Y[:, [-4, -2]] = [[1, 1], [1, -1], [-1, 1], [-1, -1]]
    loads = Y @ rec.kernels["firm"]
    variance = np.var(np.sum(loads * Y, axis=1))
    Yu, a, within = PS.record_terms(Y, loads, rec, center="sample")
    joint = PS.joint_pair_kernel(rec, units, plan, "firm", C)
    assert np.allclose(PS.lift_contrasts(C, plan), C, atol=1e-12)
    ratio = [PS.estimate(Yu, C, plan, np.zeros(units.n), units.mass, shift=a - Yu @ C, within=within, pair_kernel=kernel,
                         changes=PS.Changes(kernel, plan, units), left_out=((Yu - Yu @ P.T) / maker, maker),
                         twomatch="bound")["estimate"].mean() / variance for kernel in (C, joint)]
    assert np.allclose(ratio, [0.39198, 1.05286], atol=2e-5), ratio
    other = joint.copy()
    other[0, 1] += 1.0
    with pytest.raises(ValueError, match="two units of a cell"):
        PS.estimate(Yu, C, plan, np.zeros(units.n), units.mass, pair_kernel=other)


def test_a_control_does_not_take_a_movers_own_error_out_of_its_square():
    # The outside review's example: two AB movers and 82 BC movers, one control, and shocks in the first mover's A
    # record and, a tenth of the size, in the last one's B record. The fitted coefficient moves with the first
    # shock by just as much as takes it out of the mover's contrast net of the control, whose square was the
    # mover's part of the variance. The four outcomes are equally likely; the entries are the mean estimate over
    # the exact variance, for the sum and with both squares of the two matches as well (varies).
    n, q, h = 82, 0.8, 0.001
    total = (n - 2) / q + q
    z = [total + q, total - q] + [1.0, -1.0] * (n // 2 - 1) + [0.0, 0.0]
    w, f = np.repeat(np.arange(n + 2), 2), np.array([0, 1] * 2 + [1, 2] * n)
    Z = np.kron(z, [0.5, -0.5])[:, None]
    Y = np.zeros((4, len(w)))
    Y[:, 0], Y[:, 1], Y[:, -2] = 1.0 + h * np.array([1, 1, -1, -1]), 1.0, 0.1 * h * np.array([1, -1, 1, -1])
    units = PS.collapse(w, f)
    X, targets, kernels, P = PS.design(w, f, units)
    plan, maker = _clean_one_path(PS.build_plan(units, X, P)), 1.0 - np.diag(P)
    rec = PS.record_design(w, f, units, Z, targets)
    variance = np.var(np.sum((Y @ rec.kernels["sum"]) * Y, axis=1))
    loads = PS.joint_loads(Y, rec, "sum", PS.joint_blocks(rec, units)["sum"])
    Yu, a, within = PS.record_terms(Y, loads, rec, center="sample")
    moved, defined = PS.coefficients_without_worker(units, plan, Y, rec, maker)
    choice = PS.contrast_choice(units, plan, Yu, maker, rec.E.T @ Z, moved, defined)
    own = PS.contrast_without_worker(plan, Yu, rec.E.T @ Z, moved)
    # The contrast of the raw wages less that of the control at the coefficient of the literal refit.
    XJ, rest = np.hstack([rec.X0, Z]), w != 0
    beta = np.linalg.lstsq(XJ[rest], Y[:, rest].T, rcond=None)[0][-1]
    assert choice[:, 0].all()
    assert np.allclose(own[:, 0], np.sqrt(0.5) * (Y[:, 0] - Y[:, 1] - z[0] * beta), atol=1e-12)
    ratio = [PS.estimate(Yu, kernels["sum"], plan, np.zeros(units.n), units.mass, shift=a - Yu @ kernels["sum"], within=within,
                         varies=np.full(units.n, both), left_out=((Yu - Yu @ P.T) / maker, maker), choice=choice,
                         own_value=value, twomatch="bound")["estimate"].mean() / variance
             for value, both in ((None, True), (own, True), (own, False))]
    assert np.allclose(ratio, [0.000288, 2.0, 1.001], rtol=2e-3), ratio


@pytest.mark.parametrize("movers, p, before, after", [
    (3, 0.1, 0.22435, 1.11986), (3, 0.01, 0.02174, 1.0068), (100, 0.1, 0.22343, 1.12334), (100, 0.01, 0.0202, 1.0101)])
def test_a_choice_that_leaks_through_the_controls_keeps_the_bound_no_more(movers, p, before, after):
    # The outside review's example: AB, AB and BC movers with one control, and one stochastic
    # outcome, the first AB mover's wage x, one with probability 1 - p. No prediction of the pooled BC
    # contrasts uses AB, but the fitted coefficient holds x, and the choice took the contrast itself
    # in the rare outcome.
    z = np.r_[0.05, -0.05, [1.0, -1.0, 0.0] if movers == 3 else np.tile([1.0, -1.0], movers // 2)]
    w, f = np.repeat(np.arange(len(z)), 2), np.array([0, 1] * 2 + [1, 2] * movers)
    units = PS.collapse(w, f)
    X, targets, kernels, P = PS.design(w, f, units)
    plan, maker = _clean_one_path(PS.build_plan(units, X, P)), 1.0 - np.diag(P)
    rec = PS.record_design(w, f, units, np.kron(z, [0.5, -0.5])[:, None], targets)
    Y = np.zeros((2, len(w)))
    Y[:, 0], Y[:, 2], Y[:, 4::2] = [1.0, 0.0], 1.0 - p, 0.0075 if movers == 3 else 0.15 * 0.05 / (movers / 2)
    prob = np.array([1.0 - p, p])
    T = np.sum((Y @ rec.kernels["firm"]) * Y, axis=1)
    variance = p * (1.0 - p) * (T[0] - T[1]) ** 2
    loads = PS.joint_loads(Y, rec, "firm", PS.joint_blocks(rec, units)["firm"])
    Yu, a, within = PS.record_terms(Y, loads, rec, center="sample")
    # The BC movers whose control takes the whole variation are flagged for its leverage.
    flagged = np.repeat(np.r_[False, False, np.full(movers, movers == 3)], 2)
    moved, defined = PS.coefficients_without_worker(units, plan, Y, rec, maker)
    Zu = rec.E.T @ rec.Z
    ratio = []
    for choice in (PS.contrast_choice(units, plan, Yu, maker), PS.contrast_choice(units, plan, Yu, maker, Zu, moved, defined)):
        out = PS.estimate(Yu, kernels["firm"], plan, np.zeros(units.n), units.mass, shift=a - Yu @ kernels["firm"],
                          within=within, changes=PS.Changes(kernels["firm"], plan, units), flagged=flagged,
                          bound=loads * (Y @ rec.R.T), left_out=((Yu - Yu @ P.T) / maker, maker), choice=choice)
        ratio.append(prob @ out["estimate"] / variance)
    assert np.allclose(ratio, [before, after], atol=6e-5)
