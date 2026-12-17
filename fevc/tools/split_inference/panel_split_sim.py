"""Monte Carlo driver for the dense panel split-sample reference (development).

A run draws one synthetic panel (panel_design), a known wage model and repeated outcome draws.
For each of the four components it records the exact variance V of the leave-out estimate, the
mean of the variance estimate over V, the mean standard error over the true standard deviation,
the share of non-positive estimates and the coverage of the 95 per cent normal interval, for
three treatments of the within-worker term Lambda:

    max     exact products where they exist, pair rules elsewhere (the estimator of the note);
    lamkss  pair rules only;
    nolam   no correction (no expectation bound for the worker variance and the sum);

and, with --kss, for the supplement's rules as written (centred squares).

    panel_split_sim.py run OUT.json --seed 1 --workers 600 --firms 60 --draws 400 --errors gauss
    panel_split_sim.py grid OUT_DIR --jobs 4      # the 13 runs behind docs/split_panel
    panel_split_sim.py table GRID_DIR OUT.tex     # Table 1 and the numbers quoted in the note

With controls (year dummies, optionally tenure in the match) the point estimate is fevc's own
(controls in every leave-out fit, centred correction outcome) and errors are drawn per record:

    panel_split_sim.py run-controls OUT.json --seed 1 --workers 600 --firms 60 --draws 400 --trend 0.10
    panel_split_sim.py grid OUT_DIR --controls    # the 10 runs with controls
    panel_split_sim.py table-controls GRID_DIR OUT.tex   # Table 2 and its quoted numbers

Errors: gauss | uniform | twopoint | skew (centred exponential) | skewlevel, skewneg (centred
exponential whose skewness has the sign of the worker effect, or the opposite sign).

All random numbers come from one RandomState(seed) in a fixed order (panel, wage model, checks if
requested, draws), so a record is reproduced exactly by its command. Dense matrices: a run with
about 2,400 units takes ten minutes.
"""

from __future__ import annotations

import argparse
import glob
import json
import os
import subprocess
import sys
import time

import numpy as np

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))

from split_inference import match_bounds as MB  # noqa: E402
from split_inference import panel_design as PD  # noqa: E402
from split_inference import panel_split as PS  # noqa: E402
from split_inference import reference as REF  # noqa: E402

CLASSES = ["SR", "S2", "M2y", "M2n", "M3y", "M3n"]
ERRORS = ["gauss", "uniform", "twopoint", "skew", "skewlevel", "skewneg"]
RULES = {"max": dict(rule="max"), "lamkss": dict(rule="max", lam="kss"), "nolam": dict(rule="max", lam=False)}

# The runs behind docs/split_panel: record name, seed, workers, firms, errors, extra options.
GRID = [
    ("g_s1_600_30_gauss", 1, 600, 30, "gauss", []),
    ("g_s1_600_60_gauss", 1, 600, 60, "gauss", ["--kss"]),
    ("g_s2_600_60_gauss", 2, 600, 60, "gauss", []),
    ("g_s1_600_120_gauss", 1, 600, 120, "gauss", []),
    ("g_s1_600_60_uniform", 1, 600, 60, "uniform", []),
    ("g_s1_600_60_twopoint", 1, 600, 60, "twopoint", []),
    ("g_s1_600_60_skew", 1, 600, 60, "skew", []),
    ("g_s1_600_60_skewlevel", 1, 600, 60, "skewlevel", []),
    ("g_s1_600_60_skewneg", 1, 600, 60, "skewneg", []),
    ("g_s1_600_30_skew", 1, 600, 30, "skew", []),
    ("g_s1_600_30_skewneg", 1, 600, 30, "skewneg", []),
    ("g_s1_600_120_skewneg", 1, 600, 120, "skewneg", []),
    ("c_s1_600_60_gauss_samplecenter", 1, 600, 60, "gauss", ["--sample-center"]),
]
GRID_DRAWS = 400

# The runs with year dummies (run-controls): record name, seed, workers, firms, errors, options.
GRID_CONTROLS = [
    ("y_s1_600_60_t03_gauss", 1, 600, 60, "gauss", ["--trend", "0.03"]),
    ("y_s1_600_60_t03_d05_level_samplecenter_gauss", 1, 600, 60, "gauss",
     ["--trend", "0.03", "--drift", "0.05", "--level", "8", "--sample-center"]),
    ("y_s1_600_30_t10_d10_gauss", 1, 600, 30, "gauss", ["--trend", "0.10", "--drift", "0.10"]),
    ("y_s1_600_60_t10_d10_gauss", 1, 600, 60, "gauss", ["--trend", "0.10", "--drift", "0.10"]),
    ("y_s1_600_120_t10_d10_gauss", 1, 600, 120, "gauss", ["--trend", "0.10", "--drift", "0.10"]),
    ("y_s1_600_60_t10_d10_skew", 1, 600, 60, "skew", ["--trend", "0.10", "--drift", "0.10"]),
    ("y_s1_600_60_t30_gauss", 1, 600, 60, "gauss", ["--trend", "0.30"]),
    ("y_s1_600_60_t10_d10_fixedoffset_gauss", 1, 600, 60, "gauss",
     ["--trend", "0.10", "--drift", "0.10", "--nuisance", "fixedoffset"]),
    ("y_s1_600_60_t03_tenure05_gauss", 1, 600, 60, "gauss", ["--trend", "0.03", "--tenure", "0.05"]),
    ("y_s1_600_60_t03_tenure15_gauss", 1, 600, 60, "gauss", ["--trend", "0.03", "--tenure", "0.15"]),
]

