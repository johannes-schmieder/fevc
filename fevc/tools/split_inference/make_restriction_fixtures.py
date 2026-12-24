"""Fixtures that bind the native restriction test to the dense reference `restriction_panel`.

One text file per panel (numbers separated by blanks), with exact projections. Units are the movers'
matches; the panels with controls also have the stayers' records, which carry weight there:
`year_dummies` with dummies for the years after the first, `years_by_group` with these and their
products with the group. `few_movers_per_control` has movers only and controls that rest on four of them.

 1. n edges contrasts workers levels restricted_levels rank records kind (0 groups, 1 classes)
    controls (0 without)
 2. n lines, one per unit: worker, unrestricted level, restricted level, records, firm, group
 3. without controls
    a. n lines: d, 1/M_ii
    b. n(n+1)/2 lines, pairs u <= v row by row: P_U and Q/r. The kernel is
       Q_uv/r + P_uv (d_u + d_v)/2 for u != v and zero for u = v.
    with controls
    a. one line per record: unit, controls
    b. for every unit g with records in this order, f_g lines of f_g numbers: D_gg = (Q_gg/r) M_gg^{-1}
       of the joint fits. A stayer is one deletion block but a unit per record here: of the block only
       the diagonal is written
    c. n(n+1)/2 lines, pairs u <= v: e_u'K e_v, e_u the unit sum of the records over sqrt(f_u)
 4. the network of the unrestricted model without controls:
    a. edges lines with the units of an edge (second -1 for one unit); contrasts come first
    b. 2 lines per edge with its predictions: count, then edge and weight. Weights apply to
       differences of match means (contrasts) and to match means (other edges)
    c. edges numbers: 1 for two predictions, 0 for one
    d. the number of products made for pairs; for each a line e, l, options, and for each option
       p, q and the line of the prediction made for p (count 0 where both of its own avoid q)
 5. two draws, each: y (units; records with controls); with controls their coefficients; loads Ky;
    leave-out residuals of the unrestricted fit (each unit's records without the unit); theta, |Qy|^2;
    for A and then for B: first_split first_single first_contrast first_stayer separable dependence
    correction pair estimate variance bound replaced

choices.txt holds the variance averaged over CHOICES choices of the predictions for the panels in
CHOICE_PANELS, one after the other: for every choice after the first the predictions and the products
made for pairs, as in 4b and 4d; then a third outcome, for which the estimate B of some choices is
replaced and that of others is not; for each of the two draws and this outcome the terms of A and of B
averaged over the choices, the variance with the replacement of each choice made before (average_variance),
and after them the number of choices replaced and the standard deviation of their variances; and for
few_movers_per_control the design ratio of the averaged estimate B, before any replacement.

    ./.venv/bin/python fevc/tools/split_inference/make_restriction_fixtures.py [directory]
"""
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from split_inference import restriction_panel as RP  # noqa: E402

OUT = Path(__file__).resolve().parents[3] / "rust/crates/vckss-core/tests/fixtures/restriction"
# name: kind, years, seed, workers, firms, classes
CONTROLS = "year_dummies"
BY_GROUP = "years_by_group"
PANELS = {"groups_two_years": ("groups", 2, 1, 95, 6, 0), "groups_six_years": ("groups", 6, 2, 70, 6, 0),
          "classes": ("classes", 6, 3, 75, 12, 4), "thin": ("groups", 6, 4, 75, 11, 0),
          CONTROLS: ("groups", 6, 5, 60, 6, 0), BY_GROUP: ("groups", 3, 6, 80, 6, 0)}
# Four movers from a hub to each of ten firms and a control for every firm, which rests on them alone.
CONCENTRATED = "few_movers_per_control"
CHOICES, CHOICE_PANELS = 3, ("groups_six_years", "thin", CONTROLS, CONCENTRATED)
FIRST = ("split", "single", "contrast", "stayer")
TERMS = tuple("first_" + k for k in FIRST) + (
    "separable", "dependence", "correction", "pair", "estimate", "variance", "bound", "replaced")
MATCH_SHARES = {2: (0.4, 0.6), 3: (0.4, 0.45, 0.15), 6: (0.4, 0.4, 0.15, 0.05)}


def panel(rng, workers, firms, years):
    """Records (worker, firm) of histories with one to four matches; firm sizes are Pareto."""
    size = rng.pareto(1.5, firms) + 1.0
    size /= size.sum()
    worker, firm = [], []
    for w in range(workers):
        matches = 1 + rng.choice(len(MATCH_SHARES[years]), p=MATCH_SHARES[years])
        records = rng.randint(max(matches, 2), years + 1)
        cuts = np.sort(rng.choice(np.arange(1, records), matches - 1, replace=False))
        length = np.diff(np.concatenate([[0], cuts, [records]]))
        worker += [w] * records
        firm += np.repeat(rng.choice(firms, matches, replace=False, p=size), length).tolist()
    return np.array(worker), np.array(firm)


