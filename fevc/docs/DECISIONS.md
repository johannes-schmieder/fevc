# Current decisions

## October 8, 2026: Mean component inference with the observed mean fixed

The owner accepts all five recommendations in
[the implementation plan](MEAN_COMPONENT_INFERENCE_PLAN.md): extend highrank
and q1 on every existing supported tuple, keep Mean as the default with
explicit output/metadata, perform independent algebra checks and a new bounded
sampling assessment, qualify the complete intended native platform set, and
review then commit/push the task changes and four existing package ancestors.
The companion technical note belongs in the separate paper repository. This
authorization does not include a package tag or hosted release.

Mean uses the retained physical-frequency working-outcome mean as a fixed
constant in realized influence, variance-proxy and q1 calculations. Inference
error probes remain uncentered. Exact Mata retains target-specific smoothing;
Rust retains residual-moment variance fitting. The approximation omits
mean-estimation uncertainty and is not inference conditional on the observed
mean. Fixed-offset nuisance uncertainty is a separate omission. Corrected
inference and all previously unsupported tuples remain withheld.

The active component returns are `e(inference_centering)` (`uncentered` or
`fixed observed mean`) and `e(inference_mean_omitted)` (`0` or `1`). Native Mean
component inference requires additive `component_centering_api=1`; native
Mean projection separately requires projection-centering API 1. Existing
combined exact-Mata requests support Mean; native combined component/projection
requests remain unsupported for Mean and None.
Existing ABI layouts and explicit None behavior remain. Historical source-
bound confirmations, failures and native receipts retain their scope and do
not qualify this extension. Pending assessment or platform results must not
be reported as passes; an incomplete platform set is not a complete qualified
distribution.

## October 7, 2026: Mean projection covariance

The owner requests Mean support for `project()`, using the same retained
frequency-weighted working-outcome mean as point centering. Mean is the
default; None remains available and Corrected projection is unsupported.
Target/projection weights keep their separate roles and do not redefine this
mean. Only the outcome factor in the symmetric leave-out covariance proxy
changes; fitted coefficients, residuals and naive covariance are unchanged.
At this checkpoint component inference remained None-only, including combined
requests; the October 8 decision above extends that scope.

This convention is translation invariant and follows Stata frequency weights.
It differs from the KSS Matlab main mover-match mean after square-root-mass
transformation. Estimated-mean bias is not corrected, and no uniform MSE or
finite-sample coverage advantage is claimed. Native Mean projection requires
separate projection-centering API 1. Previously adopted point-centering
payloads lack it. Rebuilt local Mac plugins pass development runtime checks;
historical distribution receipts do not qualify these new bytes or Mean
projection. See [CENTERING.md](CENTERING.md).

## October 7, 2026: Mean centering by default

The owner requests `centering(mean)` as the default for both exact and JLA.
Explicit `centering(none)` retains the former default; Corrected remains
opt-in. This changes option resolution, not the three estimators or their
MCSE conventions. At this checkpoint, active inference and projection required
explicit `centering(none)`; Mean projection is extended by the decision above.
An omitted option is not a fallback to None. Historical
receipts and Monte Carlo reports retain their original explicit modes.

## October 6, 2026: small outcome-centering scope

The initial implementation exposes only `centering(none|mean|corrected)`,
with None as its original default, superseded by the October 7 decision above.
Mean changes the correction factor with a retained frequency-weighted mean,
adds no solves/probes and uses ordinary MCSE with that observed mean fixed.
Corrected exact shares the existing inverse/deletion work and one correction
system. Corrected JLA uses the existing full/two-half leverage pools, requiring
even probes of at least four. Its MCSE is Mean's with the increment also fixed;
full numerical uncertainty for the increment is outside this implementation.

In this initial scope, active centering with inference/projection was
unsupported and rejected before RNG; the October 7 projection decision above
extends that scope. Failures do not silently substitute a mode. There are no
comparison
options, extra random pools, derivative/adjoint/replay machinery for the
increment, or automatic centering choices. Native centering API 1 is additive
and separate from numerical API 2. Source checks and exact-artifact Mac/Linux
qualification are complete, and the four matching local plugins are updated.
The owner authorized source commit/push on October 7. The Windows hosted
build passes, but full private qualification and a focused diagnostic fail.
The owner subsequently authorizes adoption of the exact candidate for manual
testing, with runtime qualification pending. No release or representative-scale/
statistical claim follows. [CENTERING.md](CENTERING.md)
records the method, assumptions, local timings and evidence.

## Inference

The component-inference items below record the decisions behind the exact and
structured models of 0.5.x. Those models were removed from the command on
2026-11-14 (0.6.0; see that section below); the `project()` and licensing
items remain current.

- Version `0.5.0-alpha.1` adds inference only by explicit request. Point-only
  behavior and the absence of `e(V)` on default calls are unchanged.
- Component `inference(highrank|q1)` defaults to Mata exact with observation
  deletion, movers, and unit frequency weights. Supported explicit
  `inferencemodel(structured_common|structured_leverage)` instead selects the
  Rust generic-JLA/Counter-V1 observation-deletion attachment for unit-
  frequency movers and joint nuisance handling with low-dimensional controls.
  The owner-approved fixed-offset match attachment is also explicit:
  `backend(rust) algorithm(jla) engine(generic) rng(counter_v1)` with
  `deletion(match) nuisance(fixedoffset) stayers(movers)`, a named structured
  model and `preconditioner(diagonal|cmg)`. It allows integer frequency mass
  and stored-row target weights. Point-estimation defaults are unchanged.
  Fixed-effect `project()` is a
  distinct surface: exact Mata and explicit Rust generic JLA support the
  requested observation or default match partition, positive integer
  frequency weights, and the default mover/eligible-stayer population.
- Scalable Rust component inference is a separately identified supported
  explicit method, never an automatic substitute for `inference(highrank)`. Its
  matrix-free core uses one common positive variance vector for the full joint
  covariance and leaves component point estimates unchanged. Strict
  unrestricted KSS variance products and the common structured FEVC variance
  regression are separate constructions. FEVC does not currently reserve or
  promise a strict unrestricted-KSS public mode. The structured model conditions primarily on
  leverage plus all three primitive target diagonals, with leverage-only as a
  sensitivity analysis; neither it nor the target-specific MATLAB/Mata LOWESS
  comparator may be called the unrestricted KSS estimator. Historical V5
  passed on its own source, but does not qualify the corrected q1 source.
  The corrected observation confirmation FAILS one unchanged SE-ratio gate
  (1.101204 versus 1.10), an unresolved RC limitation. The separately
  registered full match q0 and repaired match q1 confirmations PASS their
  primary gates. Severe omitted variance drivers visibly
  invalidated intervals without changing component point estimates. That
  limitation is part of the supported contract, not a robustness claim.
