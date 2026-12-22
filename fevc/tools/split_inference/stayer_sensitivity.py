"""Dense reference: sensitivity diagnostics for units that cannot be predicted from two disjoint sets
of others (development; small designs only).

The split-sample pass bounds what it cannot estimate: a mover's unit with one prediction enters the
first term with a square, a stayer with the square of a replacement, and the point estimates of the
worker variance and of the sum take the noise of a stayer's match mean from the differences of its
records. The diagnostics put averages over the movers' units with two predictions in these places, as
if the other units were like them. That is an assumption. The results are not bounds, can be off in
either direction, and are not used for any interval.

Donors are the movers' units with two predictions of their own and the contrasts of two-match workers
with two predictions. In scaled coordinates a donor's product of two residuals is unbiased for f times
the error variance of the mean of a match of f records, or for a contrast for the average of
k^2 f v over its two matches. From the donors come

    vbar    the average product, for a mover's unit with one prediction (scaled);
    v(n)    the average of product / n over the donors of n records (contrasts of two matches of n),
            the error variance of the mean of a match of n records; with fewer than `least` donors
            that of the nearest shorter length with as many;
    m       the average error variance of one record. For a match of f records with any covariance
            matrix it is E[product + SS] / f, SS the centred sum of squares of the records, and for
            a contrast the same holds for the average of its two matches;
    v(1)    from the donors of one record, or m with fewer than `least` of these.

Imputed variance (imputed_variance): the first term with 4 a^2 vbar in place of the square of a unit
with one prediction (a its load; a contrast has two such units), the product of the two residuals for
every contrast with two predictions, and per stayer of n records with loads L

    4 (sum L)^2 v(n) + 4 v(1) sum (L - mean L)^2,

less the pair term of the reported estimate. Where the value is not positive its first term stands for
it, and where that is not positive either there is none.

Imputed point estimates (point_estimates). For the record kernel C of the reported estimate and a
stayer g with error covariance matrix W, the estimate is off by tr(C_gg W). With
E(e_r - e_s)^2 = W_rr + W_ss - 2 W_rs and one variance m on the diagonal of W this is

    m k - E q,    k = 1'C_gg 1,    q = sum_r (C_gg 1)_r e_r^2 - e'C_gg e,

whatever else W holds (stayer_forms). For the worker variance and the sum k = w_g = (n/N)(1 - n/N), with
or without controls, and without controls q = w_g s^2, s^2 the variance of the stayer's records. Two
versions put a number on m: the donors' m ("record"), or v(n) + (n - 1) s^2 / n ("length"), which takes the
variance of the match mean from the donors of n records. Without controls they are

    T + sum_g w_g (s_g^2 - m)    and    T + sum_g w_g (s_g^2 / n - v(n)).
"""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np

from . import panel_split as PS

__all__ = ["LEAST", "Donors", "Lengths", "donors", "by_length", "imputed_variance", "stayer_forms",
           "point_estimates", "within_squares", "GIVEN", "FEW_DONORS", "NOT_POSITIVE", "NO_FIRST_TERM",
           "RANGE_ONLY", "NO_STAYERS"]

LEAST = 30
# Why a number is not there.
GIVEN, FEW_DONORS, NOT_POSITIVE, NO_FIRST_TERM, RANGE_ONLY, NO_STAYERS = range(6)


@dataclass
class Donors:
    product: np.ndarray      # (R, D): product of two residuals, scaled
    size: np.ndarray         # (D,): records of the match; 0 for a contrast of two unequal matches
    record: np.ndarray       # (R, D): the donor's variance of one record
    units: np.ndarray        # (D, 2): its units, the second -1 for a unit of its own


@dataclass
class Lengths:
    unit: np.ndarray         # (R,): vbar
    record: np.ndarray       # (R,): m
    mean: dict               # length -> (R,): v
    source: dict             # length -> the length of the donors, 0 for m
    count: dict              # length -> donors of that length
    donors: int


def within_squares(Yrec, units: PS.Units):
    """Centred sums of squares of the records of every unit, (R, n), for record outcomes (R, N)."""
    Yrec = np.atleast_2d(Yrec)
    member = np.zeros((Yrec.shape[1], units.n))
    member[np.arange(Yrec.shape[1]), units.rec_unit] = 1.0
    mean = (Yrec @ member / units.mass)[:, units.rec_unit]
    return (Yrec - mean) ** 2 @ member


