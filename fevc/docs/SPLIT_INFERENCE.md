# Split-sample inference prototype

Development record for branch `claude/fevc-split-inference`, November 19, 2026.
This is a prototype of the KSS (2020) split-sample standard error and the KSS
Remark 6 test of many restrictions for the **two-period first-differenced
design**. It is not reachable from `fevc`, is not listed in `fevc.pkg`, and the
distributed plugins are not rebuilt; a merge, a package default or a release
are owner decisions.

## What is implemented

**Model and estimand.** One wage change per worker, `Δy_i = ψ_{f2(i)} − ψ_{f1(i)} + Δε_i`,
independent workers with unrestricted variances, fixed design. Movers are the
rows; stayers contribute person-years to the target only. The sample is the
leave-one-out connected set of the mover graph (bridges removed, largest
component). The component target is the person-year-weighted variance of firm
effects, `A = (diag(n) − n n′/N)/N` for firm person-year masses `n`; the point
estimate is the KSS leave-out estimate `y′Cy` with exact leverages. This
differenced estimand is **not** `fevc`'s levels estimator; no SE is attached to
an existing `fevc` estimate.

**Variance estimator.** KSS (2020, §5.2, Lemma 5) with the online supplement's
adjustment for rows without a second split prediction (§3, Lemma 3.1, the six
pair cases with the sign branch on `C̃`). The pair sum is evaluated through the
exact decomposition

    Σ_{i≠l} C̃_il π_il = Σ_{i≠l} C_il² a_i a_l + 4 (H₁a)′(H₂a) + Σ_{(i,l)∈E} C̃_il (π_il − a_i a_l),

with `a_i = y_i (y_i − P₁[i] y)`, `H_s = C ∘ P_s` and `E` the design-only frame
of exceptional pairs (not in case 1, or one row inside the other's first
prediction), built from inverted support lists.

**Witness paths.** Two edge-disjoint signed paths per mover by two
breadth-first augmentations in the residual graph (the second may reroute the
first), with a design-only rotation over parallel workers and a deterministic
decomposition. Paths are certified: zero own weight, disjoint supports, and
each path telescopes to the focal contrast (`P_s X = X`).

**Targets.** Firm variance; equality of two groups' relative firm schedules
(KSS §9.3: each group's connected set formed separately, group-only firms kept
as nuisance levels, the restricted fit identifies common firms, `r = J_c − 1`,
certified by `Σ_i Q_ii = r`); and user restrictions `Rψ = 0` given as
(row, firm, weight) triplets (estimability by component balance, effective rank
of `R S⁺ R′` with redundant rows allowed).

**Reported inference.** Normal component interval; upper-tail restriction
test `z = θ̂_R/SE`, `p = 1 − Φ(z)`. The SE and p-value are withheld with a reason
when `V̂ ≤ 0`, or when the ±2 MCSE band of a randomized bulk straddles the
decision boundary. Weak-identification (`q = 1`) intervals are **not**
implemented on this route.

**Routes.**

| Route | Solves | Use |
|---|---|---|
| Reference: diagonal pass plus full rows of `C` | `n` + `2n` | parity with the dense reference |
| Fast: one pass storing `(B_ml, M_ml)` on supports and exceptional partners, signed-stratum bulk | `2n` + `3` + `6b` | timing |
| Matched point-only (T0): exact diagonals and `y′Cy` | `n` + `3` | denominator of the timing ratio |

The signed-stratum estimator draws `C(√a_± ∘ z)` per sign stratum; its
conditional expectation is exactly `Σ a_i a_l C_il²` and its numerical MCSE is
reported.

## Where it lives

