# Return and failure contract

## Point-estimate matrices

The column order of every result matrix is:

1. `worker_variance`
2. `firm_variance`
3. `worker_firm_covariance`
4. `total_variance`

`e(results)` has rows `plugin`, `bias_correction`, `corrected`, and
`mcse`. Its last row equals the selected-mode diagnostic `e(mcse)`. The corrected row is also stored in `e(b)` and `e(kss)`.
The component rows and selected MCSE are available separately as `e(plugin)`, `e(correction)`,
and `e(mcse)`. Point-only and projection-only calls post no `e(V)`.
The standard errors of the components post `e(V)` only when the joint
covariance is admissible and every component has a normal interval, and
split-sample standard errors never do; see
[Successful status](#successful-status).

## Outcome-centering metadata

`e(centering)` records `none`, `mean` or `corrected`; omitted `centering()`
records `mean` for both exact and JLA. `e(mcse_centering)` is
`uncentered`, `fixed observed mean`, or
`fixed observed mean and fixed centering increment`, respectively.
Both macros are posted in exact mode and with MCSE off. They describe the
centering convention, not diagnostic availability. The `corrected` row of
`e(results)` is the final leave-out estimate in every centering mode.

Centering leaves `e(plugin)` unchanged; `e(correction)` includes the selected
adjustment and `e(kss)=e(plugin)-e(correction)`. No separate increment
covariance is returned. Mean's MCSE holds its observed mean fixed. Corrected
JLA returns Mean's MCSE/covariance for the same call and holds the extra
increment fixed, excluding its numerical uncertainty. Record both centering
macros with exported diagnostics. See [CENTERING.md](CENTERING.md).

## All-point-probe numerical diagnostics

`mcse(all)` is the default. The canonical `e(mcse)` is a one-by-four SE
vector in the target order above. `e(mcse_cov_raw)` and `e(mcse_cov)` are
four-by-four raw and usable numerical covariances in the same order, including
the exact `(1,1,2)` total contraction of the three primitive components.
`e(mcse_mode)`, `e(mcse_method)`, `e(mcse_status)` and `e(mcse_available)`
record requested mode, method, typed status and usability. Exporters must save
these fields, `e(centering)`, `e(mcse_centering)`, the four SEs and raw
covariance together. These numerical
diagnostics do not create `e(V)`.

JLA all mode uses method `crossfit_if_v1`. Exact uses method `exact`, status
`exact_zero`, availability one and zero SEs/covariance. JLA statuses `ok_local`
and `ok_local_psd_adjusted` also provide usable MCSEs. Statuses
`unstable_nonpsd`, `nonsmooth_adjustment`, `nonfinite_derivative`,
`replay_failed` and `unavailable_capability` set availability zero and withhold
the SE vector and usable covariance. Material negative eigenvalues preserve
raw covariance; tolerance-level PSD cleanup is scaled to conditional plus
leverage covariance norm and receipted. Diagnostic unavailability retains
accepted points and the explicit developer conditional vector. Allocation,
corruption, invariant failure and cancellation remain command failures.

Compatibility `e(numerical_mcse)` and `e(numerical_mcse_available)` alias
`e(mcse)` and its availability. The all-probe compatibility vector is
`e(numerical_mcse_all)`; primitive three-by-three attachments remain
`e(numerical_mccov_cond)`, `e(numerical_mccov_leverage)`,
`e(numerical_mccov_all_raw)` and `e(numerical_mccov_all)`. Their primitive
order is worker variance, firm variance and worker–firm covariance.
`e(mcse_conditional)` and `e(mcse_conditional_available)` preserve the
conditional calculation for development when mode is all or conditional.
Legacy all-probe method/status returns retain their original meanings.

`e(mc_*)` returns include stage/fold counts, certified/attempted/executed replay
work, generator re-evaluations, allocation bound, PSD adjustment, residual and
sensitivity/maker margins, replay time and failed zero-based probe.
`e(numerical_replay_rhs)` stores certified phase/probe/complete-residual rows.
The status, matrix dimensions, conditional contraction, every count and
residual gate are reconciled before posting. Exact enabled MCSE returns zeros and performs
no probe/replay work. Supported projection/sampling-inference requests retain
this diagnostic for the main point estimates; no MCSE is attached to those
additional results. Their estimates, covariance, intervals, simulations and
scientific gates retain their existing contracts.

`mcse(off)` skips additional derivative/fold/replay work. Its public SE
vector, covariance matrices and last row of `e(results)` are missing, with
method `none`, status `off` and availability zero. Legacy all-probe attachments
and replay returns are absent. The developer `mcse(conditional)` selects
`e(mcse_conditional)` as `e(mcse)`, with method `conditional_target_v1` and
status `conditional` for JLA. Its full covariance is unavailable and remains
missing; no covariance is fabricated from the four SEs. Exact conditional
mode has method `exact`, status `exact_zero` and zero SEs.
`numericalmcse()` is an accepted compatibility alias; using both option names
fails before RNG.

An omitted option with an older plugin preserves the selected point backend
and posts `unavailable_capability`, with no conditional substitution. Explicit
`mcse(all)` fails with `STALE_NUMERICAL_RUNTIME` before preparation/RNG.
Automatic backend fallback retains its existing structural pre-RNG rules;
MCSE does not choose a different estimator route. See the
[original derivation](ALL_PROBE_MCSE.md) and
[current default/interface decision](MCSE_DEFAULT_INTERFACE_2026-09-30.md).

Active centering requires native centering API 1 independently of numerical
API 2. A plugin lacking it fails strict native preflight with
`RUST_BACKEND_UNAVAILABLE`; automatic routing may use Mata before
preparation/RNG under the ordinary consent rules. This capability failure
is distinct from `STALE_NUMERICAL_RUNTIME` for explicit all-probe MCSE.
Mean projection additionally requires native projection-centering API 1
(`r(projection_centering_api)`); None projection does not require it. The same
preflight/fallback rules apply when that capability is absent. Native Mean
standard errors of the components additionally require
`r(component_centering_api) == 1`; they are never combined with `project()`
in one call. Missing metadata is zero, and probe cache state is cleared.
None requests retain their existing capability requirements.

For the standard errors of the components, `e(inference_centering)` records
`uncentered` for None, `mean-centred estimate; pseudo-noise centred
identically` for Mean, and `standard error of the mean-centred estimate;
corrected-centering increment treated as fixed` for Corrected;
`e(inference_mean_omitted)` is `0` in every mode, because the pseudo-noise
is centred as the outcome is and no fixed-mean approximation is made. These
returns are absent for point-only or projection-only requests and cleared on
failure. They are separate from numerical MCSE. The models removed in 0.6.0
recorded `fixed observed mean` and `1` under Mean.

## Inference matrices

The standard errors of the components (the default since 0.6.0; off with
`inference(none)`) come from two methods: the default, `inference(auto)`,
reports repeat-measurement standard errors, as `inference(model)` does, and
the option `inference(split)` split-sample standard errors where the
request carries them ([`INFERENCE.md`](INFERENCE.md) has the conditions). Both post `e(component_inference)`
(estimate, high-rank standard error and normal endpoints for each target)
and, when the joint covariance is admissible and every component has a
normal interval, `e(V_primitive)` for worker variance, firm variance, and
worker--firm covariance and `e(V)`, which adds the total target through the
exact linear identity `total=worker+firm+2*covariance` (with
repeat-measurement standard errors; with split-sample ones there is no
matrix, see below). Their own returns,
`e(inference_intervals)`, `e(inference_leading)`, `e(inference_repeat)` and
the scalars that go with them, are listed under
[Successful status](#successful-status). The native route also posts the
attachment's shared returns, defined in the subsection below:
`e(q0_status)`; `e(inference_joint_status)`, `e(inference_joint_available)`
and `e(inference_joint_posted)` (joint status 3 when a component is
reported with the `q = 1` interval); `e(inference_computed_targets)`;
`e(component_spectrum)`, `e(component_trace_mcse)`, `e(variance_floor)` and
`e(variance_floor_share)`; `e(inference_solver_columns)`;
`e(component_inference_receipt)` and `e(component_augmentation_receipt)`;
and the unit receipt `e(component_unit_receipt)` with
`e(inference_independent_units)` and, under match deletion,
`e(inference_mover_units)`, `e(inference_stayer_units)`,
`e(inference_effective_matches)`, `e(inference_largest_mass_share)`,
`e(inference_largest_leverage)` and `e(inference_smallest_maker)`. For these
standard errors `e(inference_nuisance_omitted)` is zero when the model has
controls, whose estimation enters to first order, and one without controls.

`inference(split)` posts the same matrices with the split-sample standard
errors in `e(component_inference)` and in the column `highrank_se` of
`e(inference_intervals)`, which keeps its name (as does `inference(auto)`
under the test switch `split_first` when it reports them). Under
`deletion(observation)` every observation is a unit;
`e(inference_mover_units)` is then the movers' observations (column
`mover_units` of `e(split_panel_design)`) and `e(inference_stayer_units)`
the other units, the stayers' observations, while the column `stayers`
counts stayers; the four match diagnostics are not posted. It never posts
`e(V)` or `e(V_primitive)`. The variance of each of the four targets,
the total included, is estimated on its own, each is a bound of its own, and
no covariance of two targets is estimated. `e(inference_joint_status)` is 4,
`e(inference_joint_status_codes)` says why, and `e(inference_joint_available)` and
`e(inference_joint_posted)` are 0. `test`, `lincom` and `nlcom` then stop with
return code 321; `e(combinations)`, described below, holds the standard errors of
combinations of the targets. The report of the method is
in `e(split_panel)`, one row per target with the columns `variance` (the
estimate before any replacement, the first term less the pair sum),
`first_split`, `first_single` and `first_contrast` (the three parts of the
first term), `pair`, `fallback` (the bound on every unit), `replaced` (0 the
estimate; 1 not positive, replaced by its first term; 2 replaced by the
bound; under `stayernoise(bound)` the rule looks at each of the three less
`stayers`, the movers' part, so a replaced variance is never below
`stayers`, and `variance` can be positive where `replaced` is not zero),
`numerical_error` (the numerical standard error of the reported variance
from the random projections, the pseudo-noise draws and the sampled pairs;
above a tenth of the reported variance, which is 5 per cent of the standard
error, a line under the table names the component), `stayers` (the
sum of the stayers' squares under `stayernoise(bound)`, a fourth part of the
first term and part of the bound; zero under `stayernoise(independent)`),
`share_variance`, `share_replaced` and `share_score`, the variance, its
replacement code and the variance of the leading score with independent
records of the stayers and the rule of `twomatch(symmetric)`, and
`pair_error` (the part of the numerical error that comes from the pair sum:
its draws, the sampled pairs of units and their projected kernel entries;
`numerical_error` holds it unless the variance was replaced), and
`choice_spread` (the standard deviation of the variance estimate, before
any replacement, over the choices of the prediction sets; zero for one
choice; not part of `numerical_error`). With several choices
(`predictionsets()`) every variance, term and bound in this matrix is the mean
over the choices, `replaced` and `share_replaced` are decided once, on these
means, and `numerical_error` is that of the mean. The lead share
and the test for a replaced estimate use these three under any
`stayernoise()` and `twomatch()`; under `independent` with `symmetric` they are
the reported ones. `e(stayernoise)` is `bound` or `independent` and
`e(twomatch)` is `bound` or `symmetric`; neither is
posted without split-sample standard errors. With `combinations()`,
`e(combinations)` has one row for every combination of the components that was
named, in that order (`combination_1` and so on), then `correlation`, then
`share_worker`, `share_firm` and `share_covariance`, as far as they were
asked for, with the columns `w_worker`, `w_firm` and
`w_covariance` (its weights on the worker variance, the firm variance and
the covariance; for the correlation and the shares the derivatives at the
reported estimates), `estimate` (the combination, the correlation or the
share of the reported estimates),
`se`, `lb` and `ub` (the split-sample standard error of the combination
itself and its normal interval at `level()`; missing only where the variance
estimate is zero), `replaced` (0, 1 or 2, as in `e(split_panel)`) and
`numerical_error` (the numerical standard error of the variance, `se`
squared). The row of the correlation is missing where the estimate of the
worker variance or of the firm variance is not positive, and those of the
shares where that of the sum is not. The matrix is posted under no other request.
With `sensitivity`, three matrices hold diagnostics that rest on an assumption about the
matches without two disjoint predictions. They are not bounds, and no other result reads
them. `e(sensitivity)` has the rows `se_worker`, `se_firm`, `se_covariance`,
`se_sum`, `length_worker`, `length_sum`, `record_worker` and `record_sum`, and the columns
`reported`, `diagnostic`, `difference` (in per cent of the reported number), `range_low`,
`range_high`, `status` and `replaced` (1 where the first term stands for a variance that is
not positive). A number that cannot be formed is missing, never filled from elsewhere, and
`status` says why: 0 given; 1 fewer than 30 donors; 2 an average variance of the donors
that the row needs is not positive; 3 neither the variance nor its first term is
positive; 4 no stayer has donors of its own length, so there is a range but no estimate; 5 no
stayers; 6 the controls' part of the stayers' kernel is not at hand (it is in every
request that the command makes). `e(sensitivity_donors)` has one row for each
number of records of a match (`records_1` and so on; `over_40` for all longer ones)
with the columns `records`, `donors`, `stayers`, `source` (the length whose average the
stayers take, 0 for the variance of one record from all donors) and `variance`.
`e(sensitivity_totals)` has one row with the columns `donors`,
`unit_variance`, `record_variance`, `singles`, `stayers` and `extrapolated`. Also in
`e(split_panel_design)`, one row with the columns `direct`, `shared`,
`sampled_direct`, `sampled_shared`, `listed_pairs`, `mover_units`,
`two_match_workers`, `one_prediction`, `stayers`, `plan_seconds`,
`leverage_seconds`, `target_seconds`, `solve_seconds`, `evaluate_seconds`,
`exact_solves`, `exact_units` (the units whose rows of the kernel were
solved for), `deferred_solves`, `deferred_residual`, `accurate_residual`,
`flagged_solves`, `control_share`, `replicate_solves` (the solves for the
numerical error of the first term, three for each of eight groups of
projections left out), `exact_geometry` (1 when the leave-out ratios and
kernel entries behind the standard errors are exact: at most 2,000
coefficients, or `exact_limit()` where it is given, and at most 10,000
deletion units; otherwise 0), `score_solves` (the solves for the loads of
the remainders of the four leading directions with controls under
`nuisance(joint)`: 4, otherwise 0), `prediction_sets` (the number of choices of
the prediction sets, also in `e(prediction_sets)`) and `prediction_seed` (the seed of
those after the first, also in `e(prediction_seed)`). The pairs in the first five
columns are totals over the choices; the units, the workers, the units with one prediction
and the solves are the same for every choice. With exact ratios `numerical_error` is zero unless
the pairs of units were sampled, and `exact_solves`, `exact_units`,
`flagged_solves`, `replicate_solves` and `score_solves` are zero. `flagged_solves` counts the solves for
the bounds of units on whose products the fitted controls have a large
leverage: 3 under `nuisance(joint)` with centring where a unit is flagged,
otherwise 0. `control_share` is, over all directions of the controls, the
largest share of a direction's variation net of the worker and firm effects
that one mover's match or all records of one stayer hold (0 without
controls); it does not depend on the basis of the controls. Above 0.10 a line
under the table says that the standard errors can be too small; no number
depends on it. The pass accepts each of its solves by the complete residual of the model
operator at the general gate. `deferred_solves` counts the columns that the
direct solver's own residual check would have refused while that residual
met the gate; `deferred_residual` is the largest direct residual among them
and `accurate_residual` the largest model-operator residual among them, at
most the gate. All three are zero without the direct solver. The full-CMG
receipt's maximum, `e(cmg_max_complete_residual)`, covers the columns that
the direct solver certified itself. `e(variance_floor)`, `e(variance_floor_share)`,
`e(inference_repeat)`, `e(inference_repeat_sets)` and
`e(inference_pair_term)` belong to the variance model and are not posted.
`e(inference_effective_rank)`, `e(inference_min_effective_rank)`,
`e(inference_max_influence_share)` and `e(inference_low_rank_warning)` are
not posted either, and `e(component_inference_receipt)` keeps its 38 shared
columns without the columns 39 to 78 of the repeat-measurement route.

