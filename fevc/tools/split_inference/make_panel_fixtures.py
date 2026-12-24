"""Fixtures that bind the native general-panel split variance to the dense reference.

Each fixture holds one small synthetic panel: the deletion units (worker, firm, records, and whether a
control varies within the unit), the reference's predictions as
weights on the edges of the native network, exact P and B entries between movers' units, two
outcome draws with their loads and within-unit terms, and the reference's terms for the four
components. The last panel has year dummies and tenure as controls; its loads are those of the
fixed-offset estimate. Each of its draws also holds the terms with some units flagged for the
leverage of the controls: the flags, the numbers F whose 4 F^2 replace a flagged unit's part (for
the three primitive targets; the sum's are w + f + 2c), and the four rows of terms. The panels without controls also hold the leading direction of every
component, the loads and ratios of the remainder, and the covariance of the leading score with the
remainder (estimate and bound).

Every draw ends with the stayers as blocks: the units' residuals from the full-sample fit, the fitted
effect of every unit's worker, and per component the separable pair sum of the movers alone, the
estimate, the bound on every unit, the sum of the stayers' squares, the pair sum left out and its part
of two stayers' records, the estimate with independent records, and the reported variance with what
replaced the movers' part (with the flags of the panel with controls in place). The last draw of
"sparse" has a movers' part of the covariance's estimate that is not positive. The panels without controls add the separable sum and the six
entries of the leading covariance.

After these come the estimates in which each match of a two-match worker, and each of two records of a
stayer, enters with its own square, or the two with the larger one (twomatch "bound"): per component the first term of these workers,
the estimate and the bound on every unit, with independent records and then with the stayers as blocks
(with the flags of the panel with controls); and without controls the 11, 12 and 22 entries of
the leading covariance, likewise for both. Nearly every mover of the panel "pairs" has two matches.

Last in every draw come four further linear combinations of the components (COMBINATIONS), each
estimated as one quadratic form with its own kernel: for every one, with twomatch "symmetric" and then
"bound", with independent records and then with the stayers as blocks, the separable pair sum of its
units, the three first terms, the pair term, the estimate, the bound on every unit and the sum of the
stayers' squares (with the flags of the panel with controls).

The panel with controls also has the kernel of the joint estimate between two movers' units (after the
entries of P and B): for the three primitive targets, and for the firm variance on the contrasts of
two-match workers. Its draws end with the estimates whose pair term and corrections rest on it: per
component, with twomatch "symmetric" and "bound", independent records and blocks, the separable pair sum, the
first term of the two-match workers, the pair term and the estimate.

sensitivity.txt holds the sensitivity diagnostics on the same draws, panel by panel (diagnostics below).

choices.txt holds the estimates averaged over CHOICES choices of the prediction sets on the same draws of the
panels in CHOICE_PANELS, one after the other (averages below): the predictions of the choices after the first,
as above, and with controls the flags of these choices; and per draw and component, with twomatch "bound" and
the stayers as blocks, the separable pair sum of every choice, and of the average the estimate, the three
first terms with the stayers' squares, the bound on every unit, the reported variance and what replaced the
movers' part, and the standard deviation of the estimates over the choices; without controls also the
separable pair sums of the remainder and the averaged entries 11, 12 and 22 of the leading covariance and
of its bound; and for every one of COMBINATIONS the separable pair sums, the estimate, the bound on every
unit, the reported variance and what replaced the movers' part.

one_prediction.txt is a panel of four two-match workers (firms AB, BC, AC, AC with 1, 1, 3 and 1
records per match) whose contrasts AB and BC have one prediction: the design, the exact entries
of the firm variance, its kernel, the four equiprobable outcomes of the case and the reference's
firm-variance estimates on them.

    ./.venv/bin/python fevc/tools/split_inference/make_panel_fixtures.py [output directory]
"""
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from split_inference import panel_design as PD  # noqa: E402
from split_inference import panel_split as PS  # noqa: E402
from split_inference import stayer_sensitivity as SS  # noqa: E402
from split_inference.reference import pinv_sym, target_kernel  # noqa: E402
import q1_reference as Q  # noqa: E402

OUT = Path(__file__).resolve().parents[3] / "rust/crates/vckss-core/tests/fixtures/split_panel"
if __name__ == "__main__" and len(sys.argv) > 1:
    OUT = Path(sys.argv[1])
PANELS = [("dense", 5, 60, 6), ("medium", 2, 110, 16), ("sparse", 3, 90, 22), ("controls", 2, 110, 16),
          ("pairs", 5, 80, 10)]
# Shares of workers with one to four matches: nearly every mover of "pairs" has two.
SHARES = {"pairs": [0.35, 0.62, 0.02, 0.01]}
VENETO = PD.MATCH_SHARES
# Weights on the worker variance, the firm variance and the covariance.
COMBINATIONS = [(1.0, -1.0, 0.0), (0.0, 1.0, -2.0), (0.5, 2.0, -3.0), (0.0, 1.0, 0.0)]
CHOICES, CHOICE_PANELS = 3, ("medium", "sparse", "controls")


