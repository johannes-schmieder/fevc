"""Dense reference: test of many linear restrictions on firm effects on a general panel
(development; small designs only).

Kline, Saggio and Soelvsten (2020, KSS), Remark 6, on the units of `panel_split`: a mover's match
collapsed to its mean and scaled by the root of its records, each record of a stayer its own unit.
With P_U and P_R the projections of the unrestricted and the restricted model, Q = P_U - P_R of
rank r, M = I - P_U and d_i = Q_ii / (r M_ii), the statistic for H0: R beta = 0 is

    theta = [ |Qy|^2 - sum_i Q_ii y_i (My)_i / M_ii ] / r = y'Ky,   K = Q/r - (DM + MD)/2.

Two partitions of the firm effects have a restricted model that is again two-way: equality of the
firm effects of groups of workers up to a constant (`equal_groups`) and equality within classes of
firms (`equal_within`). A general R (`sparse_restriction`) has no such model.

Three variance estimates:
  A  `kss_variance(pair_products=False)`: KSS's split-sample estimate for the kernel K, with the
     rules of their supplement for pairs without an unbiased product;
  B  `kss_variance()`: the same with products made for such pairs (`panel_split.Reroute`), the
     rules of the native pass for the firm variance;
  D  `null_variance()`: 2 sum_{i != l} K_il^2 pi_il + 4 sum_i (K P_R y)_i^2 s_i, the variance under
     H0, with leave-out products from the network of the restricted model.

A and B are KSS's test, with the upper tail of the normal distribution. D is not in KSS: it is valid
under H0 only, is not a standard error away from H0, and its calibration by a chi-square with r
degrees of freedom rests on simulation. It stays a development estimate until it has been reviewed.

R has no weight on worker effects, so K sees a two-match worker only through the contrast of the
two matches. All three estimates work on these contrasts and on the matches of the other movers,
as `panel_split.Changes` does. Controls are partialled out of the outcome beforehand and held fixed.
"""

from __future__ import annotations

import dataclasses
from dataclasses import dataclass
from types import SimpleNamespace

import numpy as np
from scipy.linalg import null_space
from scipy.sparse import coo_matrix, csr_matrix, vstack
from scipy.sparse.csgraph import connected_components
from scipy.special import gammaincc, ndtr

from . import panel_design as PD
from . import panel_split as PS
from .reference import ctilde, hollow_kernel, pinv_sym

__all__ = ["Design", "equal_groups", "equal_within", "rank_by_counting", "partition_matrix",
           "sparse_restriction", "schur_projection", "Restriction", "restriction", "statistic",
           "Pass", "network_of", "kss_variance", "null_variance", "expected_variance", "p_value", "projected_ratios"]

NOISE = 1e-12             # least-squares weights below this are rounding, not support


# --------------------------------------------------------------------------------------------
# Designs
# --------------------------------------------------------------------------------------------

@dataclass
class Design:
    """The retained units with both firm partitions.

    units.firm holds the unrestricted firm level. level_firm, level_group and restricted map a
    level to its firm, its group (0 for classes) and its level in the restricted model.
    """
    units: PS.Units
    keep: np.ndarray              # retained input records
    order: np.ndarray             # retained records (positions in the input) in the order of units.rec_unit
    level_firm: np.ndarray
    level_group: np.ndarray
    restricted: np.ndarray

    @property
    def workers(self) -> int:
        return int(self.units.worker.max()) + 1

    @property
    def levels(self) -> int:
        return len(self.restricted)

    @property
    def restricted_levels(self) -> int:
        return int(self.restricted.max()) + 1

    def restricted_units(self) -> PS.Units:
        return dataclasses.replace(self.units, firm=self.restricted[self.units.firm])

    def matrix(self, restricted: bool = False) -> np.ndarray:
        """Scaled design [worker dummies, firm-level dummies] of either model."""
        u = self.restricted_units() if restricted else self.units
        J = self.restricted_levels if restricted else self.levels
        X = np.zeros((u.n, self.workers + J))
        X[np.arange(u.n), u.worker] = X[np.arange(u.n), self.workers + u.firm] = np.sqrt(u.mass)
        return X


