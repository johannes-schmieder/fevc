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

Two variance estimates, both with the upper tail of the normal distribution:
  B  `kss_variance()`: KSS's split-sample estimate for the kernel K, with products made for pairs
     without an unbiased one (`panel_split.Reroute`), the rules of the native pass for the firm
     variance;
  A  `kss_variance(pair_products=False)`: the same with the rules of KSS's supplement for such pairs.
Neither has a proof that the size is at most nominal in finite samples: rare one-sided shocks whose
sign differs across firms can raise it, whatever the rank and the leverages.

R has no weight on worker effects, so K sees a two-match worker only through the contrast of its
two matches, and the estimates work on these contrasts. That reduction is for two matches only: for
a worker with three or more, K does not vanish on the worker effect, and the matches stay units.

Controls enter both models (`restriction(design, controls=Z)`), and P_U, P_R, Q and M are those of
the two joint fits on the records. The correction is by deletion unit, D_gg = (Q_gg / r) M_gg^{-1},
so that K has zero blocks on the units and theta has mean zero under H0 for any coefficients of the
controls. All records of a stayer are one deletion unit. The worker's level belongs to this unit
alone: M_gg is singular in the constant, on which Q_gg vanishes too, and its inverse is the one on the
other directions. With one unit per record, K has entries between the records of a stayer with three
or more, and dependence among them moves the mean of theta. Partialling them out first does not have this property. The rank comes from the joint
fits: a control that the unrestricted firm levels absorb and the restricted ones do not takes the place
of a restriction. The variance estimate treats the fitted coefficients in the predictions as known:
a prediction that is unbiased with fitted controls uses every unit, and no pair would have an
unbiased product.
"""

from __future__ import annotations

import dataclasses
from dataclasses import dataclass
from types import SimpleNamespace

import numpy as np
from scipy.linalg import null_space
from scipy.sparse import coo_matrix, csr_matrix, vstack
from scipy.sparse.csgraph import connected_components
from scipy.special import ndtr

from . import panel_design as PD
from . import panel_split as PS
from .reference import ctilde, hollow_kernel, pinv_sym

__all__ = ["Design", "select_production", "equal_groups", "equal_within", "rank_by_counting", "partition_matrix",
           "sparse_restriction", "schur_projection", "Restriction", "restriction", "statistic",
           "Pass", "network_of", "choice_networks", "average_variance", "kss_variance", "control_share",
           "design_ratio", "expected_variance", "p_value", "projected_ratios"]

NOISE = 1e-12             # least-squares weights below this are rounding, not support
# Eigenvalues of restrictions scaled to unit standard errors, and of the shares of the controls' variation
# that the levels leave: none up to ABSORBED, some from IDENTIFIED. The rank is not determined in between.
ABSORBED, IDENTIFIED = 1e-12, 1e-7
MARGIN = 1e-9             # smallest eigenvalue of M_gg for a prediction without the unit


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


def _largest(w, f, active, workers):
    """Rows of the component with the most firms, then the most records; a tie is refused."""
    if not active.any():
        return active
    J = int(f.max()) + 1
    graph = coo_matrix((np.ones(active.sum()), (f[active], J + w[active])), shape=(J + workers, J + workers))
    label = connected_components(graph, directed=False)[1]
    firms = np.bincount(label[np.unique(f[active])], minlength=label.max() + 1)
    records = np.bincount(label[f[active]], minlength=label.max() + 1)
    order = np.lexsort((records, firms))[::-1]
    if len(order) > 1 and firms[order[1]] == firms[order[0]] and records[order[1]] == records[order[0]]:
        raise ValueError("two connected components tie for the largest one")
    return active & (label[f] == order[0])


def _cut_workers(w, f, workers):
    """Workers whose removal disconnects the match graph, in which every worker has two matches.

    A worker with a bridge is one. Without a bridge a worker needs two matches into each of two parts.
    """
    J = int(f.max()) + 1
    a, b = np.unique(np.stack([w, f]), axis=1)
    found = np.zeros(workers, bool)
    found[a[PD.find_bridges(workers + J, a, workers + b)]] = True

    def parts(keep):
        graph = coo_matrix((np.ones(keep.sum()), (b[keep], J + a[keep])), shape=(J + workers, J + workers))
        return connected_components(graph, directed=False)[0]

    whole = parts(np.ones(len(a), bool))
    for x in np.flatnonzero((np.bincount(a, minlength=workers) >= 4) & ~found):
        # The worker without its matches is one more component.
        found[x] = parts(a != x) > whole + 1
    return found


def select_production(worker, firm) -> np.ndarray:
    """Retained records: the sample of `select_match_deletion_graph` (graph.rs) with the stayers of
    the point estimate. All False if nothing is left.

    The largest component; its movers; then to a fixed point the largest component, workers with two
    matches or more, workers that are not cut vertices. No bridge remains, because its worker is a cut
    vertex: the worker leaves with all matches. `panel_design.select_sample` removes the match alone and
    ranks components by matches; its sample is not the package's. Stayers: one match, at a retained
    firm, with two records or more.
    """
    w, f = PD.relabel(worker), PD.relabel(firm)
    workers = int(w.max()) + 1

    def matches(rows):
        return np.bincount(np.unique(np.stack([w[rows], f[rows]]), axis=1)[0], minlength=workers)

    every = np.ones(len(w), bool)
    mover = matches(every)[w] >= 2
    active = _largest(w, f, every, workers) & mover
    while active.any():
        active = _largest(w, f, active, workers)
        drop = matches(active) == 1
        if not drop.any():
            drop = _cut_workers(w[active], f[active], workers)
        if not drop.any():
            break
        active &= ~drop[w]
    return active | (~mover & np.isin(f, np.unique(f[active])) & (np.bincount(w)[w] >= 2))


def _leave_out_set(worker, firm, what):
    try:
        keep = select_production(worker, firm)
    except ValueError as error:
        raise ValueError(f"{what}: {error}") from None
    if not keep.any():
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
    """rank(X_U) - rank(X_R) without controls: a two-way design has rank workers + levels -
    components. The number of firms common to all groups less one is this rank for two groups only.
    """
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


def _unit_rows(R):
    size = np.abs(R).max(axis=1, initial=0.0)
    if not np.all(np.isfinite(size) & (size > 0)):
        raise ValueError("a restriction has no weight or one that is not finite")
    return R / size[:, None]


def sparse_restriction(design: Design, triplets, tol: float = 1e-10) -> np.ndarray:
    """R from (restriction, unrestricted level, weight) triplets.

    A combination of firm effects is estimable if and only if its weights sum to zero in every
    connected component; other rows are refused. Redundant rows are allowed. Rows are returned
    with largest weight one.
    """
    triplets = list(triplets)
    for i, level, weight in triplets:
        if level != int(level) or not 0 <= level < design.levels:
            raise ValueError(f"restriction {i}: {level} is not a firm level (0 to {design.levels - 1})")
        if not np.isfinite(weight):
            raise ValueError(f"restriction {i}: the weight of level {level} is not finite")
    if not triplets:
        raise ValueError("no restriction given")
    ids = sorted({t[0] for t in triplets})
    R = np.zeros((len(ids), design.workers + design.levels))
    for i, level, weight in triplets:
        R[ids.index(i), design.workers + int(level)] += weight
    R = _unit_rows(R)
    part = _parts(design.units)
    for c in np.unique(part):
        balance = np.abs(R[:, design.workers + np.flatnonzero(part == c)].sum(axis=1))
        bad = np.flatnonzero(balance > tol * np.abs(R).max(axis=1))
        if len(bad):
            raise ValueError(f"restriction {ids[bad[0]]} is not estimable: its weights do not sum to zero "
                             "in a connected component")
    return R


def schur_projection(X, R, rtol: float = 1e-10):
    """Q = X S^+ R'(R S^+ R')^+ R S^+ X' and its rank, for estimable rows R.

    The rows are scaled to unit standard errors, so neither depends on their units. For estimable
    rows the rank of R S^+ R' is the row rank of R. Restrictions some of which are redundant up to a small
    difference have no determined rank and are refused.
    """
    sinv = pinv_sym(X.T @ X, rtol)
    R = _unit_rows(np.atleast_2d(np.asarray(R, dtype=float)))
    size = np.einsum("ij,jk,ik->i", R, sinv, R)
    if not np.all(size > 0):
        raise ValueError("a restriction has no weight on what the sample identifies")
    R = R / np.sqrt(size * len(R))[:, None]
    values, vectors = np.linalg.eigh(R @ sinv @ R.T)
    keep = values >= IDENTIFIED
    rank = int(keep.sum())
    rows = np.linalg.matrix_rank(R / np.linalg.norm(R, axis=1)[:, None], tol=1e-6)
    if np.any((values > ABSORBED) & ~keep) or rank != rows:
        raise ValueError("the rank of the restrictions is not determined: some are nearly redundant")
    root = X @ sinv @ R.T @ (vectors[:, keep] / np.sqrt(values[keep]))
    return root @ root.T, rank


@dataclass
class Controls:
    """What the joint fits add, on the retained records in the order of units.rec_unit."""
    Z: np.ndarray                 # (N, p), centred
    coefficient: np.ndarray       # (N, p): coefficients y'H of the unrestricted fit
    coefficient_restricted: np.ndarray
    unit: np.ndarray              # (N, n): scaled unit sums, y_unit = y @ unit
    left_out: np.ndarray          # (N, N): residuals of each block from the unrestricted fit without it
    block: np.ndarray             # (N,): deletion block of each record, a mover's match or a whole stayer


@dataclass
class Restriction:
    """Projections and kernel, on the units, or on the records with controls."""
    PU: np.ndarray
    PR: np.ndarray
    Q: np.ndarray
    rank: int
    D: np.ndarray                 # diagonal d_i = Q_ii / (r M_ii); blocks (Q_gg / r) M_gg^{-1} with controls
    K: np.ndarray
    design: Design
    partition: bool
    controls: Controls | None = None

    @property
    def ratio(self) -> np.ndarray:
        return np.diag(self.D)


def restriction(design: Design, R: np.ndarray | None = None, controls=None) -> Restriction:
    """Projections and kernel of the design's partition or of a general R; `controls` has a row for
    every input record of the design and enters both models."""
    if controls is not None:
        if R is not None:
            raise ValueError("controls need a restricted model: a general restriction has none")
        return _joint_restriction(design, np.asarray(controls, dtype=float))
    X = design.matrix()
    PU = X @ pinv_sym(X.T @ X) @ X.T
    if R is None:
        XR = design.matrix(restricted=True)
        PR, rank = XR @ pinv_sym(XR.T @ XR) @ XR.T, rank_by_counting(design)
        Q = PU - PR
    else:
        Q, rank = schur_projection(X, R)
        PR = PU - Q
    _check_trace(Q, rank)
    kernel = hollow_kernel(PU, Q / rank)
    return Restriction(PU, PR, Q, rank, np.diag(kernel.D), kernel.C, design, R is None)


def _check_trace(Q, rank):
    if abs(np.trace(Q) - rank) > 1e-6 * rank:
        raise ValueError(f"the trace of Q is {np.trace(Q)}, not the rank {rank}")


def _add_controls(P, Z):
    """Projection on the two-way design and Z, the number of dimensions Z adds, and H with
    coefficients y'H (of least norm). Z is centred with columns of unit length, so an eigenvalue of
    Z'MZ is a share of variation that the two-way levels leave."""
    MZ = Z - P @ Z
    values, vectors = np.linalg.eigh(Z.T @ MZ)
    if np.any((values > ABSORBED) & (values < IDENTIFIED)):
        raise ValueError("the rank with controls is not determined: a control is nearly a combination of "
                         "the others and the worker and firm effects")
    keep = values >= IDENTIFIED
    H = MZ @ (vectors[:, keep] / values[keep]) @ vectors[:, keep].T
    return P + H @ MZ.T, int(keep.sum()), H