def edges_of(units):
    """Native edge order: two-match workers as contrasts, then every other mover unit."""
    movers = np.flatnonzero(units.mover)
    by_worker = {}
    for u in movers:
        by_worker.setdefault(int(units.worker[u]), []).append(int(u))
    pairs = [tuple(v) for _, v in sorted(by_worker.items()) if len(v) == 2]
    return pairs + [(u,) for _, v in sorted(by_worker.items()) if len(v) > 2 for u in v]


def masked_draw(units, X, P, plan, C):
    """The first draw of errors that are correlated within a stayer for which the movers' part of the
    covariance's variance estimate is not positive while the stayers' squares make the sum positive."""
    rng, root, maker = np.random.RandomState(9), np.sqrt(units.mass), 1.0 - np.diag(P)
    W, fit = int(units.worker.max()) + 1, pinv_sym(X.T @ X) @ X.T
    mu = (0.3 * rng.standard_normal(W)[units.worker]
          + 0.15 * rng.standard_normal(int(units.firm.max()) + 1)[units.firm]) * root
    for _ in range(1000):
        e = rng.standard_normal(units.n) * root ** 0.5
        for g in PS.stayer_groups(units):
            e[g] = np.sqrt(0.5) * (rng.standard_normal() + rng.standard_normal(len(g)))
        y = mu + 0.17 * e
        d = PS.stayer_deviations(units, y - P @ y, (fit @ y)[:W])
        out = PS.estimate(y, C, plan, np.zeros(units.n), units.mass, blocks=d,
                          left_out=(((y - P @ y) / maker)[None], maker))
        if out["estimate"][0] - out["stayers"][0] <= 0.0 < out["estimate"][0]:
            return y
    raise ValueError("no draw with a movers' part that is not positive")


def year_and_tenure(w, f, year):
    """Year dummies and the years since the match began, by record."""
    T = int(year.max()) + 1
    Z = np.zeros((len(w), T - 1))
    Z[np.arange(len(w)), np.maximum(year - 1, 0)] = year > 0
    key = w.astype(np.int64) * (int(f.max()) + 1) + f
    began = np.full(int(key.max()) + 1, T)
    np.minimum.at(began, key, year)
    return np.column_stack([Z, year - began[key]])


def cleaned(plan):
    """The one-path contrasts of the reference are dense leave-worker-out fits whose zero weights are
    rounding noise. Remove the noise, which the pair cases would count as support."""
    for c in np.flatnonzero(~plan.cell_two):
        row = np.where(np.abs(plan.PI1[c]) > 1e-10, plan.PI1[c], 0.0)
        a, b = plan.cell_a[c], plan.cell_b[c]
        plan.PI1[c] = plan.PI2[c] = row
        for u, v, ku, kv in ((a, b, plan.ka[c], plan.kb[c]), (b, a, plan.kb[c], plan.ka[c])):
            plan.P1[u] = row / ku
            plan.P1[u, v] = -kv / ku
    plan.case, plan.use2 = PS.pair_cases_fast(plan.P1 != 0, plan.P2 != 0)
    return plan


def prediction_rows(units, plan, edges):
    """The two predictions of every edge of the native network as weights on other edges."""
    root, n = np.sqrt(units.mass), units.n
    cell = {(int(a), int(b)): c for c, (a, b) in enumerate(zip(plan.cell_a, plan.cell_b))}
    lines = []
    for e in edges:
        if len(e) == 2:
            c = cell[e]
            scale = root[e[0]] * root[e[1]] / np.sqrt(units.mass[e[0]] + units.mass[e[1]])
            rows = [plan.PI1[c] / scale, plan.PI2[c] / scale if plan.cell_two[c] else np.zeros(n)]
        else:
            rows = [plan.P1[e[0]] / root[e[0]], plan.P2[e[0]] / root[e[0]]]
        for row in rows:
            value = row * root
            support = [(k, value[x[0]]) for k, x in enumerate(edges) if abs(value[x[0]]) > 1e-12]
            for k, x in enumerate(edges):
                if len(x) == 2:
                    assert abs(value[x[0]] + value[x[1]]) < 1e-9
            lines.append(" ".join([str(len(support))] + [f"{k} {v:.17g}" for k, v in support]))
    return lines


def flagged_units(plan, n, shift=0):
    """Flagged units of the panel with controls: some two-unit cells (both units), some units of workers with
    three or more matches and some records of stayers."""
    flag = np.zeros(n, bool)
    for c in range(len(plan.cell_a)):
        if c % 5 == 1 + shift:
            flag[[plan.cell_a[c], plan.cell_b[c]]] = True
    others = np.flatnonzero(plan.cls != "S2")
    others = others[~np.isin(others, np.concatenate([plan.cell_a, plan.cell_b]))]
    flag[others[3 + shift::7]] = True
    return flag