def _leave_out_set(worker, firm, what):
    try:
        keep = PD.select_sample(worker, firm)
        movers = np.bincount(np.unique(np.stack([worker[keep], firm[keep]]), axis=1)[0]).max() > 1
    except ValueError:
        movers = False
    if not movers:
        raise ValueError(f"{what} has no movers in a leave-out connected set")
    return keep


def _design(worker, firm, group, keep, restricted_key) -> Design:
    position = np.flatnonzero(keep)
    w = PD.relabel(worker[keep])
    base = int(group.max()) + 1
    key, level = np.unique(firm[keep].astype(np.int64) * base + group[keep], return_inverse=True)
    order = np.lexsort((level, w))
    level_firm, level_group = key // base, key % base
    return Design(PS.collapse(w[order], level[order]), keep, position[order], level_firm, level_group,
                  PD.relabel(restricted_key(level_firm, level_group)))


def equal_groups(worker, firm, group, stayers: bool = True) -> Design:
    """H0: the firm effects of the groups differ by constants only.

    The group is constant within worker. The leave-out set of each group is formed separately. A
    firm in the sets of several groups gives one restricted level; a firm in one set only keeps
    its own level, a nuisance parameter in both models.
    """
    worker, firm, group = (PD.relabel(np.asarray(x)) for x in (worker, firm, group))
    if len(np.unique(np.stack([worker, group]), axis=1)[0]) != worker.max() + 1:
        raise ValueError("the group is not constant within worker")
    if group.max() < 1:
        raise ValueError("the group takes one value only")
    keep = np.zeros(len(worker), bool)
    for g in range(group.max() + 1):
        rows = np.flatnonzero(group == g)
        keep[rows] = _leave_out_set(worker[rows], firm[rows], f"group {g}")
    return _checked(_design(worker, firm, group, _with(keep, worker, firm, stayers), lambda f, g: f))


def equal_within(worker, firm, classes, stayers: bool = True) -> Design:
    """H0: firm effects are equal within the classes, which are constant within firm."""
    worker, firm, classes = (PD.relabel(np.asarray(x)) for x in (worker, firm, classes))
    if len(np.unique(np.stack([firm, classes]), axis=1)[0]) != firm.max() + 1:
        raise ValueError("the class is not constant within firm")
    of_firm = np.zeros(firm.max() + 1, np.int64)
    of_firm[firm] = classes
    keep = _leave_out_set(worker, firm, "the panel")
    return _checked(_design(worker, firm, np.zeros(len(worker), np.int64), _with(keep, worker, firm, stayers),
                            lambda f, g: of_firm[f]))


def _with(keep, worker, firm, stayers):
    if stayers:
        return keep
    matches = np.bincount(np.unique(np.stack([worker[keep], firm[keep]]), axis=1)[0], minlength=worker.max() + 1)
    return keep & (matches[worker] > 1)


def _checked(design: Design) -> Design:
    if rank_by_counting(design) < 1:
        raise ValueError("the hypothesis restricts nothing in this sample")
    return design


def _parts(units: PS.Units) -> np.ndarray:
    """Connected component of every firm level."""
    J, W = int(units.firm.max()) + 1, int(units.worker.max()) + 1
    graph = coo_matrix((np.ones(units.n), (units.firm, J + units.worker)), shape=(J + W, J + W))
    return connected_components(graph, directed=False)[1][:J]


def rank_by_counting(design: Design) -> int:
    """rank(X_U) - rank(X_R): a two-way design has rank workers + levels - components."""
    parts = lambda u: len(np.unique(_parts(u)))
    return (design.levels - parts(design.units)) - (design.restricted_levels - parts(design.restricted_units()))


# --------------------------------------------------------------------------------------------
# Restriction matrices and projections
# --------------------------------------------------------------------------------------------

def partition_matrix(design: Design) -> np.ndarray:
    """R of a partition on the coefficients [worker, unrestricted level], with estimable rows.

    A difference between levels of two components (groups) is not estimable by itself. The rows are
    the combinations of all differences within restricted levels whose weights sum to zero in
    every component.
    """
    rows = []
    for level in range(design.restricted_levels):
        first, *others = np.flatnonzero(design.restricted == level)
        for other in others:
            row = np.zeros(design.levels)
            row[other], row[first] = 1.0, -1.0
            rows.append(row)
    rows, part = np.array(rows), _parts(design.units)
    balance = rows @ (part[:, None] == np.unique(part)[None, :])
    if np.any(balance):
        rows = null_space(balance.T).T @ rows
    return np.hstack([np.zeros((len(rows), design.workers)), rows])