def donors(Y, plan: PS.Plan, units: PS.Units, squares, flagged=None) -> Donors:
    """Donors for unit outcomes Y (R, n), scaled, with the centred sums of squares within the units."""
    Y, squares = np.atleast_2d(Y), np.atleast_2d(squares)
    flagged = np.zeros(units.n, bool) if flagged is None else np.asarray(flagged, bool)
    product, size, record, own = [], [], [], []
    for u in np.flatnonzero(units.mover & (plan.kind == "E") & ~flagged):
        x = (Y[:, u] - Y @ plan.P1[u]) * (Y[:, u] - Y @ plan.P2[u])
        product.append(x)
        size.append(units.mass[u])
        record.append((x + squares[:, u]) / units.mass[u])
        own.append((u, -1))
    for c in np.flatnonzero(plan.cell_two & units.mover[plan.cell_a]):
        a, b = plan.cell_a[c], plan.cell_b[c]
        if flagged[a] or flagged[b]:
            continue
        q = plan.ka[c] * Y[:, a] + plan.kb[c] * Y[:, b]
        x = (q - Y @ plan.PI1[c]) * (q - Y @ plan.PI2[c])
        fa, fb = units.mass[a], units.mass[b]
        product.append(x)
        size.append(fa if fa == fb else 0)
        # x (1/fa + 1/fb) is unbiased for the sum of the variances of the two match means.
        record.append((x * (1 / fa + 1 / fb) + squares[:, a] / fa + squares[:, b] / fb) / 2)
        own.append((a, b))
    R = len(Y)
    stack = lambda x: np.array(x).T if x else np.zeros((R, 0))
    return Donors(stack(product), np.array(size, dtype=int), stack(record), np.array(own, dtype=int).reshape(-1, 2))


def by_length(d: Donors, lengths, least: int = LEAST) -> Lengths | None:
    """The averages for matches of the given lengths, or None with fewer than `least` donors."""
    if len(d.size) < least:
        return None
    longest = max(list(lengths) + [1])
    count = {n: int((d.size == n).sum()) for n in range(1, longest + 1)}
    record = d.record.mean(axis=1)
    mean, source = {}, {}
    for n in sorted({1, *(int(x) for x in lengths)}):
        near = next((k for k in range(n, 0, -1) if count[k] >= least), 0)
        source[n] = near
        mean[n] = d.product[:, d.size == near].mean(axis=1) / near if near else record
    return Lengths(d.product.mean(axis=1), record, mean, source, count, len(d.size))