def _joint_restriction(design: Design, controls) -> Restriction:
    u = design.units
    if len(controls) != len(design.keep) or not np.all(np.isfinite(controls)):
        raise ValueError("the controls need one finite row per input record")
    Z = controls.reshape(len(controls), -1)[design.order]
    size = np.abs(Z).max(axis=0, initial=0.0)
    Z = Z - Z.mean(axis=0)
    length = np.linalg.norm(Z, axis=0)
    # A constant has no variation; centring leaves rounding only.
    Z = np.where(length > 1e-12 * np.sqrt(len(Z)) * size, Z / np.where(length > 0, length, 1.0), 0.0)
    unit = np.zeros((len(Z), u.n))
    unit[np.arange(len(Z)), u.rec_unit] = 1.0 / np.sqrt(u.mass[u.rec_unit])
    fits = []
    for restricted in (False, True):
        X = unit @ design.matrix(restricted)
        fits.append(_add_controls(X @ pinv_sym(X.T @ X) @ X.T, Z))
    (PU, added, HU), (PR, added_restricted, HR) = fits
    rank = rank_by_counting(design) + added - added_restricted
    if rank < 1:
        raise ValueError("the hypothesis restricts nothing in this sample once the controls are in both models")
    Q, M = PU - PR, np.eye(len(Z)) - PU
    _check_trace(Q, rank)
    D, left_out = np.zeros_like(Q), np.zeros_like(Q)
    # A mover's match, or a whole stayer.
    worker, mover = u.worker[u.rec_unit], u.mover[u.rec_unit]
    members = np.where(mover, u.rec_unit, u.n + worker)
    for g in np.unique(members):
        i = np.flatnonzero(members == g)
        values, vectors = np.linalg.eigh(M[np.ix_(i, i)])
        if not mover[i[0]]:
            # The level of a stayer: the smallest eigenvalue is zero, with the constant as its vector
            # where it is the only one.
            values, vectors = values[1:], vectors[:, 1:]
        if values[0] <= MARGIN:
            raise ValueError("with the controls a match has no prediction from the others" if mover[i[0]] else
                             "a direction of the controls rests on one stayer")
        inverse = (vectors / values) @ vectors.T
        D[np.ix_(i, i)] = Q[np.ix_(i, i)] @ inverse / rank
        left_out[i] = inverse @ M[i]
    DM = D @ M
    K = Q / rank - (DM + DM.T) / 2.0
    # Exact algebraically; removes rounding only.
    K[members[:, None] == members[None, :]] = 0.0
    return Restriction(PU, PR, Q, rank, D, K, design, True, Controls(Z, HU, HR, unit, left_out, members))


