"""Write dense-reference fixtures for the native split-sample tests.

Each fixture fixes a mover graph, firm masses, outcomes and the split paths (taken from the
reference path search), and records the dense reference values of every term. The native
tests read the paths from the fixture so that the estimator is compared on identical supports.

Usage: python fevc/tools/split_inference/make_rust_fixtures.py OUTDIR
"""

from __future__ import annotations

import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from split_inference import graph_reference as G  # noqa: E402
from split_inference import reference as R  # noqa: E402


def paths_from_dense(P: np.ndarray, i: int) -> list[str]:
    return [f"{k}:{int(P[i, k])}" if abs(P[i, k]) == 1.0 else f"{k}:{float(P[i, k])!r}"
            for k in np.flatnonzero(P[i])]


def write_fixture(path: Path, g, mass, y, sup, k, extra: dict | None = None,
                  restricted_map=None, restricted_firms=None, rank=None, rmatrix=None) -> None:
    d = R.pair_sum_decomposition(y, k.C, sup)
    vr = R.variance_estimate(y, k.C, sup)
    lines = [f"firms {g.n_firms}", f"edges {g.n_edges}",
             "tail " + " ".join(map(str, g.tail.tolist())),
             "head " + " ".join(map(str, g.head.tolist())),
             "mass " + " ".join(repr(float(x)) for x in mass),
             "y " + " ".join(repr(float(x)) for x in y)]
    if restricted_map is not None:
        lines.append(f"restricted {restricted_firms} {rank}")
        lines.append("map " + " ".join(map(str, restricted_map)))
    if rmatrix is not None:
        lines.append(f"rrows {rmatrix.shape[0]} {rank}")
        for r, f in zip(*np.nonzero(rmatrix)):
            lines.append(f"rtrip {r} {f} {float(rmatrix[r, f])!r}")
    for i in range(g.n_edges):
        lines.append("p1 " + (" ".join(paths_from_dense(sup.P1, i)) or "-"))
        lines.append("p2 " + (" ".join(paths_from_dense(sup.P2, i)) or "-"))
    cy = k.C @ y
    # Known moments for the exact expectation check (independent of the outcome draw).
    gen = np.random.default_rng(len(y) * 7919 + g.n_firms)
    mu = g.design() @ gen.normal(size=g.n_firms)
    v = gen.uniform(0.3, 2.0, size=g.n_edges)
    b = float(mu.mean())
    lines.append("mu " + " ".join(repr(float(x)) for x in mu))
    lines.append("v " + " ".join(repr(float(x)) for x in v))
    expect = {
        "theta": float(y @ cy),
        "variance": float(vr.estimate[0]),
        "first": float(vr.first_term[0]),
        "bulk": d["bulk"],
        "h_term": d["h_term"],
        "addback": d["addback"],
        "exceptional_pairs": d["exceptional_pairs"],
        "missing_rows": int(sup.missing.sum()),
        "center": b,
        "true_variance": R.true_variance(k.C, mu, v),
        "expected_estimate": R.expected_estimate(k.C, sup, mu, v, b),
    }
    dm = R.pair_sum_decomposition(y, k.C, sup, rule="mixed")
    expect["variance_mixed"] = float(R.variance_estimate(y, k.C, sup, rule="mixed").estimate[0])
    expect["bulk_mixed"] = dm["bulk"]
    expect["h_term_mixed"] = dm["h_term"]
    expect["addback_mixed"] = dm["addback"]
    expect["exceptional_pairs_mixed"] = 2 * dm["exceptional_unordered"]
    expect["expected_mixed"] = R.expected_estimate(k.C, sup, mu, v, b, rule="mixed")
    third = G.third_predictions(g, sup, R.pair_cases(sup))
    expect["rerouted_pairs"] = len(third)
    expect["variance_rerouted"] = float(R.variance_estimate(y, k.C, sup, third=third).estimate[0])
    expect["expected_rerouted"] = R.expected_estimate(k.C, sup, mu, v, b, third=third)
    if extra:
        expect.update(extra)
    for name, value in expect.items():
        lines.append(f"expect {name} {value!r}")
    lines.append("pdiag " + " ".join(repr(float(x)) for x in np.diag(k.P)))
    lines.append("bdiag " + " ".join(repr(float(x)) for x in np.diag(k.B)))
    lines.append("cy " + " ".join(repr(float(x)) for x in cy))
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def firm_variance_fixtures(outdir: Path, count: int, seed: int) -> None:
    rng = np.random.default_rng(seed)
    made = 0
    while made < count:
        n_firms = int(rng.integers(5, 9))
        g = G.random_mover_graph(rng, n_firms=n_firms, n_movers=int(rng.integers(12, 22)),
                                 parallel_share=0.25)
        P1, P2, tel = G.split_support_from_graph(g)
        if (tel["paths"] == 0).any():
            continue
        X = g.design()
        stayers = rng.integers(0, 5, g.n_firms) * 2.0
        A = G.firm_variance_target(g, stayer_years=stayers)
        try:
            k = R.target_kernel(X, A)
        except ValueError:
            continue
        sup = R.SplitSupport(P1, P2)
        sup.validate(X)
        mass = np.bincount(g.tail, minlength=n_firms) + np.bincount(g.head, minlength=n_firms)
        mass = mass + stayers
        y = X @ rng.normal(size=n_firms) + rng.normal(size=g.n_edges) * rng.uniform(0.5, 1.5)
        write_fixture(outdir / f"firmvar_{made:02d}.txt", g, mass, y, sup, k)
        made += 1