TABLE_ROWS = [
    ("Dense, normal", "g_s1_600_30_gauss"),
    ("Medium, normal", "g_s1_600_60_gauss"),
    ("Medium (second panel), normal", "g_s2_600_60_gauss"),
    ("Sparse, normal", "g_s1_600_120_gauss"),
    ("Medium, uniform", "g_s1_600_60_uniform"),
    ("Medium, two-point", "g_s1_600_60_twopoint"),
    ("Medium, exponential", "g_s1_600_60_skew"),
    ("Medium, exponential, sign with worker", "g_s1_600_60_skewlevel"),
    ("Medium, exponential, sign against worker", "g_s1_600_60_skewneg"),
    ("Dense, exponential", "g_s1_600_30_skew"),
    ("Dense, exponential, sign against worker", "g_s1_600_30_skewneg"),
    ("Sparse, exponential, sign against worker", "g_s1_600_120_skewneg"),
]


def run(args):
    t0 = time.time()
    rules = dict(RULES)
    if args.kss:
        rules["kss"] = dict(rule="kss")
    w1, f1, rng = PD.synthetic_panel(args.seed, args.workers, args.firms)
    units = PS.collapse(w1, f1)
    X, targets, kernels, P = PS.design(w1, f1, units)
    plan = PS.build_plan(units, X, P, kmax=args.kmax, parallel=args.kmax > 2, pair_rule=args.pair_rule)
    n, nw, nf = units.n, w1.max() + 1, f1.max() + 1
    root = np.sqrt(units.mass)

    # Known wage model: unit means, then scaled coordinates.
    psi = 0.15 * rng.standard_normal(nf)
    first = np.zeros(nw, np.int64)
    first[w1[::-1]] = f1[::-1]
    alpha = 0.6 * psi[first] + 0.30 * rng.standard_normal(nw)
    mu = (alpha[units.worker] + psi[units.firm]) * root
    s2 = 0.03 * np.exp(0.5 * rng.standard_normal(n) - 0.125)
    vmean = np.where(units.mover, s2 * (args.rho + (1 - args.rho) / units.mass), s2)
    v = units.mass * vmean
    center = root * float(np.sum(mu * root) / np.sum(units.mass))   # design-fixed: the true grand mean

    res = {"seed": args.seed, "errors": args.errors, "rho": args.rho, "units": int(n), "workers": int(nw),
           "firms": int(nf), "records": int(len(w1)), "draws": args.draws,
           "units_by_class": {c: int((plan.cls == c).sum()) for c in CLASSES},
           "kmax": args.kmax, "mean_set_size": float(plan.set_sizes.mean()) if len(plan.set_sizes) else 0.0,
           "kernels": {}}

    if args.checks:
        # The unit kernel is the whole-match record kernel; the vectorized pair cases are KSS's.
        block = units.rec_unit
        Xr, _, _ = MB.two_way_design(w1, f1)
        yr = rng.standard_normal(len(w1))
        ybar = np.bincount(block, weights=yr, minlength=n) / units.mass
        worst = 0.0
        for k in PS.COMPONENTS:
            Cr, obstruction = MB.match_kernel(Xr, targets[k], block)
            t_rec = float(yr @ Cr @ yr)
            t_unit = float((root * ybar) @ kernels[k] @ (root * ybar))
            worst = max(worst, abs(t_rec - t_unit) / max(abs(t_rec), 1e-300), obstruction)
        res["check_unit_kernel_equals_record_kernel"] = worst
        if n <= 500:
            sup = REF.SplitSupport.__new__(REF.SplitSupport)
            sup.P1, sup.P2 = plan.P1, plan.P2
            sup.S1, sup.S2 = plan.P1 != 0, plan.P2 != 0
            sup.missing = ~sup.S2.any(axis=1)
            res["check_pair_cases_equal_reference"] = bool(
                (REF.pair_cases(sup, args.pair_rule) == plan.case).all())
    a, b = plan.cell_a, plan.cell_b

    z = rng.standard_normal((args.draws, n))
    if args.errors == "skew":
        z = rng.exponential(1.0, (args.draws, n)) - 1.0
    elif args.errors in ("skewlevel", "skewneg"):
        sign = np.where(alpha[units.worker] >= np.median(alpha), 1.0, -1.0)
        z = (sign if args.errors == "skewlevel" else -sign) * (rng.exponential(1.0, (args.draws, n)) - 1.0)
    elif args.errors == "uniform":
        z = rng.uniform(-np.sqrt(3.0), np.sqrt(3.0), (args.draws, n))
    elif args.errors == "twopoint":
        z = np.where(rng.rand(args.draws, n) < 0.5, 1.0, -1.0)
    Y = mu + np.sqrt(v) * z
    for k in PS.COMPONENTS:
        C = kernels[k]
        V, lin, quad = PS.true_variance(C, mu, v)
        theta = float(mu @ C @ mu)
        T = np.einsum("ri,ij,rj->r", Y, C, Y)
        cm = C @ mu
        info = {"theta": theta, "sd_over_theta": float(np.sqrt(V) / abs(theta)), "quadratic_share": quad / V,
                "var_T_over_V": float(T.var(ddof=1) / V),
                "within_pair_coefficient": float(np.abs(C[a, b]).max() / np.abs(C).max()) if len(a) else 0.0,
                "branch_load_gap": float(np.max(np.abs(np.abs(cm[a] / plan.ka) - np.abs(cm[b] / plan.kb)))
                                         / np.abs(cm).max()) if len(a) else 0.0,
                "linear_share_by_class": {c: float(lin[plan.cls == c].sum() / V) for c in CLASSES}}
        lam, dep = PS.second_order_terms(C, plan, v)
        info["lambda_abs_over_V"], info["cell_dependence_abs_over_V"] = lam / V, dep / V
        # Largest third-moment term of the bound for skewness +/-2 (exponential errors): sum |T_w|.
        k3 = 2.0 * v**1.5
        tw = 0.0
        for c in range(len(a)):
            best = 0.0
            for x, o, kx, ko in ((a[c], b[c], plan.ka[c], plan.kb[c]), (b[c], a[c], plan.kb[c], plan.ka[c])):
                best = max(best, abs(4 * cm[x] * C[a[c], b[c]] / (kx**2 * ko)) * (abs(ko) ** 3 * k3[o] + abs(kx) ** 3 * k3[x]))
            tw += best
        info["third_moment_abs_over_V_skew2"] = tw / V
        for rule, options in rules.items():
            est = PS.estimate(Y, C, plan, "sample" if args.sample_center else center, units.mass, **options)
            Vh = est["estimate"]
            cover = np.abs(T - theta) <= 1.959964 * np.sqrt(np.maximum(Vh, 0.0))
            Vf = np.where(Vh > 0, Vh, est["conservative"])
            cover_f = np.abs(T - theta) <= 1.959964 * np.sqrt(Vf)
            info[rule] = {
                "mean_over_V": float(Vh.mean() / V), "mcse": float(Vh.std(ddof=1) / np.sqrt(args.draws) / V),
                "sd_over_V": float(Vh.std(ddof=1) / V), "nonpositive": float(np.mean(Vh <= 0)),
                "se_ratio": float(np.sqrt(np.maximum(Vh, 0)).mean() / np.sqrt(V)),
                "coverage": float(cover.mean()), "coverage_with_fallback": float(cover_f.mean()),
                "conservative_over_V": float(est["conservative"].mean() / V),
                "first_E": float(est["first_E"].mean() / V), "first_N": float(est["first_N"].mean() / V),
                "first_D": float(est["first_D"].mean() / V), "pair": float(est["pair"].mean() / V),
                "first_D_raw": float(est["first_D_raw"].mean() / V),
                "first_D_unbiased_only": float(est["first_D_unbiased_only"].mean() / V),
                "pair_unbiased": float(est["pair_unbiased"].mean() / V),
                "pair_addback": float(est["pair_addback"].mean() / V)}
        info["oracle_coverage"] = float(np.mean(np.abs(T - theta) <= 1.959964 * np.sqrt(V)))
        res["kernels"][k] = info
    res["seconds"] = time.time() - t0
    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    with open(args.out, "w") as fh:
        json.dump(res, fh, indent=1)
    print(json.dumps({x: res[x] for x in res if x != "kernels"}))
    for k, i in res["kernels"].items():
        print("%-8s sd/theta %.3f quad %.2f VarT/V %.3f | C_ab %.1e gap %.1e | oracle cover %.3f" % (
            k, i["sd_over_theta"], i["quadratic_share"], i["var_T_over_V"], i["within_pair_coefficient"],
            i["branch_load_gap"], i["oracle_coverage"]))
        for rule in rules:
            m = i[rule]
            print("    %-7s E[Vhat]/V %.3f (mcse %.3f)  <=0 %.3f  SE x%.2f  cover %.3f" % (
                rule, m["mean_over_V"], m["mcse"], m["nonpositive"], m["se_ratio"], m["coverage"]))