Fixed-effect projections post `e(projection_b)`, `e(projection_V)`,
`e(projection_V_naive)`, and `e(projection_results)`. They do not populate the
component `e(V)`; with `project()` the default reports point estimates for the
components, and explicit component inference in the same call is refused.
`e(inference_diagnostics)` records simulations, seed, bins, confidence level,
component and projection PSD cleanups, component and projection variance-proxy
ranges, mover/stayer row counts, and the count of tiny fitted variances set to zero. See
[`INFERENCE.md`](INFERENCE.md) for definitions and limitations.

Projection metadata records the effective deletion mode, mover/stayer
partition, exact or sparse-JLA route, and the fixed-effect normalization. The
reported slopes are invariant to equivalent worker/firm location shifts. The
automatic constant is explicitly normalization-dependent under the last-
retained-firm-zero convention.

`e(decomposition)` is the applied additive view. Its rows are
`worker_variance`, `firm_variance`, `sorting_2covariance`, and
`total_worker_firm`; its columns are `plugin`, `bias_correction`, `corrected`,
`plugin_share_outcome`, `corrected_share_outcome`,
`plugin_share_worker_firm`, and `corrected_share_worker_firm`. Unlike the raw
covariance in the established matrices, the sorting row is twice the
worker--firm covariance, so the first three rows add to the fourth. Shares are
stored as proportions and are missing when their denominator is nonpositive.
Negative component contributions remain valid when the denominator is
positive.