def statistic(Y, res: Restriction) -> dict:
    """theta from the two fits, with its two parts, for outcome rows Y (units; records with controls)."""
    Y = np.atleast_2d(Y)
    residual = Y - Y @ res.PU
    gain = np.sum((Y - Y @ res.PR) ** 2, axis=1) - np.sum(residual**2, axis=1)
    correction = np.sum((Y @ res.D) * residual, axis=1)
    return {"theta": gain / res.rank - correction, "gain": gain, "correction": correction}


def _contrasts(units: PS.Units):
    """(edges, first unit): contrasts of two-match workers, then the other movers' matches, as
    orthonormal rows on the scaled units."""
    order = np.flatnonzero(units.mover)
    order = order[np.argsort(units.worker[order], kind="stable")]
    count = np.bincount(units.worker[order])[units.worker[order]]
    a, b = order[count == 2].reshape(-1, 2).T
    rest = np.sort(order[count > 2])
    E, i = np.zeros((len(a) + len(rest), units.n)), np.arange(len(a))
    both = units.mass[a] + units.mass[b]
    E[i, a], E[i, b] = np.sqrt(units.mass[b] / both), -np.sqrt(units.mass[a] / both)
    E[len(a) + np.arange(len(rest)), rest] = 1.0
    return E, np.concatenate([a, rest])