def run_controls(args):
    """One panel with year dummies: the split-sample variance of fevc's joint point estimate.

    Records carry a calendar year; the wage model adds year effects (a trend and noise), an
    optional drift of the worker effects with the worker's first year, and a wage level. Errors
    are drawn per record: in a mover's match they share a component (correlation rho), a
    stayer's records are independent. The point estimate is fevc's (controls in every leave-out
    fit, outcome centred in the correction). Variants:
        max        record loads of the point estimate, outcomes net of the estimated controls;
        nocontrol  the estimator without controls applied to those outcomes (loads of the
                   two-way kernel, no within-unit term);
        oracle     true control coefficients and centre, mean loads of the point estimate added
                   as a fixed shift: the setting of the note's bound for a fixed load shift.
    """
    t0 = time.time()
    w1, f1, year, rng = PD.synthetic_panel_years(args.seed, args.workers, args.firms)
    units = PS.collapse(w1, f1)
    X, targets, kernels, P = PS.design(w1, f1, units)
    plan = PS.build_plan(units, X, P, kmax=args.kmax, parallel=args.kmax > 2, pair_rule=args.pair_rule)
    n, N, nw, nf = units.n, len(w1), w1.max() + 1, f1.max() + 1
    T = int(year.max()) + 1
    Z = np.zeros((N, T - 1))
    Z[np.arange(N), np.maximum(year - 1, 0)] = year > 0
    if args.tenure:
        # Years since the match began: varies within a match and is identified by movers only
        # (for a stayer it is the year minus a constant).
        key = w1.astype(np.int64) * nf + f1
        began = np.full(int(key.max()) + 1, T)
        np.minimum.at(began, key, year)
        Z = np.column_stack([Z, year - began[key]])
    rec = PS.record_design(w1, f1, units, Z, targets, args.nuisance, center=True)
    ru = units.rec_unit

    # Wage model (the draws of `run`, then the year effects).
    psi = 0.15 * rng.standard_normal(nf)
    first = np.zeros(nw, np.int64)
    first[w1[::-1]] = f1[::-1]
    alpha = 0.6 * psi[first] + 0.30 * rng.standard_normal(nw)
    s2 = 0.03 * np.exp(0.5 * rng.standard_normal(n) - 0.125)
    delta = args.trend * np.arange(1, T) + 0.02 * rng.standard_normal(T - 1)
    if args.tenure:
        delta = np.append(delta, args.tenure)
    entry = np.full(nw, T)
    np.minimum.at(entry, w1, year)
    alpha = alpha + args.drift * (entry - entry.mean())
    mu0 = alpha[w1] + psi[f1] + args.level
    mu = mu0 + Z @ delta
    c0 = float(mu0.mean())
    gam = np.concatenate([alpha, psi])
    Om = np.where(ru[:, None] == ru[None, :], args.rho * s2[ru][:, None], 0.0)
    Om[np.arange(N), np.arange(N)] = s2[ru]
    v = units.mass * np.where(units.mover, s2 * (args.rho + (1 - args.rho) / units.mass), s2)

    res = {"seed": args.seed, "errors": args.errors, "rho": args.rho, "trend": args.trend,
           "drift": args.drift, "level": args.level, "nuisance": args.nuisance,
           **({"tenure": args.tenure} if args.tenure else {}),
           "units": int(n), "workers": int(nw), "firms": int(nf), "records": int(N), "draws": args.draws,
           "records_by_year": [int(x) for x in np.bincount(year, minlength=T)],
           "units_by_class": {c: int((plan.cls == c).sum()) for c in CLASSES},
           "control_index_sd": float((Z @ delta).std()), "kernels": {}}

    def standard(shape):
        if args.errors == "skew":
            return rng.exponential(1.0, shape) - 1.0
        if args.errors == "uniform":
            return rng.uniform(-np.sqrt(3.0), np.sqrt(3.0), shape)
        if args.errors == "twopoint":
            return np.where(rng.rand(*shape) < 0.5, 1.0, -1.0)
        return rng.standard_normal(shape)

    # Leverage of the fitted controls on the prediction contrasts. A residual of unit i is
    # v'yt with a contrast v that annihilates the two-way design, and with fitted controls its
    # error is v'(I - P) eps, P = MZ (Z'MZ)^{-1} Z'M. The expected product of two residuals
    # changes by -v_1'(P Om + Om P - P Om P) v_2.
    E = rec.E
    isE, isN = plan.kind == "E", plan.kind == "N"
    V1, V2 = E @ (np.eye(n) - plan.P1).T, E @ (np.eye(n) - plan.P2).T      # columns: contrasts
    V2[:, ~isE] = V1[:, ~isE]
    nc = len(plan.cell_a)
    Kc = np.zeros((nc, n))
    Kc[np.arange(nc), plan.cell_a], Kc[np.arange(nc), plan.cell_b] = plan.ka, plan.kb
    Q1, Q2 = E @ (Kc - plan.PI1).T, E @ (Kc - plan.PI2).T                  # contrasts of the cells
    PV1, PQ1 = rec.control_projection(V1), rec.control_projection(Q1)
    lev_unit, lev_cell = np.sum(PV1 * V2, axis=0), np.sum(PQ1 * Q2, axis=0)

    def lost(A, PA, B):
        """Columns a, b: a'(P Om + Om P - P Om P) b."""
        PB = rec.control_projection(B)
        return np.sum(PA * (Om @ B), axis=0) + np.sum((Om @ A) * PB, axis=0) - np.sum(PA * (Om @ PB), axis=0)

    lost_unit, lost_cell = lost(V1, PV1, V2), lost(Q1, PQ1, Q2)
    hat = np.sum(rec.H * (rec.H @ rec.ZMZ), axis=1)
    res["control_leverage"] = {
        "largest_record": float(hat.max()),
        "largest_unresidualized": float(np.max(np.sum(Z * (Z @ np.linalg.inv(rec.ZMZ)), axis=1))),
        "largest_two_prediction_unit": float(np.abs(lev_unit[isE]).max()),
        "largest_one_prediction_unit": float(lev_unit[isN].max()) if isN.any() else 0.0,
        "largest_cell": float(np.abs(lev_cell).max()) if nc else 0.0}

    common, own = standard((args.draws, n)), standard((args.draws, N))
    share = np.where(units.mover[ru], args.rho, 0.0)
    eps = np.sqrt(s2[ru]) * (np.sqrt(share) * common[:, ru] + np.sqrt(1 - share) * own)
    Y = mu + eps
    same_unit = ru[:, None] == ru[None, :]
    for k in PS.COMPONENTS:
        C, CJ = kernels[k], rec.kernels[k]
        theta = float(gam @ targets[k] @ gam)
        mJ = CJ @ mu
        CO = CJ @ Om
        lin, quad, bias = float(4 * mJ @ Om @ mJ), float(2 * np.sum(CO * CO.T)), float(np.trace(CO))
        V = lin + quad
        V0, lin0, quad0 = PS.true_variance(C, E.T @ (mu0 - c0), v)
        mean_part = float(4 * np.sum((E.T @ mJ) ** 2 * v))
        Th = np.einsum("ri,ij,rj->r", Y, CJ, Y)
        # First-order effect of the control fit on the first term: each unit's variance product
        # falls by the lost part above, times the mean square of its load.
        EC = E.T @ CJ
        a2 = (E.T @ mJ) ** 2 + np.sum((EC @ Om) * EC, axis=1)
        first_order = -4.0 * np.sum(a2[isE | isN] * lost_unit[isE | isN])
        if nc:
            ca, cb = plan.cell_a, plan.cell_b
            level = (np.abs(C[ca, cb]) > PS.ZERO_TOL * np.abs(C).max()) & ~plan.cell_two
            first_order -= 4.0 * np.sum(np.maximum(a2[ca] / plan.ka**2, a2[cb] / plan.kb**2)[~level] * lost_cell[~level])
            first_order -= 4.0 * np.sum((a2[ca] * lost_unit[ca] + a2[cb] * lost_unit[cb])[level])
        info = {"theta": theta, "sd_over_theta": float(np.sqrt(V) / abs(theta)), "bias_over_sd": bias / np.sqrt(V),
                "quadratic_share": quad / V, "var_T_over_V": float(Th.var(ddof=1) / V),
                "mean_T_minus_theta_over_sd": float((Th.mean() - theta) / np.sqrt(V)),
                "no_control_variance_over_V": V0 / V,
                "linear_two_way_over_linear": float(np.sum(lin0)) / lin,
                "linear_unit_mean_part_over_linear": mean_part / lin,
                "quadratic_two_way_over_quadratic": quad0 / quad,
                "oracle_target_over_V": (lin + quad0) / V,
                "control_fit_first_order_over_V": float(first_order / V)}
        loads = Y @ CJ
        Yu, a, wi = PS.record_terms(Y, loads, rec, center="sample" if args.sample_center else c0)
        centre = "sample" if args.sample_center else np.zeros(n)
        Yo, _, wo = PS.record_terms(Y, np.broadcast_to(mJ, Y.shape), rec, center=c0, delta=delta)
        variants = {
            "max": (Yu, dict(shift=a - Yu @ C, within=wi), centre, V),
            "nocontrol": (Yu, dict(), centre, V),
            "oracle": (Yo, dict(shift=np.broadcast_to(E.T @ mJ - C @ (E.T @ (mu0 - c0)), Yo.shape), within=wo),
                       np.zeros(n), lin + quad0),
        }
        for name, (Yin, extra, cen, target) in variants.items():
            est = PS.estimate(Yin, C, plan, cen, units.mass, **extra)
            Vh = est["estimate"]
            cover = np.abs(Th - theta) <= 1.959964 * np.sqrt(np.maximum(Vh, 0.0))
            info[name] = {
                "mean_over_V": float(Vh.mean() / V), "mcse": float(Vh.std(ddof=1) / np.sqrt(args.draws) / V),
                "mean_over_target": float(Vh.mean() / target),
                "sd_over_V": float(Vh.std(ddof=1) / V), "nonpositive": float(np.mean(Vh <= 0)),
                "se_ratio": float(np.sqrt(np.maximum(Vh, 0)).mean() / np.sqrt(V)),
                "coverage": float(cover.mean()),
                "first_E": float(est["first_E"].mean() / V), "first_N": float(est["first_N"].mean() / V),
                "first_D": float(est["first_D"].mean() / V), "pair": float(est["pair"].mean() / V)}
            if name == "max":
                keep = Vh
            elif name == "oracle":
                info["max_minus_oracle_over_V"] = float((keep - Vh).mean() / V)
                info["max_minus_oracle_mcse"] = float((keep - Vh).std(ddof=1) / np.sqrt(args.draws) / V)
        U = PS.efron_stein_bound(Y, CJ, rec, ru)
        info["fallback"] = {"mean_over_V": float(U.mean() / V), "se_ratio": float(np.sqrt(U).mean() / np.sqrt(V)),
                            "coverage": float(np.mean(np.abs(Th - theta) <= 1.959964 * np.sqrt(U)))}
        info["oracle_coverage"] = float(np.mean(np.abs(Th - theta) <= 1.959964 * np.sqrt(V)))
        res["kernels"][k] = info
    res["seconds"] = time.time() - t0
    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    with open(args.out, "w") as fh:
        json.dump(res, fh, indent=1)
    print(json.dumps({x: res[x] for x in res if x != "kernels"}))
    for k, i in res["kernels"].items():
        print("%-8s sd/theta %.3f quad %.2f VarT/V %.3f bias/sd %.4f | no-control variance/V %.3f, unit-mean part of linear %.3f | oracle cover %.3f" % (
            k, i["sd_over_theta"], i["quadratic_share"], i["var_T_over_V"], i["bias_over_sd"],
            i["no_control_variance_over_V"], i["linear_unit_mean_part_over_linear"], i["oracle_coverage"]))
        for name in ("max", "nocontrol", "oracle"):
            m = i[name]
            print("    %-9s E[Vhat]/V %.3f (mcse %.3f; over its target %.3f)  <=0 %.3f  SE x%.2f  cover %.3f" % (
                name, m["mean_over_V"], m["mcse"], m["mean_over_target"], m["nonpositive"], m["se_ratio"], m["coverage"]))
        print("    max - oracle: %.4f V (mcse %.4f); first-order effect of the control fit %.4f V; fallback on every unit SE x%.2f" % (
            i["max_minus_oracle_over_V"], i["max_minus_oracle_mcse"], i["control_fit_first_order_over_V"],
            i["fallback"]["se_ratio"]))