| Piece | Path |
|---|---|
| Dense reference, oracles, path reference | `fevc/tools/split_inference/{reference,oracle,graph_reference}.py` |
| Reference tests (56) | `fevc/tests/python/test_split_inference_reference.py` |
| Native module | `rust/crates/vckss-core/src/split_inference/` (`graph`, `kernel`, `estimator`, `inference`, `driver`) |
| Native parity tests (11) and fixtures | `rust/crates/vckss-core/tests/split_inference.rs`, `tests/fixtures/split_inference/` |
| Fixture generator | `fevc/tools/split_inference/make_rust_fixtures.py` |
| Plugin command `splitinferencev1` (modes 1–4) | `rust/stata_backend/src/split_api.rs`, `cshim/stata_entry.c` |
| Stata prototype | `fevc/fevc_split.ado` |
| Stata parity check | `fevc/tools/split_inference/stata_parity.{py,do}` |
| Timing benchmark, Monte Carlo | `rust/crates/vckss-core/examples/split_inference_{bench,mc}.rs` |

## Validation

| Check | Result |
|---|---|
| Exact expectation by enumeration of all 2ⁿ outcomes under skewed two-point noise (12 graph designs, 5–8 firms, all six pair cases, missing splits) | `E[V̂]` equals the case-by-case analytic expectation to 1e-10; `Var(y′Cy)` equals `4Σ(Cμ)²v + 2ΣC²vv`; `E[V̂] ≥ V` |
| Repeated-cell design with no sign-branch pair | `E[V̂] = V` exactly |
| Vectorized estimator against a set-based scalar implementation of the supplement's rule | agree to 1e-12 |
| Separable/exceptional decomposition against the direct pair sum | exact |
| Witness counts against exhaustive cuts (Python 600 queries, native 960) | identical; native and reference paths identical on all 248 fixture rows |
| Restriction kernel: Schur against nested fit, `Q² = Q`, `tr Q = r`, `Q_ii ≤ P_ii`, both forms of the statistic, invariance to row scaling, order and redundancy, refusal of a non-estimable row | pass |
| Native exact route against the dense reference (6 firm-variance, 4 equality, 3 user-restriction fixtures) | every term (`P_ii`, `B_ii`, `Cy`, θ̂, first term, bulk, H term, add-back, V̂) to 1e-7 relative or better |
| Native exact expectation against the reference | 1e-8 |
| Signed-stratum bulk (4,000 draws) against the exact bulk | within 5 MCSE on all fixtures |
| Stata → plugin → native against the dense reference (`stata_parity.do`; panels with 0%, 14% and 16% one-split movers) | θ̂ to 1e-8, `V̂` to 1e-7 for firm variance, equality test and user restrictions; randomized bulk within its MCSE |

## Cost against a matched point-only run

Synthetic two-period networks (Pareto firm sizes, 8 regions, 2% cross-region
moves, leave-one-out pruned), Apple M-series, 16 threads, cold runs including
solver construction, interleaved pairs, same binary (`065156e4`), 32 draws per
stratum.

| Movers | Firms | Pairs | Point-only, median (s) | With split SE, median (s) | Median ratio | Worst pair | Solves (point / split) |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 19,235 | 4,913 | 5 | 5.57 | 11.32 | **2.03** | 2.04 | 19,238 / 38,665 |
| 57,337 | 14,237 | 5 | 51.9 | 105.4 | **2.03** | 2.07 | 57,340 / 114,869 |
| 143,526 | 35,773 | 3 | 386.4 | 810.8 | **2.10** | 2.11 | 143,529 / 287,247 |

One-split movers were 10.0%, 10.8% and 10.8% of rows; the exceptional frames
held 0.12, 0.45 and 1.50 million unordered pairs. Part of the first 143k split
run overlapped a four-thread development job. Raw records:
`.local/split-inference-impl-20261119/bench/` (untracked).

Witness paths and the pair frame take under 2% of the extra time at every size
(0.03 s and 0.01 s at 19k movers; 1.8 s and 0.15 s at 144k); the extra time is the second
solve per row. The ratio therefore stays at the solve-count ratio, about two.

**Scope of the 2× result.** It holds against a point estimate with **exact**
leverages on this differenced path. `fevc`'s default point estimate uses random
projections (JLA) whose cost does not grow with the number of rows; against it
the exact-entry split route is much more than twice as expensive at scale. A
JLA-matched split route would need sketched entries of `C` on the supports and
exceptional pairs with cross-bank products (plan §"Where the time goes"); that
is not implemented. Whole-command Stata timings and the existing `fevc`
command on the same data: see the next table.