- The structured Rust `q=1` leading square is recentered by the raw leave-out
  product `sum_i v_i^2 y_i e_(i,-i)`. The common positive fitted variance
  vector is used only for leading/remainder covariance and studentization.
  A direct rank-one-remainder identity is a hard numerical gate. The public
  route uses at least 100,000 Counter-V1 critical draws. The registered V3
  factorized development campaign completed all 20,000 attempts, but the
  oracle t8 firm cell at dimension 64 again covered 0.972 and failed its fixed
  gate despite a `3.3e-13` remainder-identity error. The subsequent registered
  V4 diagnosis used 20,000 calibration and 10,000 independent evaluation
  replications at dimension 64. Production and analytic fixed-population q=1
  coverage were 0.9584--0.9591 under standardized-t8 and Gaussian errors; no
  one-component covariance substitution changed the result materially. Exact
  joint-Gaussian reference draws covered 0.9581--0.9593, while held-out
  calibration of the particular parabola's shortest required radius covered
  0.9483--0.9510. This is the intended conservatism of the KSS
  maximal-curvature, at-least-nominal construction, not a covariance,
  studentization, heavy-tail, decomposition, or ellipse-image defect. No
  production correction or empirical critical value was justified by that
  historical diagnosis. The subsequent curvature/recenter repair and fresh
  confirmations, not historical V5, govern the current source. `q=1` is
  supported only for target-specific one-mode regimes with a diffuse
  remainder; the deliberately multi-mode covariance target remains outside
  the coverage claim even when computation succeeds. No automatic
  concentration cutoff or `q` selection is authorized.
- Deletion unit, variance model, and reference distribution are independent
  dimensions. `q=1` never denotes match deletion. On 2026-09-05 the owner
  authorized public fixed-offset match q0/q1 integration using the separately
  passing confirmations, while retaining the failed corrected observation
  result. This prospective scope decision does not waive a scientific gate
  or approve release; see `fixed_offset_match_interface_v1.json`.
  Match inference collapses fixed-offset outcomes to declared matches and
  permits unrestricted within-match dependence, but assumes independent
  matches and a specified structured aggregate-variance model. The label is
  **Fixed-offset approximate match inference, ignoring nuisance-control
  estimation uncertainty.** Same-sample control estimation can violate the
  independence approximation even with few controls. No joint-controls or
  second-stage correction is included. Match mass/concentration, leverage,
  maker denominator and omitted-uncertainty diagnostics must be returned.
- `inference(highrank)` posts a polarized joint covariance for the three
  primitive targets and maps it to the four established targets.
  `inference(q1)` additionally posts rank-one weak-identification diagnostics
  and Anderson--Rubin-style intervals from repository-authored simulation and
  ellipsoid mapping.
- `project()` is a separate fixed-effect linear-projection surface. Its KSS
  covariance and naive residual-squared comparison are stored under
  `e(projection_*)`; projection alone never populates component `e(V)`.
- None projection covariance uses uncentered cross fitting. For observation units,
  `E[y_i ehat_{i,-i}|X]=sigma_i^2`. For declared match blocks it uses the
  symmetrized identity
  `.5*(y_g ehat_{g,-g}' + ehat_{g,-g} y_g')`, allowing unrestricted
  within-match covariance. The October 7 Mean option substitutes the
  frequency-centered working outcome in that proxy, with estimated-mean bias
  uncorrected. The exact unbiasedness identity is retained only for None under
  its stated assumptions.
- The explicit Rust/JLA sparse projection route accepts positive integer
  frequency weights as literal physical-copy counts. Frequency projection
  mass and the KSS/naive covariance are physical-copy weighted; explicit
  target mass remains stored-row mass.
- The sparse projection route accepts explicit `preconditioner(diagonal)` and
  forced `preconditioner(cmg)`. Forced CMG reuses the planned generic-JLA
  hierarchy, supports controls and weighted samples, and fails closed after
  selection. It is not the specialized compressed `CMG_FULL_V2` route.
  Automatic projection routing remains withheld so no existing projection
  request silently changes solver.
- The KSS Matlab package is a behavioral reference only. Its source and
  critical-value table are not licensed for copying and are not included.
  The implementation follows the published formulas and ships as
  MIT repository-authored source under the 2026-11-03 license decision.
- Materially negative smoothed variances or indefinite covariance estimates
  withhold the complete request. Only tiny registered roundoff values may be
  set to zero, and all such cleanups are receipted.

## Comparative-scaling right-censoring

- On 29 August 2026, the owner accepted the largest `strong_d2` one-core
  KSS Matlab cell as right-censored rather than authorizing another long rerun.
  KSS Matlab reached the registered 10,800-second estimator limit in
  all three position-balanced repetitions in both immutable production
  generations. The affected historical task IDs are 61, 62, and 63
  (`scale_strong_d2_n1966080_c1_r1` through `r3`).
- The accepted study therefore contains 297 complete same-host tasks and 891
  successful estimator calls. The three KSS Matlab lower bounds remain in a
  separate source-bound censor ledger. Partial Mata and Rust results from
  those sequential tasks do not enter the accepted call ledger.
- The entire graph--size--core cell is excluded from route rankings, paired
  ratios, and one-to-many-core scaling. This is a declared missing-cell rule,
  not an imputation or a relaxed numerical/application gate.
- Future comparative-scaling generations must not submit those three exact
  experiments. The executable record is
  [`future_exclusions.json`](../benchmarks/comparative_scaling/future_exclusions.json).

## Development priority and equivalence

- The primary product objective is a fast Stata alternative to KSS Matlab that returns the same statistical result on compatible problems.
  Corrected-result equivalence is first, end-to-end KSS Matlab competitiveness is
  second, and pathwise/backend-internal parity is secondary.
- The machine-readable policy is
  [`development_acceptance_v1.json`](development_acceptance_v1.json). For a
  corrected target pair `a,b`, let `s=max(1,abs(a),abs(b))`. Deterministic
  comparisons accept `abs(a-b)<=1e-8*s`; common-draw randomized comparisons
  additionally allow ten percent of the larger reported numerical MCSE.
  Independent-draw comparisons accept the greater of the scale floor and `6`
  times combined numerical MCSE. Comparators without MCSE use a registered
  repeated-seed distribution.
- The primary result comparison is the four corrected targets. Plug-in and
  correction rows, bitwise/ULP equality, iteration counts, counters, and
  reduction order remain valuable diagnostics but do not block a faster
  candidate whose corrected estimates pass the registered rule.
- Legacy source-bound receipts keep their original thresholds and statuses.
  Active development may reinterpret a legacy roundoff miss under the current
  policy without rewriting historical evidence.
- Test and qualification selection is impact-based. A new commit SHA alone
  does not require a full rerun. Large SCC arrays, broad platform matrices, and
  full native profiles require a material affected-surface reason, a benchmark
  or release question, risk that focused checks cannot bound, or an explicit
  owner request.
- Exact-source receipts remain immutable, but unaffected claims may be carried
  forward through a recorded compatibility review that identifies both source
  states, the changed paths, the relevant unchanged production/build/binary/
  input/acceptance identities, focused checks, reused claims, and limitations.
- Hard correctness still includes the same estimand/sample/target semantics,
  finite results, identification and accounting, complete original-system
  residuals, no hidden regularization or post-RNG estimator fallback, direct
  memory admission, typed failure/UserBreak, and caller-state/lifecycle
  restoration.
- A candidate is speed-competitive when its registered median complete-command
  time is no slower than KSS Matlab on the compatible comparison. The
  development target remains approximately one-half KSS Matlab time. Kernel-only
  or solver-only wins are diagnostic rather than sufficient.

## Package identity

- `fevc` is the only public command, help topic, package manifest, and
  installed package identity.