def grid(args):
    os.makedirs(args.out_dir, exist_ok=True)
    pending = []
    runs, command = (GRID_CONTROLS, "run-controls") if args.controls else (GRID, "run")
    for name, seed, workers, firms, errors, extra in runs:
        out = os.path.join(args.out_dir, name + ".json")
        if os.path.exists(out):
            continue
        pending.append((name, [sys.executable, os.path.abspath(__file__), command, out, "--seed", str(seed),
                               "--workers", str(workers), "--firms", str(firms), "--draws", str(GRID_DRAWS),
                               "--errors", errors] + extra))
    running, failed = [], []
    while pending or running:
        while pending and len(running) < args.jobs:
            name, cmd = pending.pop(0)
            log = open(os.path.join(args.out_dir, name + ".log"), "w")
            running.append((name, subprocess.Popen(cmd, stdout=log, stderr=subprocess.STDOUT), log))
        time.sleep(1.0)
        for item in list(running):
            name, proc, log = item
            if proc.poll() is not None:
                log.close()
                running.remove(item)
                print(name, "done" if proc.returncode == 0 else "FAILED (exit %d)" % proc.returncode, flush=True)
                if proc.returncode != 0:
                    failed.append(name)
    missing = [name for name, *_ in runs if not os.path.exists(os.path.join(args.out_dir, name + ".json"))]
    if failed or missing:
        sys.exit("grid incomplete: failed %s, missing %s" % (failed, missing))