def averages(units, y, P, kernels, terms, directions, plans, flagged, varies, deviation):
    """The rows of one draw in choices.txt: every estimate is made for each plan, with the leave-out products,
    the pairs and the flags of that plan, and the estimates are averaged (average_estimates)."""
    n, maker, zero = units.n, 1.0 - np.diag(P), np.zeros(units.n)
    left_out, rows = (((y - P @ y) / maker)[None], maker), []

    def estimates(C, load, within, firm, **options):
        """The separable pair sum of the movers for every plan, and the average of the estimates."""
        sums, outs = [], []
        for plan, flag in zip(plans, flagged):
            changes = PS.Changes(C, plan, units) if firm else None
            first = changes.first_products(y) if firm else y * PS.residuals(y, plan)[0]
            first = first * units.mover
            own = {}
            if flag is not None:
                first = np.where(flag, 0.0, first)
                own = dict(flagged=flag, bound=(load * left_out[0][0] + within)[None])
            sums.append(float(first @ (C * C) @ first))
            outs.append(PS.estimate(y, C, plan, zero, units.mass, shift=(load - C @ y)[None], within=within[None],
                                    changes=changes, left_out=left_out, blocks=deviation, twomatch="bound",
                                    varies=varies, **own, **options))
        return sums, outs, PS.average_estimates(outs)

    def reported(mean):
        return [float(x[0]) for x in PS.reported_variance(mean)]

    for k in ("worker", "firm", "sorting", "sum"):
        sums, outs, mean = estimates(kernels[k], *terms[k], k == "firm")
        first = sum(float(mean[x][0]) for x in ("first_E", "first_N", "first_D", "stayers"))
        rows.append(sums + [float(mean["estimate"][0]), first, float(mean["conservative"][0]), *reported(mean),
                            float(np.std([out["estimate"][0] for out in outs], ddof=1))])
        if flagged[0] is None:
            C = directions[k][2]
            sums, _, mean = estimates(C, C @ y, zero, k == "firm", lead=directions[k][1])
            rows.append(sums + [float(mean[x][0]) for x in ("s11", "s12", "estimate", "f11", "f12", "f22")])
    for weights in COMBINATIONS:
        primitive = ("worker", "firm", "sorting")
        C = sum(w * kernels[k] for w, k in zip(weights, primitive))
        load, within = (sum(w * terms[k][part] for w, k in zip(weights, primitive)) for part in (0, 1))
        sums, _, mean = estimates(C, load, within, False)
        rows.append(sums + [float(mean["estimate"][0]), float(mean["conservative"][0]), *reported(mean)])
    return rows


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    sensitivity = {name: [] for name, *_ in PANELS}
    choices = {name: [] for name in CHOICE_PANELS}
    for name, seed, workers, firms in PANELS:
        with_controls = name == "controls"
        PD.MATCH_SHARES = SHARES.get(name, VENETO)
        if with_controls:
            w, f, year, rng = PD.synthetic_panel_years(seed, workers, firms)
        else:
            w, f, rng = PD.synthetic_panel(seed, workers, firms)
        PD.MATCH_SHARES = VENETO
        units = PS.collapse(w, f)
        X, targets, kernels, P = PS.design(w, f, units)
        plan = cleaned(PS.build_plan(units, X, P))
        n, m = units.n, int(units.mover.sum())
        assert units.mover[:m].all() and not units.mover[m:].any()
        root = np.sqrt(units.mass)
        edges = edges_of(units)
        sinv = pinv_sym(X.T @ X)
        primitive = ("worker", "firm", "sorting")
        B = {k: X @ sinv @ targets[k] @ sinv @ X.T for k in primitive}
        ratio = {k: np.diag(B[k]) / (1.0 - np.diag(P)) for k in primitive}
        lines = [f"{n} {m} {len(edges)} {int(units.worker.max()) + 1} {int(units.firm.max()) + 1} {len(w)}"]
        varies = np.zeros(n, bool)
        if with_controls:
            Z = year_and_tenure(w, f, year)
            varies = PS.varying_units(units, Z)
        for u in range(n):
            lines.append(f"{units.worker[u]} {units.firm[u]} {units.mass[u]:.17g} {int(varies[u])}")
        lines += prediction_rows(units, plan, edges)
        for u in range(m):
            for v in range(u, m):
                lines.append(" ".join(f"{x:.17g}" for x in (P[u, v], *(B[k][u, v] for k in primitive))))
        if with_controls:
            # The kernel of the joint estimate between two units, and that of the firm variance on contrasts.
            joint = PS.record_design(w, f, units, Z, targets, "joint", center=False)
            pair_kernel = {k: PS.joint_pair_kernel(joint, units, plan, k, kernels[k]) for k in (*primitive, "sum")}
            lifted = PS.lift_contrasts(pair_kernel["firm"], plan)
            for u in range(m):
                for v in range(u, m):
                    lines.append(" ".join(f"{x:.17g}" for x in (*(pair_kernel[k][u, v] for k in primitive), lifted[u, v])))
        maker = 1.0 - np.diag(P)
        for u in range(n):
            lines.append(" ".join(f"{x:.17g}" for x in (*(ratio[k][u] for k in primitive), 1.0 / maker[u])))
        psi = 0.15 * rng.standard_normal(int(units.firm.max()) + 1)
        alpha = 0.30 * rng.standard_normal(int(units.worker.max()) + 1)
        if with_controls:
            rec = PS.record_design(w, f, units, Z, targets, "fixedoffset")
            Yrec = alpha[w] + psi[f] + 0.02 * year + 0.2 * (rng.exponential(1.0, (2, len(w))) - 1.0)
            draws = []
            for y in Yrec:
                terms = {k: PS.record_terms(y, y[None] @ rec.kernels[k], rec, center="sample")
                         for k in (*primitive, "sum")}
                draws.append((terms["worker"][0][0], {k: (x[1][0], x[2][0]) for k, x in terms.items()}))
        else:
            mu = (alpha[units.worker] + psi[units.firm]) * root
            Y = mu + 0.2 * (rng.exponential(1.0, (2, n)) - 1.0) * root ** 0.5
            if name == "sparse":
                Y = np.vstack([Y, masked_draw(units, X, P, plan, kernels["sorting"])])
            draws = [(y, {k: (kernels[k] @ y, np.zeros(n)) for k in (*primitive, "sum")}) for y in Y]
        directions = {}
        for k in (*primitive, "sum"):
            lead = Q.leading_direction(X, targets[k])
            remainder = Q.remainder_target(X, targets[k], lead)
            B1 = X @ sinv @ remainder @ sinv @ X.T
            directions[k] = (float(lead.lam[0]), lead.w, target_kernel(X, remainder).C, np.diag(B1) / (1.0 - np.diag(P)))
            if not with_controls:
                lines.append(f"{directions[k][0]:.17g}")
                for vector in (lead.w, directions[k][3]):
                    lines.append(" ".join(f"{x:.17g}" for x in vector))
        flag = flagged_units(plan, n)
        plans, own_flags = [plan], [flag if with_controls else None]
        if name in choices:
            plans += [cleaned(x) for x in PS.choice_plans(units, X, P, CHOICES, seed=1)[1:]]
            assert all(np.array_equal(x.cell_two, plan.cell_two) for x in plans)
            own_flags = [flagged_units(x, n, k) if with_controls else None for k, x in enumerate(plans)]
            for x, own in zip(plans[1:], own_flags[1:]):
                choices[name] += prediction_rows(units, x, edges)
                if with_controls:
                    choices[name].append(" ".join(str(int(x)) for x in own))
        for y, terms in draws:
            lines.append(" ".join(f"{x:.17g}" for x in y))
            left_out = (y - P @ y) / maker
            lines.append(" ".join(f"{x:.17g}" for x in left_out))
            for part in (0, 1):
                for k in primitive:
                    lines.append(" ".join(f"{x:.17g}" for x in terms[k][part]))
            a = y * PS.residuals(y, plan)[0]
            effect = sinv @ (X.T @ y)
            block_rows = [y - P @ y, effect[units.worker]]
            deviation = PS.stayer_deviations(units, y - P @ y, effect[: int(units.worker.max()) + 1])
            flagged_rows, bounds, single_rows = [], [], []
            for k in ("worker", "firm", "sorting", "sum"):
                C = kernels[k]
                load, within = terms[k]
                changes = PS.Changes(C, plan, units) if k == "firm" else None
                est = PS.estimate(y, C, plan, np.zeros(n), units.mass, shift=(load - C @ y)[None],
                                  within=within[None], changes=changes, left_out=(left_out[None], maker))
                first = changes.first_products(y) if changes else a
                row = [float(first @ (C * C) @ first)] + [float(est[key][0]) for key in
                                                 ("first_E", "first_N", "first_D", "pair", "estimate", "conservative")]
                lines.append(" ".join(f"{x:.17g}" for x in row))
                if with_controls:
                    bound = load * left_out + within
                    est = PS.estimate(y, C, plan, np.zeros(n), units.mass, shift=(load - C @ y)[None],
                                      within=within[None], changes=changes, left_out=(left_out[None], maker),
                                      flagged=flag, bound=bound[None])
                    first = np.where(flag, 0.0, first)
                    flagged_rows.append([float(first @ (C * C) @ first)] + [float(est[key][0]) for key in (
                        "first_E", "first_N", "first_D", "pair", "estimate", "conservative")])
                    bounds.append(bound)
                # The stayers as blocks.
                flags = dict(flagged=flag, bound=bound[None]) if with_controls else {}
                block = PS.estimate(y, C, plan, np.zeros(n), units.mass, shift=(load - C @ y)[None],
                                    within=within[None], changes=changes, left_out=(left_out[None], maker),
                                    blocks=deviation, **flags)
                own = first * ~units.mover
                pairs, movers_only = first @ (C * C) @ first, (first - own) @ (C * C) @ (first - own)
                block_rows.append([movers_only] + [float(block[key][0]) for key in ("estimate", "conservative", "stayers")]
                                  + [pairs - movers_only, own @ (C * C) @ own, float(est["estimate"][0])]
                                  + [float(x[0]) for x in PS.reported_variance(block)])
                # Every match of a two-match worker with its own square.
                single_rows.append([])
                for blocks in (None, deviation):
                    single = PS.estimate(y, C, plan, np.zeros(n), units.mass, shift=(load - C @ y)[None],
                                         within=within[None], changes=changes, left_out=(left_out[None], maker),
                                         blocks=blocks, twomatch="bound", varies=varies, **flags)
                    single_rows[-1] += [float(single[key][0]) for key in ("first_D", "estimate", "conservative")]
                if not with_controls:
                    C1 = directions[k][2]
                    changes = PS.Changes(C1, plan, units) if k == "firm" else None
                    first = changes.first_products(y) if changes else a
                    q = PS.estimate(y, C1, plan, np.zeros(n), units.mass, lead=directions[k][1], changes=changes,
                                    left_out=(left_out[None], maker))
                    lines.append(" ".join(f"{x:.17g}" for x in C1 @ y))
                    lines.append(" ".join(f"{x:.17g}" for x in (float(first @ (C1 * C1) @ first), *(float(q[key][0]) for key in (
                        "s11", "s12", "estimate", "f11", "f12", "f22")))))
                    q = PS.estimate(y, C1, plan, np.zeros(n), units.mass, lead=directions[k][1], changes=changes,
                                    left_out=(left_out[None], maker), blocks=deviation)
                    first = first * units.mover
                    block_rows.append([first @ (C1 * C1) @ first] + [float(q[key][0]) for key in (
                        "s11", "s12", "estimate", "f11", "f12", "f22")])
                    single_rows.append([])
                    for blocks in (None, deviation):
                        q = PS.estimate(y, C1, plan, np.zeros(n), units.mass, lead=directions[k][1], changes=changes,
                                        left_out=(left_out[None], maker), blocks=blocks, twomatch="bound")
                        single_rows[-1] += [float(q[key][0]) for key in ("s11", "s12", "estimate")]
            if with_controls:
                lines.append(" ".join(str(int(x)) for x in flag))
                for bound in bounds[:3]:
                    lines.append(" ".join(f"{x:.17g}" for x in bound))
                for row in flagged_rows:
                    lines.append(" ".join(f"{x:.17g}" for x in row))
            # Further linear combinations of the components, each a kernel of its own.
            combined_rows = []
            for weights in COMBINATIONS:
                C = sum(w * kernels[k] for w, k in zip(weights, primitive))
                load, within = (sum(w * terms[k][part] for w, k in zip(weights, primitive)) for part in (0, 1))
                flags = dict(flagged=flag, bound=(load * left_out + within)[None]) if with_controls else {}
                for twomatch in ("symmetric", "bound"):
                    for blocks in (None, deviation):
                        est = PS.estimate(y, C, plan, np.zeros(n), units.mass, shift=(load - C @ y)[None],
                                          within=within[None], left_out=(left_out[None], maker), blocks=blocks,
                                          twomatch=twomatch, varies=varies, **flags)
                        first = np.where(flag, 0.0, a) if with_controls else a
                        first = first if blocks is None else first * units.mover
                        combined_rows.append([float(first @ (C * C) @ first)] + [float(est[key][0]) for key in (
                            "first_E", "first_N", "first_D", "pair", "estimate", "conservative", "stayers")])
            # The pair term with the kernel of the joint estimate, for each rule for two matches and stayers.
            joint_rows = []
            for k in ("worker", "firm", "sorting", "sum") if with_controls else ():
                C, pairs, (load, within) = kernels[k], pair_kernel[k], terms[k]
                changes = PS.Changes(pairs, plan, units) if k == "firm" else None
                first = np.where(flag, 0.0, changes.first_products(y) if changes else a)
                S = PS.lift_contrasts(pairs, plan) if changes else pairs
                for twomatch in ("symmetric", "bound"):
                    for blocks in (None, deviation):
                        est = PS.estimate(y, C, plan, np.zeros(n), units.mass, shift=(load - C @ y)[None], within=within[None],
                                          changes=changes, left_out=(left_out[None], maker), blocks=blocks, twomatch=twomatch,
                                          varies=varies, pair_kernel=pairs, flagged=flag, bound=(load * left_out + within)[None])
                        own = first if blocks is None else first * units.mover
                        joint_rows.append([float(own @ (S * S) @ own)] + [float(est[key][0]) for key in (
                            "first_D", "pair", "estimate")])
            for row in block_rows + single_rows + combined_rows + joint_rows:
                lines.append(" ".join(f"{x:.17g}" for x in row))
            if name in choices:
                found = averages(units, y, P, kernels, terms, directions, plans, own_flags, varies, deviation)
                choices[name] += [" ".join(f"{x:.17g}" for x in row) for row in found]
            squares, forms = None, None
            if with_controls:
                groups = [np.array([np.flatnonzero(units.rec_unit == u)[0] for u in g]) for g in PS.stayer_groups(units)]
                record = Yrec[len(sensitivity[name])]
                net = record - Z @ (rec.H.T @ record)
                squares = SS.within_squares(net, units)
                forms = [SS.stayer_forms(net, rec.kernels[k], groups)[1] for k in ("worker", "sum")]
            sensitivity[name].append(diagnostics(
                units, plan, y, kernels, terms, (left_out, maker), squares, forms, dict(flagged=flag) if with_controls else {}))
        (OUT / f"{name}.txt").write_text("\n".join(lines) + "\n")
        print(name, "units", n, "movers", m, {c: int((plan.cls == c).sum()) for c in ("SR", "S2", "M2y", "M2n", "M3y", "M3n")})
    rows = [row for draws in sensitivity.values() for draw in draws for row in draw]
    (OUT / "sensitivity.txt").write_text("\n".join(" ".join(f"{x:.17g}" for x in row) for row in rows) + "\n")
    (OUT / "choices.txt").write_text("\n".join(row for rows in choices.values() for row in rows) + "\n")