TBD: Stata whole-command table.

## Development Monte Carlo

Fixed synthetic designs, outcomes redrawn with known noise variances
(homoskedastic; heteroskedastic rising with leverage and higher for one-split
movers; heteroskedastic centered-exponential). `E[V̂]/V` is exact (computed by
`SplitPlan::expectation`); coverage and rejection rates come from replications.

TBD: tables.

**Finding.** The published rule's conservatism is driven by the sign branch
with `C̃ ≥ 0` (KSS's set 𝓑: mutually included pairs whose alternative paths still
overlap; the product is set to zero), and secondarily by missing splits. It
does not shrink with size at fixed network density, and it falls sharply with
density.

**Experimental rerouting.** With `PlanOptions::reroute`, one row of each
sign-branch pair receives a pair-specific third prediction that avoids the
other row and its leave-out support; the product is then unbiased (verified by
exact enumeration). It resolves most sign-branch pairs by count but only part of
the slack on sparse networks, because the heaviest pairs sit at bottlenecks
where no third path exists. It is off by default and is not part of the
published method.

## Open extensions and items not done

- `q = 1` weak-identification intervals with the split-sample joint covariance
  (KSS Lemma 6 and supplement) — not implemented; intervals are normal only.
- Replication pilot on the six KSS Table IV samples and Figure 1 (published
  `z = 3.95`): requires the private Veneto data on SCC; not run. The published
  disjoint-subgraph prediction weights of the replication code are not
  implemented; the short-path predictors here can give a different SE on the
  same data.
- JLA-matched route (sketched entries, independent banks, diagonal-error
  correction for estimated `D`) and its precision ledger.
- The plan's final size/coverage campaign (≥2,000 outcomes per prespecified
  cell, frozen manifest) — only the development grid above was run.
- Connected-at-random sensitivity for one-split movers, stayer and serial
  correlation bounds, controls, weights, levels estimator mapping, block
  deletion, sampled exceptional pairs, the double-overlap bulk weight.
- Per-solve cost of the CMG preconditioner on these graphs (a 4,800-firm solve
  takes about 10 ms single-threaded, dominated by the preconditioner apply);
  it affects both arms equally.
- Plugin builds for Linux and Windows and native qualification.

## Label corrections for published notes

`fevc/docs/INFERENCE.md` now states that `leave_out_COMPLETE.m` is undocumented
legacy code distinct from the published split-sample method. The frozen
LaTeX notes keep their wording; suggested publication overlays: in
`fevc/docs/repeat_measurement/unified/k_empirical.tex` (estimate and timing
tables) and `s09_kss.tex`, label the rows now called "KSS Matlab model-based"
as "KSS Matlab `leave_out_COMPLETE` (undocumented, model-based)", and keep
"KSS (2020) `table_4`" for the published split-sample replication; apply the
same distinction in `docs/feasible-standard-errors.tex`.

## Reproduce

```bash
./.venv/bin/python -m pytest -q fevc/tests/python/test_split_inference_reference.py
./.venv/bin/python fevc/tools/split_inference/make_rust_fixtures.py rust/crates/vckss-core/tests/fixtures/split_inference
(cd rust && cargo test --release -p vckss-core --test split_inference)
(cd rust/stata_backend && VCKSS_STATA_SPI_DIR=/path/to/stata-spi cargo build --release)
cp rust/stata_backend/target/release/libvckss_stata.dylib PLUGINDIR/fevc_split_dev.plugin
./.venv/bin/python fevc/tools/split_inference/stata_parity.py DATADIR 7 200 60
stata-mp -b do fevc/tools/split_inference/stata_parity.do DATADIR PLUGINDIR "$PWD"
(cd rust && cargo run --release -p vckss-core --example split_inference_bench -- \
    --movers 60000 --firms 18000 --regions 8 --cross 0.02 --draws 32 --reps 5 --threads 16 --seed 7)
(cd rust && cargo run --release -p vckss-core --example split_inference_mc -- --reps 1000 --threads 16)
```