def table(args):
    K = PS.COMPONENTS

    def load(name):
        with open(os.path.join(args.grid_dir, name + ".json")) as fh:
            return json.load(fh)

    lines = [r"\begin{table}[t]\centering\small",
             r"\caption{Simulated standard errors and coverage. Entries: mean of $\hat V^{1/2}$ over the true "
             r"standard deviation, and coverage of the 95 per cent normal interval (400 draws per row; Monte "
             r"Carlo standard error of a coverage about 0.01). ``Two paths'': share of two-match movers whose "
             r"contrast has two disjoint predictions.}\label{tab:sim}",
             r"\setlength{\tabcolsep}{4pt}",
             r"\begin{tabular}{@{}p{5.3cm}r*{4}{rr}@{}}\toprule",
             r" & Two & \multicolumn{2}{c}{Firm variance} & \multicolumn{2}{c}{Covariance} & "
             r"\multicolumn{2}{c}{Worker variance} & \multicolumn{2}{c}{Sum} \\",
             r"Network, errors & paths & SE & cov. & SE & cov. & SE & cov. & SE & cov. \\\midrule",
             r"\multicolumn{10}{@{}l}{\emph{A. The estimator of this note}}\\"]
    for label, name in TABLE_ROWS:
        r = load(name)
        c = r["units_by_class"]
        two = 100.0 * c["M2y"] / max(c["M2y"] + c["M2n"], 1)
        cells = " & ".join("%.2f & %.2f" % (r["kernels"][k]["max"]["se_ratio"], r["kernels"][k]["max"]["coverage"]) for k in K)
        lines.append("%s & %.0f\\%% & %s \\\\" % (label, two, cells))
    lines.append(r"\midrule\multicolumn{10}{@{}l}{\emph{B. Worker variance and sum with other treatments of $\Lambda$, normal errors}}\\")
    for tag, rule in (("Pair rules only", "lamkss"), ("No correction", "nolam")):
        for label, name in TABLE_ROWS[:4]:
            r = load(name)
            cells = " & ".join(("%.2f & %.2f" % (r["kernels"][k][rule]["se_ratio"], r["kernels"][k][rule]["coverage"]))
                               if k in ("worker", "sum") else " & " for k in K)
            lines.append("%s: %s & & %s \\\\" % (tag, label.split(",")[0].lower(), cells))
    lines.append(r"\midrule\multicolumn{10}{@{}l}{\emph{C. Alternatives, normal errors (square root of the mean of $\hat V$ over $V$)}}\\")
    for label, name in TABLE_ROWS[:4]:
        r = load(name)
        cells = " & ".join("%.2f & " % (r["kernels"][k]["max"]["conservative_over_V"] ** 0.5) for k in K)
        lines.append("Fallback on every unit: %s & & %s \\\\" % (label.split(",")[0].lower(), cells))
    r = load("g_s1_600_60_gauss")
    cells = " & ".join("%.2f & " % (r["kernels"][k]["kss"]["mean_over_V"] ** 0.5) for k in K)
    lines.append("Supplement as written (centred squares): medium & & %s \\\\" % cells)
    lines += [r"\bottomrule\end{tabular}", r"\end{table}"]
    with open(args.out, "w") as fh:
        fh.write("\n".join(lines) + "\n")

    # The numbers quoted in the text of the note.
    runs = {os.path.basename(f)[2:-5]: json.load(open(f))
            for f in sorted(glob.glob(os.path.join(args.grid_dir, "g_*.json")))}

    def span(names, key, rule="max", comps=K):
        vals = [runs[n]["kernels"][k][rule][key] for n in names for k in comps]
        return "%.2f to %.2f" % (min(vals), max(vals))

    normal = [name[2:] for _, name in TABLE_ROWS[:4]]
    fixed, sample = runs["s1_600_60_gauss"], load("c_s1_600_60_gauss_samplecenter")
    quoted = {
        "coverage": span(runs, "coverage"),
        "se_ratio_dense": span([n for n in runs if "_600_30_" in n], "se_ratio"),
        "se_ratio_medium": span([n for n in runs if "_600_60_" in n], "se_ratio"),
        "se_ratio_sparse": span([n for n in runs if "_600_120_" in n], "se_ratio"),
        "se_ratio_firm": span(runs, "se_ratio", comps=["firm"]),
        "se_ratio_worker": span(runs, "se_ratio", comps=["worker"]),
        "min_mean_over_V": "%.2f" % min(runs[n]["kernels"][k]["max"]["mean_over_V"] for n in runs for k in K),
        "max_nonpositive_percent": "%.1f" % (100 * max(runs[n]["kernels"][k]["max"]["nonpositive"] for n in runs for k in K)),
        "worker_sum_exact_products": span(normal, "se_ratio", "max", ["worker", "sum"]),
        "worker_sum_pair_rules_only": span(normal, "se_ratio", "lamkss", ["worker", "sum"]),
        "worker_sum_no_correction": span(normal, "se_ratio", "nolam", ["worker", "sum"]),
        "sum_mean_over_V_dense_normal_to_adverse_skew": "%.2f to %.2f" % (
            runs["s1_600_30_gauss"]["kernels"]["sum"]["max"]["mean_over_V"],
            runs["s1_600_30_skewneg"]["kernels"]["sum"]["max"]["mean_over_V"]),
        "sum_mean_over_V_medium_normal_to_adverse_skew": "%.2f to %.2f" % (
            fixed["kernels"]["sum"]["max"]["mean_over_V"],
            runs["s1_600_60_skewneg"]["kernels"]["sum"]["max"]["mean_over_V"]),
        "sample_centre_largest_change_se_ratio": "%.4f" % max(
            abs(sample["kernels"][k]["max"]["se_ratio"] - fixed["kernels"][k]["max"]["se_ratio"]) for k in K),
        "sample_centre_largest_change_coverage": "%.4f" % max(
            abs(sample["kernels"][k]["max"]["coverage"] - fixed["kernels"][k]["max"]["coverage"]) for k in K),
    }
    print(json.dumps(quoted, indent=1))