- No predecessor-command compatibility wrapper is installed.
- Distributed Mata/runtime filenames use `fevc*`; private Stata helpers use
  `_fevc_*`. Internal Mata symbols, plugin scalars, protocol/build IDs,
  environment variables, and Rust crate names retain their established
  `vckss__*`, `__vckss_*`, `VCKSS_*`, and `vckss-*` identities.

## Backend consent and defaults

- The alpha contract makes omitted `backend()` and `backend(auto)` prefer Rust
  only after a complete effective-request capability preflight.
- Missing runtime or a structurally unsupported tuple may fall back to Mata
  before native preparation and estimator RNG. Stale/corrupt receipts and all
  later failures fail closed.
- `backend(rust)` is strict and `backend(mata)` is explicit Mata.
- Omitted `rng()` and `rng(auto)` select Counter-V1 for Rust or Stata RNG for
  Mata. `rng(counter_v1)` is strict Rust consent; `rng(stata)` selects Mata and
  conflicts with strict Rust.
- Omitted `algorithm()` selects KSS Matlab-like JLA with 200 probes. Explicit
  `algorithm(auto)` retains exact-small/JLA-large structural planning.

## Automatic planning

- Algorithm, engine, solver route, fallback, batch width, memory, and wall
  planning resolve from the materialized retained structure before estimator
  RNG.
- The V7 execution plan is frozen. A later memory, rank, setup, convergence, or
  numerical failure cannot trigger a different estimator or engine.
- Explicit CMG fails closed. Automatic CMG-to-diagonal fallback is allowed only
  before RNG and must be recorded.
- Exact plans use no iterative route, probe batch, or estimator counter range.
- `memory_gib()` is optional. Omission forecasts and continues with no
  memory-based batch, concurrency or route choice. An explicit budget guides
  automatic batches and defaults to `memorycheck(warn)`; only `error`
  enforces forecast admission. `off` suppresses warnings/rejection but does
  not remove an explicit planning budget. Explicit batches are preserved.
- Native preparation is measured while it runs, and CMG forecasts are refined
  after deterministic setup before estimator RNG. Expected direct allocation
  and conditional admission reserve are separate from process RSS. The
  [memory guide](MEMORY.md) defines policy, timing, returns and accuracy limits.

## Scientific and numerical acceptance

- Point estimation remains the default; only an explicit accepted
  exact-observation component-inference request posts `e(V)`. Probe dispersion
  has no econometric interpretation.
- Omitted `deletion()` on a `project()` request therefore remains match
  deletion; projection inference never silently changes that default to
  observation deletion. Explicit observation deletion remains supported.
- Match deletion defaults to the KSS Matlab combined population:
  declared match blocks for movers and physical-observation deletion for
  eligible attached stayers. `stayers(movers)` is the mover-only opt-out.
- Frequency weights are literal positive integer copies; explicit target
  weights are stored-row target mass.
- Coefficient cells, deletion units, and exact target-scale strata remain
  separate.
- Every accepted RHS passes the complete original-system residual gate, target
  accounting identities, rank/estimability gates, policy-aware memory admission
  and receipt reconciliation, and finite-output checks.
- Omitted `tolerance()` uses `1e-10` for fit/deterministic solves and `1e-6`
  for randomized probes. An explicit value overrides both; effective phase
  tolerances and residual gates are receipted.
- No hidden regularization or silent change of sample, target, deletion,
  nuisance, algorithm, explicit tolerance, probe count, or route is permitted.

## Results and failure behavior

- Request, selection, execution-plan, memory, residual, counter, and
  caller-state receipts are part of the development contract.
- A result family is posted only by its matching poster: exact, compressed JLA,
  or generic JLA.
- Unsupported, inconsistent, unavailable, singular, unconverged, or
  resource-inadmissible states fail with a typed status. They do not fall back
  to a scientifically different command.

## Fixed-offset collapsed-match inference

- The explicit match-deletion component-inference family uses
  `nuisance(fixedoffset)` and holds fixed the full-sample estimated control
  offset. It does not estimate or add uncertainty from `gamma_hat`; joint-
  nuisance match inference is a separate future method.
- Within a declared match, the FE design row is constant. Conditional on the
  offset, regression mass `F_g`, the weighted offset-outcome mean, cell
  identity, and separately aggregated target mass are exact scalar sufficient
  statistics for the FE fit, component plug-ins, whole-match deletion,
  adjusted residual contraction, point correction, and component kernel.
- The inferential observations are declared matches, not physical rows or
  frequency-weight copies. Aggregate match errors may have unrestricted
  within-match covariance; declared matches are assumed independent.
- The primary match-variance model uses normalized midranks of match leverage,
  the three primitive collapsed target diagonals, and total match regression
  mass, with intercept, linear, square, and pairwise terms. The sensitivity
  fit uses only intercept, leverage, and leverage squared. No additional
  duration/support feature is admitted in the first model version.
- Cross-fitting the structured match-variance regression is a regularization
  device. It is not an independent-sample construction and does not turn the
  method into unrestricted-KSS inference.
- The grouped route is public only through the explicit match tuple listed
  above. Independent match q0 and repaired eligible q1 confirmations and
  macOS arm64/Rosetta native/install qualification pass; see
  `FIXED_OFFSET_MATCH_INTERFACE_2026-09-05.md`. It is never selected
  automatically, and the observation-only native entrypoint is unchanged.
- The first registered grouped q1 development campaign is a preserved
  scientific failure. Its exact execution and inventory complete, but the
  equal-mass structured-common and leverage-only cells miss the 0.98 success
  gate and the structured-common worker target modestly exceeds its frozen
  coverage ceiling among successful fits. Thresholds, targets, and failed
  attempts are not changed or conditioned away. That failure blocked the
  original development source. The separately registered repair and later
  passing confirmations supersede that development restriction, not its FAIL
  result. No new campaign is part of RC finalization.

## CMG ownership

- CMG is a package component, not a shared library or independent release.
- Its deterministic generator produces only the shipped `vckss_cmg` runtime
  and the checked-in `cmgtest` target.
- CMG API 9 adds command memory policy to the API 8 ownership/interface
  successor over the numerically qualified API 6 core; generator API 5 is
  unchanged.

## Evidence and release

- Historical reports, receipts, reviews, logs, manifests, and benchmark outputs
  are immutable source-bound evidence.
- Quick CI does not qualify the native plugin. Native claims require the
  source-local plugin profile and an exact-SHA receipt.
- Advisory timing, headroom or memory-budget misses do not withhold an
  otherwise admissible command. Actual allocation failures and malformed
  resource receipts remain errors under every memory policy.
- MIT governs covered code under the 2026-11-03 permission in `CODE_LICENSE.md`. The human package-boundary,
  corresponding-source, notice, provenance, and data-exclusion review was
  completed on 2026-08-29. Public tagging and release remain separate owner
  decisions, with a fresh exact-artifact check required before conveyance.

## 2026-09-25: original deletion units define match movers

Owner-authorized pooled-employer repair: match-mode movers have more than one
original deletion unit, not necessarily more than one model firm. Default
worker--firm IDs give the former classification. Freeze eligible one-block
stayers before graph pruning and synthetic observation IDs; do not reclassify
dropped movers. Preserve worker-articulation, bridge and full/nuisance-rank
gates, and the independence assumption across declared blocks. No new option
is needed. Gate all parallel partitions from old native selectors before
preparation; automatic routing uses Mata and strict Rust/Counter withholds.
See [contract](ESTIMATOR_CONTRACT.md) and
[validation notes](POOLED_DELETION_2026-09-25.md).

