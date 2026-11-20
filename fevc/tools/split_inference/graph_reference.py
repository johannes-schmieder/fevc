"""Reference mover graph, two edge-disjoint witness paths and differenced designs (NumPy only).

In the first-differenced two-period AKM model a mover is an edge between the firms of the two
periods, with x_i = e_{f2} - e_{f1}. The signed sum of wage changes along a path from f1 to f2
is an unbiased prediction of psi_{f2} - psi_{f1}; two edge-disjoint paths avoiding mover i give
the two split predictions of KSS (Section 5.2, design requirements). Paths are found by two
breadth-first augmentations in the residual graph, so the second search may reroute the first
path (greedy deletion can miss a second path that exists).
"""

from __future__ import annotations

from collections import deque
from dataclasses import dataclass

import numpy as np


@dataclass
class MoverGraph:
    """Undirected multigraph over firms; edge i is mover i oriented from tail to head."""

    tail: np.ndarray
    head: np.ndarray
    n_firms: int

    def __post_init__(self) -> None:
        self.adj: list[list[tuple[int, int, int]]] = [[] for _ in range(self.n_firms)]
        for k, (a, b) in enumerate(zip(self.tail.tolist(), self.head.tolist())):
            if a == b:
                raise ValueError("a mover edge must join two different firms")
            self.adj[a].append((b, k, 1))
            self.adj[b].append((a, k, -1))

    @property
    def n_edges(self) -> int:
        return len(self.tail)

    def design(self) -> np.ndarray:
        X = np.zeros((self.n_edges, self.n_firms))
        X[np.arange(self.n_edges), self.head] = 1.0
        X[np.arange(self.n_edges), self.tail] = -1.0
        return X


def _augment(g: MoverGraph, s: int, t: int, banned: int, flow: dict, rotate: int):
    """One BFS augmentation in the residual graph; returns (found, scanned)."""
    parent = {s: None}
    queue = deque([s])
    scanned = 0
    while queue and t not in parent:
        a = queue.popleft()
        nbrs = g.adj[a]
        d = len(nbrs)
        off = rotate % d if d else 0
        for j in range(d):
            b, key, direction = nbrs[(j + off) % d]
            scanned += 1
            if key == banned or b in parent:
                continue
            f = flow.get(key, 0)
            # Edge capacity one in either direction; existing flow can only be cancelled.
            if f != 0 and f == direction:
                continue
            parent[b] = (a, key, direction)
            if b == t:
                break
            queue.append(b)
    if t not in parent:
        return False, scanned
    node = t
    while node != s:
        a, key, direction = parent[node]
        flow[key] = flow.get(key, 0) + direction
        node = a
    return True, scanned


def _decompose(g: MoverGraph, s: int, t: int, flow: dict) -> list[list[tuple[int, int]]]:
    """Split a unit-capacity s-t flow into edge-disjoint simple paths of (edge, sign).

    Deterministic rule shared with the native code: at each node take the unused outgoing
    flow edge with the smallest edge index; a revisited node closes a cycle, which is dropped.
    """
    out = sorted((int(g.tail[k] if f == 1 else g.head[k]), int(k), f)
                 for k, f in flow.items() if f != 0)
    used = [False] * len(out)
    paths = []
    while any(o[0] == s and not used[j] for j, o in enumerate(out)):
        path: list[tuple[int, int]] = []
        nodes = [s]
        node = s
        while node != t:
            j = next(j for j, o in enumerate(out) if o[0] == node and not used[j])
            used[j] = True
            _, key, f = out[j]
            nxt = int(g.head[key] if f == 1 else g.tail[key])
            if nxt in nodes:  # drop a cycle: its signed sum is zero and it only adds noise
                cut = nodes.index(nxt)
                nodes = nodes[: cut + 1]
                path = path[:cut]
            else:
                nodes.append(nxt)
                path.append((key, f))
            node = nxt
        paths.append(path)
    return paths