def projected_ratios(res: Restriction, Z) -> tuple[np.ndarray, float]:
    """d_i from probes Z (n, p) and the unscaled estimate of the rank, without controls.

    Each probe goes through both fits, so (Qz)^2 estimates a diagonal entry of Q itself; the
    difference of two leverages with their own errors would be far noisier. Scaling to the known
    rank removes the offset sum_i v_i (Q~_ii - Q_ii) / r of the statistic for equal variances.

    A two-match worker has one ratio, from its contrast: Q_ii and M_ii are those of the contrast times
    the same weight, so the exact ratios of the two matches are equal, and unequal estimates would
    let the worker effect into the statistic. With a, b and q the means of (P_U z)^2, (Mz)^2 and (Qz)^2,
    q / sum(q) * (1 + a/b) has a bias of order 1/p from their covariances, twice as large for a
    contrast as for its matches. The jackknife over the probes takes it out.
    """
    if res.controls is not None:
        raise ValueError("projected ratios are for models without controls")
    u, p = res.design.units, Z.shape[1]
    E, _ = _contrasts(u)
    fit = res.PU @ Z
    gain, left = (E @ (fit - res.PR @ Z)) ** 2, (E @ (Z - fit)) ** 2
    fit = (E @ fit) ** 2
    ratio = lambda q, a, b: q / q.sum(axis=0) * (1.0 + a / b)
    total = [x.sum(axis=1, keepdims=True) for x in (gain, fit, left)]
    every = ratio(*total)[:, 0]
    without = ratio(*(t - x for t, x in zip(total, (gain, fit, left)))).mean(axis=1)
    d = np.zeros(u.n)
    edge, unit = np.nonzero(E)
    d[unit] = (p * every - (p - 1) * without)[edge]
    return d, float(gain.sum() / p)


