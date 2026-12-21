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
    # With one record per unit the loads from the two-way objects and one joint ratio per unit
    # are those of fevc's joint kernel, built with the controls in every deleted fit; the loads
    # of the fixed-offset estimate are not.
    w, f, z, units, targets = _finding_three()
    rec = PS.record_design(w, f, units, z[:, None], targets, "joint", center=center)
    fo = PS.record_design(w, f, units, z[:, None], targets, "fixedoffset", center=center)
    ratio = PS.joint_ratios(rec, units)
    Y = 2.0 + 3.0 * z + np.random.RandomState(15).standard_normal((3, len(w)))
    for k in PS.COMPONENTS:
        exact = Y @ rec.kernels[k]
        scale = np.abs(exact).max()
        assert np.abs(PS.joint_loads(Y, rec, k, ratio[k], center) - exact).max() < 1e-10 * scale, k
        assert np.abs(Y @ fo.kernels[k] - exact).max() > 0.3 * scale, k


def test_joint_loads_with_controls_that_vary_within_a_match(controls):
    # Year dummies vary across the records of a match, and one ratio per unit describes the
    # correction of the unit sum alone: the loads are within 2 per cent of the joint kernel's and
    # have its sum of squares within 1 per cent. The fixed-offset loads lack the part along the
    # fitted controls.
    c = controls
    units = c["units"]
    rec = PS.record_design(c["w"], c["f"], units, c["Z"], c["targets"])
    fo = PS.record_design(c["w"], c["f"], units, c["Z"], c["targets"], "fixedoffset")
    ratio = PS.joint_ratios(rec, units)
    mu = c["mu0"] + 7.0 + c["Z"] @ (3.0 * c["delta"])
    for k in PS.COMPONENTS:
        exact = rec.kernels[k] @ mu
        mine = PS.joint_loads(mu, rec, k, ratio[k])[0]
        scale = np.abs(exact).max()
        assert np.abs(mine - exact).max() < 0.02 * scale, k
        assert abs(mine @ mine / (exact @ exact) - 1.0) < 0.01, k
        assert np.abs(fo.kernels[k] @ mu - exact).max() > 0.2 * scale, k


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
    ratio = PS.joint_ratios(rec, units)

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
        loads = PS.joint_loads(np.eye(len(w)), rec, k, ratio[k]).T
        assert np.abs(loads - CJ).max() < 1e-10 * np.abs(CJ).max()
        for d in (0.0, 1.0, 3.0, 10.0):
            mu = d * z
            V = 2 * np.sum(CJ**2) + 4 * np.sum((CJ @ mu) ** 2)
            assert expected_bound(loads, mu) >= V, (k, d)
        assert expected_bound(fo.kernels[k], 10.0 * z) < 0.1 * V, k