def two_witnesses(g: MoverGraph, focal: int, rotate: int | None = None):
    """Up to two edge-disjoint signed paths joining the endpoints of `focal`, avoiding it."""
    s, t = int(g.tail[focal]), int(g.head[focal])
    flow: dict[int, int] = {}
    scanned = 0
    found = 0
    rot = focal if rotate is None else rotate
    for _ in range(2):
        ok, sc = _augment(g, s, t, focal, flow, rot)
        scanned += sc
        if not ok:
            break
        found += 1
    return _decompose(g, s, t, flow) if found else [], scanned


def multi_witnesses(g: MoverGraph, focal: int, k: int):
    """Up to k edge-disjoint signed paths joining the endpoints of `focal`, avoiding it."""
    s, t = int(g.tail[focal]), int(g.head[focal])
    flow: dict[int, int] = {}
    found = 0
    for _ in range(k):
        ok, _ = _augment(g, s, t, focal, flow, focal)
        if not ok:
            break
        found += 1
    return _decompose(g, s, t, flow) if found else []


def split_support_multi(g: MoverGraph, k: int):
    """Averaged predictions: up to k disjoint paths dealt into two groups in snake order by
    length (A B B A ...), each group averaged with weights proportional to 1/length."""
    n = g.n_edges
    P1, P2 = np.zeros((n, n)), np.zeros((n, n))
    for i in range(n):
        paths = sorted(multi_witnesses(g, i, k), key=len)
        groups = ([], [])
        for j, path in enumerate(paths):
            groups[0 if j % 4 in (0, 3) else 1].append(path)
        for P, group in zip((P1, P2), groups):
            if not group:
                continue
            inv = sum(1.0 / len(path) for path in group)
            for path in group:
                for key, sign in path:
                    P[i, key] = sign * (1.0 / len(path)) / inv
    return P1, P2


def split_support_from_graph(g: MoverGraph):
    """Dense P1, P2 prediction weights and telemetry for every mover."""
    n = g.n_edges
    P1 = np.zeros((n, n))
    P2 = np.zeros((n, n))
    counts = np.zeros(n, dtype=int)
    scans = np.zeros(n, dtype=int)
    for i in range(n):
        paths, scanned = two_witnesses(g, i)
        scans[i] = scanned
        counts[i] = len(paths)
        paths.sort(key=len)
        for P, path in zip((P1, P2), paths):
            for key, sign in path:
                P[i, key] = sign
    return P1, P2, {"paths": counts, "scanned": scans}


def random_mover_graph(rng: np.random.Generator, n_firms: int, n_movers: int,
                       blocks: int = 1, bridges: int = 1, parallel_share: float = 0.2):
    """Small random multigraph with optional bottleneck blocks and repeated firm pairs."""
    block = np.arange(n_firms) % blocks
    tails, heads = [], []
    while len(tails) < n_movers:
        if tails and rng.random() < parallel_share:
            k = rng.integers(len(tails))
            tails.append(tails[k])
            heads.append(heads[k])
            continue
        b = rng.integers(blocks)
        firms = np.flatnonzero(block == b)
        a, c = rng.choice(firms, 2, replace=False)
        tails.append(int(a))
        heads.append(int(c))
    for _ in range(bridges if blocks > 1 else 0):
        b = rng.integers(blocks - 1)
        a = rng.choice(np.flatnonzero(block == b))
        c = rng.choice(np.flatnonzero(block == b + 1))
        tails.append(int(a))
        heads.append(int(c))
    return MoverGraph(np.array(tails), np.array(heads), n_firms)


def firm_variance_target(g: MoverGraph, stayer_years: np.ndarray | None = None) -> np.ndarray:
    """Person-year-weighted firm variance A = (diag(n) - n n'/N) / N in firm coordinates.

    Each mover contributes one person-year at each endpoint; stayer_years[f] adds stayer
    person-years at firm f (two per two-period stayer).
    """
    nf = np.zeros(g.n_firms)
    np.add.at(nf, g.tail, 1.0)
    np.add.at(nf, g.head, 1.0)
    if stayer_years is not None:
        nf = nf + stayer_years
    N = nf.sum()
    return (np.diag(nf) - np.outer(nf, nf) / N) / N