# --------------------------------------------------------------------------------------------
# Predictions and leave-out products
# --------------------------------------------------------------------------------------------

def _single_paths(units: PS.Units, X, plan: PS.Plan, order=None):
    """One-prediction contrasts predicted from one shortest path, as in the native pass.

    build_plan predicts them by the fit on every other unit. That prediction uses many more units,
    so many more pairs lack an unbiased product. `order` of the units decides between paths of one length.
    """
    J = int(units.firm.max()) + 1
    adj = [[] for _ in range(J + int(units.worker.max()) + 1)]
    order = np.arange(units.n) if order is None else np.asarray(order)
    for u in order[units.mover[order]]:
        f, w = int(units.firm[u]), J + int(units.worker[u])
        adj[f].append((w, int(u), 1))
        adj[w].append((f, int(u), -1))
    for c in np.flatnonzero(~plan.cell_two):
        a, b = int(plan.cell_a[c]), int(plan.cell_b[c])
        ka, kb = plan.ka[c], plan.kb[c]
        row = np.zeros(units.n)
        if units.firm[a] == units.firm[b]:
            # Restricted model only (restriction_null_dev): a contrast within a class has mean
            # zero, so it has two predictions that are zero and use no unit.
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

    def __init__(self, units: PS.Units, X, P, order=None) -> None:
        plan = PS.build_plan(units, X, P, order=order)
        self.plan = plan = _single_paths(units, X, plan, order)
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
        self.first = np.concatenate([a, self.rest])
        self.scale = np.concatenate([np.sqrt(units.mass[a] * units.mass[b] / (units.mass[a] + units.mass[b])),
                                     np.sqrt(units.mass[self.rest])])
        # The leave-out residual of a contrast is that of either unit, rescaled.
        self.alone_scale = self.scale / np.sqrt(units.mass[self.first])
        self.alone = self.alone_scale[:, None] * self.left_out[self.first]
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

    def others(self) -> np.ndarray:
        """Rows that take from each match the mean of the worker's records outside it, for the matches of
        workers with three or more; on the edges, scaled as these. Free of the worker effect."""
        nc, u = self.contrasts, self.units
        worker, mass = u.worker[self.rest], u.mass[self.rest]
        same = (worker[:, None] == worker[None, :]) & ~np.eye(len(worker), dtype=bool)
        weight = np.where(same, mass, 0.0)                      # of the other matches' means
        weight = weight / np.maximum(weight.sum(axis=1, keepdims=True), 1.0)
        # The mean of match l is z_l / sqrt(f_l); the deviation of match e is scaled by sqrt(f_e).
        out = np.zeros((len(self.edges), len(self.edges)))
        out[nc:, nc:] = np.eye(len(worker)) - np.sqrt(mass)[:, None] * weight / np.sqrt(mass)[None, :]
        return out

    def residuals(self, Y, own_contrast: bool = True, left=None, own_match: str = "choice"):
        """Edge outcomes z, the residuals of the two predictions and the residuals from the fit
        without the unit; `left` holds the latter by unit where they come from another fit.

        own_match: what stands for the error of a match with one prediction, of a worker with three
        matches or more: the "leave_out" residual, the deviation from the worker's "others", or
        the "choice" of the two. The load g of the unit is free of the unit's error e, since the kernel
        is hollow. So for any c that is free of it too E g^2 (z - c)^2 = E g^2 s + E g^2 (m - c)^2, with
        m and s the mean and the variance of z: at least E g^2 s. The choice is KSS's for the contrasts
        (next), from the matches with two predictions; neither the predictions nor the deviations of
        those that count use the match.
        own_contrast: a contrast with one prediction is its own residual where its expected square
        is smaller, judged from the contrasts whose predictions do not use it (KSS's practice).
        """
        Z = Y @ self.edges.T
        e1, e2 = Z - Z @ self.P1.T, Z - Z @ self.P2.T
        alone = Y @ self.alone.T if left is None else left[:, self.first] * self.alone_scale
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
        single = np.flatnonzero(~self.two[nc:]) + nc
        if own_match != "leave_out" and len(single):
            deviation = self.others()
            away = Y @ (deviation @ self.edges).T
            chosen = np.ones((len(Y), len(single)), bool)
            if own_match == "choice":
                pool = self.two[:, None] & (deviation[:, single] == 0) & (self.P1[:, single] == 0) \
                    & (self.P2[:, single] == 0)
                pool[:nc] = False
                for k, e in enumerate(single):
                    row = np.flatnonzero(pool[:, k])
                    if len(row) == 0:
                        chosen[:, k] = False
                        continue
                    split = e1[:, row] * e2[:, row]
                    error = split.mean(axis=1)
                    excess = self.scale[e] ** 2 * (away[:, row] ** 2 - split).sum(axis=1) / np.sum(self.scale[row] ** 2)
                    chosen[:, k] = (error > 0) & (excess < error * (1.0 / self.maker[e] - 1.0))
            alone[:, single] = np.where(chosen, away[:, single], alone[:, single])
        return Z, e1, e2, alone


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