### Returns of the models removed in 0.6.0

The rest of this section describes the returns of the exact and structured
models removed from the command in 0.6.0 (see
[INFERENCE.md](INFERENCE.md#removed-in-060)). The shared returns named at
the start of this section keep the meanings given here on the native route
of the repeat-measurement standard errors, except the nuisance flag. The
others,
including `e(q1_inference)`, `e(q1_status)`, `e(q1_computed_targets)`,
`e(component_q1_diagnostics)`, `e(structured_variance_summary)`,
`e(structured_variance_folds)`, `e(structured_variance_cv)`,
`e(residual_moment_diagnostics)`, `e(inference_gram_probes)`,
`e(inference_gram_method)`, `e(variance_gram_rcond)` and
`e(component_raw_covariance)`, are no longer reachable from the command.

When the joint matrix is admissible, component inference posts `e(V_primitive)` for
worker variance, firm variance, and worker--firm covariance. `e(V)` adds the
total target through the exact linear identity
`total=worker+firm+2*covariance`. `e(component_inference)` stores estimate,
standard error, and ordinary Wald endpoints. `inference(q1)` also posts
`e(q1_inference)` with the high-rank and Anderson--Rubin-style endpoints,
dominant eigenvalue and spectral share, observation-mode concentration,
rank-one covariance terms, F statistic, curvature, and critical value.

`e(q1_status)` and `e(q1_computed_targets)` describe target availability.
Status codes are 0 computed, 1 nonpositive variance, 2 singular covariance,
3 interval failure, 4 unidentified Mata mode, 5 invalid target-specific Mata
variance fit, and 6 uncertified Rust mode. Unavailable AM endpoints are
missing, never replaced by q0 intervals. Shared failures remain atomic.
See [the repair erratum](https://github.com/johannes-schmieder/fevc/blob/ffca8b5cfc0ff8c495923c00d93ca292528e57d9/fevc/docs/INFERENCE_REPAIR_ERRATUM_2026-09-04.md).

The supported explicit Rust structured modes additionally post
`e(component_spectrum)`, `e(component_trace_mcse)`,
`e(structured_variance_summary)`, `e(structured_variance_folds)`,
`e(structured_variance_cv)`, `e(component_inference_receipt)`, and
`e(component_augmentation_receipt)`. The `q=1` route also posts the raw
`e(component_q1_diagnostics)`. These report both primary and leverage-only
fits, support/extrapolation and positivity-floor behavior, ridge selection,
spectral concentration, solver receipts, Counter-V1 use, and numerical MCSE.

For the current unified V4-augmentation/V5-result development candidate,
the cross-fit matrices just listed are legacy diagnostics and are not posted.
Both observation and match deletion instead post
`e(residual_moment_diagnostics)`, `e(inference_gram_probes)`, `e(inference_gram_method)`,
`e(variance_gram_rcond)` and `e(variance_floor_share)`; cross-fit/ridge fields
are inapplicable, not zero-valued evidence. `e(inference_variance_fit)` names
the actual fitter. `e(q0_status)` codes are 0 computed, 1 nonpositive variance,
4 no positive linear influence, and 6 uncertified spectrum.
`e(inference_joint_status)` codes are 0 admissible, 1 nonpositive diagonal,
2 materially indefinite, 3 a component with the `q = 1` interval, and 4
split-sample standard errors, which have no covariance matrix; `e(inference_joint_available)` is its zero-code
indicator and `e(inference_joint_posted)` records whether `e(V)` was posted.
`e(inference_computed_targets)` counts available intervals under the requested
reference. Joint rejection withholds both covariance matrices but leaves
individually computable intervals available. Missing q0 intervals are not
replaced by q1, or conversely. These are numerical availability diagnostics,
not a new coverage claim. See the
[candidate contract](INDIVIDUAL_INFERENCE_INTERFACE.md).
`e(inference_solver_columns)` reports the actual number of component-attachment
inverse-action columns; the peak and complete-residual receipts cover all of
them. They do not certify the structured conditional-variance assumption.
`e(inference_support_status)`, `e(inference_capability)`,
`e(inference_population)`, `e(inference_reference_requested)`,
`e(inference_reference_selected)`, `e(inference_q_condition)`,
`e(inference_execution_scope)`, `e(inference_variance_warning)`, and
`e(inference_reference_guarantee)` record the selected supported tuple and its
interpretation limits. Paired requested/selected inference fields reconcile
deletion, population, variance model, reference, backend, solver, and result
family. The population is that of the standard errors: under match deletion
`movers and stayers` where stayers are in the estimate and `movers` otherwise,
under observation deletion the value of `stayers()`, `both` or `movers`. The
Mata backend does not post it. `e(result_family)` remains `generic` because the
component result is a versioned augmentation of that prepared JLA family.
For structured `q=1`, `e(component_q1_diagnostics)` also reports the raw
leave-out leading-mode variance product and the remainder-identity error.
`e(component_inference_receipt)` records the requested per-target critical
count, actual total `critical_draws`, actual `solver_columns`, and maximum
remainder-identity error. This diagnostic remains the raw absolute difference
between direct and raw-recentered remainders. The native hard gate separately
subtracts the independently computed signed normal-equation residual
contribution of both accepted solves and tests the unexplained discrepancy at
the unchanged arithmetic threshold. No displayed error is replaced by zero,
and both original solver gates remain mandatory. The raw product recenters
the leading square; the positive structured variance fit is used only for
covariance and studentization. A material unexplained identity error, fewer
than 100,000 public q=1 critical draws per computed target, or malformed V4
dimensions withholds the result. See the
[numerical certificate](NUMERICAL_ARCHITECTURE.md#native-q1-remainder-certificate).

The explicit fixed-offset match `q=0`/`q=1` attachment retains the statistical
result V4 and adds `e(component_unit_receipt)` from a separate native V1 ABI.
Its columns are `schema deletion independent_units nuisance_omitted
effective_matches largest_mass_share largest_leverage smallest_maker`;
deletion codes are 1 match and 2 observation. The independent count must
reconcile with prepared deletion units before posting. Its
Rust result identifies `Match` as the inferential unit, reports the independent
match count, effective match count, largest match-mass share, largest match
leverage, smallest finite-JLA scalar maker denominator, target-specific maximum
match influence shares, spectral diagnostics, structured-model support and
floor summaries, solver/MCSE/PSD receipts, and
`nuisance_uncertainty_conditioned_away=true`. That final flag means the
full-sample estimated control offset is held fixed: the reported
uncertainty is suggestive approximate uncertainty and omits uncertainty from
estimating the nuisance-control coefficients. The public scalars are
`e(inference_independent_units)`, `e(inference_nuisance_omitted)`,
`e(inference_effective_matches)`, `e(inference_largest_mass_share)`,
`e(inference_largest_leverage)`, and `e(inference_smallest_maker)`.
Effective count is `(sum F_g)^2 / sum F_g^2`, a regression-mass concentration
diagnostic, not an estimated degrees-of-freedom adjustment. Observation
requests receive the unit receipt with match-specific entries zero and do not
post match-specific scalars. The requested/selected nuisance metadata and
`e(inference_offset_warning)` make the fixed-offset approximation explicit.
Pooled match inference uses the additive native unit receipt V2 (schema 2),
with the V1 fields followed by mover-unit and physical-stayer-observation counts.
`e(inference_mover_units)` and `e(inference_stayer_units)` sum to
`e(inference_independent_units)`. Frequency copies count separately for stayers.
The mass concentration and maker diagnostics above refer to the mover units.
The native capability `r(component_mixed_api)==1` is required before preparation
for default/explicit `stayers(both)`; an older plugin returns
`MIXED_COMPONENT_NATIVE_REQUIRED`. The old V1 ABI layout remains unchanged and
rejects mixed results. Mixed ordering is `FEVC-MIXED-DESIGN-ORDER-V1` (code 4).

Explicit exact Mata structured match inference posts the same unit-count scalars,
`e(residual_moment_diagnostics)`, `e(component_spectrum)`, individual target status,
and `e(component_raw_covariance)`. Its fit is `exact_residual_moments`, Gram method
is `exact_coefficient_contraction`, and Gram probe count is zero. A valid highrank
joint covariance is posted as `e(V)`; otherwise individual available intervals
remain. Structured q1 never posts a substitute joint Gaussian `e(V)`. Both
backends record omitted nuisance estimation uncertainty. These fields report
computation and model assumptions, not general coverage qualification; see
[the pooled contract](POOLED_COMPONENT_INFERENCE.md).

For match `q=1`, the same Rust result additionally retains the raw
leave-match leading recenter, leading and remainder covariance, direct
remainder-identity error, curvature, critical value, interval endpoints,
remainder spectral share, maximum leading-mode match weight, and maximum
remainder-influence share for each target. Singular or materially indefinite
joint covariance or an unidentified/nonconverged mode withholds that target's
q1 interval. A material unexplained remainder identity error under the
certificate above, nonestimable deletion,
malformed shared state, resource rejection, or interruption withholds the
atomic result. These diagnostics do not assert that
a computed target has a one-mode, diffuse-remainder asymptotic regime.

## Main metadata

The command records the requested, complete, initial-component, mover-input,
retained stored-row, and physical-copy counts. It also records worker and firm
levels, parameters, deletion units, target mass, maximum leverage, weighted
RSS, dense-information reciprocal conditioning when available, the
matrix-free Schur-diagonal ratio, the exact low-dimensional control-Schur
reciprocal conditioning, inverse/solver residuals, solver iterations, probes,
batch, seed, and tolerances. Timing scalars separately report graph selection,
fit, matrix-free setup, Schur actions, preconditioner
applications, PCG, leverage probes, target probes, the combined correction,
and the solver backend. `e(preconditioner_seconds)` remains a compatibility
alias for `e(setup_seconds)`. Under API 18, setup and fit are disjoint; exact
mode reports zero for iterative fields.
Profiling borrows only unused caller timers and releases them on every exit.
If timers are unavailable, estimation continues: affected timing fields and
totals are missing, while unexecuted phases retain their structural zeros and
independently measured native timings remain available. Timer availability
never changes solver selection or numerical acceptance.
JLA additionally records RHS-equivalent action counts, physical matrix-batch
counts, and `e(solver_rhs_diagnostics)` with stage, batch start, RHS index,
iterations, freshly recomputed complete relative residual, and convergence.
It also posts `e(route_diagnostics)`, `e(preconditioner_requested)`,
`e(preconditioner_selected)`, `e(routing_reason)`, `e(fallback_status)`, and
`e(fallback_message)`. `e(route_api)` identifies structural routing.
`e(memory_budget_supplied)` records whether `memory_gib()` was supplied;
`e(memory_gib)` is its value in GiB or missing when omitted. The policy macro
`e(memory_check)` is `warn` by default, `error`, or `off`; a policy alone
creates no budget. `e(memory_forecast_bytes)` is the expected peak within
`e(memory_forecast_scope)`. `e(memory_admission_forecast_bytes)` adds
conditional refinement reserve and is the value compared with an explicit
budget. `e(memory_conditional_reserve_bytes)` is their difference, and
`e(memory_forecast_model)` is currently 1. These returns follow successful
completion; they are not a separate pre-execution forecast API. Native direct
allocation payload is distinct from total process RSS. Mata JLA includes
modeled Stata working data. See [MEMORY.md](MEMORY.md).

`e(batch_requested)` preserves `auto` or the caller's integer, and `e(batch)`
is the selected numeric batch. `e(batch_routing_reason)`,
`e(batch_column_forecast_bytes)`, `e(batch_scratch_forecast_bytes)`, and
`e(batch_memory_budget_bytes)` identify the deterministic choice. The last is
a route-specific planning allowance, not necessarily the whole budget; it is
missing without a budget. Omission disables memory-based batch, concurrency
and route adjustments. Explicit batches are preserved under every policy.
Exact mode labels routing not applicable.
CMG routes expose the fine hybrid vertex/edge counts, hierarchy level count,
and bounded terminal vertex count in `e(route_hybrid_vertices)`,
`e(route_hybrid_edges)`, `e(route_hierarchy_levels)`, and
`e(route_terminal_vertices)`.
Forced CMG never reports a diagonal fallback. Automatic fallback retains the
typed structural CMG boundary that caused diagonal selection. Historical
pilot matrices, pilot iteration scalars, and projected-work ratios are not
part of the active return contract.

`e(full_parameters)` is the dimension of the preliminary full design.
`e(correction_parameters)` is the dimension of the design used for the
leave-out correction. Under `nuisance(fixedoffset)`, the latter therefore
counts the pure two-way working design after the preliminary full joint fit;
under joint mode the two values agree. `e(parameters)` remains a compatibility
alias for `e(correction_parameters)`.

The retained-sample descriptive moments are
`e(target_outcome_variance)`, `e(regression_outcome_variance)`,
`e(residual_variance)`, `e(full_model_explained_variance)`, and
`e(full_model_explained_share)`. The first uses the KSS target mass. The second
uses literal frequency mass; the residual variance is
`e(weighted_rss)/e(N_physical)`, and their difference is the descriptive
full-model explained variance. This full-model quantity includes controls and
is not a KSS correction of control components. When `targetweight()` differs
from frequency weights, the target and regression moments describe different
populations and are not presented as one additive decomposition.

`e(information_rcond)` is populated only by the dense exact backend.
`e(preconditioner_ratio)` is the minimum-to-maximum Schur-diagonal ratio used
by JLA and is not mislabeled as an information-matrix condition number.
`e(control_schur_rcond)` reports the exact residualized-control Schur
reciprocal condition number prepared by the matrix-free JLA backend. Dense
exact joint mode reports the reciprocal conditioning of its complete
identified information matrix in `e(information_rcond)`. Dense exact fixed
offset reports the minimum reciprocal conditioning of the preliminary full
joint fit and the pure-FE working fit, because both factorizations authorize
the returned conditional calculation.
`e(deletion_rank_gap)` is the probe-independent lower bound from the
within-cell full-fit and deletion-rank certificate. It is populated for every
accepted JLA calculation with controls, including fixed offset. A positive
value certifies that the control block retains rank in the full fit and after
every declared deletion at the registered numerical margin, conditional on
the graph certificate for the FE block. The reported bound already subtracts
the measured whitening residual and a rounding allowance and is no larger
than either the trace lower bound or the smallest directly factored
deleted-scatter eigenvalue.

Graph fields report the initial deletion-unit edge count, retained edge count,
articulation workers removed, largest number of components encountered,
insufficient workers removed, bridge units and rows removed, bridge passes,
total fixed-point passes, and the final bridge count. A successful match
calculation requires `e(graph_final_bridge_units)==0`. String metadata names the model, correction,
algorithm, deletion unit, nuisance convention, sample-selection convention,
target population, weight conventions, numerical error label, and the
requested inference method or its absence.

## Successful status

`e(status)` is `KSS_POINT_ESTIMATES_ONLY` for point-only general and exact engines
and `KSS_SCALE_EXPERIMENTAL_POINT_ESTIMATES` for the compressed engine. Both
mean that the requested finite point calculation passed its registered
scientific, numerical, memory-policy/reconciliation, and restoration gates. The latter name
is an engine-development label, not a scale qualification. Neither status
means that the application's independence assumptions were verified.

A projection request uses `KSS_PROJECTION_INFERENCE`. Like the statuses
below, it means that the finite inference calculation passed the registered
numerical and capability gates; none verifies the sampling assumptions in an
application. The statuses `KSS_HIGHRANK_INFERENCE`, `KSS_Q1_INFERENCE`,
`KSS_Q1_PARTIAL`, their combined projection variants,
`FEVC_STRUCTURED_Q0_INFERENCE`, `FEVC_STRUCTURED_Q1_INFERENCE` and their
`_PARTIAL` forms belonged to the models removed in 0.6.0 and are no longer
reachable from the command.
The repeat-measurement standard errors of the components
(`inference(auto)`, the default; `inference(model)`; `inference(highrank)`
or `inference(q1)`; `inferencemodel(repeat_measurement)` names their
variance model)
post
`FEVC_REPEAT_MEASUREMENT_SE`, or `FEVC_REPEAT_MEASUREMENT_SE_PARTIAL` when a
component variance is withheld (`FEVC_STRUCTURED_INFERENCE_UNAVAILABLE`, a
name kept from the structured models, when none is available), with
`e(inference_variance_fit)` equal to `repeat_measurement`, the returns of the
shared pass (`e(inference_draws)`, `e(inference_simulations)`,
`e(inference_effective_rank)`, `e(inference_min_effective_rank)`,
`e(inference_max_influence_share)`, `e(inference_low_rank_warning)` and the
assumption text in `e(inference_variance_warning)`),
`e(inference_nuisance_omitted)` equal to zero when the model has controls
(their estimation enters the standard errors to first order) and to one
when it has none, and the shape of the variances
in `e(inference_repeat)` (one row: scale terms, profile terms, scale floor,
units at the scale floor, repeat-measurement sets, their units, their units
at the variance floor, the worker-variance entry of the pair term, six
profile coefficients), with `e(inference_repeat_sets)` and
`e(inference_pair_term)` as scalars. A set is a worker-firm cell with two or
more deletion units: an eligible stayer under match deletion, and under
observation deletion also every match of a mover with two or more
observations.
In every mode (`inference(auto)`, the default, `inference(model)`,
`inference(highrank)` and
`inference(q1)`; before 0.6.1 not under `inference(highrank)`) the model
also posts
`e(inference_intervals)` (one row per target: estimate, high-rank standard
error, normal bounds, `q = 1` bounds, regime (0 normal, 1 `q = 1`, missing
when neither exists), the reported bounds, the share of the estimated
variance carried by the leading direction, curvature, critical value,
eigenvalue share, largest squared weight of a deletion unit (with
split-sample standard errors the sum of the squared weights over the records of an
independent unit: a mover's match, and a whole stayer or, under
`stayernoise(independent)`, one of its records), convergence of the search, and the
status of the decomposition) and `e(inference_leading)` (one row per target
with the 28 values of the leading direction and its decomposition;
`var_b1_fitted` is the method's own estimate of the variance of the leading
score, `var_b1_leaveout` the leave-out estimate and `var_b1` the value used:
the larger of the two with repeat-measurement standard errors, and with
split-sample standard errors the leave-out estimate where it is usable,
otherwise the larger of the two). The status is 0 (computed), 1 (a variance is
not positive), 2 (a singular covariance), 3 (no interval), 7 (no direction)
and, with split-sample standard errors, 6 in `e(inference_intervals)` (the
search stopped at its cap) and 8 in both (a second search from another start
found a direction with a larger eigenvalue, or did not settle; on small panels
with exact leave-out ratios, an exact check could not rule out a larger one): the component
then keeps the normal interval. `steps` counts the solves of both searches.
With split-sample standard errors and controls the directions are those of the
estimate with the controls' fit, and the share of the variance of the sum in
`e(inference_intervals)` is that of its direction along a control; above
`e(inference_share_threshold)` a line under the table warns, and the interval
stays normal. They come with
`e(inference_q1_components)`, `e(inference_leading_steps)`,
`e(inference_leading_unresolved)`, `e(inference_share_threshold)`,
`e(inference_leading_request)` (`auto`, `highrank` or `q1`) and
`e(inference_regime_rule)`. The status is
`FEVC_REPEAT_MEASUREMENT_Q1` when a component is reported with the `q = 1`
interval; `e(V)` is then not posted, `e(inference_joint_posted)` is zero and
the native joint status is 3. `e(inference)` remains `highrank`, the pass
that was run, and `e(component_inference)` keeps the normal table.
Under `inference(highrank)` the regime is 0 for every target with a positive
variance estimate (missing otherwise), the reported bounds are the normal
ones, `e(inference_q1_components)` is 0 and the status is never
`FEVC_REPEAT_MEASUREMENT_Q1`; `e(V)`, `e(V_primitive)`,
`e(inference_joint_posted)` and the native joint status are those of 0.6.0,
and `e(component_inference)` and `e(V)` equal those of the same request in
0.6.0. `e(inference_intervals)`, `e(inference_leading)`,
`e(inference_leading_steps)` and `e(inference_solver_columns)` equal those
of `inference(model)` on the same data, except the regime and the reported
bounds; `e(inference_regime_rule)` and `e(inference_reference)` say that
the normal interval was requested for every component. The search does not
stop `inference(highrank)`: if the run that carries it stops, the command
runs once more without the search (the 0.6.0 pass), so the standard errors,
`e(V)` and the status are those of 0.6.0; every row of
`e(inference_leading)` and `e(inference_intervals)` then has status 7 (no
direction), convergence 0 and missing shares, `e(inference_leading_steps)`
is 0, `e(inference_leading_unresolved)` is 4 and
`e(inference_leading_failure)` holds the status of the stopped run (empty
otherwise). As in 0.6.0 a strict `inference(highrank)` stops only when a
normal interval is unavailable: on the Mata routes with
`INFERENCE_VARIANCE_INVALID` when a component variance estimate is not
positive; natively that component is withheld under the partial status. Under
`inference(auto)`, `inference(split)` and `inference(model)`,
`e(inference_auto)` is 1, `e(inference_request)` holds `auto`, `split` or
`model`, and
`e(inference_auto_reason)` is empty when the standard errors were computed
and otherwise states why the request returned
point estimates only; that outcome is not a failure and keeps the
point-estimate status. If the run that carried them stops, the command runs
once more without them and the reason names the status of the stopped run.
Two refusals of a run with status `RESOURCE_LIMIT` have reasons of their own:
"the calculation that carried them needs more memory than memory_gib()
allows", and under `inference(split)` "the calculation that carried them needs
more planning work than allowed (long detours)", where the predictions of the
split-sample pass exceed a limit that depends on the network alone
([`SPLIT_INFERENCE.md`](SPLIT_INFERENCE.md), "A limit on the planning work").
`e(inference_split_reason)` is posted only under the test switch
`FEVC_DEFAULT_INFERENCE=split_first` ([`INFERENCE.md`](INFERENCE.md)), and
is empty without it. Under the switch it holds, in one line, why
`inference(auto)` did not use split-sample standard errors: an option that
they do not support
(`split-sample standard errors do not support weights`, and likewise
`need the native backend`,
`with algorithm(exact) need preconditioner(auto) and batch(auto)` (or `algorithm(auto)`),
`under deletion(observation) need nuisance(joint)`,
`do not support targetweight()`, `deletionid()`, `project()`, `rng(stata)`
or `engine(compressed)`), `split-sample standard errors under
deletion(observation) need every mover match to have one observation`
(checked on the sample before pruning, or found by the plugin on the
retained sample), `inferencemodel(repeat_measurement) was
specified`, an `inferencedraws()` that is odd or below 4, a missing or
older native plugin, or
`the run with split-sample standard errors stopped (STATUS)` after an
attempt with them that stopped and was repeated with the
repeat-measurement method. It is empty when `inference(auto)` reported
split-sample standard errors and after every other request. The method of
the fit is in `e(inference_model)` and `e(inference_variance_fit)`,
`split_sample` or `repeat_measurement`.
`e(inference_offset_pass_solves)` counts the additional target-pass solves
under joint nuisance with controls on the native backend. The native route
widens `e(component_inference_receipt)` to 78 columns: 39 to 64 carry the
diagnostic of the shared pass (draws, controls, model terms, offset-pass
solves, the covariance as computed and the effective ranks) and 65 to 78
the shape of the variances in `e(inference_repeat)`; a diagnostic that does
not reconcile with the shared receipt withholds the standard errors with
the internal-invariant status. `inferencemodel(leaveout_residual)`, removed
before release, posted `FEVC_LEAVEOUT_RESIDUAL_SE` or
`FEVC_LEAVEOUT_RESIDUAL_SE_PARTIAL`, `e(inference_variance_fit)` equal to
`leaveout_residual`, a 64-column receipt and `e(V_modelbased)`,
`e(se_modelbased)`, `e(inference_working_terms)`,
`e(inference_signal_truncation)` and `e(inference_controls)`; the
repeat-measurement route posts none of them.

`inference(split)`, the split-sample standard errors of KSS (2020) on the
native backend, posts (and so does `inference(auto)` under the test switch
`split_first` where it reports them)
`FEVC_SPLIT_SAMPLE_SE`, or
`FEVC_SPLIT_SAMPLE_SE_PARTIAL` when a component variance is withheld
(`FEVC_STRUCTURED_INFERENCE_UNAVAILABLE` when none is available; a variance estimate
is withheld where it is zero up to rounding, as that of the covariance where every
worker is at the same firms: its standard error, interval and `regime` are missing,
its `q1_status` is 1 and its row of `e(split_panel)` is zero), and
`FEVC_SPLIT_SAMPLE_Q1` when a component is reported with the `q = 1`
interval. `e(inference)` is `split`; `e(inference_variance_fit)`,
`e(inference_model)`, `e(inference_model_requested)` and
`e(inference_model_selected)` are `split_sample`. The intervals follow the
lead-share rule of `inference(model)`: `e(inference_leading_request)` is
`auto`, and
`e(inference_intervals)`, `e(inference_leading)`,
`e(inference_q1_components)` and the scalars of the search are posted as
described above, with the split-sample standard errors in the column
`highrank_se`. `e(inference_split_replaced)` counts the targets whose
variance estimate was not positive and was replaced, by the first term or
by the bound; such a target receives the `q = 1` interval when it exists.
`e(split_panel)`, `e(split_panel_design)` and why there is no `e(V)`
are described under [Inference matrices](#inference-matrices).
`e(inference_draws)` holds the draws and `e(inference_simulations)` four
times as many; the pass uses six solves per draw.
`e(inference_support_status)` is
`no_variance_model_bound_for_unsplit_units`, and
`e(inference_qualification)` names the evidence (dense references,
simulations and the benchmark campaigns of December 2026 in
[`SPLIT_INFERENCE.md`](SPLIT_INFERENCE.md)) and says that native binaries
with the method have not been released.
`e(inference_request)` is `split` and `e(inference_auto)` is 1 after every
`inference(split)` call that returns results. When the request or the
installed plugin cannot carry the method, or the run that carried it
stops, `inference(split)` returns point estimates:
`e(inference_auto_reason)` holds the reason, `e(status)` and `e(inference)`
are what `inference(none)` gives for the same call (`e(inference)` is
`not implemented`, or `none` with `project()`, where the status is
`KSS_PROJECTION_INFERENCE`), and none of the split-sample returns is
posted. It never posts another kind of standard error in their place.
With `algorithm(exact)`, and with `algorithm(auto)` where it selects the
exact estimate, `e(algorithm)` and `e(result_family)` are `exact`, `e(probes)` is 0
and the numerical MCSE is `exact_zero`, as without standard errors, and
`e(b)`, `e(results)` and `e(decomposition)` are the same numbers. The scalars of
the solves and the memory of the standard errors (`e(inference_...)`) are
those of the run beside the exact estimate, `e(memory_forecast_bytes)` is the
larger forecast of the two, and `e(inference_solver_selected)` is `native
planner`.

## Withholding statuses

Before exiting a recognized failure path, the command sets `e(status)` to
`WITHHELD` and records a typed `e(withholding_status)`. It also records the
technical detail in `e(withholding_detail)`, an applied explanation in
`e(withholding_reason)`, and concrete next steps in
`e(withholding_suggestion)`. The displayed failure block links to the help
file's troubleshooting section. These suggestions explain available remedies
but never silently alter the deletion assumption, tolerance, sample, or
estimand. The catalog includes:

- `INVALID_CENTERING` (return code 198) for an unknown centering mode;
- `CENTERING_INFERENCE_UNSUPPORTED` (return code 498) for Corrected with
  `project()`, rejected before estimator RNG. Mean (the default) and None are
  permitted on the supported projection tuples; the standard errors of the
  components accept all three modes;
- `INVALID_FREQUENCY`, `PHYSICAL_TOTAL_LIMIT` when the exact literal count
  exceeds `2^53`, and `INVALID_TARGET_WEIGHT`;
- `INVALID_DEPVAR`, `INVALID_CONTROLS`, `INVALID_INPUT`, `NONFINITE_INPUT`,
  `INVALID_TUNING`, `INVALID_TOLERANCE`, `INVALID_NUISANCE`, and
  `INVALID_STAYER_CONVENTION`, plus `INVALID_PRECONDITIONER` and
  `INVALID_MEMORY_ENVELOPE`, `INVALID_WALL_ENVELOPE`, and `INVALID_ENGINE`;
- `UNSUPPORTED_ALGORITHM`, `UNSUPPORTED_DELETION`,
  `UNSUPPORTED_DELETION_ID`, and `UNSUPPORTED_STAYER_CONVENTION`;
- `INFERENCE_MODEL_REMOVED` (return code 198) for
  `inferencemodel(target_lowess|structured_common|structured_leverage|leaveout_residual)`,
  before every other check: "inferencemodel(...) was removed in fevc 0.6.0;
  inference(model) reports repeat-measurement standard errors (help fevc,
  Standard errors)";
- `INFERENCE_OPTION_REMOVED` (return code 198) for `inferencesimulations()`,
  `inferencebins()` or `inferencegramprobes()`: "...() applied only to the
  variance models removed in fevc 0.6.0";
- `INVALID_INFERENCE`, `INVALID_INFERENCE_TUNING`,
  `INVALID_INFERENCE_MODEL`, and `INFERENCE_MODEL_WITHOUT_INFERENCE`,
  `INVALID_PROJECTION_EFFECT`, `INVALID_PROJECTION_WEIGHT`, and
  `PROJECTION_OPTIONS_INCOMPLETE` for malformed inference requests;
  `inferencemodel()` accepts only `repeat_measurement`, and any other
  unknown token fails as `INVALID_INFERENCE_MODEL`;
- `STAYERNOISE_WITHOUT_SPLIT` (return code 198) for `stayernoise()` with an
  `inference()` that does not ask for split-sample standard errors, and
  `INVALID_STAYERNOISE` (return code 198) for a value other than `bound` or
  `independent`; likewise `TWOMATCH_WITHOUT_SPLIT` and `INVALID_TWOMATCH`
  (return code 198) for `twomatch()`, whose values are `bound` and
  `symmetric`; and `COMBINATIONS_WITHOUT_SPLIT` and `INVALID_COMBINATIONS`
  (return code 198) for `combinations()`, which takes at most four rows of
  three weights, none all zero, and the words `correlation` and `shares`,
  separated by backslashes; and `SENSITIVITY_WITHOUT_SPLIT` (return code 198) for
  `sensitivity` with any other `inference()`; `INVALID_PREDICTIONSETS` (return code 198)
  for a `predictionsets()` that is not an integer from 1 to 16, `INVALID_PREDICTIONSEED`
  (return code 198) for a `predictionseed()` that is not an integer from 0 to 2147483647, and
  `PREDICTIONSETS_WITHOUT_SPLIT` (return code 198) for either with any other `inference()`;
- `INFERENCE_MODEL_WITH_SPLIT` (return code 198) for `inference(split)`
  with `inferencemodel(repeat_measurement)`: "inferencemodel() cannot be
  combined with inference(split)." The split-sample standard errors have no
  variance model. A removed or unknown model name stops earlier, as
  `INFERENCE_MODEL_REMOVED` or `INVALID_INFERENCE_MODEL` above, also under
  `inference(split)`. `inference(split)` with an `inferencedraws()` that is
  odd or below 4 stops with `INVALID_INFERENCE_TUNING`; a request that it
  cannot carry for another reason returns point estimates with the reason
  in `e(inference_auto_reason)`. `inference(auto)` stops for neither: it
  reports repeat-measurement standard errors, which accept any
  `inferencedraws()` from 2;
- `INFERENCE_SPLIT_BACKEND_UNAVAILABLE` (return code 498) for an attempt
  that the route resolved to split-sample standard errors while
  `backend(auto)` pointed at the plugin and that the native preflight then
  moved to Mata, which has no split-sample pass. The attempt stops before
  the Mata preparation, and the command runs once more without standard
  errors under `inference(split)` (`e(inference_auto_reason)` names this
  status; under the test switch `split_first`, `inference(auto)` reruns
  with repeat-measurement standard errors and `e(inference_split_reason)`
  names it). It is the final status only if that second run fails too;
- `INFERENCE_RESULT_REFUSED` (return code 498) when the standard errors came
  back from the plugin and failed a check of the command: their receipts, or
  whether the covariance matrix of the components adds up to the variance of
  their sum (to 1e-12 of its largest entry). `e(withholding_detail)` says
  which. The command runs once more without them, and the line it prints and
  `e(inference_auto_reason)` give that sentence. Before, they gave
  "return code 498";
- `INFERENCE_SPLIT_UNITS` (return code 498) for `inference(split)` with
  `deletion(observation)` when a mover match of the complete-case sample has
  two or more observations. Split-sample standard errors under observation
  deletion take every observation as a unit of match deletion, so every
  mover match must have one observation. The check runs on the sample before
  the network is pruned, before any native call; pruning removes whole
  workers, so a sample that passes it passes after pruning, and the plugin
  checks the retained sample again. The attempt prints nothing, and the
  command runs once more without standard errors, with
  "split-sample standard errors under deletion(observation) need every mover
  match to have one observation" in `e(inference_auto_reason)`; a refusal by
  the plugin gives the same reason. `inference(auto)` is not affected: it
  reports repeat-measurement standard errors;
- `JLA_INFERENCE_UNSUPPORTED`, `RUST_INFERENCE_UNSUPPORTED`, and
  `COUNTER_INFERENCE_UNSUPPORTED` for a projection tuple outside the
  separately documented block capability;
- `COMPONENT_PROJECTION_COMBINATION_UNSUPPORTED` (return code 498) for
  explicit `inference(highrank)` or `inference(q1)` with `project()`:
  "Standard errors of the components and project() cannot be combined in one
  call; run them in separate calls." With `project()` the default reports
  point estimates for the components;
- `REPEAT_MEASUREMENT_TUPLE_REQUIRED` (return code 498) for a strict
  `inference(highrank)` or `inference(q1)` request that the options or the
  installed plugin cannot carry: observation deletion with
  `nuisance(fixedoffset)` or, natively, frequency weights; `algorithm(auto)`;
  `algorithm(exact)` or an explicit `engine(compressed)` without
  `backend(mata)` (or `rng(stata)`); a plugin without the capability.
  `inference(auto)` and `inference(model)` return point estimates with the
  reason instead;
- statuses that only the models removed in 0.6.0 produced and that are no
  longer reachable from the command: `INFERENCE_DELETION_UNSUPPORTED`,
  `INFERENCE_STAYER_UNSUPPORTED`, `INFERENCE_FREQUENCY_UNSUPPORTED` and the
  component variants of the three statuses above (requests outside the
  exact-observation Mata capability); `INFERENCE_MODEL_UNSUPPORTED`,
  `STRUCTURED_INFERENCE_TUPLE_REQUIRED` and
  `STRUCTURED_FREQUENCY_UNSUPPORTED` (a structured request outside its
  explicit tuple); `INFERENCE_GRAM_TUPLE_REQUIRED` (see below);
  `MIXED_COMPONENT_NATIVE_REQUIRED` (structured pooled match inference on a
  plugin without the mixed capability); and `LEAVEOUT_RESIDUAL_TUPLE_REQUIRED`
  and `LEAVEOUT_RESIDUAL_Q1_UNSUPPORTED` (`inferencemodel(leaveout_residual)`,
  removed before release). Their definitions are kept for the retained
  machinery and the 0.5.2 record;
- `NEGATIVE_INFERENCE_VARIANCE`, `INFERENCE_VARIANCE_INVALID`,
  `INFERENCE_COVARIANCE_NOT_PSD`, `INFERENCE_EIGEN_FAILURE`,
  `INFERENCE_INTERVAL_FAILED`, and
  `Q1_COVARIANCE_INVALID` for nonfinite, nonpositive, singular, or materially
  indefinite component inference;
- `PROJECTION_DESIGN_SINGULAR` and `PROJECTION_COVARIANCE_INVALID` for an
  unidentified projection or an invalid KSS covariance;
- `STALE_INFERENCE_RUNTIME`, `INFERENCE_RUNTIME_NOT_FOUND`,
  `INVALID_INFERENCE_RUNTIME`, and `INFERENCE_RUNTIME_FAILED` for an absent,
  incompatible, or unexpectedly stopped inference runtime;
- `INVALID_IDENTIFIER`, `INVALID_PROBE_ORDER`, `CROSS_COORDINATE_MATCH`, and
  `MATCH_INPUT_MISSING`;
- `NO_USABLE_OBSERVATIONS`, `NO_MOVER_SAMPLE`, and
  `NO_LEAVEOUT_COMPONENT`;
- `AMBIGUOUS_LARGEST_COMPONENT` when the registered component ranking ties
  and therefore has no ID-relabeling-invariant winner;
- `AMBIGUOUS_CONTROL_BASIS` when controlled exact has the same unresolved
  numerical basis problem, more than 32 controls are requested, the dimensioned
  whitening/anchor/span envelope cannot certify a pivot, a pivot score lies
  within its cutoff envelope, or full/deletion conditioning cannot propagate
  the canonical basis within the registered `1e-8` ceiling;
- `SINGULAR_INFORMATION`, `SINGULAR_NUISANCE_BLOCK`, and
  `NONESTIMABLE_DELETION`;
- `INVERSE_FORWARD_ERROR_FAILED` when a dense information inverse is too
  ill-conditioned relative to its recomputed residual for a fail-closed
  Woodbury rank decision;
- `INVERSE_RESIDUAL_FAILED`, `BLOCK_INVERSE_FAILED`, and
  `CONTROL_SCHUR_RESIDUAL_FAILED` when a recomputed dense, block, or
  low-dimensional inverse residual fails its registered numerical gate;
- `UNVERIFIED_DELETION_RANK` when a JLA control design, including a fixed-offset
  full fit, does not satisfy the deterministic sufficient certificate and
  therefore requires exact verification or revised controls;
- `EXACT_SIZE_LIMIT` and `BLOCK_SIZE_LIMIT`;
- `PHYSICAL_COPY_LIMIT` when any selected JLA route would allocate more
  literal-copy state than `physical_limit()` authorizes;
- `RESOURCE_ADMISSION_FAILED` or `GENERIC_RESOURCE_ADMISSION_FAILED` for
  over-budget allocation forecasts only when an explicit `memory_gib()` is
  paired with `memorycheck(error)`;
- `SOLVER_MEMORY_LIMIT` when the solver admission forecast exceeds that
  explicit strict budget before estimator RNG. Preparation and hierarchy
  construction may already have run. With no budget, `warn`, or `off`, an
  over-budget forecast alone does not fail the public command. Actual
  allocation failures, overflow and inconsistent memory receipts remain
  errors. Legacy internal callers retain their older strict semantics;
- percentage headroom and wall forecasts do not independently produce a
  memory rejection; conditional refinement storage is included in the
  admission forecast and is not percentage headroom;
- `PCG_BREAKDOWN`, `PCG_NONCONVERGENCE`, and
  `SOLVER_RESIDUAL_FAILED`;
- `FORCED_CMG_FAILED` when an explicitly requested CMG route fails setup or
  execution;
- typed CMG preflight, memory, hierarchy, construction, or application
  failures. Under `preconditioner(auto)`, only structural pre-RNG boundaries
  may produce `FALLBACK_TO_DIAGONAL`; `preconditioner(cmg)` fails closed and
  preserves the original status and message;
- `JLA_CONSTRAINT_FAILED`, `JLA_MOMENT_FAILED`, and
  `JLA_INVERSE_FAILED`;
- `STALE_MATA_RUNTIME`, `STALE_CMG_RUNTIME`, `STALE_SOLVER_RUNTIME`,
  `STALE_RNG_RUNTIME`, `STALE_RESOURCE_RUNTIME`,
  `INVALID_MATA_RUNTIME`, `INVALID_GRAPH_RUNTIME`, `INVALID_CMG_RUNTIME`,
  `INVALID_RNG_RUNTIME`, `INVALID_RESOURCE_RUNTIME`, and
  `INVALID_SOLVER_RUNTIME` when an installed runtime does not match the ado
  caller, plus `RNG_RUNTIME_UNREGISTERED` when JLA is requested on an
  unregistered Stata runtime. Exact estimation does not require that RNG
  registration;
- `INVALID_GRAPH_INPUT`, `GRAPH_ITERATION_FAILED`,
  `GRAPH_BRIDGE_CERTIFICATE_FAILED`, `GRAPH_RUNTIME_FAILED`, and
  `MATA_RUNTIME_FAILED` for typed graph or backend execution failures;
- `NONFINITE_FIT`, `NONFINITE_LEVERAGE`, `NONFINITE_CORRECTION`, and
  `NONFINITE_CORRECTED_TARGET` when the final finite component subtraction
  overflows; and
- `NO_MOVER_SAMPLE` when explicit observation `stayers(movers)` excludes every
  complete-case worker. `stayers(both)` is accepted and is the default in both
  deletion modes. Mixed match/stayer Rust requests still reject unsupported
  explicit probe-order and wall-time options before estimator RNG; observation
  deletion does not use that mixed attachment.

The command never repairs these states through an undisclosed ridge,
different component, changed deletion unit, reduced probe count, or loosened
tolerance.

The combined match-deletion default is deliberately labelled mixed deletion: its mover
correction follows declared match blocks, while its stayer correction is not
match-robust. `stayers(movers)` is the explicit opt-out when a uniformly
match-deleted target is required.

`inferencegramprobes()` was removed in 0.6.0 and stops with
`INFERENCE_OPTION_REMOVED`. In 0.5.2 it set the Gram probes of the structured
Rust tuple (integers from 512 to 2147483647, default 2048); outside that
tuple it returned `INFERENCE_GRAM_TUPLE_REQUIRED`, which is no longer
reachable. `INVALID_INFERENCE_TUNING` now covers `inferencedraws()` outside
[2,4096] and `inferenceseed()` outside [1,2147483629], and under
`inference(split)` an `inferencedraws()` that is odd or below 4. Current
Stata requires component interface 4; with an older plugin `inference(auto)`
and `inference(model)` report point
estimates and a strict request stops with
`REPEAT_MEASUREMENT_TUPLE_REQUIRED`. The result count must equal
the requested/planned count; a corrupted receipt fails atomically.

## Control-basis certification (API 23)

`AMBIGUOUS_CONTROL_BASIS` describes an unavailable numerical certificate, not
demonstrated model singularity. This includes a control-Gram inverse-residual
failure in both backends. Its diagnostic detail retains
`INVERSE_RESIDUAL_FAILED`, `control_basis_gram`, the measured residual and gate.
An actual singular Gram retains its existing singularity status. Inspect scales
and near dependencies and consider a scientifically equivalent representation;
the command does not change the sample, controls or numerical tolerances.
See [the complete numerical contract](CONTROL_BASIS_CERTIFICATION.md).

## API 24 control-preparation memory and interruption

The 256-lane control kernel is checked against its allocation forecast before
Gram construction when `memorycheck(error)` and an explicit budget apply.
Insufficient control-phase memory returns `RESOURCE_LIMIT`; the generic route
may reject earlier through its existing resource-admission status. Warning,
off and omitted-budget behavior is unchanged. A user interrupt during control
preparation returns Stata code 1, clears estimates, and restores ordinary
caller state; it is not `MATA_RUNTIME_FAILED` or control-basis ambiguity.

`RUST_PARALLEL_DELETION_UNSUPPORTED` means the complete-case supplied match
partition has distinct blocks at one coefficient cell and the loaded plugin
lacks deletion-unit mover readiness (bit 15). Update the plugin to use Rust. Automatic point routing records
`e(backend_fallback)=1`, the same reason, and phase `preflight`, and uses Mata.
Strict Rust or Counter requests withhold before native preparation/RNG.
Match-mode `e(N_stayers)`/`e(N_stayer_rows)` count original one-block histories;
observation-mode counts still use original one-firm histories.

## fevc_test

`fevc_test` stores its results in `r()`, listed in `help fevc_test`, and leaves
`e()` as it is. `r(replaced)` is 0 when the variance is the split-sample
estimate, 1 when that was not positive and its first term replaced it, and 2
when a bound with one square per unit replaced both. `r(withheld)` is empty,
or says why `r(z)` and `r(p)` are missing: no estimate of the variance is
positive, the standard error is below 1,000 times the rounding error of the
statistic, `r(rounding)`, or the variance cannot be corrected for the fitted
controls because `r(design_ratio)` is not above three times `r(design_error)`.
With controls `r(control_share)`, `r(se_unadjusted)`, `r(design_ratio)`,
`r(design_error)` and `r(design_draws)` are stored; the ratio is missing and
the draws are zero where no worker holds more than a tenth of a direction of
the controls. `r(prediction_sets)` is the number of choices of the prediction
sets over which the variance is averaged, `r(prediction_seed)` the seed of those after
the first and `r(choice_spread)` the standard deviation over them of the variances that
they report, zero for one choice. Every choice replaces its own estimate where that is not
positive, and the variance is the mean of the results: `r(replaced_sets)` is the number of
choices with a replaced estimate and `r(replaced)` the largest code of one. The terms in
`r(variance_terms)`, with the estimate and the bound, are means over the choices before
any replacement, so the estimate there is below the variance where `r(replaced_sets)` is
not zero. The error of the pair terms in `r(variance_error)` is that of the choices that keep
their estimate. `r(largest_share)` and the design ratio are those of the mean, `r(withheld)`
is decided once, on the mean variance, and `r(pairs)` counts the pairs of all choices. The statistic,
`r(rounding)`, `r(control_share)` and `r(one_prediction)` do not depend on the
choices. A refusal has no results, a message and one of these return codes:

| Code | Reason |
|---|---|
| 101 | weights |
| 110 | `generate()` names a variable that exists |
| 198 | none or both of `equalgroups()` and `equalwithin()`; `pairrule()`, `probes()`, `inferencedraws()`, `seed()`, `nativethreads()`, `predictionsets()` or `predictionseed()` outside its range |
| 199 | no native plugin, or one that predates this version of the test (split schema below 11) |
| 459 | the group is not constant within worker or takes one value, or the class is not constant within firm; a group, or the sample, has no movers in a leave-out connected set; two connected parts tie for the largest; the hypothesis restricts nothing, also once the controls are in both models; the rank with controls is not determined; with the controls a match has no prediction from the others, or a combination of the controls rests on one stayer |
| 498 | planning the predictions takes too much work on this network, or the native calculation failed: a solve above its residual limit, or a trace of the two fits that is not the rank |
| 2000 | no observations |

The native error detail of the last call is in the message. The plugin's codes
are those of the engine: `GRAPH_EMPTY`, `GRAPH_UNIDENTIFIED`,
`SINGULAR_INFORMATION`, `AMBIGUOUS_CONTROL_BASIS` and `NONESTIMABLE_DELETION`
give 459, `RESOURCE_LIMIT`, `ACCOUNTING_IDENTITY_FAILED` and
`FULL_RESIDUAL_FAILED` 498.

## Candidate control-span failure diagnostics

The generic Rust control-span certificate emits `FEVC_CONTROL_CERT_V1` in
`e(withholding_detail)` and sets `e(status)=WITHHELD`. The exact native phase
is `e(native_failure_phase)`; `e(native_error_phase)` retains its existing
outer-operation meaning. `e(control_certificate_failure)` is a failure-only
row with columns `N controls units bound transform_norm conditioning propagated
ceiling original_residual canonical_bound accumulated_bound inconclusive`.
The selected span bound is an absolute weighted Frobenius residual; the
conditioning value is the certified least eigenvalue in the reported phase's
whitened coordinates. The propagated field is the relative information-inverse
bound, not a measured target error or Monte Carlo error. Missing propagated
values mean nonfinite/unavailable certification. The final column is one.
The schema, selected bound and prepared-population label are also returned as
`e(control_certificate_schema)`, `e(control_certificate_selected)` and
`e(control_certificate_population)`. Request population remains in `e(stayers)`.
The full-phase original residual is the maximum original-system control
projection residual; the deletion-phase value is the original-system full-fit
residual. Before a quantity is computed it is unavailable, never assumed zero.

Errors that occur before this certificate retain their typed code, exact phase
and existing residual/rank detail. An inconclusive span certificate is
`AMBIGUOUS_CONTROL_BASIS`, not evidence of structural nonidentification.
Failure receipts contain no coefficient vectors, success matrices or `e(sample)`.
Error-string retrieval bypasses the progress wrapper to preserve its Stata
macro scope under normal, verbose and quiet execution.
