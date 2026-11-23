"""Fixtures for the native two-period match-bound route, from the dense reference.

Each fixture is a two-period design (movers and stayers, two unit-weight records per worker)
with outcomes and the dense values of every reported quantity: the six point estimates, the
within-match certificate of the all-worker worker variance, and the joint bound under three
predictor settings. Kernel order: firm (all), sorting (all), worker/firm/sorting (movers),
worker (all, reference point only).

`diagnostic_00.txt` adds true means and match covariances for the known-mean diagnostic
(match_diagnostic.py), on a design with a pendant firm whose bridge mover and stayer are pruned.

Usage: python fevc/tools/split_inference/make_match_fixtures.py OUTDIR
"""

from __future__ import annotations

import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from split_inference import match_bounds as MB  # noqa: E402
from split_inference import match_diagnostic as MD  # noqa: E402


def design(rng, firms, movers_per_edge, stayers):
    edges = [(j, (j + 1) % firms) for j in range(firms)] + [(0, firms // 2)]
    plan = []
    for a, b in edges:
        for k in range(movers_per_edge):
            plan.append((a, b) if k % 2 == 0 else (b, a))
    for j in range(firms):
        plan += [(j, j)] * int(stayers[j])
    order = rng.permutation(len(plan))
    return [plan[i] for i in order]


def reference(plan, y1, y2, fit_weight, grand, eta, offset, shrink=0.0):
    n_w = len(plan)
    worker = np.repeat(np.arange(n_w), 2)
    firm = np.array([j for route in plan for j in route])
    stayer = np.repeat([a == b for a, b in plan], 2)
    match = np.where(stayer, 2 * worker, np.arange(2 * n_w))
    mover = ~stayer
    X, _, _ = MB.two_way_design(worker, firm)
    y = np.column_stack([y1, y2]).ravel().astype(float)
    delta = 0.0
    if offset:
        year = np.tile([0.0, 1.0], n_w)
        coef = np.linalg.lstsq(np.column_stack([X, year]), y, rcond=None)[0]
        delta = float(coef[-1])
        y = y - delta * year
    all_t = MB.component_targets(worker, firm)
    mov_t = MB.component_targets(worker, firm, mover)
    targets = [all_t["firm"], all_t["sorting"], mov_t["worker"], mov_t["firm"], mov_t["sorting"], all_t["worker"]]
    kernels = [MB.kss_kernel(X, A) for A in targets]
    est = [float(y @ C @ y) for C in kernels]
    within = MB.certify(kernels[5], X, targets[5], match).within_match
    press, supported = MB.press_operator(X, match)
    center = MB.mean_operator(match) if grand else MB.mean_operator(match, firm)
    R = MB.with_fallback(press, supported, center)
    # Design-only weights: a mover record has M_ii = (1 - p) / 2, p the leave-out leverage of
    # the worker's wage change; the fit weight is fit_weight (1 - p) / ((1 - p) + shrink p).
    M = np.eye(len(y)) - X @ np.linalg.pinv(X)
    lev = 1.0 - 2.0 * np.diag(M)[mover]
    w = fit_weight * (1.0 - lev) / ((1.0 - lev) + shrink * lev)
    R[mover] = w[:, None] * press[mover] + (1.0 - w)[:, None] * center[mover]
    assert MB.excludes_own_match(R, match)
    if eta == 1.0 or fit_weight != 1.0 or shrink != 0.0:
        U = MB.bound(y, kernels[:5], R, match)
    else:
        first = np.flatnonzero(mover)[::2]
        pairs = np.column_stack([first, first + 1])
        U = MB.paired_bound(y, kernels[:5], pairs, (press @ y)[first], eta)
        s = MB.scores(y, kernels[:5], R, match)
        labels = np.unique(match)
        stay = np.isin(labels, match[stayer])
        U = U + s[stay].T @ s[stay]
    return est, within, U, delta


def write(path, plan, y1, y2, firms):
    lines = [f"firms {firms}",
             "f1 " + " ".join(str(a) for a, _ in plan),
             "f2 " + " ".join(str(b) for _, b in plan),
             "y1 " + " ".join(repr(float(v)) for v in y1),
             "y2 " + " ".join(repr(float(v)) for v in y2)]
    for name, (w, grand, eta, offset, shrink) in {
            "fit": (1.0, False, 1.0, False, 0.0), "blend": (0.75, True, 1.0, False, 0.0),
            "eta": (1.0, False, 0.5, False, 0.0), "offset": (1.0, False, 1.0, True, 0.0),
            "shrink": (1.0, False, 1.0, False, 0.25)}.items():
        est, within, U, delta = reference(plan, y1, y2, w, grand, eta, offset, shrink)
        lines.append(f"estimate_{name} " + " ".join(repr(v) for v in est))
        lines.append(f"bound_{name} " + " ".join(repr(float(v)) for v in U.ravel()))
        lines.append(f"within_{name} {within!r}")
        lines.append(f"offset_{name} {delta!r}")
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def diagnostic(path, rng, shrink=0.5, rho=0.6):
    firms = 5
    plan = design(rng, firms, 2, rng.integers(1, 4, firms))
    first, second = sorted(rng.choice(len(plan) + 2, 2, replace=False))
    plan.insert(first, (2, firms))       # a bridge mover to the pendant firm
    plan.insert(second, (firms, firms))  # a stayer there
    n = len(plan)
    f1, f2 = np.array([a for a, _ in plan]), np.array([b for _, b in plan])
    mover = f1 != f2
    alpha, psi = rng.normal(0, 0.45, n), rng.normal(0, 0.25, firms + 1)
    mu1, mu2 = alpha + psi[f1], alpha + psi[f2]
    var1, var2 = rng.uniform(0.02, 0.08, n), rng.uniform(0.02, 0.08, n)
    corr = np.where(mover, 0.0, rho)
    cov12 = corr * np.sqrt(var1 * var2)
    z1, z2 = rng.normal(size=n), rng.normal(size=n)
    y1 = mu1 + np.sqrt(var1) * z1
    y2 = mu2 + np.sqrt(var2) * (corr * z1 + np.sqrt(1.0 - corr**2) * z2)
    keep = (f1 != firms) & (f2 != firms)
    d = MD.two_period(f1[keep], f2[keep])
    pred = MD.predictors(d, shrink=shrink)
    mu = np.column_stack([mu1, mu2])[keep].ravel()
    y = np.column_stack([y1, y2])[keep].ravel()
    mom = MD.moments(d, mu, MD.omega_matrix(d.mover, var1[keep], var2[keep], cov12[keep]))
    stats = MD.statistics(d, pred, y, mu)
    lines = [f"firms {firms + 1}",
             "f1 " + " ".join(str(v) for v in f1),
             "f2 " + " ".join(str(v) for v in f2)]
    for tag, v in (("y1", y1), ("y2", y2), ("mu1", mu1), ("mu2", mu2),
                   ("omega", np.column_stack([var1, var2, cov12]).ravel())):
        lines.append(tag + " " + " ".join(repr(float(x)) for x in v))
    lines.append("keep " + " ".join("1" if k else "0" for k in keep))
    lines.append(f"shrink {shrink!r}")
    # Per kernel: T, theta, L, Qhat, then U for each variant; pairs are (movers, stayers).
    for name in MD.NAMES:
        m, s = mom[name], stats[name]
        vals = [s["T"][0], m["theta"], *m["L"], *(x[0] for x in s["Qhat"])]
        vals += [x[0] for v in MD.VARIANTS for x in s["U"][v]]
        lines.append(f"diag_{name} " + " ".join(repr(float(v)) for v in vals))
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def main():
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    rng = np.random.default_rng(20261122)
    for k, (firms, per_edge) in enumerate([(4, 3), (5, 2), (6, 3)]):
        stayers = rng.integers(0 if k == 1 else 1, 4, firms)
        plan = design(rng, firms, per_edge, stayers)
        n = len(plan)
        alpha = rng.normal(0, 0.45, n)
        psi = rng.normal(0, 0.25, firms)
        shock = rng.normal(0, 0.2, n)  # persistent within a stayer's match
        y1 = np.array([alpha[w] + psi[a] + (shock[w] if a == b else 0) for w, (a, b) in enumerate(plan)]) + rng.normal(0, 0.2, n)
        y2 = np.array([alpha[w] + psi[b] + (shock[w] if a == b else 0) for w, (a, b) in enumerate(plan)]) + rng.normal(0, 0.2, n) + 0.05
        write(out / f"match_{k:02d}.txt", plan, y1, y2, firms)
    diagnostic(out / "diagnostic_00.txt", np.random.default_rng(20261123))


if __name__ == "__main__":
    main()