def network_of(res: Restriction, order=None) -> Pass:
    """The leave-out products of the unrestricted model, without the controls."""
    X = res.design.matrix()
    P = res.PU if res.controls is None else X @ pinv_sym(X.T @ X) @ X.T
    return Pass(res.design.units, X, P, order)


def choice_networks(res: Restriction, count: int, seed: int = 0) -> list[Pass]:
    """`count` choices of the predictions: those of network_of, and then those with the units in random
    orders. They depend on the design and on `seed` alone."""
    rng = np.random.RandomState(seed)
    return [network_of(res, None if k == 0 else rng.permutation(res.design.units.n)) for k in range(count)]


def average_variance(outs, once: bool = False) -> dict:
    """The mean of complete reports of `kss_variance`, one for every choice of the predictions.

    The variance is the mean of the variances that the choices report, each with its own replacement of an
    estimate that is not positive. Its mean is that of the single reports, for any errors, and at least the
    variance of the statistic where theirs is. `replaced` is the largest of their codes, `replaced_sets` the
    number of choices with one above zero. The terms, the estimate and the bound are means too, before any
    replacement.

    once: average the estimates, the first terms and the bounds, and replace the mean of the estimates where
    it is not positive, the rule of `panel_split.average_estimates`. A mean of positive and negative estimates can
    then be small and positive, and nothing replaces it.
    """
    keys = [k for k in outs[0] if k != "replaced"]
    mean = {k: sum(out[k] for out in outs) / len(outs) for k in keys}
    mean["replaced"] = np.max([out["replaced"] for out in outs], axis=0)
    mean["replaced_sets"] = np.sum([out["replaced"] > 0 for out in outs], axis=0)
    if once:
        first = sum(mean["first_" + k] for k in ("contrast", "split", "single", "stayer"))
        mean["replaced"] = np.where(mean["estimate"] > 0, 0, np.where(first > 0, 1, 2))
        mean["variance"] = np.choose(mean["replaced"], [mean["estimate"], first, mean["bound"]])
        mean["replaced_sets"] = np.where(mean["replaced"] > 0, len(outs), 0)
    return mean


def _edge_terms(Y, res: Restriction, network: Pass):
    """Inputs of the variance estimate: outcomes on the units, loads and within-match terms on the
    edges, the kernel on the edges, joint leave-out residuals by unit, the stayers' term.

    With controls the outcomes are net of the fitted controls. A match enters the statistic through its
    records, sum_r load_r (y_r - prediction) = load (y - prediction) + w on the scaled unit, with w the
    loads times the deviations from the match mean, which need no prediction (`PS.record_terms`). The
    correction by unit gives the two matches of a worker loads that are not quite those of a contrast;
    for a contrast of variance t, l_a^2 v_a + l_b^2 v_b <= t max(l_a^2 / k_a^2, l_b^2 / k_b^2).
    """
    E = network.edges
    if res.controls is None:
        C = E @ res.K @ E.T
        np.fill_diagonal(C, 0.0)
        return Y, (Y @ E.T) @ C, 0.0, C, None, np.zeros(len(Y))
    c = res.controls
    records = Y @ res.K
    net = Y - (Y @ c.coefficient) @ c.Z.T
    units, loads, left = net @ c.unit, records @ c.unit, (Y @ c.left_out.T) @ c.unit
    within = (records * (net - units @ c.unit.T)) @ (c.unit != 0) @ (E != 0).T
    a, b = network.plan.cell_a[network.cells], network.plan.cell_b[network.cells]
    load = loads[:, network.first] / E[np.arange(len(E)), network.first]
    nc = network.contrasts
    other = loads[:, b] / E[np.arange(nc), b]
    load[:, :nc] = np.where(np.abs(other) > np.abs(load[:, :nc]), other, load[:, :nc])
    C = E @ c.unit.T @ res.K @ c.unit @ E.T
    np.fill_diagonal(C, 0.0)
    # One square per stayer, of the sum over the records; each record is a unit of its own here.
    still = ~network.units.mover
    owner = network.units.worker[still]
    by_stayer = (2.0 * loads * left)[:, still] @ (owner[:, None] == np.unique(owner)[None, :])
    stayers = np.sum(by_stayer**2, axis=1)
    return units, load, within, C, left, stayers