def imputed_variance(Y, C, plan: PS.Plan, units: PS.Units, left_out, lengths: Lengths | None, pair,
                     beside=0.0, shift=None, within=None, changes=None, flagged=None, bound=None, center=None, choice=None):
    """(variance, status, replaced) for outcome rows Y (R, n) and the kernel C of one component.

    left_out, shift, within, changes, flagged, bound and choice are estimate's. pair (R,) is the pair term of the
    reported estimate. beside: 1 when that pair term holds the movers' pairs alone (the stayers as
    blocks), so that the movers' part has to be positive without the stayers'; 0 when it also holds the
    records of the stayers. replaced is 1 where the first term stands for the value.
    """
    Y = np.atleast_2d(Y)
    R, n = Y.shape
    center = np.zeros(n) if center is None else center
    loads = Y @ C + (0.0 if shift is None else shift)
    w = np.zeros((R, n)) if within is None else within
    flagged = np.zeros(n, bool) if flagged is None else flagged
    # The movers' first term with zero residuals for the units with one prediction: what is left of
    # these is 4 w^2. The squares of the stayers' blocks are zero.
    residual, maker = left_out
    one_cell = ~plan.cell_two
    alone = (plan.kind == "N") & units.mover
    alone[plan.cell_a[one_cell]] = alone[plan.cell_b[one_cell]] = True
    rest = PS.estimate(Y, C, plan, center, units.mass, shift=shift, within=within, changes=changes,
                       left_out=(np.where(alone, 0.0, residual), maker), flagged=flagged,
                       bound=np.zeros((R, n)) if bound is None else bound, blocks=np.zeros((R, n)),
                       choice=np.zeros((R, len(plan.cell_a)), bool))
    first = rest["first_E"] + rest["first_N"] + rest["first_D"]
    alone &= ~flagged
    stayers = PS.stayer_groups(units)
    status = np.zeros(R, int)
    if lengths is None:
        if alone.any() or stayers:
            return np.full(R, np.nan), np.full(R, FEW_DONORS), np.zeros(R, int)
    if alone.any():
        first = first + 4.0 * lengths.unit * np.sum(loads[:, alone] ** 2, axis=1)
        status[lengths.unit <= 0] = NOT_POSITIVE
        # The cross products with the deviations within a match keep the unit's own residual.
        units_n = np.flatnonzero(alone & (plan.kind == "N"))
        first = first + 8.0 * np.sum((loads * w * residual)[:, units_n], axis=1)
        own = choice
        if own is None:
            own = PS.estimate(Y, C, plan, center, units.mass, left_out=left_out)["own_square"]
        for c in np.flatnonzero(one_cell & units.mover[plan.cell_a]):
            a, b = plan.cell_a[c], plan.cell_b[c]
            if flagged[a]:
                continue
            q = plan.ka[c] * Y[:, a] + plan.kb[c] * Y[:, b]
            kappa = np.sqrt(units.mass[a] * units.mass[b] / (units.mass[a] + units.mass[b]))
            x = np.where(own[:, c], q, kappa * residual[:, a] / np.sqrt(units.mass[a]))
            first = first + 8.0 * x * (loads[:, a] * w[:, a] / plan.ka[c] + loads[:, b] * w[:, b] / plan.kb[c])
    part = np.zeros(R)
    for g in stayers:
        L = loads[:, g]
        total = L.sum(axis=1)
        spread = np.sum((L - total[:, None] / len(g)) ** 2, axis=1)
        part += 4.0 * total**2 * lengths.mean[len(g)] + 4.0 * lengths.mean[1] * spread
        status[(lengths.mean[len(g)] <= 0) | (lengths.mean[1] <= 0)] = NOT_POSITIVE
    floor = part if beside else 0.0
    first = first + part
    value = first - pair
    replaced = value <= floor
    value = np.where(replaced, first, value)
    status = np.where((status == GIVEN) & replaced & (first <= floor), NO_FIRST_TERM, status)
    given = status == GIVEN
    return np.where(given, value, np.nan), status, (replaced & given).astype(int)


def stayer_forms(Yrec, C, groups):
    """k_g (G,) and q_g (R, G) of the stayers with records `groups`, for the record kernel C and record
    outcomes Yrec (R, N) net of the controls."""
    Yrec = np.atleast_2d(Yrec)
    k, q = np.zeros(len(groups)), np.zeros((len(Yrec), len(groups)))
    for j, g in enumerate(groups):
        block = C[np.ix_(g, g)]
        e = Yrec[:, g] - Yrec[:, g].mean(axis=1, keepdims=True)
        k[j] = block.sum()
        q[:, j] = e**2 @ block.sum(axis=1) - np.sum((e @ block) * e, axis=1)
    return k, q


def point_estimates(T, k, q, size, spread, lengths: Lengths | None):
    """{version: (estimate, low, high, status)} for estimates T (R,), the stayers' k (G,) and q (R, G), their
    records (G,) and their centred sums of squares (R, G).

    low and high of the version "length" are its values with v(n) = v(l) and v(n) = v(l) l / n for a
    stayer of n records whose donors have l: the records beyond l add nothing to the precision of the
    mean, or as much as independent ones. Where no stayer has donors of its own length there is no
    estimate between the two.
    """
    T = np.atleast_1d(np.asarray(T, dtype=float))
    R, none = len(T), np.full(len(T), np.nan)
    if not len(size) or lengths is None:
        status = np.full(R, FEW_DONORS if len(size) else NO_STAYERS)
        return {x: (none, none, none, status) for x in ("length", "record")}
    total = T + q.sum(axis=1)
    m, own = lengths.record, spread / size
    source = np.array([max(lengths.source[int(n)], 1) for n in size])
    v = np.stack([lengths.mean[int(n)] for n in size], axis=1)
    low, high = (total - (x + own) @ k for x in (v, v * source / size))
    record = total - m * k.sum()
    away = np.all(source != size)
    status = np.where((v <= 0).any(axis=1), NOT_POSITIVE, RANGE_ONLY if away else GIVEN)
    bad = status == NOT_POSITIVE
    out = {"length": (np.where(status == GIVEN, low, np.nan), np.where(bad, np.nan, low),
                      np.where(bad, np.nan, high), status)}
    bad = m <= 0
    record = np.where(bad, np.nan, record)
    out["record"] = (record, record, record, np.where(bad, NOT_POSITIVE, GIVEN))
    return out