def reroute(g: MoverGraph, focal: int, banned: set[int]):
    """Shortest signed path joining the endpoints of `focal` avoiding `banned` edges and it."""
    s, t = int(g.tail[focal]), int(g.head[focal])
    parent = {s: None}
    queue = deque([s])
    while queue and t not in parent:
        a = queue.popleft()
        nbrs = g.adj[a]
        d = len(nbrs)
        off = focal % d if d else 0
        for j in range(d):
            b, key, direction = nbrs[(j + off) % d]
            if key == focal or key in banned or b in parent:
                continue
            parent[b] = (a, key, direction)
            if b == t:
                break
            queue.append(b)
    if t not in parent:
        return None
    path = []
    node = t
    while node != s:
        a, key, direction = parent[node]
        path.append((key, direction))
        node = a
    return path[::-1]


def third_predictions(g: MoverGraph, sup, case: np.ndarray) -> dict:
    """Pair-specific third predictions for sign-branch pairs (cases 4-6), where possible.

    For an ordered pair (i, l) the product sigma^2_{i,-l} * sigma3^2_{l,-i} is unbiased for
    v_i v_l when the third prediction of l avoids l, i and the leave-out support of i (and
    symmetrically with the roles exchanged). Returns {(i, l): (row, weights)} with `row` the
    rerouted row; pairs without such a path keep the conservative rule.
    """
    n = sup.n
    out = {}
    use2 = sup.leave_out_choice()
    for i in range(n):
        for l in range(n):
            if i == l or case[i, l] < 4:
                continue
            for row, other in ((l, i), (i, l)):
                q_other = sup.missing[other] and sup.S1[other, row]
                if q_other:
                    continue  # the other row has no prediction excluding `row`
                lo = sup.S2[other] if use2[other, row] else sup.S1[other]
                banned = set(np.flatnonzero(lo).tolist()) | {other}
                path = reroute(g, row, banned)
                if path is None:
                    continue
                w = np.zeros(n)
                for key, sign in path:
                    w[key] = sign
                out[(i, l)] = (row, w)
                break
    return out


def dyad_split_support(g: MoverGraph):
    """Repeated-dyad witnesses (cyclic peers +1/+2 for q >= 3; peer plus a bypass avoiding the
    whole dyad for q = 2 unless the dyad is a bridge of the simple graph); search otherwise."""
    n = g.n_edges
    key = [(min(a, b), max(a, b)) for a, b in zip(g.tail.tolist(), g.head.tolist())]
    groups: dict = {}
    for e in range(n):
        groups.setdefault(key[e], []).append(e)
    simple = list(groups)
    simple_graph = MoverGraph(np.array([a for a, _ in simple]), np.array([b for _, b in simple]),
                              g.n_firms)
    def is_bridge(k):
        a, b = simple[k]
        banned_graph_paths = reroute(simple_graph, k, set())
        return banned_graph_paths is None
    P1 = np.zeros((n, n))
    P2 = np.zeros((n, n))
    for (a, b), members in groups.items():
        q = len(members)
        for p, f in enumerate(members):
            sign = lambda e: 1.0 if g.tail[e] == g.tail[f] else -1.0
            if q >= 3:
                for P, off in ((P1, 1), (P2, 2)):
                    e = members[(p + off) % q]
                    P[f, e] = sign(e)
            elif q == 2:
                other = members[1 - p]
                P1[f, other] = sign(other)
                if not is_bridge(simple.index((a, b))):
                    route = reroute(g, members[0], {members[1]})
                    flip = 1.0 if g.tail[members[0]] == g.tail[f] else -1.0
                    for e, s in route:
                        P2[f, e] = s * flip
            else:
                paths, _ = two_witnesses(g, f)
                paths.sort(key=len)
                for P, path in zip((P1, P2), paths):
                    for e, s in path:
                        P[f, e] = s
    return P1, P2
