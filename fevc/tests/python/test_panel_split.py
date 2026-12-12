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