def sparse_restriction(design: Design, triplets, tol: float = 1e-10) -> np.ndarray:
    """R from (restriction, unrestricted level, weight) triplets.

    A combination of firm effects is estimable if and only if its weights sum to zero in every
    connected component; other rows are refused. Redundant rows are allowed.
    """
    ids = sorted({t[0] for t in triplets})
    R = np.zeros((len(ids), design.workers + design.levels))
    for i, level, weight in triplets:
        R[ids.index(i), design.workers + int(level)] += weight
    part = _parts(design.units)
    for c in np.unique(part):
        balance = np.abs(R[:, design.workers + np.flatnonzero(part == c)].sum(axis=1))
        bad = np.flatnonzero(balance > tol * np.abs(R).max(axis=1))
        if len(bad):
            raise ValueError(f"restriction {ids[bad[0]]} is not estimable: its weights do not sum to zero "
                             "in a connected component")
    return R


def schur_projection(X, R, rtol: float = 1e-10):
    """Q = X S^+ R'(R S^+ R')^+ R S^+ X' and its rank, the effective rank of the restrictions."""
    sinv = pinv_sym(X.T @ X, rtol)
    G = R @ sinv @ R.T
    values = np.linalg.eigvalsh(G)
    if values.max(initial=0.0) <= 0:
        raise ValueError("the restrictions have rank zero")
    W = X @ sinv @ R.T
    # pinv_sym cuts at rtol * max(largest eigenvalue, 1); scaling G makes the cut relative.
    scale = values.max()
    return W @ pinv_sym(G / scale, rtol) @ W.T / scale, int(np.sum(values > rtol * scale))


@dataclass
class Restriction:
    PU: np.ndarray
    PR: np.ndarray
    Q: np.ndarray
    rank: int
    ratio: np.ndarray             # d_i = Q_ii / (r M_ii)
    K: np.ndarray
    design: Design
    partition: bool


def restriction(design: Design, R: np.ndarray | None = None) -> Restriction:
    """Projections and kernel, of the design's partition or of a general R."""
    X = design.matrix()
    PU = X @ pinv_sym(X.T @ X) @ X.T
    if R is None:
        XR = design.matrix(restricted=True)
        PR, rank = XR @ pinv_sym(XR.T @ XR) @ XR.T, rank_by_counting(design)
        Q = PU - PR
    else:
        Q, rank = schur_projection(X, R)
        PR = PU - Q
    if abs(np.trace(Q) - rank) > 1e-6 * rank:
        raise ValueError(f"the trace of Q is {np.trace(Q)}, not the rank {rank}")
    kernel = hollow_kernel(PU, Q / rank)
    return Restriction(PU, PR, Q, rank, kernel.D, kernel.C, design, R is None)


def statistic(Y, res: Restriction) -> dict:
    """theta from the two fits, with its two parts, for outcome rows Y."""
    Y = np.atleast_2d(Y)
    residual = Y - Y @ res.PU
    gain = np.sum((Y - Y @ res.PR) ** 2, axis=1) - np.sum(residual**2, axis=1)
    correction = np.sum(res.ratio * Y * residual, axis=1)
    return {"theta": gain / res.rank - correction, "gain": gain, "correction": correction}


def projected_ratios(res: Restriction, Z) -> tuple[np.ndarray, float]:
    """d_i from probes Z (n, p) and the unscaled estimate of the rank.

    Each probe goes through both fits, so (Qz)_i^2 estimates Q_ii itself; the difference of two
    leverages with their own errors would be far noisier. Scaling to the known rank removes the
    offset sum_i v_i (Q~_ii - Q_ii) / r of the statistic for equal variances. With a and b the
    means of (P_U z)_i^2 and (Mz)_i^2, 1 + (1 - 2/p) a/b estimates 1 / M_ii, for Gaussian probes
    without bias.
    """
    p = Z.shape[1]
    fit = res.PU @ Z
    q = np.mean((fit - res.PR @ Z) ** 2, axis=1)
    a, b = np.mean(fit**2, axis=1), np.mean((Z - fit) ** 2, axis=1)
    return q / q.sum() * (1.0 + (1.0 - 2.0 / p) * a / b), float(q.sum())