## 2026-09-26: native deletion-unit support

The Rust selector, final graph certificate and match-component inference guard
now use original deletion-unit support, matching Mata. Additive readiness bit
15 admits parallel blocks; the earlier fallback remains for older binaries.
No ABI layout, observation definition, articulation restriction or numerical
acceptance threshold changes. See the [integration record](DELETION_UNIT_MOVERS_2026-09-26.md)
for source-bound validation and platform qualification status.

## 2026-09-30: default numerical MCSE and orthogonal attachments

The owner selected public `mcse(all|off)`, default all, with conditional MCSE
retained as a developer option and `numericalmcse()` as a compatibility alias.
Main point MCSE can accompany supported projection or inference; their extra
results receive no MCSE. The native V2 interface preserves original point
executors and adds separate replay accounting, including existing Windows
routes. Binary refresh and scoped Linux SCC qualification are authorized;
release, CI policy and large cluster campaigns remain separate decisions.
See [the interface decision](MCSE_DEFAULT_INTERFACE_2026-09-30.md).

## 2026-11-10: leave-out residual standard errors

The owner chose a residual-based sampling standard error for the four
components over the KSS leave-two-out construction, accepted its stronger
assumption (similar error variances among units that share a worker or firm;
not robust to arbitrary heteroskedasticity), and decided that it should be
posted as `e(V)` by default with stated caveats once every default route can
carry it. `centering(corrected)` reports the mean-centred standard error and
treats the increment as fixed.

On the owner's further instruction the default is now `inference(auto)`:
standard errors are computed whenever the request can carry them, the user's
backend, algorithm and solver route are never changed, and a failed attempt
is repeated without them so that point estimates never depend on them.
`inference(none)` is the opt-out. The owner also accepted (i) one further
target pass under joint nuisance with controls, where the engine forms the
fixed-offset unit geometry beside the joint point estimate, (ii) running a
mover-only request without controls on the generic engine when standard
errors are attached, since the compressed engine carries no attachment and
both engines estimate the same quantities, and (iii) a separate Mata stage
for `algorithm(jla)` that draws its own projections. The registered
campaign example sources are unchanged; the owner has said they may be
changed and the campaigns rerun later if that becomes useful.

Additive readiness bit 18 and variance-source code 3 gate the native path; no
ABI layout changes. Shipped binaries predate the capability, so until they
are rebuilt the default reports point estimates and says why. The Stata and
Mata sources were written without access to Stata and are unexecuted; the
registered Stata suites keep the point-only default through
`FEVC_DEFAULT_INFERENCE=none`. See the
[technical supplement](standard_errors/standard_errors.tex).

## 2026-11-13: repeat-measurement standard errors and one interval per component by default

The owner asked for "a single method for calculating standard errors so
that the user doesn't really have to think about this": standard errors
that are "either high rank or Q1", with "the diagnostics ... run
automatically by the code to decide which one is appropriate", shown
"together with the information for the user", cheap, and available for the
exact estimate, for JLA and for the options a user chooses; centering with
a fixed centering value and controls as a fixed offset are acceptable to
him. On the plan proposed in reply he decided: "Q1 with interval and e(V)
only for high rank makes sense. The stata output should explain that"; the
leading direction is computed by default if it costs no more than about
100% of the point estimate alone; and the method is extended to observation
deletion.

Accordingly `inference(auto)`, the default, selects
`inferencemodel(repeat_measurement)`: error variances come from independent
repeat measurements wherever they exist (the rule he set on 2026-11-12,
with the more conservative model for the units without them), every
component is reported with the normal interval or the `q = 1` interval of
KSS Section 7.1, `e(V)` is posted only when all components are normal, and
the display says which interval each component received and why.
`inferencemodel(leaveout_residual)` keeps the default of 2026-11-10. The
guarantees of that decision stand: the selected backend, algorithm and
solver are never changed, and point estimates never depend on the standard
errors.