def equality_fixtures(outdir: Path, count: int, seed: int) -> None:
    """Two groups of movers on overlapping firms; H0: equal relative firm schedules."""
    rng = np.random.default_rng(seed)
    made = 0
    while made < count:
        shared = int(rng.integers(4, 6))
        own = [int(rng.integers(0, 2)), int(rng.integers(0, 2))]
        firm_ids, tails, heads, group_of_edge = [], [], [], []
        offset = 0
        group_firms = []
        for gidx in range(2):
            J = shared + own[gidx]
            group_firms.append(list(range(offset, offset + J)))
            sub = G.random_mover_graph(rng, n_firms=J, n_movers=int(rng.integers(10, 16)),
                                       parallel_share=0.25)
            tails += (sub.tail + offset).tolist()
            heads += (sub.head + offset).tolist()
            group_of_edge += [gidx] * sub.n_edges
            offset += J
        n_firms = offset
        g = G.MoverGraph(np.array(tails), np.array(heads), n_firms)
        P1, P2, tel = G.split_support_from_graph(g)
        if (tel["paths"] == 0).any():
            continue
        X = g.design()
        # Restricted design: shared firm f of group 2 is identified with firm f of group 1.
        rmap = np.arange(n_firms)
        J1 = len(group_firms[0])
        for f in range(shared):
            rmap[J1 + f] = f
        uniq = {v: i for i, v in enumerate(sorted(set(rmap.tolist())))}
        rmap = np.array([uniq[v] for v in rmap])
        rows = []
        for f in range(1, shared):
            r = np.zeros(n_firms)
            r[f], r[0] = 1, -1
            r[J1 + f], r[J1] = -1, 1
            rows.append(r)
        try:
            k = R.restriction_kernel(X, np.array(rows))
        except ValueError:
            continue
        if k.nested_max_diff > 1e-10:
            continue
        # The native route fits the contracted design; it must span the restricted fit.
        XR = np.zeros((g.n_edges, len(uniq)))
        np.add.at(XR, (np.arange(g.n_edges), rmap[g.head]), 1.0)
        np.add.at(XR, (np.arange(g.n_edges), rmap[g.tail]), -1.0)
        PR = XR @ R.pinv_sym(XR.T @ XR) @ XR.T
        if np.abs((k.P - PR) - k.Q).max() > 1e-10:
            raise AssertionError("contracted design does not reproduce Q")
        sup = R.SplitSupport(P1, P2)
        sup.validate(X)
        psi = rng.normal(size=n_firms)
        psi[J1:J1 + shared] = psi[:shared] + 0.3  # null holds up to a group constant
        y = X @ psi + rng.normal(size=g.n_edges)
        write_fixture(outdir / f"equality_{made:02d}.txt", g, np.ones(n_firms), y, sup, k,
                      restricted_map=rmap.tolist(), restricted_firms=len(uniq), rank=k.rank)
        made += 1


