"""Two-period panel and dense-reference expectations for the fevc_split Stata parity test.

Writes OUTDIR/panel.csv (worker, firm, year, wage, group) and OUTDIR/expected.do, which
defines scalars with the dense reference values for the firm variance (exact bulk), the
equal-schedules test across groups and a user restriction test. The leave-one-out pruning
and firm labeling replicate the native driver so that the witness paths coincide.

Usage: python fevc/tools/split_inference/stata_parity.py OUTDIR [SEED [WORKERS [FIRMS]]]
"""

from __future__ import annotations

import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from split_inference import graph_reference as G  # noqa: E402
from split_inference import reference as R  # noqa: E402


def is_bridge(n, tail, head, k):
    """Edge k is a bridge if its endpoints disconnect when it is removed."""
    adj = [[] for _ in range(n)]
    for j, (a, b) in enumerate(zip(tail, head)):
        if j != k:
            adj[a].append(b)
            adj[b].append(a)
    seen = {tail[k]}
    stack = [tail[k]]
    while stack:
        v = stack.pop()
        for w in adj[v]:
            if w not in seen:
                seen.add(w)
                stack.append(w)
    return head[k] not in seen


def leave_one_out(n, tail, head):
    keep = np.ones(len(tail), dtype=bool)
    while True:
        idx = np.flatnonzero(keep)
        t, h = tail[idx], head[idx]
        br = np.array([is_bridge(n, t, h, j) for j in range(len(t))], dtype=bool)
        parent = list(range(n))

        def find(x):
            while parent[x] != x:
                parent[x] = parent[parent[x]]
                x = parent[x]
            return x

        for j in range(len(t)):
            if not br[j]:
                a, b = find(t[j]), find(h[j])
                if a != b:
                    parent[a] = b
        size = np.zeros(n, dtype=int)
        for j in range(len(t)):
            if not br[j]:
                size[find(t[j])] += 1
        big = int(np.argmax(size))
        changed = False
        for j, k in enumerate(idx):
            if br[j] or find(t[j]) != big:
                keep[k] = False
                changed = True
        if not changed:
            break
    fmap = -np.ones(n, dtype=int)
    nxt = 0
    for k in np.flatnonzero(keep):
        for f in (tail[k], head[k]):
            if fmap[f] < 0:
                fmap[f] = nxt
                nxt += 1
    return keep, fmap, nxt


def kernel_from(tail, head, J, A=None, Rm=None):
    g = G.MoverGraph(np.asarray(tail), np.asarray(head), J)
    X = g.design()
    P1, P2, tel = G.split_support_from_graph(g)
    sup = R.SplitSupport(P1, P2)
    sup.validate(X)
    k = R.target_kernel(X, A) if Rm is None else R.restriction_kernel(X, Rm)
    return g, sup, k