CONTROL_ROWS = [
    ("Medium, trend 0.03", "y_s1_600_60_t03_gauss"),
    ("Medium, trend 0.03, drift, level 8, sample centre", "y_s1_600_60_t03_d05_level_samplecenter_gauss"),
    ("Dense, trend 0.10, drift", "y_s1_600_30_t10_d10_gauss"),
    ("Medium, trend 0.10, drift", "y_s1_600_60_t10_d10_gauss"),
    ("Sparse, trend 0.10, drift", "y_s1_600_120_t10_d10_gauss"),
    ("Medium, trend 0.10, drift, exponential", "y_s1_600_60_t10_d10_skew"),
    ("Medium, trend 0.30", "y_s1_600_60_t30_gauss"),
    ("Medium, trend 0.10, drift, fixed offset", "y_s1_600_60_t10_d10_fixedoffset_gauss"),
    ("Medium, trend 0.03, tenure 0.05", "y_s1_600_60_t03_tenure05_gauss"),
    ("Medium, trend 0.03, tenure 0.15", "y_s1_600_60_t03_tenure15_gauss"),
]


SHORT_ROWS = ("y_s1_600_60_t03_gauss", "y_s1_600_60_t10_d10_gauss", "y_s1_600_120_t10_d10_gauss",
              "y_s1_600_60_t30_gauss")