def diagnostics(units, plan, y, kernels, terms, left_out, squares, forms, flags):
    """The rows of one draw in sensitivity.txt (stayer_sensitivity): the centred sums of squares of the
    records of the movers' units, drawn here where the panel has none; the point estimates; the stayers'
    forms of the worker variance and the sum, by stayer; and for at least 3 and at least 30 donors, the
    donors, their average product and variance of a record, the lengths of the stayers' matches with the
    donors, the length they are taken from and the variance; per component the variance, its status and
    whether its first term stands for it, with the stayers as blocks and then with independent records;
    and for the worker variance and the sum the estimate, the two ends of its range and its status by
    length and by record. A number that is withheld is zero."""
    n, m = units.n, int(units.mover.sum())
    point, groups = np.array([0.09, 0.12]), PS.stayer_groups(units)
    size = np.array([len(g) for g in groups])
    if squares is None:
        squares = (0.04 * np.random.RandomState(n).chisquare(np.maximum(units.mass - 1, 1e-300)))[None]
        weight = size / units.mass.sum() * (1 - size / units.mass.sum())
        forms = [np.array([[w * np.var(y[g], ddof=1) for w, g in zip(weight, groups)]])] * 2
    spread = np.array([[np.sum((y[g] - y[g].mean()) ** 2) for g in groups]])
    weight = size / units.mass.sum() * (1 - size / units.mass.sum())
    found = SS.donors(y, plan, units, squares, flags.get("flagged"))
    rows = [squares[0, :m], point, *(q[0] for q in forms)]
    for least in (3, 30):
        lengths = SS.by_length(found, size, least)
        every = [] if lengths is None else [
            x for k in sorted(set(size)) for x in (k, lengths.count[k], lengths.source[k], lengths.mean[k][0])]
        rows.append([len(found.size), found.product.mean(), found.record.mean()])
        rows.append(every)
        for blocks in (np.zeros((1, n)), None):
            for k in ("worker", "firm", "sorting", "sum"):
                C, (load, within) = kernels[k], terms[k]
                changes = PS.Changes(C, plan, units) if k == "firm" else None
                same = dict(shift=(load - C @ y)[None], within=within[None], changes=changes,
                            left_out=(left_out[0][None], left_out[1]), **flags)
                if flags:
                    same["bound"] = (load * left_out[0] + within)[None]
                pair = PS.estimate(y, C, plan, np.zeros(n), units.mass, blocks=blocks, **same)["pair"]
                one = SS.imputed_variance(y, C, plan, units, lengths=lengths, pair=pair, beside=int(blocks is not None), **same)
                rows.append([float(x[0]) for x in one])
        for version in ("length", "record"):
            for t in range(2):
                x = SS.point_estimates(point[t], weight, forms[t], size, spread, lengths)[version]
                rows.append([float(np.ravel(v)[0]) for v in x])
    return [np.nan_to_num(np.array(row, dtype=float)) for row in rows]