# --------------------------------------------------------------------------------------------
# Predictions and leave-out products
# --------------------------------------------------------------------------------------------

def _single_paths(units: PS.Units, X, plan: PS.Plan):
    """One-prediction contrasts predicted from one shortest path, as in the native pass.

    build_plan predicts them by the fit on every other unit. That prediction uses many more units,
    so many more pairs lack an unbiased product.
    """
    J = int(units.firm.max()) + 1
    adj = [[] for _ in range(J + int(units.worker.max()) + 1)]
    for u in np.flatnonzero(units.mover):
        f, w = int(units.firm[u]), J + int(units.worker[u])
        adj[f].append((w, int(u), 1))
        adj[w].append((f, int(u), -1))
    for c in np.flatnonzero(~plan.cell_two):
        a, b = int(plan.cell_a[c]), int(plan.cell_b[c])
        ka, kb = plan.ka[c], plan.kb[c]
        row = np.zeros(units.n)
        if units.firm[a] == units.firm[b]:
            # In the restricted model a contrast within a class has mean zero: two predictions
            # that are zero and use no unit.
            plan.cell_two[c] = True
            plan.cls[[a, b]] = "M2y"
        else:
            path = PS._paths(adj, int(units.firm[a]), int(units.firm[b]), {a, b}, 1)[0]
            target = ka * X[a] + kb * X[b]
            row[path] = np.linalg.lstsq(X[path].T, target, rcond=None)[0]
            if np.abs(row @ X - target).max() > 1e-9:
                raise ValueError("a prediction from one path is not unbiased")
        plan.PI1[c] = plan.PI2[c] = row
        for u, v, ku, kv in ((a, b, ka, kb), (b, a, kb, ka)):
            plan.P1[u] = row / ku
            plan.P1[u, v] = -kv / ku
    plan.case, plan.use2 = PS.pair_cases_fast(plan.P1 != 0, plan.P2 != 0)
    return plan