def kss_variance(Y, res: Restriction, network: Pass, pair_products: bool = True,
                 own_contrast: bool = True, own_match: str = "choice") -> dict:
    """Estimates B and A (pair_products False), for outcome rows Y (units; records with controls).

    estimate = first_contrast + first_split + first_single + first_stayer - pair,
    pair = 2 (separable + dependence + correction). separable is sum C_il^2 a_i a_l with a the first
    leave-out products, dependence the same for the rest of C~, correction what the products of
    the pair rules add. first_stayer is zero without controls. bound holds one squared residual per
    edge and no pair term.

    variance is the estimate where it is positive (replaced 0), otherwise the first term (1), and the
    bound (2) where that is not positive either, as in the native pass.
    """
    Y = np.atleast_2d(Y)
    units, load, within, C, left, stayers = _edge_terms(Y, res, network)
    Z, e1, e2, alone = network.residuals(units, own_contrast, left, own_match)
    r1, r2 = np.where(network.two, e1, alone), np.where(network.two, e2, alone)
    out = {"first_" + k: v for k, v in _by_class(4.0 * (load * r1 + within) * (load * r2 + within), network).items()}
    out["first_stayer"] = stayers
    first = sum(out.values())
    a = Z * e1
    H1, H2 = C * network.P1, C * network.P2
    out["separable"] = np.sum((a @ C**2) * a, axis=1)
    out["dependence"] = 4.0 * np.sum((a @ H1.T) * (a @ H2.T), axis=1)
    total = _pair_sum(ctilde(C, SimpleNamespace(P1=network.P1, P2=network.P2)), network, Z, e1, e2, pair_products)
    out["correction"] = total - out["separable"] - out["dependence"]
    out["pair"] = 2.0 * total
    out["estimate"] = first - out["pair"]
    out["bound"] = np.sum(4.0 * (load * alone + within) ** 2, axis=1) + stayers
    out["replaced"] = np.where(out["estimate"] > 0, 0, np.where(first > 0, 1, 2))
    out["variance"] = np.choose(out["replaced"], [out["estimate"], first, out["bound"]])
    return out


def control_share(res: Restriction) -> float:
    """The largest share of one direction of the controls, of what the unrestricted effects leave of them,
    in the records of one worker: the largest eigenvalue of a worker's block of the projection that the
    controls add to the two-way fit."""
    u = res.design.units
    X = res.controls.unit @ res.design.matrix()
    added, owner = res.PU - X @ pinv_sym(X.T @ X) @ X.T, u.worker[u.rec_unit]
    return max(float(np.linalg.eigvalsh(added[np.ix_(owner == w, owner == w)])[-1]) for w in np.unique(owner))


def design_ratio(res: Restriction, networks, pair_products: bool = True) -> float:
    """Mean of the variance estimate with fitted over that with known coefficients of the controls, for
    independent standard normal outcomes and no sample mean taken out: exact, for few records. `networks`
    is one choice of the predictions or a list of them; for a list it is the ratio of the averaged estimate.

    The estimate without a choice of squares is a form of degree four in the outcomes. The mean of such a form f
    of n standard normal variables is (4 - n) sum f(e_i) + sum_{i<j} [f(e_i + e_j) + f(e_i - e_j)] / 2:
    the rule is right for the monomials x_i^4, x_i^2 x_j^2 and those with an odd power.
    """
    n = len(res.PU)
    networks = networks if isinstance(networks, list) else [networks]
    known = dataclasses.replace(res, controls=dataclasses.replace(
        res.controls, coefficient=np.zeros_like(res.controls.coefficient)))
    one, (i, j) = np.eye(n), np.triu_indices(n, 1)
    points = [(one, 4.0 - n)] + [(one[i] + sign * one[j], 0.5) for sign in (1.0, -1.0)]
    mean = [sum(weight * kss_variance(x, r, network, pair_products, False, "leave_out")["estimate"].sum()
                for x, weight in points for network in networks) for r in (res, known)]
    return float(mean[0] / mean[1])