def one_prediction():
    """Wage differences a = 2 or 10 for AB and x = 1 or 11 for the first AC worker, 0 for BC and 6
    for the second, second matches at zero and repeated wages identical: the choice of the square
    for AB from averages over all contrasts would let it depend on a through the AC predictions."""
    size = [1, 1, 3, 1]
    w = np.repeat(np.arange(4), np.array(size) * 2)
    f = np.repeat([0, 1, 1, 2, 0, 2, 0, 2], np.repeat(size, 2))
    units = PS.collapse(w, f)
    X, targets, kernels, P = PS.design(w, f, units)
    plan = PS.build_plan(units, X, P)
    sinv = pinv_sym(X.T @ X)
    B = X @ sinv @ targets["firm"] @ sinv @ X.T
    maker = 1.0 - np.diag(P)
    C = kernels["firm"]
    lines = [f"{units.n} 4 3 {len(w)}"]
    lines += [f"{units.worker[u]} {units.firm[u]} {units.mass[u]:.17g}" for u in range(units.n)]
    for matrix in (P, B):
        lines += [" ".join(f"{x:.17g}" for x in row) for row in matrix]
    lines.append(" ".join(f"{x:.17g}" for x in np.diag(B) / maker))
    lines.append(" ".join(f"{x:.17g}" for x in 1.0 / maker))
    lines += [" ".join(f"{x:.17g}" for x in row) for row in C]
    estimates = []
    for a in (2.0, 10.0):
        for x in (1.0, 11.0):
            y = np.array([a, 0.0, 0.0, 0.0, x, 0.0, 6.0, 0.0]) * np.sqrt(units.mass)
            lines.append(" ".join(f"{v:.17g}" for v in y))
            left_out = (y - P @ y) / maker
            est = PS.estimate(y, C, plan, np.zeros(units.n), units.mass, changes=PS.Changes(C, plan, units),
                              left_out=(left_out[None], maker))
            estimates.append(float(est["estimate"][0]))
    lines.append(" ".join(f"{x:.17g}" for x in estimates))
    (OUT / "one_prediction.txt").write_text("\n".join(lines) + "\n")