def years_of(worker, years, seed):
    """Calendar year of every record: consecutive years from a random first one, by worker."""
    count = np.bincount(worker)
    start = np.floor(np.random.RandomState(seed).rand(len(count)) * (years - count + 1)).astype(int)
    return (start + count - np.cumsum(count))[worker] + np.arange(len(worker))


def dummies(year):
    return (year[:, None] == np.arange(1, year.max() + 1)).astype(float)


def design(name, stayers=False):
    kind, years, seed, workers, firms, classes = PANELS[name]
    rng = np.random.RandomState(seed)
    worker, firm = panel(rng, workers, firms, years)
    if kind == "groups":
        return RP.equal_groups(worker, firm, rng.randint(0, 2, workers)[worker], stayers), rng
    return RP.equal_within(worker, firm, rng.randint(0, classes, firms)[firm], stayers), rng


def with_years(name=CONTROLS):
    """The panel with stayers, its year of every retained record and the restriction with the
    controls in both fits; the third entry becomes the controls themselves for BY_GROUP."""
    d, rng = design(name, stayers=True)
    _, years, seed, workers, firms, _ = PANELS[name]
    draw = np.random.RandomState(seed)
    worker, _ = panel(draw, workers, firms, years)
    year = years_of(worker, years, seed + 1000)
    if name == CONTROLS:
        return d, rng, year[d.order], RP.restriction(d, controls=dummies(year))
    group = draw.randint(0, 2, workers)[worker]
    Z = np.hstack([dummies(year), dummies(year) * group[:, None]])
    return d, rng, Z[d.order], RP.restriction(d, controls=Z)


