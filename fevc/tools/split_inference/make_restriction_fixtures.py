"""Fixtures that bind the native restriction test to the dense reference `restriction_panel`.

One text file per panel (movers only; numbers separated by blanks), with exact projections:

 1. n edges contrasts workers levels restricted_levels rank records kind (0 groups, 1 classes)
 2. n lines, one per unit: worker, unrestricted level, restricted level, records, firm, group
 3. n lines: d, 1/M_ii (unrestricted), 1/(1 - P_R,ii)
 4. n(n+1)/2 lines, pairs u <= v row by row: P_U and Q/r. The kernel is Q_uv/r + P_uv (d_u + d_v)/2
    for u != v and zero for u = v.
 5. twice, for the network of the unrestricted and of the restricted model:
    a. edges lines with the units of an edge (second -1 for one unit); contrasts come first
    b. 2 lines per edge with its predictions: count, then edge and weight. Weights apply to
       differences of match means (contrasts) and to match means (other edges). Both lines have
       count 0 for a contrast within a class: two predictions, both zero.
    c. edges numbers: 1 for two predictions, 0 for one
    d. the number of products made for pairs; for each a line e, l, options, and for each option
       p, q and the line of the prediction made for p (count 0 where both of its own avoid q)
 6. two draws, each: y; loads Ky; loads K P_R y; leave-out residuals of the two fits; theta, |Qy|^2;
    A: first_split first_single first_contrast separable dependence correction pair variance bound
    B: the same
    D: linear_split linear_single linear_contrast separable correction quadratic variance

    ./.venv/bin/python fevc/tools/split_inference/make_restriction_fixtures.py [directory]
"""
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from split_inference import restriction_panel as RP  # noqa: E402

OUT = Path(__file__).resolve().parents[3] / "rust/crates/vckss-core/tests/fixtures/restriction"
# name: kind, years, seed, workers, firms, classes
PANELS = {"groups_two_years": ("groups", 2, 1, 95, 6, 0), "groups_six_years": ("groups", 6, 2, 70, 6, 0),
          "classes": ("classes", 6, 3, 75, 12, 4), "thin": ("groups", 6, 4, 75, 11, 0)}
FIRST = ("split", "single", "contrast")
KSS_TERMS = tuple("first_" + k for k in FIRST) + ("separable", "dependence", "correction", "pair", "variance", "bound")
NULL_TERMS = tuple("linear_" + k for k in FIRST) + ("separable", "correction", "quadratic", "variance")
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


def design(name, stayers=False):
    kind, years, seed, workers, firms, classes = PANELS[name]
    rng = np.random.RandomState(seed)
    worker, firm = panel(rng, workers, firms, years)
    if kind == "groups":
        return RP.equal_groups(worker, firm, rng.randint(0, 2, workers)[worker], stayers), rng
    return RP.equal_within(worker, firm, rng.randint(0, classes, firms)[firm], stayers), rng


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
    scale = net.scale
    lines = []
    for e in range(len(net.edges)):
        own = np.flatnonzero(net.edges[e])
        # a contrast is the first unit less the second
        own = own[np.argsort(-net.edges[e][own])]
        lines.append(" ".join(map(str, [*own, -1][:2])))
    for e in range(len(net.edges)):
        lines += [row_line(P[e], scale, scale[e]) for P in (net.P1, net.P2)]
    lines.append(" ".join(str(int(x)) for x in net.two))
    lines.append(str(len(net.options)))
    for (e, l), found in net.options.items():
        lines.append(f"{e} {l} {len(found)}")
        for p, q, _, second, _ in found:
            made = -second.copy()
            made[p] = 0.0
            own = any(np.array_equal(made != 0, P[p] != 0) for P in (net.P1, net.P2))
            lines += [f"{p} {q}", "0" if own else row_line(made, scale, scale[p])]
    return lines


def fixture(name):
    d, rng = design(name)
    u, res = d.units, RP.restriction(d)
    nets = [RP.network_of(res, restricted) for restricted in (False, True)]
    kind = int(PANELS[name][0] == "classes")
    lines = [f"{u.n} {len(nets[0].edges)} {nets[0].contrasts} {d.workers} {d.levels} {d.restricted_levels} "
             f"{res.rank} {int(u.mass.sum())} {kind}"]
    for i, j in enumerate(u.firm):
        lines.append(f"{u.worker[i]} {j} {d.restricted[j]} {int(u.mass[i])} {d.level_firm[j]} {d.level_group[j]}")
    for row in zip(res.ratio, 1.0 / (1.0 - np.diag(res.PU)), 1.0 / (1.0 - np.diag(res.PR))):
        lines.append(numbers(row))
    for i in range(u.n):
        lines += [numbers((res.PU[i, j], res.Q[i, j] / res.rank)) for j in range(i, u.n)]
    for net in nets:
        lines += network_lines(net)
    mu = null_mean(d, rng)
    for y in mu + 0.2 * (rng.exponential(1.0, (2, u.n)) - 1.0) * np.sqrt(np.sqrt(u.mass)):
        stat = RP.statistic(y, res)
        lines += [numbers(x) for x in (y, res.K @ y, res.K @ (res.PR @ y), nets[0].left_out @ y, nets[1].left_out @ y)]
        lines.append(numbers((stat["theta"][0], stat["gain"][0])))
        for terms, keys in ((RP.kss_variance(y, res, nets[0], pair_products=False), KSS_TERMS),
                            (RP.kss_variance(y, res, nets[0]), KSS_TERMS),
                            (RP.null_variance(y, res, nets[1]), NULL_TERMS)):
            lines.append(numbers([terms[k][0] for k in keys]))
    return lines, d, res, nets


def main(out=OUT):
    out.mkdir(parents=True, exist_ok=True)
    for name in PANELS:
        lines, d, res, nets = fixture(name)
        (out / f"{name}.txt").write_text("\n".join(lines) + "\n")
        print(name, "units", d.units.n, "rank", res.rank, *(
            f"| {label}: contrasts {net.contrasts}, one prediction {int((~net.two).sum())}, pairs without a product "
            f"{int((np.triu(net.case >= 4, 1)).sum())}, made {len(net.options)}"
            for label, net in zip(("unrestricted", "restricted"), nets)))


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