def joint_loads():
    """joint_loads.txt: the inputs from which the native pass forms the loads with controls and
    the loads it must form, for the fixed-offset and the joint estimate. Four cases: the outside
    review's case of finding 3 (three AB movers and two stayers at A, two records each, one
    control) and the panel with year dummies and tenure whose controls vary across the records of a
    match, each with and without centring. All by unit: the unit's mass, worker and firm; per control
    its unit sums, those net of the two-way effects and the sums of products of its deviations
    from the unit mean with those of the outcome net of the fitted controls and with the leave-out
    residuals of the joint fit; the inverse of Z'M_0 Z; the sums of these residuals; the outcome
    net of the fitted controls u, the joint estimate's correction outcome and its residuals; per
    primitive target the two-way loads of u, the two-way ratios and the joint ratios; the number of units
    within which a control varies and, for each of them, the unit, its number of records, its two-way
    leverage and joint leave-out factor, and by record the controls, the leave-out residual, u, the
    correction outcome and per primitive target the unit's joint B_gg times the leave-out residuals, the
    correction outcomes and a vector of ones; and per reported target the unit loads, within terms and
    bounds of either estimate."""
    w0 = np.array([0, 0, 1, 1, 2, 2, 3, 3, 4, 4])
    f0 = np.array([0, 1, 0, 1, 0, 1, 0, 0, 0, 0])
    z0 = np.array([1, -1, 2, -2, -3, 3, 1, -1, 1, -1.0])[:, None]
    y0 = 3.0 * z0[:, 0] + np.array([0.8, -0.3, 1.03, 0.15, -0.1, 1.34, -0.44, 0.39, 0.5, 1.8])
    w, f, year, rng = PD.synthetic_panel_years(2, 110, 16)
    T = int(year.max()) + 1
    Z = np.zeros((len(w), T - 1))
    Z[np.arange(len(w)), np.maximum(year - 1, 0)] = year > 0
    key = w.astype(np.int64) * (int(f.max()) + 1) + f
    began = np.full(int(key.max()) + 1, T)
    np.minimum.at(began, key, year)
    Z = np.column_stack([Z, year - began[key]])
    psi = 0.15 * rng.standard_normal(int(f.max()) + 1)
    alpha = 0.30 * rng.standard_normal(int(w.max()) + 1)
    y = alpha[w] + psi[f] + Z @ (0.3 * np.arange(1, Z.shape[1] + 1)) + 0.2 * rng.standard_normal(len(w))
    cases = [(w0, f0, z0, y0, True), (w0, f0, z0, y0, False), (w, f, Z, y, True), (w, f, Z, y + 2.0, False)]
    primitive = ("worker", "firm", "sorting")
    lines = [str(len(cases))]
    row = lambda x: " ".join(f"{v:.17g}" for v in x)
    for w, f, Z, y, center in cases:
        units = PS.collapse(w, f)
        X, targets, _, P = PS.design(w, f, units)
        rec = PS.record_design(w, f, units, Z, targets, "joint", center=center)
        fo = PS.record_design(w, f, units, Z, targets, "fixedoffset", center=center)
        E, member, N, n, q = rec.E, rec.E != 0, len(w), units.n, Z.shape[1]
        root = np.sqrt(units.mass)
        cen = (lambda x: x - x.mean()) if center else (lambda x: x)
        cen_u = (lambda x: x - root * (root @ x) / units.mass.sum()) if center else (lambda x: x)
        Xr = rec.X0
        M0 = np.eye(N) - Xr @ pinv_sym(Xr.T @ Xr) @ Xr.T
        zc = cen(y)
        u = cen(zc - Z @ (rec.H.T @ y))
        e = M0 @ u
        left = rec.R @ y
        dev = lambda x: x - (E.T @ x / root)[units.rec_unit]       # deviation from the unit mean
        sinv = pinv_sym(X.T @ X)
        Mu = np.eye(n) - P
        rJ, DJ = PS.joint_ratios(rec, units), PS.joint_blocks(rec, units)
        lines.append(f"{n} {q} {int(center)}")
        for x in (units.mass, units.worker, units.firm):
            lines.append(row(x))
        for k in range(q):
            lines.append(row(E.T @ Z[:, k]))
            lines.append(row(E.T @ (M0 @ Z[:, k])))
            lines.append(row(dev(Z[:, k]) * dev(u) @ member))
            lines.append(row(dev(Z[:, k]) * left @ member))
        lines.append(row(np.linalg.inv(rec.ZMZ).ravel()))
        lines.append(row(E.T @ left))
        uu, eu = E.T @ u, E.T @ e
        for x in (uu, E.T @ zc, eu):
            lines.append(row(x))
        for k in primitive:
            Bu = X @ sinv @ targets[k] @ sinv @ X.T
            r0 = np.diag(Bu) / (1.0 - np.diag(P))
            g0 = Bu @ uu - 0.5 * cen_u(r0 * eu) - 0.5 * Mu @ (r0 * uu)
            for x in (g0, r0, rJ[k]):
                lines.append(row(x))
        MJ = M0 @ (np.eye(N) - Z @ rec.H.T)
        XJ = np.hstack([Xr, Z])
        half = (XJ @ pinv_sym(XJ.T @ XJ))[:, : Xr.shape[1]]
        varying = [g for g in range(n) if (np.ptp(Z[member[:, g]], axis=0) != 0).any()]
        lines.append(str(len(varying)))
        for g in varying:
            own = np.flatnonzero(member[:, g])
            c = np.full(len(own), 1.0 / np.sqrt(len(own)))
            lines.append(row([g, len(own), P[g, g], c @ np.linalg.solve(MJ[np.ix_(own, own)], c)]))
            acted = [half[own] @ targets[k] @ half[own].T @ np.column_stack([left[own], zc[own], np.ones(len(own))])
                     for k in primitive]
            for i, r in enumerate(own):
                lines.append(row(np.r_[Z[r], left[r], u[r], zc[r], [x for A in acted for x in A[i]]]))
        for kind in ("fixedoffset", "joint"):
            for k in (*primitive, "sum"):
                L = y @ fo.kernels[k] if kind == "fixedoffset" else PS.joint_loads(y, rec, k, DJ[k], center)[0]
                assert kind == "fixedoffset" or np.allclose(L, y @ rec.kernels[k], rtol=1e-9, atol=1e-10)
                for x in (E.T @ L, L * dev(u) @ member, L * left @ member):
                    lines.append(row(x))
    (OUT / "joint_loads.txt").write_text("\n".join(lines) + "\n")


