"""Synthetic long panels for the dense split-sample references (development).

make_panel draws worker histories with the six-year Veneto mix of one-, two-, three- and
four-match workers; select_sample keeps movers in the component of the mover match graph with the
most matches, with every match bridge removed to a fixed point, and stayers with at least two
records at a retained firm. This is close to the sample of fevc's point estimator but not the
same on thin panels: fevc ranks components by firms and then records, and drops a worker who is
a cut vertex with all matches (restriction_panel.select_production). The fixtures of the
split-sample references are built on this rule.
"""
import numpy as np
from scipy.sparse import csr_matrix
from scipy.sparse.csgraph import connected_components

__all__ = ["make_panel", "select_sample", "relabel", "synthetic_panel", "synthetic_panel_years"]

T_YEARS = 6
MATCH_SHARES = [0.60, 0.29, 0.085, 0.025]     # workers with 1, 2, 3, 4 matches (six-year Veneto)


def make_panel(rng, W, J, regions=4, cross=0.15):
    size = rng.pareto(1.3, J) + 1.0
    region = rng.randint(0, regions, J)
    worker, firm = [], []
    for w in range(W):
        m = 1 + rng.choice(4, p=MATCH_SHARES)
        lo = max(m, 2)
        nrec = T_YEARS if rng.rand() < 0.55 else rng.randint(lo, T_YEARS + 1)
        cuts = np.sort(rng.choice(np.arange(1, nrec), m - 1, replace=False)) if m > 1 else np.array([], int)
        lengths = np.diff(np.concatenate([[0], cuts, [nrec]]))
        used = []
        for length in lengths:
            for _ in range(200):
                if used and rng.rand() > cross:
                    pool = np.flatnonzero(region == region[used[-1]])
                else:
                    pool = np.arange(J)
                j = int(rng.choice(pool, p=size[pool] / size[pool].sum()))
                if j not in used:
                    break
            else:
                break
            used.append(j)
            worker += [w] * int(length)
            firm += [j] * int(length)
    return np.array(worker), np.array(firm), region


def relabel(a):
    return np.unique(a, return_inverse=True)[1]


def find_bridges(n_nodes, a, b):
    adj = [[] for _ in range(n_nodes)]
    for e, (x, y) in enumerate(zip(a.tolist(), b.tolist())):
        adj[x].append((y, e))
        adj[y].append((x, e))
    disc = [-1] * n_nodes
    low = [0] * n_nodes
    out = np.zeros(len(a), dtype=bool)
    t = 0
    for root in range(n_nodes):
        if disc[root] != -1 or not adj[root]:
            continue
        disc[root] = low[root] = t
        t += 1
        stack = [(root, -1, 0)]
        while stack:
            v, pe, i = stack.pop()
            if i < len(adj[v]):
                stack.append((v, pe, i + 1))
                x, e = adj[v][i]
                if e == pe:
                    continue
                if disc[x] == -1:
                    disc[x] = low[x] = t
                    t += 1
                    stack.append((x, e, 0))
                else:
                    low[v] = min(low[v], disc[x])
            elif stack:
                p = stack[-1][0]
                low[p] = min(low[p], low[v])
                if low[v] > disc[p]:
                    out[pe] = True
    return out


def select_sample(worker, firm):
    """Movers: component with the most matches of the mover match graph, with every match bridge
    removed to a fixed point; a mover left with one match is dropped (not reclassified). Stayers:
    one original match, at a retained firm, at least two records. Not fevc's own rule; see the
    module docstring."""
    w0, f0 = relabel(worker), relabel(firm)
    J = f0.max() + 1
    key = w0.astype(np.int64) * J + f0
    mk = np.unique(key)
    nmatch0 = np.bincount(mk // J, minlength=w0.max() + 1)
    is_mover = nmatch0[w0] >= 2
    keep = is_mover.copy()
    for _ in range(100):
        k = np.unique(key[keep])
        kw, kf = k // J, k % J
        nm = np.bincount(kw, minlength=w0.max() + 1)
        ok = nm[kw] >= 2
        g = csr_matrix((np.ones(ok.sum()), (kf[ok], J + kw[ok])), shape=(J + w0.max() + 1,) * 2)
        _, lab = connected_components(g, directed=False)
        counts = np.bincount(lab[kf[ok]])
        big = counts.argmax()
        ok &= lab[kf] == big
        br = np.zeros(len(k), dtype=bool)
        br[np.flatnonzero(ok)] = find_bridges(J + w0.max() + 1, kf[ok], J + kw[ok])
        ok &= ~br
        nm2 = np.bincount(kw[ok], minlength=w0.max() + 1)
        ok &= nm2[kw] >= 2
        new = np.isin(key, k[ok])
        if (new == keep).all():
            break
        keep = new
    firms_kept = np.unique(f0[keep])
    nrec = np.bincount(w0, minlength=w0.max() + 1)
    stayer = (~is_mover) & np.isin(f0, firms_kept) & (nrec[w0] >= 2)
    sel = keep | stayer
    return sel


def synthetic_panel(seed, workers, firms):
    """Selected, relabelled and sorted records (worker, firm) of one synthetic panel."""
    rng = np.random.RandomState(seed)
    worker, firm, _ = make_panel(rng, workers, firms)
    sel = select_sample(worker, firm)
    w, f = relabel(worker[sel]), relabel(firm[sel])
    order = np.lexsort((f, w))
    return w[order], f[order], rng


def synthetic_panel_years(seed, workers, firms):
    """synthetic_panel with a calendar year (0..T_YEARS-1) per record.

    A worker's records are consecutive years from a random first year. The years come from a
    separate generator, so the panel and the returned generator equal synthetic_panel's.
    """
    rng = np.random.RandomState(seed)
    worker, firm, _ = make_panel(rng, workers, firms)
    count = np.bincount(worker)
    first = np.concatenate([[0], np.cumsum(count)[:-1]])
    start = np.floor(np.random.RandomState(seed + 104729).rand(len(count)) * (T_YEARS - count + 1)).astype(np.int64)
    year = start[worker] + np.arange(len(worker)) - first[worker]
    sel = select_sample(worker, firm)
    w, f = relabel(worker[sel]), relabel(firm[sel])
    order = np.lexsort((f, w))
    return w[order], f[order], year[sel][order], rng