def expected_variance(res: Restriction, network: Pass, mu, v, third=None, fourth=None,
                      pair_products: bool = True) -> dict:
    """Exact expectation of the estimate B or A (before any replacement, own_contrast False and own_match
    "leave_out") without controls, for independent unit errors with variances v, third moments and fourth moments
    (normal errors if not given).

    Also the true variance and the parts of the excess: `first` from the squared loads and
    one squared residual per edge with one prediction, `dropped` from pairs without a product
    whose coefficient is positive, `centred` from products with centred squares.
    """
    if res.controls is not None:
        raise ValueError("the expectation is for models without controls")
    E, P1, P2 = network.edges, network.P1, network.P2
    m, s, m3, m4 = _edge_moments(E, mu, v, third, fourth)
    C = E @ res.K @ E.T
    np.fill_diagonal(C, 0.0)
    true = 4.0 * (C @ m) ** 2 @ s + 2.0 * s @ C**2 @ s
    # Rows of the two residuals whose product stands for the edge's variance.
    alone = network.alone @ E.T
    c1 = np.where(network.two[:, None], np.eye(len(E)) - P1, alone)
    c2 = np.where(network.two[:, None], np.eye(len(E)) - P2, alone)
    g, w = C @ m, c1 * c2
    # E[(g + l'e)^2 (c1'e)(c2'e)] for independent e.
    square = (g**2 * (w @ s) + 2.0 * g * ((C * w) @ m3) + (C**2 * w) @ m4
              + (C**2 @ s) * (w @ s) + 2.0 * ((C * c1) @ s) * ((C * c2) @ s) - 3.0 * (C**2 * w) @ s**2)
    first = 4.0 * square.sum()
    Ct = ctilde(C, SimpleNamespace(P1=P1, P2=P2))
    np.fill_diagonal(Ct, 0.0)
    unbiased, dropped, centred = _expected_pairs(Ct, network, m, s, pair_products)
    return {"true": float(true), "variance": float(first - 2.0 * (unbiased - dropped - centred)),
            "first": float(first - 2.0 * unbiased - true), "dropped": 2.0 * dropped, "centred": 2.0 * centred}


def _edge_moments(E, mu, v, third, fourth):
    third = np.zeros_like(v) if third is None else third
    fourth = 3.0 * v**2 if fourth is None else fourth
    s = E**2 @ v
    # Fourth moment of a combination: sum k^4 (m4 - 3 v^2) + 3 (sum k^2 v)^2.
    return E @ mu, s, E**3 @ third, E**4 @ (fourth - 3.0 * v**2) + 3.0 * s**2


def _expected_pairs(coefficient, network: Pass, m, s, made: bool):
    """sum c_il s_i s_l, and by how much the mean of `_pair_sum` falls short of it: pairs without a
    product whose coefficient is positive, and centred squares."""
    hard = network.case >= 4
    if made:
        for i, l in network.options:
            hard[i, l] = hard[l, i] = False
    q, product = s + m**2, np.outer(s, s)
    bound = np.select([network.case == 4, network.case == 5, network.case == 6],
                      [np.outer(s, q), np.outer(q, s), np.outer(q, q)], 0.0)
    return (float(np.sum(coefficient * product)), float(np.sum((coefficient * product)[hard & (coefficient > 0)])),
            float(np.sum((-coefficient * (bound - product))[hard & (coefficient < 0)])))


def p_value(theta, variance) -> np.ndarray:
    """Upper-tail normal p-value of theta / sqrt(variance), NaN where the variance is not positive."""
    theta, variance = np.broadcast_arrays(np.asarray(theta, float), np.asarray(variance, float))
    return ndtr(-theta / np.sqrt(np.where(variance > 0, variance, np.nan)))
