"""Audit of point operators under match independence (dense, small designs).

For each setting the actual quadratic point operator C is formed explicitly and checked against
the two certificates: the signal identity X'CX = A and match-hollowness C_gg = 0. The expected
bias under a persistent within-match shock, sum_g tr(C_gg Omega_g), is reported relative to the
sampling SD of the exact uncentered statistic. Settings:

  none           exact uncentered record-deletion KSS (the reference)
  centering      the bias-correction outcome factor is y - ybar (fevc centering(mean))
  joint control  a year dummy estimated jointly (extra column of X)
  fixed offset   the year coefficient estimated once on the full sample and removed
  projections    leverages and target diagonals replaced by random-projection estimates
  copies         one mover record entered twice (a frequency weight of two), record deletion
  three periods  stayers with three records and year dummies

Usage: python fevc/tools/split_inference/match_audit.py
"""

from __future__ import annotations

import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from split_inference import match_bounds as MB  # noqa: E402
from split_inference.reference import pinv_sym  # noqa: E402

# Uneven mover counts per firm pair and unbalanced flows (one direction has more movers), so
# leverages differ across movers and a year effect is not orthogonal to the firm contrasts.
RING = [(0, 1), (1, 2), (2, 3), (3, 0), (0, 2), (1, 3)]
FIRMS = 4


def routes(scale):
    return [(a, b) if i % 3 else (b, a)
            for k, (a, b) in enumerate(RING) for i in range(scale * (2 + k % 3) + 1)]


def two_period(stayers=3, copy_first=False, periods=2, scale=1):
    plan = routes(scale) + [(f, f) for f in range(FIRMS) for _ in range(scale * (stayers + f))]
    worker, firm, year, match = [], [], [], []
    label = 0
    for w, (a, b) in enumerate(plan):
        spells = [(a, 0), (b, 1)] if a != b else [(a, t) for t in range(periods)]
        first = label
        for k, (j, t) in enumerate(spells):
            reps = 2 if (copy_first and a != b and k == 0 and w == 0) else 1
            for _ in range(reps):
                worker.append(w)
                firm.append(j)
                year.append(t)
                match.append(first if a == b else label)
            label += 1
    return map(np.array, (worker, firm, year, match))


def kss_parts(X, A):
    sinv = pinv_sym(X.T @ X)
    P = X @ sinv @ X.T
    B = X @ sinv @ A @ sinv @ X.T
    return (B + B.T) / 2.0, np.eye(len(X)) - P


def kernel_from(B, M, d):
    C = B - 0.5 * (d[:, None] * M + M * d[None, :])
    return (C + C.T) / 2.0


def pad(A, extra):
    out = np.zeros((A.shape[0] + extra, A.shape[0] + extra))
    out[:A.shape[0], :A.shape[0]] = A
    return out


def block_cov(match, rng, rho=0.6):
    n = len(match)
    sd = np.sqrt(rng.uniform(0.02, 0.08, n))
    corr = np.where(match[:, None] == match[None, :], rho, 0.0)
    np.fill_diagonal(corr, 1.0)
    return corr * np.outer(sd, sd)


def report(label, C, Xsig, A, match, Omega, sd, rows):
    cert = MB.certify(C, Xsig, A, match)
    scale = np.abs(C).max()
    rows.append((label, cert.signal_error / max(cert.scale, 1e-300), cert.within_match / scale,
                 MB.expected_bias(Omega, C, match) / sd))


