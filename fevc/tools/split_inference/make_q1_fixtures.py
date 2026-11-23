"""Fixtures for the native joint-year point, the year-change variance term and q = 1 pieces.

Each fixture is a small differenced design with stayers: movers' wage changes y, stayers'
wage changes, two witness predictions per mover, and the dense-reference values of
  - delta_hat (joint OLS year change over all workers), the joint point (fevc default) and
    the fixed-offset point on y - delta_hat;
  - the first-order variance of delta_hat, g^2 Var(delta_hat) + 2 g Cov(theta, delta_hat),
    with the split variance products of the movers and leave-one-out products of stayers;
  - the q = 1 decomposition of the fixed-offset estimate along the leading firm direction
    (lambda_1, b_hat, V_hat_b, theta_hat_1) and the split-sample covariance (S11, S12, S22)
    with and without the year-change terms.

Usage: python fevc/tools/split_inference/make_q1_fixtures.py rust/crates/vckss-core/tests/fixtures/split_q1 [SEED]
"""

from __future__ import annotations

import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import graph_reference as G  # noqa: E402
import q1_reference as Q  # noqa: E402
import reference as R  # noqa: E402
from make_rust_fixtures import paths_from_dense  # noqa: E402


def dense_values(g, stayer_firm, y, ys, sup):
    X = g.design()
    nf = g.n_firms
    n, ns = len(y), len(ys)
    stayer_years = np.bincount(stayer_firm, minlength=nf) * 2.0
    A = G.firm_variance_target(g, stayer_years=stayer_years)
    # Joint design over all workers: firm contrast plus an intercept.
    XJ = np.zeros((n + ns, nf + 1))
    XJ[:n, :nf] = X
    XJ[:, nf] = 1.0
    AJ = np.zeros((nf + 1, nf + 1))
    AJ[:nf, :nf] = A
    yall = np.concatenate([y, ys])
    kJ = R.target_kernel(XJ, AJ)
    SJ = R.pinv_sym(XJ.T @ XJ)
    h = (XJ @ SJ)[:, nf]
    delta = float(h @ yall)
    yp = y - delta
    k = R.target_kernel(X, A)
    out = {"delta": delta, "theta_joint": float(yall @ kJ.C @ yall),
           "theta_fixed": float(yp @ k.C @ yp)}
    s = Q.row_variances(yp, sup)
    s1, s2 = ys.sum(), (ys**2).sum()
    stayer_sum = s2 - (s1 * s1 - s2) / (ns - 1)
    vd = float(np.sum(h[:n] ** 2 * s) + stayer_sum * h[n] ** 2)

    def cov(t):
        return float(np.sum(t * h[:n] * s))

    cy = k.C @ yp
    g_theta = -2.0 * cy.sum()
    out["var_delta"] = vd
    out["offset_variance"] = g_theta**2 * vd + 2.0 * g_theta * 2.0 * cov(cy)
    out["variance_fixed"] = float(R.variance_estimate(yp, k.C, sup).estimate[0])
    est = Q.q1_estimate(yp, X, A, sup)
    lead = Q.leading_direction(X, A)
    k1 = R.target_kernel(X, Q.remainder_target(X, A, lead))
    c1y = k1.C @ yp
    out.update({"lambda": est.lam1, "b": est.b, "v_b": est.v_b, "theta1": est.theta1_direct,
                "s11": est.sigma[0, 0], "s12": est.sigma[0, 1], "s22": est.sigma[1, 1],
                "share": lead.share})
    gb, cb = -lead.w.sum(), cov(lead.w)
    g1, c1 = -2.0 * c1y.sum(), 2.0 * cov(c1y)
    out["s11_offset"] = est.sigma[0, 0] + gb * gb * vd + 2 * gb * cb
    out["s12_offset"] = est.sigma[0, 1] + gb * g1 * vd + cb * g1 + gb * c1
    out["s22_offset"] = est.sigma[1, 1] + g1 * g1 * vd + 2 * g1 * c1
    out["w_abs_sum"] = float(np.abs(lead.w).sum())
    return out


def main():
    outdir = Path(sys.argv[1])
    outdir.mkdir(parents=True, exist_ok=True)
    rng = np.random.default_rng(int(sys.argv[2]) if len(sys.argv) > 2 else 2026112201)
    made = 0
    while made < 3:
        nf = int(rng.integers(5, 9))
        blocks = 2 if made == 2 else 1
        g = G.random_mover_graph(rng, nf, int(rng.integers(14, 24)), blocks=blocks,
                                 bridges=3, parallel_share=0.25)
        P1, P2, tel = G.split_support_from_graph(g)
        if (tel["paths"] == 0).any():
            continue
        X = g.design()
        try:
            R.target_kernel(X, G.firm_variance_target(g))
        except ValueError:
            continue
        sup = R.SplitSupport(P1, P2)
        sup.validate(X)
        stayer_firm = rng.integers(0, nf, int(rng.integers(6, 14)))
        psi = rng.normal(size=nf)
        delta = 0.3
        y = X @ psi + delta + rng.normal(size=g.n_edges) * rng.uniform(0.5, 1.5)
        ys = delta + rng.normal(size=len(stayer_firm)) * 0.7
        vals = dense_values(g, stayer_firm, y, ys, sup)
        mass = (np.bincount(g.tail, minlength=nf) + np.bincount(g.head, minlength=nf)
                + 2.0 * np.bincount(stayer_firm, minlength=nf))
        lines = [f"firms {nf}", f"edges {g.n_edges}",
                 "tail " + " ".join(map(str, g.tail.tolist())),
                 "head " + " ".join(map(str, g.head.tolist())),
                 "mass " + " ".join(repr(float(x)) for x in mass),
                 "y " + " ".join(repr(float(x)) for x in y),
                 "stayer_dy " + " ".join(repr(float(x)) for x in ys)]
        for i in range(g.n_edges):
            lines.append("p1 " + (" ".join(paths_from_dense(sup.P1, i)) or "-"))
            lines.append("p2 " + (" ".join(paths_from_dense(sup.P2, i)) or "-"))
        for key, val in vals.items():
            lines.append(f"expect {key} {float(val)!r}")
        (outdir / f"q1_{made:02d}.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
        print(f"q1_{made:02d}: movers {g.n_edges} stayers {len(ys)} share {vals['share']:.3f}")
        made += 1


if __name__ == "__main__":
    main()