class Pass:
    """Leave-out products of one model's network: predictions, pair cases and products made for
    pairs. Its units ("edges") are the contrasts of two-match workers, then the matches of the
    other movers: rows of `edges`, orthonormal in the scaled units.
    """

    def __init__(self, units: PS.Units, X, P) -> None:
        plan = PS.build_plan(units, X, P)
        self.plan = plan = _single_paths(units, X, plan)
        self.units, self.X = units, X
        self.cells = np.flatnonzero(units.mover[plan.cell_a])
        self.rest = np.flatnonzero(units.mover & (plan.kind != "D"))
        a, b, c = plan.cell_a[self.cells], plan.cell_b[self.cells], self.cells
        nc, m = len(c), len(c) + len(self.rest)
        self.contrasts = nc
        self.edges = np.zeros((m, units.n))
        self.edges[np.arange(nc), a], self.edges[np.arange(nc), b] = plan.ka[c], plan.kb[c]
        self.edges[nc + np.arange(len(self.rest)), self.rest] = 1.0
        self.two = np.concatenate([plan.cell_two[c], plan.kind[self.rest] == "E"])

        def weights(contrast, unit, keep):
            rows = np.vstack([contrast[c], unit[self.rest]])
            rows = np.hstack([rows[:, a] / plan.ka[c], rows[:, self.rest]])
            return np.where(keep[:, None] & (np.abs(rows) > NOISE), rows, 0.0)

        self.P1, self.P2 = weights(plan.PI1, plan.P1, np.ones(m, bool)), weights(plan.PI2, plan.P2, self.two)
        # A contrast with two empty predictions counts as missing the second one here. It has the
        # same case either way, since no unit is in its predictions.
        self.case, self.use2 = PS.pair_cases_fast(self.P1 != 0, self.P2 != 0)
        self.left_out = (np.eye(units.n) - P) / (1.0 - np.diag(P))[:, None]
        self.scale = np.concatenate([np.sqrt(units.mass[a] * units.mass[b] / (units.mass[a] + units.mass[b])),
                                     np.sqrt(units.mass[self.rest])])
        # The leave-out residual of a contrast is that of either unit, rescaled.
        self.alone = np.vstack([(self.scale[:nc] / np.sqrt(units.mass[a]))[:, None] * self.left_out[a],
                                self.left_out[self.rest]])
        self.maker = np.concatenate([2.0 - P[a, a] - P[b, b], 1.0 - np.diag(P)[self.rest]])
        self._options = None

    @property
    def options(self) -> dict:
        """(i, l) -> [(p, q, residual rows 1 and 2 of p, residual row of q)] on the edges, for the
        pairs i < l without an unbiased product under KSS's rules: (row1 z)(row2 z) z_q (row_q z)
        is unbiased for the product of the two variances."""
        if self._options is None:
            reroute = PS.Reroute(self.units, self.X, self.plan)
            index = np.concatenate([self.cells, reroute.nc + self.rest])
            place = {int(e): i for i, e in enumerate(index)}
            sparse = csr_matrix(self.edges)
            self._options = {}
            for i, l in zip(*np.nonzero(np.triu(self.case >= 4, 1))):
                found = []
                for p, q, *rows in reroute.pair(index[i], index[l]):
                    p, q = place[int(p)], place[int(q)]
                    r1, r2, one = (np.where(np.abs(x) > NOISE, x, 0.0) for x in (sparse @ row for row in rows))
                    shared = np.flatnonzero((r1 != 0) & (r2 != 0))
                    if list(shared) != [p] or r1[q] != 0 or r2[q] != 0 or one[p] != 0:
                        raise ValueError("a product made for a pair is not unbiased")
                    found.append((p, q, r1, r2, one))
                reroute.memo.clear()
                if found:
                    self._options[int(i), int(l)] = found
        return self._options

    def residuals(self, Y, own_contrast: bool = True):
        """Edge outcomes z, residuals of the two predictions, first leave-out products and the
        variance estimate of every edge: the residual product, or one squared leave-out residual.

        own_contrast: a contrast with one prediction is its own residual where its expected square
        is smaller, judged from the contrasts whose predictions do not use it (KSS's practice).
        """
        Z = Y @ self.edges.T
        e1, e2 = Z - Z @ self.P1.T, Z - Z @ self.P2.T
        alone = Y @ self.alone.T
        nc = self.contrasts
        single = np.flatnonzero(~self.two[:nc])
        if own_contrast and len(single):
            used = (self.P1[:nc, single] != 0) | (self.P2[:nc, single] != 0)
            pool = (self.two[:nc, None] & ~used).astype(float)
            pool[single, np.arange(len(single))] = 0.0
            split = e1[:, :nc] * e2[:, :nc]
            count = pool.sum(axis=0)
            error = split @ pool / np.maximum(count, 1.0)
            signal = (Z[:, :nc] ** 2 - split) @ pool / np.maximum(self.scale[:nc] ** 2 @ pool, 1e-300)
            own = (count > 0) & (error > 0) & (
                self.scale[single] ** 2 * signal < error * (1.0 / self.maker[single] - 1.0))
            alone[:, single] = np.where(own, Z[:, single], alone[:, single])
        return Z, e1, e2, np.where(self.two, e1 * e2, alone**2), alone