def main() -> None:
    outdir = Path(sys.argv[1])
    seed = int(sys.argv[2]) if len(sys.argv) > 2 else 20261119
    outdir.mkdir(parents=True, exist_ok=True)
    rng = np.random.default_rng(seed)
    n_firms = int(sys.argv[4]) if len(sys.argv) > 4 else 14
    n_workers = int(sys.argv[3]) if len(sys.argv) > 3 else 150
    firm_values = 100 + 7 * np.arange(n_firms)  # nonconsecutive ids exercise the mapping
    psi = rng.normal(size=n_firms)
    group = (rng.random(n_workers) < 0.5).astype(int)
    f1 = rng.integers(0, n_firms, n_workers)
    move = rng.random(n_workers) < 0.6
    f2 = np.where(move, rng.integers(0, n_firms, n_workers), f1)
    alpha = rng.normal(size=n_workers)
    sd = 0.4 + 0.6 * rng.random(n_workers)
    w1 = alpha + psi[f1] + sd * rng.normal(size=n_workers)
    w2 = alpha + psi[f2] + 0.3 * group + sd * rng.normal(size=n_workers)
    rows = []
    for i in range(n_workers):
        rows.append((i + 1, firm_values[f1[i]], 2001, w1[i], group[i]))
        rows.append((i + 1, firm_values[f2[i]], 2003, w2[i], group[i]))
    with open(outdir / "panel.csv", "w", encoding="utf-8") as fh:
        fh.write("worker,firm,year,wage,group\n")
        for r in rows:
            fh.write(f"{r[0]},{r[1]},{r[2]},{float(r[3])!r},{r[4]}\n")
    # Stata's egen group(firm) orders firms by value, which here is the generation order.
    dy = w2 - w1
    mover = f1 != f2
    lines = []

    # Firm variance on the pooled leave-one-out set.
    idx = np.flatnonzero(mover)
    keep, fmap, J = leave_one_out(n_firms, f1[idx], f2[idx])
    kept = idx[keep]
    tail, head = fmap[f1[kept]], fmap[f2[kept]]
    mass = np.zeros(J)
    np.add.at(mass, tail, 1.0)
    np.add.at(mass, head, 1.0)
    for i in np.flatnonzero(~mover):
        if fmap[f1[i]] >= 0:
            mass[fmap[f1[i]]] += 2.0
    N = mass.sum()
    A = (np.diag(mass) - np.outer(mass, mass) / N) / N
    g, sup, k = kernel_from(tail, head, J, A=A)
    y = dy[kept]
    vr = R.variance_estimate(y, k.C, sup)
    lines += [f"scalar exp_theta = {float(y @ k.C @ y)!r}",
              f"scalar exp_V = {float(vr.estimate[0])!r}",
              f"scalar exp_movers = {len(kept)}",
              f"scalar exp_firms = {J}",
              f"scalar exp_one_split = {int(sup.missing.sum())}",
              f"scalar exp_V_mixed = {float(R.variance_estimate(y, k.C, sup, rule='mixed').estimate[0])!r}"]

    # Equal schedules across groups.
    tails, heads, ys, offsets, maps = [], [], [], [], []
    off = 0
    for gval in (0, 1):
        gi = np.flatnonzero(mover & (group == gval))
        kp, fm, Jg = leave_one_out(n_firms, f1[gi], f2[gi])
        kk = gi[kp]
        tails += (fm[f1[kk]] + off).tolist()
        heads += (fm[f2[kk]] + off).tolist()
        ys += dy[kk].tolist()
        maps.append((fm, off))
        off += Jg
    (fm0, _), (fm1, off1) = maps
    rmap = np.arange(off)
    common = 0
    for f in range(n_firms):
        if fm0[f] >= 0 and fm1[f] >= 0:
            rmap[fm1[f] + off1] = fm0[f]
            common += 1
    comp = {}
    rm2 = np.array([comp.setdefault(v, len(comp)) for v in rmap])
    # Equivalent explicit restrictions: common-firm differences relative to the first common firm.
    commons = [f for f in range(n_firms) if fm0[f] >= 0 and fm1[f] >= 0]
    ref = commons[0]
    Rm = []
    for f in commons[1:]:
        r = np.zeros(off)
        r[fm0[f]] += 1
        r[fm0[ref]] -= 1
        r[fm1[f] + off1] -= 1
        r[fm1[ref] + off1] += 1
        Rm.append(r)
    g2, sup2, k2 = kernel_from(np.array(tails), np.array(heads), off, Rm=np.array(Rm))
    y2 = np.array(ys)
    v2 = R.variance_estimate(y2, k2.C, sup2)
    assert k2.rank == common - 1
    lines += [f"scalar exp_g_stat = {float(y2 @ k2.C @ y2)!r}",
              f"scalar exp_g_V = {float(v2.estimate[0])!r}",
              f"scalar exp_g_rank = {k2.rank}"]

    # User restrictions on the pooled set: two contrasts plus a redundant row.
    inside = [f for f in range(n_firms) if fmap[f] >= 0]
    a, b, c, d = inside[:4]
    triplets = [(1, a, 1.0), (1, b, -1.0), (2, c, 0.5), (2, d, -0.5),
                (3, a, 2.0), (3, b, -2.0), (3, c, 0.5), (3, d, -0.5)]
    Ru = np.zeros((3, J))
    for r, f, w in triplets:
        Ru[r - 1, fmap[f]] += w
    g3, sup3, k3 = kernel_from(tail, head, J, Rm=Ru)
    v3 = R.variance_estimate(y, k3.C, sup3)
    lines += [f"scalar exp_r_stat = {float(y @ k3.C @ y)!r}",
              f"scalar exp_r_V = {float(v3.estimate[0])!r}",
              f"scalar exp_r_rank = {k3.rank}",
              "matrix userR = (" + " \\ ".join(f"{r}, {firm_values[f]}, {w}" for r, f, w in triplets) + ")"]
    (outdir / "expected.do").write_text("\n".join(lines) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