def concentrated(signs=(1, 1, -1, -1), firms=10):
    """Movers with one record at a hub and one at their firm, where a control of the firm has these
    signs. The variance estimate with fitted coefficients is too small on average for some orders."""
    worker = np.repeat(np.arange(4 * firms), 2)
    firm = np.stack([np.zeros(4 * firms, int), 1 + np.arange(4 * firms) // 4], axis=1).ravel()
    Z = np.zeros((len(worker), firms))
    Z[2 * np.arange(4 * firms) + 1, np.arange(4 * firms) // 4] = np.tile(np.array(signs, float), firms)
    d = RP.equal_within(worker, firm, 0 * firm)
    return d, np.random.RandomState(7), Z[d.order], RP.restriction(d, controls=Z)


def null_mean(d, rng):
    """Scaled unit means of a wage model that satisfies the hypothesis."""
    worker, level = 0.3 * rng.standard_normal(d.workers), 0.15 * rng.standard_normal(d.restricted_levels)
    return d.matrix(restricted=True) @ np.concatenate([worker, level])


def numbers(values):
    return " ".join(f"{x:.17g}" for x in values)


def row_line(row, scale, own):
    """A prediction row on scaled edge outcomes as weights on differences and match means."""
    support = np.flatnonzero(row)
    return " ".join([str(len(support))] + [f"{x} {row[x] * scale[x] / own:.17g}" for x in support])


def network_lines(net):
    lines = []
    for e in range(len(net.edges)):
        own = np.flatnonzero(net.edges[e])
        # a contrast is the first unit less the second
        own = own[np.argsort(-net.edges[e][own])]
        lines.append(" ".join(map(str, [*own, -1][:2])))
    lines += prediction_lines(net)
    lines.append(" ".join(str(int(x)) for x in net.two))
    return lines + made_lines(net)


def prediction_lines(net):
    scale = net.scale
    return [row_line(P[e], scale, scale[e]) for e in range(len(net.edges)) for P in (net.P1, net.P2)]


def made_lines(net):
    scale, lines = net.scale, [str(len(net.options))]
    for (e, l), found in net.options.items():
        lines.append(f"{e} {l} {len(found)}")
        for p, q, _, second, _ in found:
            made = -second.copy()
            made[p] = 0.0
            own = any(np.array_equal(made != 0, P[p] != 0) for P in (net.P1, net.P2))
            lines += [f"{p} {q}", "0" if own else row_line(made, scale, scale[p])]
    return lines


def pairs(*matrices):
    n = len(matrices[0])
    return [numbers([x[i, j] for x in matrices]) for i in range(n) for j in range(i, n)]


def choice_lines(name, draws, res):
    """The rows of one panel in choices.txt."""
    nets, lines = RP.choice_networks(res, CHOICES, seed=1), []
    for net in nets[1:]:
        assert np.array_equal(net.two, nets[0].two) and not np.array_equal(net.P1, nets[0].P1)
        lines += prediction_lines(net) + made_lines(net)
    Y = 0.2 * np.random.RandomState(11).standard_normal((400, len(draws[0]))) ** 3
    sets = RP.average_variance([RP.kss_variance(Y, res, net) for net in nets])["replaced_sets"]
    some = Y[np.flatnonzero((sets > 0) & (sets < CHOICES))[0]]
    lines.append(numbers(some))
    for y in (*draws, some):
        for made in (False, True):
            outs = [RP.kss_variance(y, res, net, pair_products=made) for net in nets]
            mean, own = RP.average_variance(outs), [out["variance"][0] for out in outs]
            lines.append(numbers([mean[k][0] for k in (*TERMS, "replaced_sets")] + [np.std(own, ddof=1)]))
    if name == CONCENTRATED:
        lines.append(numbers([RP.design_ratio(res, nets)]))
    return lines


def fixture(name, draws=None):
    """The lines of a panel's file, the design, the restriction and the network; the outcomes are added to the
    list `draws`."""
    Z = None
    if name == CONCENTRATED:
        d, rng, Z, res = concentrated()
    elif name in (CONTROLS, BY_GROUP):
        d, rng, Z, res = with_years(name)
        Z = dummies(Z) if name == CONTROLS else Z
    else:
        d, rng = design(name)
        res = RP.restriction(d)
    u, net = d.units, RP.network_of(res)
    lines = [f"{u.n} {len(net.edges)} {net.contrasts} {d.workers} {d.levels} {d.restricted_levels} "
             f"{res.rank} {int(u.mass.sum())} {int(name == CONCENTRATED or PANELS[name][0] == 'classes')} "
             f"{0 if Z is None else Z.shape[1]}"]
    for i, j in enumerate(u.firm):
        lines.append(f"{u.worker[i]} {j} {d.restricted[j]} {int(u.mass[i])} {d.level_firm[j]} {d.level_group[j]}")
    mu = null_mean(d, rng)
    if Z is None:
        lines += [numbers(row) for row in zip(res.ratio, 1.0 / (1.0 - np.diag(res.PU)))]
        lines += pairs(res.PU, res.Q / res.rank)
        noise = np.sqrt(np.sqrt(u.mass))
    else:
        lines += [f"{g} {numbers(z)}" for g, z in zip(u.rec_unit, Z)]
        for g in range(u.n):
            rows = np.flatnonzero(u.rec_unit == g)
            lines += [numbers(row) for row in res.D[np.ix_(rows, rows)]]
        lines += pairs(res.controls.unit.T @ res.K @ res.controls.unit)
        mu = res.controls.unit @ mu + Z @ (0.05 * rng.standard_normal(Z.shape[1]))
        noise = 1.0
    lines += network_lines(net)
    for y in mu + 0.2 * (rng.exponential(1.0, (2, len(mu))) - 1.0) * noise:
        stat = RP.statistic(y, res)
        lines.append(numbers(y))
        if draws is not None:
            draws.append(y)
        if Z is None:
            left_out = net.left_out
        else:
            left_out = res.controls.left_out
            two_way = res.controls.unit @ d.matrix()
            lines.append(numbers(np.linalg.lstsq(np.hstack([Z, two_way]), y, rcond=None)[0][:Z.shape[1]]))
        lines += [numbers(res.K @ y), numbers(left_out @ y), numbers((stat["theta"][0], stat["gain"][0]))]
        for made in (False, True):
            terms = RP.kss_variance(y, res, net, pair_products=made)
            lines.append(numbers([terms[k][0] for k in TERMS]))
    return lines, d, res, net


def main(out=OUT):
    out.mkdir(parents=True, exist_ok=True)
    choices = {}
    for name in (*PANELS, CONCENTRATED):
        draws = []
        lines, d, res, net = fixture(name, draws)
        (out / f"{name}.txt").write_text("\n".join(lines) + "\n")
        if name in CHOICE_PANELS:
            choices[name] = choice_lines(name, draws, res)
        print(name, "units", d.units.n, "rank", res.rank, "contrasts", net.contrasts, "one prediction",
              int((~net.two).sum()), "pairs without a product", int(np.triu(net.case >= 4, 1).sum()), "made",
              len(net.options))
    rows = [line for name in CHOICE_PANELS for line in choices[name]]
    (out / "choices.txt").write_text("\n".join(rows) + "\n")


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