def _pair_sum(coefficient, network: Pass, Z, e1, e2, made: bool) -> np.ndarray:
    """sum_{i != l} c_il pi_il with a mean of at most sum c_il s_i s_l for every c.

    pi_il is unbiased in cases 1 to 3 and for pairs with products made for them. In the other
    cases it is zero for c_il >= 0 and a product with centred squares for c_il < 0.
    """
    case, negative = network.case, coefficient < 0
    left = coefficient.copy()
    np.fill_diagonal(left, 0.0)
    total = np.zeros(len(Z))
    if made and network.options:
        rows, value, columns = [[], [], []], [], []
        for (i, l), found in network.options.items():
            left[i, l] = left[l, i] = 0.0
            for _, q, *residual in found:
                for store, row in zip(rows, residual):
                    store.append(csr_matrix(row))
                value.append(2.0 * coefficient[i, l] / len(found))
                columns.append(q)
        r1, r2, one = (vstack(x, format="csr") for x in rows)
        for k in range(0, len(value), 20000):
            part = slice(k, k + 20000)
            total += np.array(value[part]) @ (
                (r1[part] @ Z.T) * (r2[part] @ Z.T) * (one[part] @ Z.T) * Z.T[columns[part]])
    avoiding = {0: Z * e1, 1: Z * e2}              # leave-out product by the prediction used
    split, square = e1 * e2, Z**2
    choice = {0: ~network.use2, 1: network.use2}
    sides = {1: ("a", "a"), 2: ("s", "a"), 3: ("a", "s"), 4: ("a", "q"), 5: ("q", "a"), 6: ("q", "q")}
    for k, (kind_i, kind_l) in sides.items():
        base = (case == k) & (left != 0) & ((k <= 3) | negative)
        for s in (0, 1) if kind_i == "a" else (None,):
            for t in (0, 1) if kind_l == "a" else (None,):
                mask = base
                mask = mask & choice[s] if s is not None else mask
                mask = mask & choice[t].T if t is not None else mask
                if not mask.any():
                    continue
                x, y = (avoiding[c] if c is not None else split if kind == "s" else square
                        for c, kind in ((s, kind_i), (t, kind_l)))
                weight = csr_matrix(left * mask) if mask.mean() < 0.05 else left * mask
                total += np.sum(np.asarray((weight.T @ x.T).T) * y, axis=1)
    return total


# --------------------------------------------------------------------------------------------
# Variance estimates
# --------------------------------------------------------------------------------------------

def _by_class(values, network: Pass):
    """Sums over contrasts, other edges with two predictions and other edges with one."""
    nc, two = network.contrasts, network.two[network.contrasts:]
    return {"contrast": values[:, :nc].sum(axis=1), "split": values[:, nc:][:, two].sum(axis=1),
            "single": values[:, nc:][:, ~two].sum(axis=1)}


def network_of(res: Restriction, restricted: bool) -> Pass:
    """The leave-out products of the unrestricted (A, B) or the restricted model (D)."""
    d = res.design
    if restricted and not res.partition:
        raise ValueError("a general restriction has no network of the restricted model")
    return Pass(d.restricted_units() if restricted else d.units, d.matrix(restricted),
                res.PR if restricted else res.PU)


def kss_variance(Y, res: Restriction, network: Pass, pair_products: bool = True,
                 own_contrast: bool = True) -> dict:
    """Estimates A (pair_products False) and B, with the network of the unrestricted model.

    variance = first_contrast + first_split + first_single - pair,
    pair = 2 (separable + dependence + correction). separable is sum C_il^2 a_i a_l with a the first
    leave-out products, dependence the same for the rest of C~, correction what the products of
    the pair rules add. bound holds one squared residual per edge and no pair term.
    """
    Y = np.atleast_2d(Y)
    C = network.edges @ res.K @ network.edges.T
    np.fill_diagonal(C, 0.0)
    Z, e1, e2, square, alone = network.residuals(Y, own_contrast)
    load = Z @ C
    first = _by_class(4.0 * load**2 * square, network)
    a = Z * e1
    H1, H2 = C * network.P1, C * network.P2
    out = {"first_" + k: v for k, v in first.items()}
    out["separable"] = np.sum((a @ C**2) * a, axis=1)
    out["dependence"] = 4.0 * np.sum((a @ H1.T) * (a @ H2.T), axis=1)
    total = _pair_sum(ctilde(C, SimpleNamespace(P1=network.P1, P2=network.P2)), network, Z, e1, e2, pair_products)
    out["correction"] = total - out["separable"] - out["dependence"]
    out["pair"] = 2.0 * total
    out["variance"] = sum(first.values()) - out["pair"]
    out["bound"] = np.sum(4.0 * load**2 * alone**2, axis=1)
    return out


def null_variance(Y, res: Restriction, network: Pass, own_contrast: bool = True) -> dict:
    """Estimate D, with the network of the restricted model.

    variance = linear_contrast + linear_split + linear_single + quadratic,
    quadratic = 2 (separable + correction). Under H0, B mu = 0 and M mu = 0, so the statistic has
    mean zero, K mu = -MD mu / 2, and P_R y estimates mu without bias. The coefficients C_il^2 enter
    with a positive sign: a pair without an unbiased product takes the one with a centred square.
    """
    Y = np.atleast_2d(Y)
    C = network.edges @ res.K @ network.edges.T
    np.fill_diagonal(C, 0.0)
    Z, e1, e2, square, _ = network.residuals(Y, own_contrast)
    linear = _by_class(4.0 * (Y @ res.PR @ res.K @ network.edges.T) ** 2 * square, network)
    a = Z * e1
    total = -_pair_sum(-C**2, network, Z, e1, e2, True)
    out = {"linear_" + k: v for k, v in linear.items()}
    out["separable"] = np.sum((a @ C**2) * a, axis=1)
    out["correction"] = total - out["separable"]
    out["quadratic"] = 2.0 * total
    out["variance"] = sum(linear.values()) + out["quadratic"]
    return out