def audit(scale=1):
    rng = np.random.default_rng(20261121)
    out = {}
    worker, firm, year, match = two_period(scale=scale)
    X, W, J = MB.two_way_design(worker, firm)
    n = len(worker)
    mu = X @ np.r_[rng.normal(0, 0.45, W), rng.normal(0, 0.25, J)]
    Omega = block_cov(match, rng)
    targets = MB.component_targets(worker, firm)
    z = year.astype(float)
    for name in ("firm", "sorting"):
        A = targets[name]
        rows = []
        B, M = kss_parts(X, A)
        d = np.diag(B) / np.diag(M)
        C0 = kernel_from(B, M, d)
        sd = np.sqrt(MB.true_covariance(mu, Omega, [C0])[0, 0])
        report("none (exact, uncentered)", C0, X, A, match, Omega, sd, rows)
        # centering(mean): sigma-hat_i = (y_i - ybar) e_i / M_ii adds ybar * d'My.
        md = M @ d
        Cc = C0 + (np.outer(np.ones(n), md) + np.outer(md, np.ones(n))) / (2.0 * n)
        report("centering(mean)", Cc, X, A, match, Omega, sd, rows)
        # Year dummy estimated jointly.
        Xz = np.column_stack([X, z])
        Bz, Mz = kss_parts(Xz, pad(A, 1))
        Cz = kernel_from(Bz, Mz, np.diag(Bz) / np.diag(Mz))
        report("joint year control", Cz, Xz, pad(A, 1), match, Omega, sd, rows)
        # Fixed offset: delta-hat = h'y removed from second-period wages, then the reference.
        h = (M @ z) / (z @ M @ z)
        T = np.eye(n) - np.outer(z, h)
        Cf = T.T @ C0 @ T
        report("fixed year offset", (Cf + Cf.T) / 2.0, X, A, match, Omega, sd, rows)
        # Random projections for the leverages and target diagonals (200 probes, 20 seeds).
        sinv = pinv_sym(X.T @ X)
        lam, vec = np.linalg.eigh(A)
        root_pos = vec[:, lam > 1e-14] * np.sqrt(lam[lam > 1e-14])
        root_neg = vec[:, lam < -1e-14] * np.sqrt(-lam[lam < -1e-14])
        within, bias = [], []
        for seed in range(20):
            g = np.random.default_rng(seed)
            p = 200
            rp = g.choice([-1.0, 1.0], size=(p, n)) / np.sqrt(p)
            phat = np.sum((rp @ X @ sinv @ X.T) ** 2, axis=0)
            bhat = np.zeros(n)
            for root, sign in ((root_pos, 1.0), (root_neg, -1.0)):
                if root.size:
                    rb = g.choice([-1.0, 1.0], size=(p, root.shape[1])) / np.sqrt(p)
                    bhat += sign * np.sum((rb @ root.T @ sinv @ X.T) ** 2, axis=0)
            Cr = kernel_from(B, M, bhat / (1.0 - phat))
            cert = MB.certify(Cr, X, A, match)
            assert cert.signal_error <= 1e-10 * cert.scale
            within.append(cert.within_match / np.abs(Cr).max())
            bias.append(MB.expected_bias(Omega, Cr, match) / sd)
        rows.append(("projections (200), mean over seeds", 0.0, float(np.mean(within)), float(np.mean(bias))))
        rows.append(("projections (200), RMS over seeds", 0.0, float(np.sqrt(np.mean(np.square(within)))),
                     float(np.sqrt(np.mean(np.square(bias))))))
        out[name] = rows

    # A frequency weight of two on one mover record, record deletion: two copies in one match.
    worker, firm, year, match = two_period(copy_first=True, scale=scale)
    X, W, J = MB.two_way_design(worker, firm)
    mu = X @ np.r_[rng.normal(0, 0.45, W), rng.normal(0, 0.25, J)]
    Omega = block_cov(match, rng, rho=1.0)
    for name, A in MB.component_targets(worker, firm).items():
        if name in out:
            C = MB.kss_kernel(X, A)
            sd = np.sqrt(MB.true_covariance(mu, Omega, [C])[0, 0])
            report("copies (weight 2 on one mover record)", C, X, A, match, Omega, sd, out[name])
            fixed, left = MB.repair(C, X, match)
            assert left <= 1e-12
            report("copies, whole-match repair", fixed, X, A, match, Omega, sd, out[name])

    # Three periods: stayers with three records and two year dummies.
    worker, firm, year, match = two_period(periods=3, scale=scale)
    X, W, J = MB.two_way_design(worker, firm)
    Z = np.column_stack([year == 1, year == 2]).astype(float)
    Xz = np.column_stack([X, Z])
    mu = X @ np.r_[rng.normal(0, 0.45, W), rng.normal(0, 0.25, J)]
    equi = block_cov(match, rng)
    # A decaying within-match dependence: correlation 0.6 one period apart, 0.2 two apart.
    sdv = np.sqrt(np.diag(equi))
    lag = np.abs(year[:, None] - year[None, :])
    corr = np.where(match[:, None] == match[None, :], np.where(lag == 1, 0.6, 0.2), 0.0)
    np.fill_diagonal(corr, 1.0)
    decay = corr * np.outer(sdv, sdv)
    for name, A in MB.component_targets(worker, firm).items():
        if name in out:
            C = MB.kss_kernel(Xz, pad(A, 2))
            sd = np.sqrt(MB.true_covariance(mu, equi, [C])[0, 0])
            report("three periods, year dummies, equicorrelated", C, Xz, pad(A, 2), match, equi, sd, out[name])
            report("three periods, year dummies, decaying", C, Xz, pad(A, 2), match, decay, sd, out[name])
    return out


def main():
    small, large = audit(1), audit(4)
    for name in small:
        print(f"\n{name}: setting | signal error / max|A| | max within-match |C| / max|C| | "
              "expected bias / SD (design, and four times the design)")
        for (label, sig, within, bias), (_, sig4, within4, bias4) in zip(small[name], large[name]):
            print(f"  {label:<46s} {max(sig, sig4):9.1e}  {within:9.2e} {within4:9.2e}  {bias:+8.3f} {bias4:+8.3f}")


if __name__ == "__main__":
    main()