def table_controls(args):
    K = PS.COMPONENTS
    runs = {}
    for _, name in CONTROL_ROWS:
        with open(os.path.join(args.grid_dir, name + ".json")) as fh:
            runs[name] = json.load(fh)

    def cells(name, rule, keys=("se_ratio", "coverage")):
        r = runs[name]
        return " & ".join(" & ".join("%.2f" % r["kernels"][k][rule][key] for key in keys) for k in K)

    lines = [r"\begin{table}[t]\centering\small",
             r"\caption{Controls: standard errors and coverage for \fevc{}'s point estimate. Entries "
             r"as in Table~\ref{tab:sim} (400 draws per row). ``Index'': standard deviation of the "
             r"control index $z_r'\delta$ over records. ``Tenure'': a further control, the years "
             r"since the match began, with the coefficient shown. The row ``fixed offset'' uses the "
             r"fixed-offset point estimate, all others the default joint one.}\label{tab:controls}",
             r"\setlength{\tabcolsep}{4pt}",
             r"\begin{tabular}{@{}>{\raggedright\arraybackslash}p{5.3cm}r*{4}{rr}@{}}\toprule",
             r" & & \multicolumn{2}{c}{Firm variance} & \multicolumn{2}{c}{Covariance} & "
             r"\multicolumn{2}{c}{Worker variance} & \multicolumn{2}{c}{Sum} \\",
             r"Network, controls & Index & SE & cov. & SE & cov. & SE & cov. & SE & cov. \\\midrule",
             r"\multicolumn{10}{@{}l}{\emph{A. The estimator of Section~\ref{sec:controls}}}\\"]
    for label, name in CONTROL_ROWS:
        lines.append("%s & %.2f & %s \\\\" % (label, runs[name]["control_index_sd"], cells(name, "max")))
    lines.append(r"\midrule\multicolumn{10}{@{}l}{\emph{B. Loads of the two-way kernel instead of the record loads}}\\")
    for label, name in CONTROL_ROWS:
        if name in SHORT_ROWS:
            lines.append("%s & & %s \\\\" % (label, cells(name, "nocontrol")))
    lines.append(r"\midrule\multicolumn{10}{@{}l}{\emph{C. Variance of the point estimate over the variance "
                 r"of the two-way estimate with known year effects}}\\")
    for label, name in CONTROL_ROWS:
        r = runs[name]
        lines.append("%s & & %s \\\\" % (label, " & ".join(
            "%.2f & " % (1.0 / r["kernels"][k]["no_control_variance_over_V"]) for k in K)))
    lines.append(r"\midrule\multicolumn{10}{@{}l}{\emph{D. Fallback on every unit: the bound that holds with "
                 r"fitted controls}}\\")
    for label, name in CONTROL_ROWS:
        if name in SHORT_ROWS:
            lines.append("%s & & %s \\\\" % (label, cells(name, "fallback")))
    lines += [r"\bottomrule\end{tabular}", r"\end{table}"]
    with open(args.out, "w") as fh:
        fh.write("\n".join(lines) + "\n")

    def span(key, rule="max", names=None, fmt="%.2f"):
        vals = [runs[n]["kernels"][k][rule][key] for n in (names or runs) for k in K]
        return (fmt + " to " + fmt) % (min(vals), max(vals))

    def top(key, names=None):
        return [runs[n]["kernels"][k][key] for n in (names or runs) for k in K]

    quoted = {
        "coverage": span("coverage"),
        "coverage_two_way_loads": span("coverage", "nocontrol", fmt="%.3f"),
        "se_ratio": span("se_ratio"),
        "min_mean_over_V": "%.2f" % min(runs[n]["kernels"][k]["max"]["mean_over_V"] for n in runs for k in K),
        "min_mean_over_V_two_way_loads": "%.2f" % min(runs[n]["kernels"][k]["nocontrol"]["mean_over_V"] for n in runs for k in K),
        "max_nonpositive_percent": "%.1f" % (100 * max(runs[n]["kernels"][k]["max"]["nonpositive"] for n in runs for k in K)),
        "oracle_min_mean_over_target": "%.2f" % min(runs[n]["kernels"][k]["oracle"]["mean_over_target"] for n in runs for k in K),
        "feasible_minus_oracle_percent_of_V": "%.1f to %.1f" % (100 * min(top("max_minus_oracle_over_V")), 100 * max(top("max_minus_oracle_over_V"))),
        "feasible_minus_oracle_largest_mcse_percent": "%.1f" % (100 * max(top("max_minus_oracle_mcse"))),
        "oracle_target_over_V": "%.4f to %.4f" % (min(top("oracle_target_over_V")), max(top("oracle_target_over_V"))),
        "bias_over_sd_largest": "%.4f" % max(abs(x) for x in top("bias_over_sd")),
        "unit_mean_part_of_linear_smallest": "%.3f" % min(top("linear_unit_mean_part_over_linear")),
        "variance_over_two_way": {name: "%.2f to %.2f" % (
            min(1 / runs[name]["kernels"][k]["no_control_variance_over_V"] for k in K),
            max(1 / runs[name]["kernels"][k]["no_control_variance_over_V"] for k in K)) for name in runs},
        "var_T_over_V": "%.2f to %.2f" % (min(top("var_T_over_V")), max(top("var_T_over_V"))),
        "control_leverage_largest_record": "%.4f" % max(runs[n]["control_leverage"]["largest_record"] for n in runs),
        "control_leverage_largest_on_predictions": "%.3f" % max(
            max(runs[n]["control_leverage"][key] for key in ("largest_two_prediction_unit", "largest_one_prediction_unit",
                                                             "largest_cell")) for n in runs),
        "control_fit_first_order_percent_of_V": "%.1f to %.1f" % (
            100 * min(top("control_fit_first_order_over_V")), 100 * max(top("control_fit_first_order_over_V"))),
        **{"%s_sum_%s" % (label, group): "%.2f to %.2f" % (
            100 * min(runs[n]["kernels"]["sum"][key] for n in names),
            100 * max(runs[n]["kernels"]["sum"][key] for n in names))
           for group, names in (("year_dummies", [n for n in runs if "tenure" not in n]),
                                ("tenure", [n for n in runs if "tenure" in n]))
           for label, key in (("feasible_minus_oracle_percent", "max_minus_oracle_over_V"),
                              ("feasible_minus_oracle_mcse_percent", "max_minus_oracle_mcse"),
                              ("control_fit_first_order_percent", "control_fit_first_order_over_V"))},
        "feasible_minus_oracle_mcse_percent": "%.2f to %.2f" % (
            100 * min(top("max_minus_oracle_mcse")), 100 * max(top("max_minus_oracle_mcse"))),
        "fallback_se_ratio": span("se_ratio", "fallback"),
        "fallback_coverage": span("coverage", "fallback"),
    }
    print(json.dumps(quoted, indent=1))


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("run", help="one panel, one error distribution")
    p.add_argument("out")
    p.add_argument("--seed", type=int, required=True)
    p.add_argument("--workers", type=int, required=True)
    p.add_argument("--firms", type=int, required=True)
    p.add_argument("--draws", type=int, required=True)
    p.add_argument("--errors", choices=ERRORS, default="gauss")
    p.add_argument("--rho", type=float, default=0.6, help="within-match error correlation of movers")
    p.add_argument("--kmax", type=int, default=6, help="largest number of disjoint paths per prediction pair")
    p.add_argument("--pair-rule", default="published", choices=["published", "mixed"])
    p.add_argument("--kss", action="store_true", help="also the supplement's rules as written")
    p.add_argument("--sample-center", action="store_true", help="centre at the sample mean, not the true mean")
    p.add_argument("--checks", action="store_true", help="kernel and pair-case identities (uses random numbers)")
    p.set_defaults(func=run)
    p = sub.add_parser("run-controls", help="one panel with year dummies")
    p.add_argument("out")
    p.add_argument("--seed", type=int, required=True)
    p.add_argument("--workers", type=int, required=True)
    p.add_argument("--firms", type=int, required=True)
    p.add_argument("--draws", type=int, required=True)
    p.add_argument("--errors", choices=["gauss", "uniform", "twopoint", "skew"], default="gauss")
    p.add_argument("--rho", type=float, default=0.6, help="within-match error correlation of movers")
    p.add_argument("--trend", type=float, default=0.03, help="year effect per year")
    p.add_argument("--drift", type=float, default=0.0, help="worker effect per year of later entry")
    p.add_argument("--level", type=float, default=0.0, help="constant added to every wage")
    p.add_argument("--tenure", type=float, default=0.0, help="coefficient of years since the match began (adds the control)")
    p.add_argument("--nuisance", choices=["joint", "fixedoffset"], default="joint")
    p.add_argument("--kmax", type=int, default=6)
    p.add_argument("--pair-rule", default="published", choices=["published", "mixed"])
    p.add_argument("--sample-center", action="store_true", help="centre at the sample mean, not the true mean")
    p.set_defaults(func=run_controls)
    p = sub.add_parser("grid", help="the runs behind docs/split_panel (skips records that exist)")
    p.add_argument("out_dir")
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--controls", action="store_true", help="the runs with year dummies instead")
    p.set_defaults(func=grid)
    p = sub.add_parser("table", help="Table 1 of the note and the numbers quoted in its text")
    p.add_argument("grid_dir")
    p.add_argument("out")
    p.set_defaults(func=table)
    p = sub.add_parser("table-controls", help="Table 2 of the note (year dummies) and its quoted numbers")
    p.add_argument("grid_dir")
    p.add_argument("out")
    p.set_defaults(func=table_controls)
    args = parser.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
