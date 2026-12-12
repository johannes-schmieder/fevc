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


def grid(args):
    os.makedirs(args.out_dir, exist_ok=True)
    pending = []
    for name, seed, workers, firms, errors, extra in GRID:
        out = os.path.join(args.out_dir, name + ".json")
        if os.path.exists(out):
            continue
        pending.append((name, [sys.executable, os.path.abspath(__file__), "run", out, "--seed", str(seed),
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
    missing = [name for name, *_ in GRID if not os.path.exists(os.path.join(args.out_dir, name + ".json"))]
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
    p = sub.add_parser("grid", help="the runs behind docs/split_panel (skips records that exist)")
    p.add_argument("out_dir")
    p.add_argument("--jobs", type=int, default=4)
    p.set_defaults(func=grid)
    p = sub.add_parser("table", help="Table 1 of the note and the numbers quoted in its text")
    p.add_argument("grid_dir")
    p.add_argument("out")
    p.set_defaults(func=table)
    args = parser.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