def expected_variance(res: Restriction, network: Pass, mu, v, third=None, fourth=None,
                      estimate: str = "B") -> dict:
    """Exact expectation of estimate A, B or D (own_contrast False) under H0, for independent unit
    errors with variances v, third moments and fourth moments (normal errors if not given).

    Also the true variance and the parts of the excess: `first` from the squared loads and
    one squared residual per edge with one prediction, `dropped` from pairs without a product
    whose coefficient is positive, `centred` from products with centred squares.
    """
    E, P1, P2 = network.edges, network.P1, network.P2
    third = np.zeros_like(v) if third is None else third
    fourth = 3.0 * v**2 if fourth is None else fourth
    m, s, m3 = E @ mu, E**2 @ v, E**3 @ third
    # Fourth moment of a combination: sum k^4 (m4 - 3 v^2) + 3 (sum k^2 v)^2.
    m4 = E**4 @ (fourth - 3.0 * v**2) + 3.0 * s**2
    C = E @ res.K @ E.T
    np.fill_diagonal(C, 0.0)
    true = 4.0 * (C @ m) ** 2 @ s + 2.0 * s @ C**2 @ s
    L = E @ res.K @ res.PR @ E.T if estimate == "D" else C
    # Rows of the two residuals whose product stands for the edge's variance.
    alone = network.alone @ E.T
    c1 = np.where(network.two[:, None], np.eye(len(E)) - P1, alone)
    c2 = np.where(network.two[:, None], np.eye(len(E)) - P2, alone)
    g, w = L @ m, c1 * c2
    # E[(g + l'e)^2 (c1'e)(c2'e)] for independent e.
    square = (g**2 * (w @ s) + 2.0 * g * ((L * w) @ m3) + (L**2 * w) @ m4
              + (L**2 @ s) * (w @ s) + 2.0 * ((L * c1) @ s) * ((L * c2) @ s) - 3.0 * (L**2 * w) @ s**2)
    first = 4.0 * square.sum()
    Ct = -C**2 if estimate == "D" else ctilde(C, SimpleNamespace(P1=P1, P2=P2))
    np.fill_diagonal(Ct, 0.0)
    hard = network.case >= 4
    if estimate != "A":
        for i, l in network.options:
            hard[i, l] = hard[l, i] = False
    q = s + m**2
    product = np.outer(s, s)
    bound = np.select([network.case == 4, network.case == 5, network.case == 6],
                      [np.outer(s, q), np.outer(q, s), np.outer(q, q)], 0.0)
    dropped = 2.0 * np.sum((Ct * product)[hard & (Ct > 0)])
    centred = 2.0 * np.sum((-Ct * (bound - product))[hard & (Ct < 0)])
    unbiased = 2.0 * np.sum(Ct * product)
    return {"true": float(true), "variance": float(first - unbiased + dropped + centred),
            "first": float(first - unbiased - true), "dropped": float(dropped), "centred": float(centred)}


def p_value(theta, variance, rank: int, calibration: str = "normal") -> np.ndarray:
    """Upper-tail p-value of z = theta / sqrt(variance), NaN where the variance is not positive.

    "chi2" compares z with (chi2_r - r) / sqrt(2r), for the variance under H0.
    """
    theta, variance = np.broadcast_arrays(np.asarray(theta, float), np.asarray(variance, float))
    z = theta / np.sqrt(np.where(variance > 0, variance, np.nan))
    if calibration == "normal":
        return ndtr(-z)
    if calibration != "chi2":
        raise ValueError(f"unknown calibration {calibration}")
    return gammaincc(rank / 2.0, np.maximum(rank + z * np.sqrt(2.0 * rank), 0.0) / 2.0)
