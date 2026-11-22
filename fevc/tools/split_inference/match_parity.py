"""Two-period panel and dense-reference expectations for the fevc_match Stata parity test.

Writes OUTDIR/match_panel.csv (worker, firm, year, wage) and OUTDIR/match_expected.do with
scalars for the points, the estimated conservative scales and the joint bound under several
settings. The design is leave-one-out connected, so nothing is pruned.

Usage: python fevc/tools/split_inference/match_parity.py OUTDIR [SEED]
"""

from __future__ import annotations

import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import make_match_fixtures as F  # noqa: E402

NAMES = ["firm_all", "sorting_all", "worker_movers", "firm_movers", "sorting_movers", "worker_all"]


def main():
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    rng = np.random.default_rng(int(sys.argv[2]) if len(sys.argv) > 2 else 5)
    firms = 6
    plan = F.design(rng, firms, 3, rng.integers(1, 5, firms))
    n = len(plan)
    alpha, psi = rng.normal(0, 0.45, n), rng.normal(0, 0.25, firms)
    shock = rng.normal(0, 0.2, n)
    y1 = np.array([alpha[w] + psi[a] + (shock[w] if a == b else 0) for w, (a, b) in enumerate(plan)]) + rng.normal(0, 0.2, n)
    y2 = np.array([alpha[w] + psi[b] + (shock[w] if a == b else 0) for w, (a, b) in enumerate(plan)]) + rng.normal(0, 0.2, n) + 0.04
    with open(out / "match_panel.csv", "w") as fh:
        fh.write("worker,firm,year,wage\n")
        for w, (a, b) in enumerate(plan):
            fh.write(f"{w + 1},{100 + 7 * a},1999,{float(y1[w])!r}\n")
            fh.write(f"{w + 1},{100 + 7 * b},2001,{float(y2[w])!r}\n")
    lines = [f"scalar exp_movers = {sum(a != b for a, b in plan)}",
             f"scalar exp_stayers = {sum(a == b for a, b in plan)}", f"scalar exp_firms = {firms}"]
    settings = {"fit": (1.0, False, 1.0, False, 0.0), "blend": (0.75, True, 1.0, False, 0.0),
                "eta": (1.0, False, 0.5, False, 0.0), "offset": (1.0, False, 1.0, True, 0.0),
                "shrink": (1.0, False, 1.0, False, 0.25)}
    for tag, (w, grand, eta, offset, shrink) in settings.items():
        est, within, U, delta = F.reference(plan, y1, y2, w, grand, eta, offset, shrink)
        for k, name in enumerate(NAMES):
            lines.append(f"scalar exp_{tag}_{name} = {est[k]!r}")
            if k < 5:
                lines.append(f"scalar exp_{tag}_scale_{name} = {float(np.sqrt(U[k, k]))!r}")
        c = np.array([0.0, 0.0, 1.0, 1.0, 2.0])
        lines.append(f"scalar exp_{tag}_sum = {est[2] + est[3] + 2 * est[4]!r}")
        lines.append(f"scalar exp_{tag}_scale_sum = {float(np.sqrt(c @ U @ c))!r}")
        lines.append(f"scalar exp_{tag}_u12 = {float(U[0, 1])!r}")
        lines.append(f"scalar exp_{tag}_within = {within!r}")
        lines.append(f"scalar exp_{tag}_offset = {delta!r}")
    (out / "match_expected.do").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"wrote {out}/match_panel.csv ({2 * n} rows) and match_expected.do")


if __name__ == "__main__":
    main()
