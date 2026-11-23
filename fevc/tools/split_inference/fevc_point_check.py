"""Which differenced estimator is fevc's two-period firm-variance point? (dense, NumPy only)

Builds a small two-period panel with a year effect and stayers, and computes the KSS leave-out
firm variance (person-year weights) four ways:

  levels      records, worker + firm effects + d2001, observation deletion, outcome factor
              centered at the retained mean (fevc's defaults; centering(none) as well);
  fd_joint    one wage change per worker (movers and stayers), firm contrast plus an intercept
              estimated jointly, leave-one-worker-out;
  fd_fixed    movers' wage changes net of the full-sample year coefficient, no intercept
              (KSS's residualized outcome; fevc_split's fixed offset);
  fd_none     movers' raw wage changes, no intercept.

Writes OUTDIR/point_panel.csv and OUTDIR/point_expected.do (scalars) for fevc_point_check.do.
Usage: python fevc/tools/split_inference/fevc_point_check.py OUTDIR [SEED]
"""

from __future__ import annotations

import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from reference import pinv_sym, target_kernel  # noqa: E402


def panel(rng, firms=30, workers=420, move=0.4, delta=0.07):
    f1 = rng.integers(0, firms, workers)
    mover = rng.random(workers) < move
    f2 = np.where(mover, (f1 + rng.integers(1, firms, workers)) % firms, f1)
    psi = rng.normal(0, 0.3, firms)
    alpha = rng.normal(0, 0.4, workers) + 0.3 * psi[f1]
    sd = 0.1 + 0.2 * rng.random(workers)
    y1 = alpha + psi[f1] + sd * rng.standard_normal(workers)
    y2 = alpha + psi[f2] + delta + sd * rng.standard_normal(workers)
    return f1, f2, y1, y2


def bridges_free(f1, f2, firms):
    """True when every mover's removal leaves the mover graph on all firms connected."""
    mv = np.flatnonzero(f1 != f2)

    def connected(skip):
        adj = [[] for _ in range(firms)]
        for k in mv:
            if k != skip:
                adj[f1[k]].append(f2[k])
                adj[f2[k]].append(f1[k])
        seen, stack = {0}, [0]
        while stack:
            for b in adj[stack.pop()]:
                if b not in seen:
                    seen.add(b)
                    stack.append(b)
        return len(seen) == firms

    return connected(-1) and all(connected(k) for k in mv)


def firm_target(firm_of_record, firms):
    n = np.bincount(firm_of_record, minlength=firms).astype(float)
    N = n.sum()
    return (np.diag(n) - np.outer(n, n) / N) / N


def leave_out(X, y, A, factor=None):
    """KSS estimate y'By - sum B_ii f_i e_{i,-i} with outcome factor f (default y)."""
    S = pinv_sym(X.T @ X)
    P = X @ S @ X.T
    b = S @ X.T @ y
    B = X @ S @ A @ S @ X.T
    e = (y - X @ b) / (1 - np.diag(P))
    f = y if factor is None else factor
    return float(b @ A @ b - np.sum(np.diag(B) * f * e)), float(b @ A @ b)


def estimates(f1, f2, y1, y2, firms):
    w = len(f1)
    mover = f1 != f2
    # Levels, records ordered (w, t).
    rec_w = np.repeat(np.arange(w), 2)
    rec_f = np.column_stack([f1, f2]).ravel()
    rec_t = np.tile([0, 1], w)
    y = np.column_stack([y1, y2]).ravel()
    X = np.zeros((2 * w, w + firms + 1))
    X[np.arange(2 * w), rec_w] = 1
    X[np.arange(2 * w), w + rec_f] = 1
    X[:, -1] = rec_t
    A = np.zeros((w + firms + 1, w + firms + 1))
    A[w:w + firms, w:w + firms] = firm_target(rec_f, firms)
    out = {}
    out["levels_mean"], out["plugin"] = leave_out(X, y, A, y - y.mean())
    out["levels_none"], _ = leave_out(X, y, A)
    beta = pinv_sym(X.T @ X) @ X.T @ y
    delta = float(beta[-1])
    out["delta"] = delta
    # Differenced designs; psi in its own coordinates (A is invariant to a common shift).
    Af = firm_target(rec_f, firms)
    dy = y2 - y1
    D = np.zeros((w, firms))
    D[np.arange(w), f2] += 1
    D[np.arange(w), f1] -= 1
    XJ = np.column_stack([D, np.ones(w)])
    AJ = np.zeros((firms + 1, firms + 1))
    AJ[:firms, :firms] = Af
    out["fd_joint"], _ = leave_out(XJ, dy, AJ)
    out["fd_fixed"], _ = leave_out(D[mover], dy[mover] - delta, Af)
    out["fd_none"], _ = leave_out(D[mover], dy[mover], Af)
    # The joint kernel is hollow at the worker level (its y'Cy equals the estimate).
    k = target_kernel(XJ, AJ)
    out["fd_joint_kernel"] = float(dy @ k.C @ dy)
    out["movers"] = int(mover.sum())
    out["stayers"] = int((~mover).sum())
    return out


def main():
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    rng = np.random.default_rng(int(sys.argv[2]) if len(sys.argv) > 2 else 11)
    firms = 30
    while True:
        f1, f2, y1, y2 = panel(rng, firms)
        if bridges_free(f1, f2, firms):
            break
    est = estimates(f1, f2, y1, y2, firms)
    with open(out / "point_panel.csv", "w") as fh:
        fh.write("worker,firm,year,wage\n")
        for k in range(len(f1)):
            fh.write(f"{k + 1},{200 + 3 * f1[k]},1999,{float(y1[k])!r}\n")
            fh.write(f"{k + 1},{200 + 3 * f2[k]},2001,{float(y2[k])!r}\n")
    with open(out / "point_expected.do", "w") as fh:
        for key, val in est.items():
            fh.write(f"scalar exp_{key} = {float(val)!r}\n")
    for key, val in est.items():
        print(f"{key:16s} {val!r}")


if __name__ == "__main__":
    main()