Not decided by the owner, and recorded for his review: the statistic of the
rule (the share of the estimated sampling variance carried by the leading
direction) and its threshold of ten per cent were chosen by the implementer
from development simulations; twenty per cent posts `e(V)` more often where
there is no bottleneck at a slightly lower worst-case coverage
([INFERENCE.md](INFERENCE.md), development table). The first registered
confirmation of the default as shipped failed its verdict on the inventory
of the outputs (one fit of 40,000 returned point estimates and the harness had
no rule for it); the second, with package, designs and tolerances
unchanged, met all of its tolerances (lowest coverage 0.930, mean 0.959,
40,000 fits, none failed, none returned point estimates). On three Veneto
panels the default adds 24% to 30% to the time of the point estimates and
reports normal intervals for every component. There is no theoretical
result for the data-dependent choice between the two intervals, and two or
more dominant directions are not covered. Control coefficients are treated
as known, which the owner accepted ("treating the control variables as
fixed offset"); a development check with a control strongly correlated
with the effects shows what that costs: the standard error of the sum is 9%
to 16% too small there and its interval covers 0.90 to 0.92
([INFERENCE.md](INFERENCE.md)). There is no simulation on the Mata routes
beyond the regression tests.

The distributed plugins predate the method; until they are rebuilt the
default reports point estimates and says why. Binaries, tag and release
remain separate owner decisions.

## 2026-11-14: control term, threshold, harness, release 0.6.0

The owner: "Ok add the control term. I think we stick with 10 percent for
the interval threshold. Harness can go into the repo. Afterwards we want to
merge this into main. Build and validate the plugins and release as 0.6.0".

Accordingly the threshold of the rule stays at ten per cent and is now the
owner's decision. The repeat-measurement standard errors and the `q = 1`
pieces include the estimation of the control coefficients to first order
(the variance of the fixed-offset estimate under the noise of the
control-adjusted outcome), on every route; this replaces the treatment of
the coefficients as known that the owner had accepted on 2026-11-13. The
joint estimate's additional term in the control index is not covered and
is stated as a limit; so are error variances that move with a control
inside a worker-firm cell and poorly identified coefficients
([INFERENCE.md](INFERENCE.md)). The Monte Carlo harness and the compact
records of its runs are in the repository (`tools/default_interval/`,
`docs/default_interval/`). The registered suites keep the point-only
default they were written for, and the command's own default has a test of
its own in every suite and qualifier. The version is 0.6.0.

The owner then asked: "what do you mean by: 'inferencemodel(leaveout_residual)
keeps the earlier default' What default? I thought the plan was that we were
offering only one way to get standard errors. explain." Offered three
options, he chose "Only the default". Accordingly the command computes the
standard errors of the components by one method, the repeat-measurement
model. `inferencemodel(leaveout_residual)`, added on 2026-11-10 and never
released, and the three experimental structured models of 0.5.2,
`inferencemodel(target_lowess)`, `inferencemodel(structured_common)` and
`inferencemodel(structured_leverage)`, are removed, with the options that
served only them (`inferencesimulations()`, `inferencebins()`,
`inferencegramprobes()`). A request for one of them stops before every other
check with `INFERENCE_MODEL_REMOVED` or `INFERENCE_OPTION_REMOVED` (return
code 198) and a message that names the change. `inference(highrank)` and
`inference(q1)` stay as interval overrides of the one method (normal
intervals only; the `q = 1` interval wherever it exists), and
`inferencemodel(repeat_measurement)` stays as an alias. Explicit
`inference(highrank|q1)` with `project()`, which 0.5.2 allowed on exact
Mata, stops with `COMPONENT_PROJECTION_COMBINATION_UNSUPPORTED`; `project()`
alone or beside the default is unchanged. The Mata and Rust machinery of
the removed models stays in the source, unreachable from the command, and
the plugin is unchanged; their documentation is that of the tag `v0.5.2`
([INFERENCE.md](INFERENCE.md), Removed in 0.6.0).

Merging into `main`, adopting the rebuilt binaries, tagging and publishing
remain the owner's to carry out. The Windows binary needs, besides, an
owner-approved change of the private runner's export list and a new
campaign protocol against 0.5.2 before its licensed qualification can run.


## 2026-11-15: Stata 15 and common-source 0.6.0 adoption

The owner approved lowering the minimum to Stata 15, fixing compatibility
defects without renewed permission and rebuilding/requalifying every platform.
Common build `2082f209` supplies all five qualified binaries. The Windows
explicit generic/diagonal dispatcher now carries requested inference through
the existing diagonal executor. The failed first confirmation remains recorded;
the new campaign uses unchanged gates and rebuilt binaries. The source review
records changes to legacy runtime interfaces, exact eigensolver normalization
and repeated-root direction selection, plus complete native diagnostic-table
transport beyond Stata 15's matrix-write limit. Scientific gates are unchanged;
all earlier failed attempts remain preserved.

The owner separately authorized the private Windows export/collector update,
new fixed 0.5.2 comparison protocol, one adoption commit, main push, tag, release
and actual HTTP installation checks. The
[adoption record](../../native/repeat-measurement-20261115/manifest.json) binds
qualified bytes and platform scope. Earlier dated statements about pending
rebuilds describe their original checkpoints; final publication is recorded
separately.

## 2026-12-18: split-sample standard errors where the default can carry them (branch `claude/fevc-split-inference`)

The owner's stated goal for the package is that the default,
`inference(auto)`, reports split-sample standard errors whenever the request
can carry them, with the repeat-measurement method otherwise and under its
own name. The routing below implements that goal on the branch
`claude/fevc-split-inference`, in one commit that can be dropped. It becomes
the package's behaviour only if the owner merges the branch; a merge,
rebuilt plugins, a tag and a release remain his decisions. In versions 0.6.0
and 0.6.1 `inference(auto)` always uses the repeat-measurement method
(decision of 2026-11-13).

The rule:

1. `inference()` accepts `none`, `auto`, `split`, `model`, `highrank` and
   `q1`. An omitted `inference()` means `auto`, unless
   `FEVC_DEFAULT_INFERENCE`, in the environment or as a global macro, is
   `none` (point estimates, as before) or `model` (`inference(model)`).
2. `inference(auto)` reports split-sample standard errors when all of these
   hold: no `inferencemodel()` was given; `inferencedraws()` is even and at
   least 4; the request is one the method carries (the native backend
   through `backend(auto)` or `backend(rust)`, `algorithm(jla)` named or
   omitted, `deletion(match)`, no weights, `targetweight()`, `deletionid()`
   or `project()`, not `rng(stata)` or `engine(compressed)`, and the other
   conditions of the native route); the native plugin loads and reports
   `component_split_api` 3 and interface version 4; and no earlier attempt
   of the same command with them stopped. Otherwise it resolves as it did
   before: repeat-measurement standard errors on the native or the Mata
   route with one interval per component by the lead-share rule, and point
   estimates with a reason where those cannot be carried either. The
   command records in one line why split-sample standard errors were not
   used (`e(inference_split_reason)`).
3. `inference(model)` is the repeat-measurement method with the lead-share
   rule and the same return of point estimates with a reason: what
   `inference(auto)` was before. `inference(highrank)` and `inference(q1)`
   stay model-based and strict. `inferencemodel(repeat_measurement)` stays
   accepted with `auto`, `model`, `highrank` and `q1`; with `auto` it
   selects the model, and with `split` it stays an error.
4. `inference(split)` is unchanged and strict: split-sample standard errors
   or point estimates with a reason, never another kind.
5. `e(inference_request)` holds `auto`, `split` or `model` after those three
   requests, `e(inference_model)` the method of the fit, and
   `e(inference_split_reason)` the reason of rule 2. When `inference(auto)`
   reports repeat-measurement standard errors, one line under the table
   says so and gives the reason; `estat inference` states the request and
   the method.
6. If an attempt in which `inference(auto)` carried split-sample standard
   errors fails in the way that triggered the rerun without standard
   errors, the command runs once more with the split-sample method
   suppressed, so that `inference(auto)` resolves to the model, and records
   the reason. If that attempt fails in the same way, the rerun without
   standard errors follows. `inference(split)` and `inference(model)` keep
   the single rerun without standard errors.

The evidence it rests on is in [SPLIT_INFERENCE.md](SPLIT_INFERENCE.md):
dense references, simulations, and campaign 4 of December 18, 2026, whose
limits were written before the version of commit `9d46a065` ran on any of
its draws. The campaign met three of its four criteria and missed the
fourth. Met: the reported interval covered at least 0.943 for every
component on four designs with known truth (2,000 draws), the numerical
noise of the standard errors stayed below 3 per cent over ten seeds on two
samples, and the command took 1.09 to 1.14 times as long as with the
repeat-measurement method on twelve inputs. Missed: memory. The limit was
1.5 times the peak memory of the repeat-measurement method on the same
twelve inputs; split-sample standard errors needed 1.51, 1.57 and 1.58
times as much on three of the ten synthetic graphs, where every record is
a mover's, and 1.12 and 1.15 times on the two Veneto inputs. The same
record states the price and the limits: split-sample intervals were 1.20
to 1.62 times as long as the repeat-measurement ones on two of the
networks, no design of the campaign shows the extra length buying
coverage, every design imposes independence across matches and across a
stayer's years, and all four networks are Veneto networks.

Recorded for the owner's review, not decided by him:

- The same command now reports standard errors of a different kind with
  and without the native plugin, and with and without weights,
  `targetweight()`, `deletionid()`, observation deletion or
  `backend(mata)`. The output and `e()` say which and why.
- The five distributed plugins predate the method. With them the default
  keeps reporting repeat-measurement standard errors, with the reason
  "split-sample standard errors need a newer native plugin; the installed
  one predates them", until qualified binaries are built and adopted.
- The lead share is computed from the standard errors in use, so the two
  methods can give a component different intervals on the same data (on the
  help's `ex4` example the worker variance is `q = 1` under split-sample
  and normal under repeat-measurement standard errors).
- The help's Example 8 and the checks of the repeat-measurement method name
  `inference(model)`; the Monte Carlo harness `tools/default_interval/`
  runs `inference(model)`, the method its confirmations were registered
  for.
- The Mata backend has no split-sample pass. A request that the route
  resolved to split-sample standard errors and that the native preflight
  then moved to Mata (for example `probeorder()` with stayers and an
  explicit diagonal preconditioner) used to run the Mata standard-error
  stage with another variance and report it under `inference(split)`. It
  now stops before the Mata preparation with
  `INFERENCE_SPLIT_BACKEND_UNAVAILABLE` and is rerun by rule 6. Under the
  default such a request prints that error block on every call before it
  reports repeat-measurement standard errors from Mata.
- A `memory_gib()` budget can stop the attempt with split-sample standard
  errors where the repeat-measurement pass runs. On the help's `ex1` data
  the forecast of the command is 0.52 GiB with split-sample and 0.26 GiB
  with repeat-measurement standard errors. With the development plugin of
  December 16 and `memory_gib(0.5)` under `memorycheck(warn)`, which
  elsewhere warns and continues, the plain command printed the error block
  of `INTERNAL_INVARIANT_FAILED` ("statistical queue exceeds solver
  admission") and then reported repeat-measurement standard errors by
  rule 6; `inference(model)` ran under the same budget without an error,
  as the default did before this change. The stop is in the native code
  and was not retested against changes made to it after that plugin.
- The test of rule 6 is the existing one, and it cannot tell a failure of
  the standard errors from any other failure inside the native
  calculation. A sample without movers (`GRAPH_EMPTY`) is therefore
  attempted and printed three times under the default, where it was
  printed twice before this change. `maxiter()` reached, and
  `wallseconds()` or `probeorder()` with stayers and no named
  preconditioner or batch width (which the native attempt refuses with
  `INVALID_TUNING`), are printed twice, where they were printed once,
  before the point estimates are returned.
- Not changed here: an explicit `algorithm(jla) engine(auto)
  preconditioner(diagonal) batch(#) rng(counter_v1) stayers(movers)`
  request without controls runs on the legacy native executor, which
  carries no standard errors. `inference(auto)` then returns point
  estimates with `e(inference_auto_reason)` and
  `e(inference_split_reason)` empty, as it did before this change.

## 2026-12-19: the split-sample pass's residual certificate and its exact rows (branch `claude/fevc-split-inference`)

Decided by the lead developer of the branch; like the entry of 2026-12-18
it becomes the package's behaviour only if the owner merges the branch.

1. Every solve of the split-sample pass is accepted by the complete
   residual of the model operator at the general gate, and the direct
   solver's own residual check is set aside for it: the loads, the fits and
   images of the pseudo-noise, the remainder images, the solves of the
   leading directions and of their remainders, the centering of the exact
   rows, and the fits and images of the unit vectors. The direct solver's
   check forms the same residual from sums by firm and cancels at firms
   with many records, so it can refuse any of these columns while the
   residual formed record by record is far below the gate; the certificate
   used instead is the one the routes without the direct solver use, at
   the same gate, and a residual that is not finite is refused by both. The
   point estimate and the repeat-measurement pass keep the direct solver's
   check and are unchanged bit for bit. `e(split_panel_design)` counts the
   columns accepted this way (`deferred_solves`).
2. The images of the unit vectors for exact rows are solved in calls of at
   most three columns, one unit per call where the planned width allows it,
   so that a solve that fails costs only the row of that unit and of the
   units after it, not those of its whole chunk. On inputs whose rows were
   all certified before, this changes the split-sample results by rounding
   only. In the check of this change through the command, on a six-year
   panel of 120,000 records whose solves run on the direct solver, the
   largest relative change was 4.4e-13 (6.0e-14 in `e(V)`; `e(b)`
   unchanged); on the smaller panels, whose solves run on the diagonal
   queue, nothing changed. In the benchmark program the reported variances
   moved by at most 8.8e-12.

The evidence of campaign 4 stays bound to its build (commit `9d46a065`)
and is not restated for this one.

## 2026-12-19: split-sample standard errors under observation deletion (branch `claude/fevc-split-inference`)

This entry amends rule 2 of 2026-12-18, which named `deletion(match)`;
like it, it applies only if the owner merges the branch.

1. Split-sample standard errors are carried under `deletion(observation)`
   when the model has `nuisance(joint)` and every mover match has one
   observation; the other conditions of rule 2 are unchanged. Each record
   is then a match of one record, and the pass runs on the units of match
   deletion.
2. The command checks the condition on the complete-case sample before any
   native call. Under `inference(auto)` a sample that fails it gets
   repeat-measurement standard errors in the same attempt; under
   `inference(split)` it gets point estimates through the rerun without
   standard errors, with no failure message. Both name the reason. The
   plugin checks the retained sample again and refuses with the same
   reason, which the reruns of the public entry point report.
3. One plugin capability, `component_split_api` 3, stands for the solves of
   2026-12-19 and for observation units; no plugin with an earlier value
   carries either.

## 2026-12-19: split-sample standard errors independent of the thread count (branch `claude/fevc-split-inference`)

Decided by the lead developer of the branch; like the entries before it, it
becomes the package's behaviour only if the owner merges the branch.

1. The split-sample pass gives the same numbers, bit for bit, whatever the
   number of threads and the memory budget, which set the widths of the
   batches of projections and of its solver calls. Before, `nativethreads(1)`
   and `nativethreads(8)` differed by 2.6e-11 to 4.0e-10 (`mreldif` over
   `e(b)`, `e(V)`, `e(inference_intervals)`, `e(split_panel)` and
   `e(split_panel_design)` without its times) on six-year and two-year
   panels.
2. The kernel entries are summed over blocks of eight projections counted
   from the first of each half, each block in a fixed order and the blocks
   in their order; a block left incomplete by a batch is carried, at most
   seven columns, to the next batch, and its memory is in the forecast. The
   pair sum of the exact rows is added unit by unit in a fixed order
   instead of chunk by chunk. The sums that set the sampling probabilities
   of the exceptional pairs run over blocks of fixed size. No constant of
   the estimator, the pair budget, the number of exact rows or the
   precision of the entries changes.
3. The numbers move by rounding. Through the command, on six-year panels of
   4,800 and 120,000 records with stayers (diagonal queue and direct
   solver) and on a two-year panel of 2,000 records under both deletion
   modes, each with and without a control, the largest relative change was
   3.4e-9 for a standard error and 1.8e-9 for an interval bound;
   `inference(none)` and `inference(model)` are unchanged bit for bit.
   Recording the projections takes 15 to 30 per cent longer (the leverage
   projections alone up to 53 per cent on a small panel); the whole pass
   0.7 to 1.3 per cent.
4. The guarantee rests on every solver column not depending on the other
   columns of its call. In one synthetic benchmark panel on the direct
   solver the point estimate's leverage values depend on the leverage batch
   width (about 1e-14 relative), so there the point estimate, and with it
   every kind of standard error, still depends on the thread count; this
   change does not address that.

## 2026-12-19: the larger of the split-sample and the leave-out variance of the leading score (branch `claude/fevc-split-inference`)

Decided by the lead developer of the branch; like the entries before it, it
becomes the package's behaviour only if the owner merges the branch.

1. In the `q = 1` reference of split-sample standard errors the variance of
   the leading score is the larger of the method's own estimate (the 11
   entry of the estimate, or of the bound where the estimate is not positive
   definite) and the leave-out estimate that recentres the leading square,
   also with controls. Repeat-measurement standard errors already take the
   larger of their fit and the same leave-out estimate. Both estimates rest
   on the few units that carry the direction, the split-sample one on
   products of two residuals of those units, and either can be far too small
   or negative where the other is not. Raising a diagonal entry keeps a
   positive definite matrix positive definite. `e(inference_leading)`
   reports the method's own estimate in `var_b1_fitted` and the value used
   in `var_b1`.
2. Development evidence, on draws already used and not a confirmation: on
   draws 1 to 200 of the two older-worker designs with known truth (build
   `9d46a065`; intervals recomputed offline from the stored pieces of
   `e(inference_leading)`, which reproduce the stored intervals to 1e-10),
   the split-sample estimate of the score's variance fell below half its
   true value in 0.5, 13.5 and 1.0 per cent of the draws on the
   leave-one-out design (worker variance, firm variance, covariance) and in
   19 per cent on the leave-two-out design; the larger of the two estimates
   did so in 0 to 2.3 per cent. Coverage of the reported 95 per cent
   intervals (worker variance, firm variance, covariance) was 0.990, 0.990
   and 1.000 before and after on the leave-one-out design, with mean length
   0.3 to 0.7 per cent longer; on the leave-two-out design 0.940, 0.985 and
   0.950 before and 0.975, 0.995 and 0.980 after, with mean length 7.5 to
   9.2 per cent longer. On the real older leave-two-out sample the
   split-sample estimate was 0.0116 against a leave-out estimate of 0.0266,
   and the split-sample intervals were 0.57 to 0.76 times the
   repeat-measurement ones; with the rule they are 0.86 to 1.01 times.
3. The leave-out estimate alone (KSS's entry of eq. 55) was considered and
   not taken: it fell below half the true value in 6 to 7 per cent of the
   draws.
4. Through the command, on the three panels of the entry above and a
   weakly joined two-year panel of 2,400 records whose worker variance, firm
   variance and covariance get the `q = 1` interval, the reported intervals
   changed only where the `q = 1` interval is reported and the leave-out
   estimate is the larger: 12 of the 16 intervals of the weak panel (both
   deletion modes, with and without a control), 1.26 to 1.82 times as long.
   The normal intervals, `e(b)` and `e(V)` did not change; the `q = 1`
   pieces of one normal interval moved on the two-year panel with a
   control. `inference(none)` and `inference(model)` are unchanged bit for
   bit.


## 2026-12-20: split-sample standard errors are an option; the default stays the repeat-measurement standard errors

The owner decided on December 20, 2026, in his words: "a version that we can
release where the new is an option, but not yet the default". This replaces
the routing of the decision of 2026-12-18 as the default of the branch
`claude/fevc-split-inference`.

1. `inference(auto)`, named or omitted, reports repeat-measurement standard
   errors with one interval per component by the lead-share rule, as in
   0.6.0 and 0.6.1 (decision of 2026-11-13): the stored results `e(b)`,
   `e(V)`, `e(kss)` and `e(inference_intervals)` are those of
   `inference(model)` bit for bit, the display has no line about
   split-sample standard errors, and `e(inference_split_reason)` is empty.
   `e(inference_request)` is `auto`.
2. `inference(split)` is a documented option and stays strict: split-sample
   standard errors where the request carries them (the native plugin that
   carries them, no weights, `targetweight()`, `deletionid()` or
   `project()`, and match deletion, or observation deletion with
   `nuisance(joint)` where every mover match has one observation), and
   otherwise point estimates with a one-line reason; it never reports
   another method's standard errors. `inference(model)` and
   `inference(none)` are unchanged.
3. The routing of December 18 remains in the code, reachable only through
   the test switch `FEVC_DEFAULT_INFERENCE=split_first` (environment or
   global macro), which makes `inference(auto)`, named or omitted, take it.
   The switch is read in one place, `fevc__component_model_route.ado`, so
   that the default can be changed there later; the Stata tests of that
   routing set it and keep it tested. Its numbers under the switch are
   those of the branch at `e194d620` bit for bit.
4. The benchmark campaigns of December 2026 ran `inference(split)`
   explicitly, so their results describe the option as it now is; campaign
   5 also checked the routing of December 18, which is the one behind the
   switch.

No version, plugin, tag or release is attached to this decision.

## 2026-12-20: the leave-out variance of the leading score in the split-sample q = 1 interval (branch `claude/fevc-split-inference`)

Decided by the lead developer of the branch; it replaces item 1 of the entry
"2026-12-19: the larger of the split-sample and the leave-out variance of the
leading score" for split-sample standard errors and becomes the package's
behaviour only if the owner merges the branch. The owner had been asked which
of the two rules to use and had not answered; the commit is separate and can
be dropped (`e4cb403a`).

1. In the `q = 1` reference of split-sample standard errors the variance of
   the leading score is the leave-out estimate that recentres the leading
   square wherever it is positive and gives a positive definite matrix with
   the 12 and 22 entries of the split-sample estimate. This is the 11 entry
   of KSS's own covariance estimate (their Section 6.2; the published
   article has no equation 55, the number under which earlier entries cite
   it). Where it cannot be used, the rule of December 19 applies unchanged:
   the split-sample estimate, or its bound where the estimate is not
   positive definite, with the 11 entry raised to the leave-out estimate
   where that is larger. `var_b1_fitted` keeps its meaning. The
   repeat-measurement method keeps the larger of its fit and the leave-out
   estimate.
2. Evidence, all of it development evidence. Recomputed offline from the
   stored pieces of campaign 5 (build `b1d0ac8f`; main-stage draws 2101 to
   2900 of the two older-worker designs, 800 each; the port reproduces the
   stored `q = 1` intervals to 1e-9 of their length), coverage and mean
   length over 3.92 true standard deviations of the reported 95 per cent
   interval are, for the larger of the two (as run), the split-sample
   estimate alone, and the leave-out estimate: leave-one-out design, worker
   variance 0.989 and 1.34, 0.986 and 1.33, 0.976 and 1.16; firm variance
   0.998 and 1.45, 0.998 and 1.43, 0.996 and 1.42; covariance 0.999 and
   1.59, 0.999 and 1.58, 0.995 and 1.44; leave-two-out design, worker
   variance 0.974 and 1.12, 0.930 and 1.02, 0.969 and 1.03; firm variance
   0.979 and 1.81, 0.974 and 1.67, 0.978 and 1.66; covariance 0.979 and
   1.19, 0.945 and 1.09, 0.973 and 1.09. The entry of December 19 had
   rejected the leave-out estimate alone because it fell below half the
   true value in 6 to 7 per cent of the draws; it had not computed its
   coverage.
3. A development build of `e4cb403a` on the cluster (run folder `run6dev`,
   outputs `c6dev_*`; draws 1 to 200 of both designs and the six Table IV
   samples with three seeds) reproduces the offline numbers on those draws
   (coverage 0.960, 0.990, 0.995 on the leave-one-out and 0.965, 0.985,
   0.970 on the leave-two-out design). Against campaign 5's records of the
   same calls, every entry of `e(kss)`, every estimate, standard error and
   normal bound of `e(inference_intervals)` and every entry of
   `e(split_panel)` is equal bit for bit on all six samples and all 400
   draws. On the younger leave-two-out sample, where the rule of December 19
   had replaced the split-sample matrix by its bound for every component,
   the bound is no longer used, the reported interval of the firm variance
   is 0.80 and that of the covariance 0.47 times as long (the covariance
   now gets the normal interval), and the firm variance's interval is .0211
   to .0235 beside KSS's published `q = 1` interval of .0209 to .0234. On
   the older leave-one-out sample the intervals of the worker variance and
   the covariance are 0.93 and 0.94 times as long; the older leave-two-out
   sample does not change. On the younger leave-one-out sample the
   leave-out estimate is negative, the bound stays, and the reported
   intervals are normal.
4. On common simulated draws KSS's own code and this method agree for the
   firm variance: mean standard error 0.00169 against 0.00169 (leave-two-out,
   200 draws) and 0.00237 against 0.00240 (leave-one-out, 100 draws), and
   with the leave-out rule the reported interval has mean length 1.80 and
   1.61 times 3.92 true standard deviations where KSS's `q = 1` interval
   has 1.76 and 1.63.
5. The draws of item 2 have been used for this choice. The rule is
   confirmed, or not, by campaign 6 on draws that no version has been run
   on; campaign 5's coverage results are those of the rule of December 19.
6. What the rule is not (outside review of December 20, checked against
   the paper): for observations without a second prediction KSS's
   supplement (Section 3) puts the centred square into the 11 entry as
   well, which keeps their whole matrix conservative; this rule keeps the
   unbiased leave-out estimate for every unit, so it is KSS's entry only
   where every unit has two predictions. The matrix used is not ordered
   above the true one in expectation in general (the other two entries
   have an off-diagonal excess where a unit has one prediction, and the
   choice between matrices depends on the data); a first wording of the
   method note that claimed such an ordering was withdrawn. The rule rests
   on KSS's consistency argument where it coincides with theirs and on
   simulation otherwise.
7. Campaign 6 (December 20 and 21, build `38b955f9`; recorded in
   [SPLIT_INFERENCE.md](SPLIT_INFERENCE.md)) ran the rule on 2,000 draws
   that no version had been run on and met every coverage criterion: the
   reported intervals of the worker variance, the firm variance and the
   covariance cover 0.985, 0.990 and 0.998 on the leave-one-out and 0.954,
   0.969 and 0.963 on the leave-two-out design, the latter at a median
   length of 1.00, 1.40 and 1.03 times 3.92 true standard deviations (the
   rule of December 19 on campaign 5's draws: 0.974, 0.979 and 0.979 at
   1.05, 1.56 and 1.11). The worker variance's 0.954 is 0.015 below the
   offline recomputation of item 2. The campaign's verdict is all the same
   "criterion not met", 25 of 26: one of its 17 cells that compare the
   candidate's stored numbers with campaign 5's records digit by digit
   differs, for the repeat-measurement method, in the 13th digit of one
   standard error. The two campaigns ran that sample on processors of
   different generations, and on the older one the candidate's build
   reproduces campaign 5's records in every stored result. The rule itself
   is not involved; the cell was the registered condition for carrying
   campaign 5's results on numerical noise, time and memory, which now
   rest on a compatibility review recorded with the campaign.

## 2026-12-21: version 0.7.0; split-sample standard errors to become the default once the implementation is strong

The owner's statements of December 21, 2026, in his words.

1. On the one identity cell that campaign 6 missed and the review that
   carries campaign 5's results on numerical noise, time and memory to the
   candidate: "The compatibility is fine."
2. "Version 0.7.0 sounds good." The version commit is `a4606a04`.
3. "You can publish binaries." After the outside review of the same day
   recommended against publishing `inference(split)` as it stood: "Ok, stop
   the qualification of the plugins." No plugin is built, qualified or
   adopted for 0.7.0, and nothing is merged, tagged or released.
4. On the default: "Once we are confident that we have a very strong SE
   implementation I'm happy to make it the default." This reopens the
   decision of 2026-12-20, under which split-sample standard errors are an
   option. Until the owner changes it, `inference(auto)` stays the
   repeat-measurement method, bit for bit, and `inference(split)` stays the
   strict option.
5. The defects the review found are to be fixed. Those whose fix changes
   what the command reports (a stayer's standard error under dependence
   across its records, the controls' treatment in the default, `e(V)` under
   split-sample standard errors) wait for the owner's answer; the others
   are fixed on the branch, each with a test
   ([SPLIT_INFERENCE.md](SPLIT_INFERENCE.md), outside review of December 21).

## 2026-12-21: stayers, controls, `e(V)` and the restriction test under split-sample standard errors

The owner's answers of December 21, 2026 to the four questions the outside
review left with him, and what follows from each.

1. **Stayers.** "For stayers, I prefer the bound", with independence across
   a stayer's records as an option the user can choose. The default
   standard error therefore treats a stayer's whole match as one unit whose
   wages, net of a centre that does not depend on them, could be all noise.
   It is valid under any dependence within a match. The option restores the
   present treatment, in which a stayer's records are independent. The
   bound contains the stayer's own worker effect, so it widens the standard
   errors of the worker variance and of the sum by a multiple that is to be
   measured in the dense reference and reported to the owner before the
   default is switched; the firm variance and the covariance barely change.
   The point estimates of the worker variance and of the sum still take
   their bias correction from products within a stayer, as KSS's code does
   by default; no standard error repairs that under serial correlation.
2. **Controls.** The joint fit stays the default and the fixed offset an
   option, as in `fevc` without split-sample standard errors. The standard
   error is to describe the estimate that is reported: the loads of the
   jointly fitted estimate are added to the split pass (finding 3 of the
   review). The default route's numbers stay bit for bit.
3. **`e(V)`.** Not withheld. The diagonal is sound. A split-sample
   covariance between two components does not exist (for a worker with two
   matches only the sum of two error variances is identified, and the
   conservative rules differ by component), so the off-diagonal entries are
   first-order approximations. They are to be chosen so that the matrix is
   positive semidefinite, has the reported variances on its diagonal and
   reproduces the reported variance of the sum under the adding-up identity;
   the help file says what they are. `e(V)` is withheld only where no such
   matrix exists.
4. **Restriction test.** "Implement the restriction test as well": the test
   of many linear restrictions of KSS's Remark 6, `A = R'(R S^-1 R')^-1 R / r`,
   with the split-sample standard error and the upper-tail normal p-value.
5. Otherwise the proposed order stands: the remaining findings of the
   review and a second outside review; the stayer bound and, beside the
   bound for movers without two predictions, a standard error that imputes
   their error variance from the movers that have two ("connected at
   random", section 4.2 of the handbook chapter); a table that traces the
   gaps to KSS's code; a newly registered campaign; then the default, the
   plugins and the memo. Merging, tagging, releasing and the Windows
   collector's export list remain separate owner decisions.

Point 3 was replaced on December 22, 2026 (next entry).

## 2026-12-22: no `e(V)` under split-sample standard errors

After the third outside review the owner decided that `inference(split)` posts
no `e(V)`, and that `combinations()` gives the standard errors of combinations
of the components. This replaces the choice of December 21 to repair the
matrix and keep it (point 3 of the entry above). The grounds:

1. Under the default options the matrix was posted in 0 to 36 per cent of
   the draws.
2. The signs of its off-diagonal entries often disagreed with the truth.
3. On calibrated panels it gave no test that `combinations()` does not give
   at least as well.

The four variances, the intervals and `e(combinations)` do not change by a bit.
`e(inference_joint_status)` is 4 with the reason in
`e(inference_joint_status_codes)`, and the output names `combinations()`. `test`,
`lincom` and `nlcom` stop with Stata's own message. The default method keeps its
`e(V)`, which is an estimate of the covariance of the components, bit for bit
([SPLIT_INFERENCE.md](SPLIT_INFERENCE.md), finding 7 of the third outside review).