def lowrank_fixtures(outdir: Path, count: int, seed: int) -> None:
    """General user restrictions: random zero-sum contrasts plus a redundant row."""
    rng = np.random.default_rng(seed)
    made = 0
    while made < count:
        n_firms = int(rng.integers(6, 9))
        g = G.random_mover_graph(rng, n_firms=n_firms, n_movers=int(rng.integers(14, 22)),
                                 parallel_share=0.25)
        P1, P2, tel = G.split_support_from_graph(g)
        if (tel["paths"] == 0).any():
            continue
        X = g.design()
        rows = []
        for _ in range(3):
            r = np.zeros(n_firms)
            idx = rng.choice(n_firms, 3, replace=False)
            r[idx] = np.round(rng.normal(size=3), 3)
            r[idx[0]] -= r.sum()
            rows.append(r)
        rows.append(2.0 * rows[0] - rows[1])  # redundant: effective rank 3 of 4 rows
        Rm = np.array(rows)
        try:
            k = R.restriction_kernel(X, Rm)
        except ValueError:
            continue
        sup = R.SplitSupport(P1, P2)
        sup.validate(X)
        y = X @ rng.normal(size=n_firms) + rng.normal(size=g.n_edges)
        write_fixture(outdir / f"lowrank_{made:02d}.txt", g, np.ones(n_firms), y, sup, k,
                      rank=k.rank, rmatrix=Rm)
        made += 1


def weighted_fixtures(outdir: Path, count: int, seed: int) -> None:
    """Averaged multi-path predictions (non-unit weights) on dense multigraphs."""
    rng = np.random.default_rng(seed)
    made = 0
    while made < count:
        n_firms = int(rng.integers(5, 7))
        g = G.random_mover_graph(rng, n_firms=n_firms, n_movers=int(rng.integers(20, 28)),
                                 parallel_share=0.3)
        P1, P2 = G.split_support_multi(g, 5)
        if not (P2 != 0).any(axis=1).all():
            continue
        if not (np.abs(P1[P1 != 0]) < 1).any():
            continue
        X = g.design()
        stayers = rng.integers(0, 5, g.n_firms) * 2.0
        A = G.firm_variance_target(g, stayer_years=stayers)
        try:
            k = R.target_kernel(X, A)
        except ValueError:
            continue
        sup = R.SplitSupport(P1, P2)
        sup.validate(X)
        mass = np.bincount(g.tail, minlength=n_firms) + np.bincount(g.head, minlength=n_firms)
        mass = mass + stayers
        y = X @ rng.normal(size=n_firms) + rng.normal(size=g.n_edges) * rng.uniform(0.5, 1.5)
        write_fixture(outdir / f"wmulti_{made:02d}.txt", g, mass, y, sup, k)
        made += 1


def main() -> None:
    outdir = Path(sys.argv[1])
    outdir.mkdir(parents=True, exist_ok=True)
    firm_variance_fixtures(outdir, 6, 20261119)
    equality_fixtures(outdir, 4, 20261120)
    lowrank_fixtures(outdir, 3, 20261121)
    weighted_fixtures(outdir, 3, 20261122)


if __name__ == "__main__":
    main()