def single_contrast():
    """single_contrast.txt: which square a contrast with one prediction takes when controls are fitted,
    chosen at the coefficients of the fit without its worker. A sparse panel with year dummies and a
    control drawn per record. The design as in the panels above; per control its unit sums, and those
    net of the two-way effects; the inverse of Z'M_0 Z and the leave-out factors; per contrast with one
    prediction the deviations of its records' controls from their match means; and per draw the unit
    outcomes net of the fitted controls, their two-way residuals, per control the products of the
    deviations of the control and of the outcome, and per contrast the coefficients of the full sample
    less those without the worker, the choice, one for the contrast itself, and the contrast at the
    coefficients without the worker, in means."""
    w, f, year, rng = PD.synthetic_panel_years(3, 90, 22)
    Z = np.column_stack([year == t for t in range(1, 6)] + [rng.standard_normal(len(w))]).astype(float)
    units = PS.collapse(w, f)
    X, targets, _, P = PS.design(w, f, units)
    plan, maker = PS.build_plan(units, X, P), 1.0 - np.diag(P)
    for c in np.flatnonzero(~plan.cell_two):
        plan.PI1[c] = plan.PI2[c] = np.where(np.abs(plan.PI1[c]) > 1e-10, plan.PI1[c], 0.0)
    rec = PS.record_design(w, f, units, Z, targets)
    E, member, root, n, m = rec.E, rec.E != 0, np.sqrt(units.mass), units.n, int(units.mover.sum())
    edges, cell = edges_of(units), {(int(a), int(b)): c for c, (a, b) in enumerate(zip(plan.cell_a, plan.cell_b))}
    single = [cell[e] for e in edges if len(e) == 2 and not plan.cell_two[cell[e]]]
    row = lambda x: " ".join(f"{v:.17g}" for v in np.ravel(x))
    lines = [f"{n} {m} {len(edges)} {int(w.max()) + 1} {int(f.max()) + 1} {Z.shape[1]} {len(single)}"]
    lines += [f"{units.worker[u]} {units.firm[u]} {units.mass[u]:.17g}" for u in range(n)]
    for e in edges:
        if len(e) == 2:
            c = cell[e]
            scale = root[e[0]] * root[e[1]] / np.sqrt(units.mass[e[0]] + units.mass[e[1]])
            rows = [plan.PI1[c] / scale, plan.PI2[c] / scale if plan.cell_two[c] else np.zeros(n)]
        else:
            rows = [plan.P1[e[0]] / root[e[0]], plan.P2[e[0]] / root[e[0]]]
        for x in rows:
            support = [(k, x[g[0]] * root[g[0]]) for k, g in enumerate(edges) if abs(x[g[0]] * root[g[0]]) > 1e-12]
            lines.append(" ".join([str(len(support))] + [f"{k} {v:.17g}" for k, v in support]))
    Zt = rec.H @ rec.ZMZ
    for k in range(Z.shape[1]):
        lines += [row(E.T @ Z[:, k]), row(E.T @ Zt[:, k])]
    lines += [row(np.linalg.inv(rec.ZMZ)), row(1.0 / maker)]
    dev = lambda x: x - ((E.T @ x).T / root).T[units.rec_unit]
    for c in single:
        lines.append(row(dev(Z)[member[:, plan.cell_a[c]] | member[:, plan.cell_b[c]]]))
    draws, taken = 8, 0
    lines.append(str(draws))
    for _ in range(draws):
        y = 0.3 * rng.standard_normal(len(w)) + 0.15 * rng.standard_normal(int(f.max()) + 1)[f] \
            + Z @ rng.standard_normal(Z.shape[1])
        net = y - Z @ (rec.H.T @ y)
        U = net @ E
        moved, defined = PS.coefficients_without_worker(units, plan, y, rec, maker)
        assert defined[single].all()
        choice = PS.contrast_choice(units, plan, U, maker, E.T @ Z, moved, defined)[0, single]
        taken += int(choice.sum())
        lines += [row(U), row(U - P @ U)] + [row((dev(Z[:, k]) * dev(net)) @ member) for k in range(Z.shape[1])]
        # The contrast of the two means, without the scale k_a sqrt(f_a) of the reference's contrast.
        scale = plan.ka[single] * root[plan.cell_a[single]]
        value = PS.contrast_without_worker(plan, U, E.T @ Z, moved)[0, single] / scale
        lines += [row(moved[0, single]), row(choice.astype(float)), row(value)]
    assert 0 < taken < draws * len(single)
    (OUT / "single_contrast.txt").write_text("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
    single_contrast()
    one_prediction()
    joint_loads()
