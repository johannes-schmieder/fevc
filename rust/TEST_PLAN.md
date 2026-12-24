# Rust backend test plan

## Current 0.6.0 binaries

All five 0.6.0 plugins are built from `2082f209` with unmodified common
CMG `e5613e81` and the explicit 128-level limit. They include repeat-measurement
component standard errors and normal/q=1 intervals on the supported routes.
Mac arm64 and Rosetta thin/universal/installed, SCC Linux full/native/installed,
and all 18 private Windows groups pass. Stata 15.1 also passes the full suite
and installed-native tests on Intel/Rosetta; focused Stata 18/19 tests pass.
Windows qualification uses Stata 19 and one/two workers. Native Intel hardware
and Stata 16/17 runtime execution are not claimed.
The [adoption manifest](../native/repeat-measurement-20261115/manifest.json) binds all exact bytes,
corresponding source and qualification evidence. Version 0.6.0 is published
at `b861a368`; the [publication audit](../native/repeat-measurement-20261115/final-audit.json)
records the HTTP installation checks. Historical checkpoints below retain their scope.

## 0.5.2 Windows full-CMG binaries

All five 0.5.2 plugins share build source `ec5e1e0e` and the unmodified common
CMG revision `e5613e81`. Native Mac arm64/Rosetta, SCC Linux and all 18 private
Windows groups pass, including the registered complete-command comparison.
The [adoption manifest](../native/windows-cmg-20261107/manifest.json) binds
exact binaries, corresponding source and evidence. Windows scope is one/two
workers; Mac x86-64 runtime tests use Rosetta. Published installation checks
are recorded separately. Historical evidence below retains its original scope.

## Split-sample standard errors (branch `claude/fevc-split-inference`)

Residual certificate and exact rows. In `full_cmg.rs`,
`deferring_call_returns_the_column_its_own_check_refuses`,
`deferring_call_equals_the_plain_call_where_the_gate_is_met`,
`deferred_verdict_still_refuses_nonfinite_residuals` and
`receipt_maximum_covers_only_columns_within_the_gate` check the direct
solver's deferring call on a weak link whose stayers' records make its own
check fail while every prediction is exact. In `model_full_cmg.rs`,
`deferring_entry_certifies_by_the_model_residual`,
`failed_deferring_call_leaves_the_direct_count_as_it_was`,
`deferring_entry_equals_the_plain_entry_where_nothing_is_deferred` and
`certificate_refuses_a_residual_that_is_not_finite` check the certificate
through the model operator, the restored receipt after a caught failure, and
bitwise equality with the plain entry. `tally_holds_the_columns_with_a_deferred_verdict`
in `split_panel_attachment.rs` checks the pass's tally. In
`tests/split_panel_attachment.rs`,
`failed_solves_for_exact_rows_leave_projected_entries` injects every caught
failure code at every solver call for exact rows, and one at each of the
narrower calls that repeat it, on the diagonal queue and the direct solver,
and checks which units keep their rows, the receipts and
that other errors end the pass; `exact_rows_with_calls_narrower_than_a_unit`
covers planned widths 1 and 2; and
`separable_pair_sum_of_a_chunk_cut_short_matches_the_dense_kernels` compares
the pair sum of runs whose first chunk is cut short after four units with the
dense kernels. `cargo test -p vckss-plugin --test engine_ffi` reads the
48-byte `VckssSplitPanelSolvesV1` export; `abi_header_compat_test.c` pins its
size and offsets and `cshim_error_transport_test.c` the capability
`component_split_api` 15. `fevc/tests/stata/test_split_inference.do` checks
the 26 columns of `e(split_panel_design)`.

Solver calls of the pass. In `model_full_cmg.rs`,
`groups_of_a_call_are_refined_as_calls_of_their_own` puts right-hand sides of
different sizes, all of which the direct solver refines, into one call and
compares the solutions bit for bit with those of a call for each group, at one
and four threads and at capacities that cut the call into batches; and
`a_solve_shared_with_the_effects_equals_one_for_each` does the same for the
solves that the model with controls shares with its worker and firm part, and
for the solver's counts. In `tests/split_panel_attachment.rs`,
`the_report_does_not_depend_on_the_threads_or_the_batch_widths` runs pools of 1,
3, 8 and 16 threads (with sixteen, the solves for exact rows and replicates
stand beside the searches for the leading directions), and
`a_failed_call_of_the_searches_changes_no_number` makes one, two and three
calls of these searches fail in turn on either route, and compares a run whose
centering fails, so that the solves made beside the searches are not used, with
one on four threads, which makes none there.

Combinations of the components. `combinations_reproduce_the_dense_reference`
(`tests/split_panel.rs`) compares every term of four combinations with the dense
reference, which takes the combined kernel as a kernel like any other, under
both rules for two matches and for the stayers and with flagged units; a
combination without the worker variance has the same numbers under either rule
for two matches. `combinations_that_are_targets_have_their_variances`
(`tests/split_panel_attachment.rs`) runs the pass with and without controls,
under either nuisance rule and with exact and projected geometry: the report,
the leading directions and the solves are those of a run without
combinations, (1, 1, 2) has the sum's variance and numerical error to the last bit
and (1, 0, 0) the worker variance's. `the_numerical_error_is_the_spread_over_the_seeds`
covers three combinations as well. In the dense reference
`test_a_combination_of_the_components_has_the_rules_of_the_sum`
(`test_panel_split.py`) compares exact expectations over two-point errors with
the exact variance. `the_correlation_and_the_shares_have_their_gradients`
(`component_inference.rs`) compares their weights with numerical derivatives and
lists the cases without an estimate, and
`the_correlation_and_the_shares_are_combinations_at_the_estimates`
(`tests/split_panel_attachment.rs`) checks that their variances are to the last bit those of
combinations with these weights. The request and result structs cross the boundary in
`tests/engine_ffi.rs`, `abi_header_compat_test.c` and
`cshim_error_transport_test.c`.

Sensitivity diagnostics. `sensitivity_diagnostics_reproduce_the_dense_reference`
(`tests/split_panel.rs`) compares the donors, their averages by length, the four variances and
the four point estimates with the dense reference
(`fevc/tools/split_inference/stayer_sensitivity.py`) on every draw of the five panels, for at least 3
and at least 30 donors, with the stayers as blocks and with independent records, and with
flagged units; the numbers are the same bits on one and on four threads and under either rule for two
matches. `sensitivity_diagnostics_say_why_a_number_is_missing` covers the withheld numbers.
`sensitivity_diagnostics_change_nothing_else` (`tests/split_panel_attachment.rs`)
runs the pass with and without the request, with and without a control and with exact and
projected geometry: the whole result is the same bit for bit, receipts included, and
without controls the version by record follows from the outcomes by hand.
`the_stayers_forms_are_those_of_the_exact_estimates_kernel`
(`generic_jla/split_panel_loads_tests.rs`) takes the kernel within every stayer from second
differences of the exact estimator, beside controls and under either nuisance rule, and
`the_sensitivity_diagnostics_count_copies_as_records` compares rows of frequency two with
two rows. The dense reference
is checked in `fevc/tests/python/test_stayer_sensitivity.py`: the mean of the
imputed first term against its target, the corrections against the bias of the stayers' terms under
any covariance matrix, and the outside review's two examples.

Leading directions of the split pass. In
`generic_jla/leading_direction_tests.rs`,
`the_directions_beside_controls_are_those_of_the_joint_fit` compares the
eigenvalues of all four targets under either nuisance rule with the exact
spectrum of the joint fit's matrix, on a two-period panel with a control that
the worker effects nearly absorb, and
`a_direction_that_is_not_the_leading_one_is_not_confirmed` takes a panel with
a mirror symmetry on which two of the searches stop at 0.81 of the largest
eigenvalue. `a_direction_that_passes_both_searches_does_not_pass_the_certificate`
takes one on which the second search agrees with the first at 0.989 of it, and
`the_certificate_accepts_the_leading_eigenvalue_and_no_smaller_one` checks the
certificate against exact spectra to 1e-7. `test_split_inference.do` runs the first of these panels through the command, and
`test_inference_display.do` checks the line for the sum, whose interval is always normal. The dense reference has
the closed form of the sum's eigenvalues (`test_panel_split.py`).

Checks on weakly connected networks.
`the_error_of_a_remainder_is_measured_against_what_cancels_in_it`
(`generic_jla/split_panel_attachment.rs`) pins the scale of the identity check
of the leading remainder; `test_split_inference.do` runs a ring of 400 firms
with both kinds of standard errors, the default ones through the adding-up check of the
command, and a refused result through the rerun and its message.

Leading score with jointly fitted controls. In
`generic_jla/split_panel_loads_tests.rs`,
`the_variance_of_a_score_is_that_of_the_fits_without_each_unit` compares the
leave-out variance under exact geometry with least-squares fits without each
unit, over all units and over the movers', and
`the_loads_are_the_derivative_of_the_reported_joint_estimate` holds the
remainder's loads to the symmetric differences of the engine's own remainder.
`the_leading_variance_with_a_control_has_the_adjusted_weights` in
`tests/split_observation_units.rs` takes a design whose score has the
variance 5. The dense reference has the same comparison and the exact means
on that design (`fevc/tests/python/test_panel_split.py`).

Origin of a control. `a_controls_origin_changes_nothing`
(`generic_jla/split_panel_loads_tests.rs`) adds a constant to a control and
compares every number the pass reports, under each pair of centring and nuisance
rule but the uncentred fixed-offset estimate, which itself depends on the
level: to 1e-8 with exact geometry and 1e-7 with projections.
`test_split_inference.do` does the same through the command with a
calendar year. `a_controls_origin_changes_no_repeat_measurement_standard_error`
is the counterpart for the default method, with match and observation units, and
`test_repeat_measurement_se.do` compares both backends through the command.

Weight of one unit in a leading score.
`the_concentration_of_a_score_is_that_of_its_independent_units`
(`generic_jla/split_panel_loads_tests.rs`) has the two designs of the outside review
with stayers as blocks and as single records, and
`the_variance_of_a_score_is_that_of_the_fits_without_each_unit` compares the figure with
dense weights record by record, whose squares sum to one.

Components without a variance. In `tests/standard_error_inputs.rs`,
`a_balanced_network_keeps_the_standard_errors_that_exist` runs 20 balanced
networks of two and three firms with exact geometry and with projections, and
`components_without_a_variance_estimate_do_not_stop_the_others` a panel of movers whose
wages do not change. `cshim_error_transport_test.c` checks that a leading variance of
zero passes with status 1 alone, and `test_split_inference.do` runs both panels
through the command with `inference(none)`, also on the compressed engine,
`inference(model)` and `inference(split)`, the last with exact ratios and with
projected ones, where the covariance of a balanced network has none either.

Numerical error of the split-sample estimate. In
`tests/split_panel_attachment.rs`,
`the_numerical_error_is_the_spread_over_the_seeds` compares the mean reported
error with the spread of the variance estimates over 60 seeds, without and
with a control under either nuisance rule, and
`a_panel_without_noise_in_its_pair_sum_reports_that_of_its_ratios` takes the
outside review's panel of two movers and one stayer. The sums by group of
projections have a unit test in `split_panel/replicates.rs`. The tests of
thread counts, batch widths and solver capacity compare the whole report and
so the new number.

Several choices of the prediction sets. In `split_panel/choices.rs`,
`a_choice_is_the_panel_with_other_identifiers` renumbers a panel's workers and firms literally and
requires the sets, the weights and every variance of a choice to be those of the renumbered panel, and the
estimate over four choices to be the mean of the four; `the_choices_depend_on_their_seed_alone_and_count_towards_the_limits`
covers threads, seeds, the limits on the planning work and the automatic number near them; and
`the_mixtures_of_the_choices_estimate_the_mean_of_their_squares` the weights of the pseudo-noise.
`several_choices_reproduce_the_average_of_the_dense_reference` (`tests/split_panel.rs`) takes three choices of the
dense reference (`fixtures/split_panel/choices.txt`), each with its products, pairs and flags, and compares the
averaged terms, what is reported and what replaced it, the spread, the matrix behind the q = 1 interval and four
combinations to 1e-8. The reference makes its choices itself, by random orders of the units in its own searches;
`test_panel_split.py` checks that one choice, or equal ones, change nothing, and enumerates two-point errors for the
mean of the average. In `tests/split_panel_attachment.rs`,
`several_choices_of_the_prediction_sets_are_averaged_through_the_engine` compares the engine with dense kernels and
checks threads and seeds, `the_mean_separable_pair_sum_of_several_choices_matches_the_dense_kernels` the draws with
as many solves as for one choice, and the tests of the numerical error over seeds and of thread counts and batch
widths run with two to eight choices as well.

Exact geometry on a small panel. In `tests/split_panel_attachment.rs`,
`exact_geometry_reproduces_the_dense_calculation` compares the report with one
formed from dense P and B matrices, and
`exact_geometry_leaves_nothing_to_the_seeds` checks that no seed or number of
projections moves it, that the point estimate is the one without it bit for
bit, that one coefficient above the limit gives the projections, and that the
two agree within the spread over seeds, with and without controls and under
both nuisance rules. `with_exact_geometry_the_loads_are_the_derivative_of_the_exact_estimate`
in `generic_jla/split_panel_loads_tests.rs` differentiates the exact
estimator, which has its own dense algebra. The plugin test of observation
units runs with exact geometry and with projections, and
`test_split_inference.do` has a block on it; its other panels set
`exact_limit(2)`.

Beside an exact point estimate.
`beside_an_exact_estimate_the_quantities_are_formed_at_it` (`tests/split_panel_attachment.rs`)
gives the run the estimate of the dense estimator: the combinations, the correlation and the diagnostics
move to it, no other number moves by a bit, the pass's own estimate with exact ratios is the dense one to
1e-9, and a control that is constant within matches, which stops a run that must certify every
deletion itself, does not stop it. The split-sample plugin test (`engine_ffi.rs`) solves one panel with the exact, the
automatic and the projected algorithm and compares the estimates with the exact request alone and the
standard errors with the projected one bit for bit, and
`a_named_exact_limit_holds_for_split_sample_standard_errors` checks the two limits. In Stata
`test_split_inference.do` repeats this with controls under both nuisance rules, movers alone, both values of
`stayernoise()` and `twomatch()`, `combinations()` and `sensitivity`, checks that the pieces of the q = 1 interval
add up to the reported estimate, and has a panel beyond 10,000 deletion units, one between 500 and 2,000
coefficients, and observation deletion.

No covariance matrix. `tests/split_observation_units.rs` requires zeros off the diagonal of the
report, the C shim refuses anything else, and `test_split_inference.do` checks after every
split-sample fit that there is no `e(V)`, that the joint status is 4 with its reason, and on a panel where
every component has a normal interval that `lincom` and `test` stop with return code 321
while `combinations()` gives the variances of the components to the last bit.

Limit on the planning work. In `tests/split_panel.rs`,
`a_plan_beyond_its_steps_is_refused_and_no_path_is_cut` plans rings of firms
at the number of steps they take and one below it, with one and three
threads, and checks that a detour of 149 matches is used whole;
`predictions_made_for_a_pair_have_a_limit_of_their_own` checks on a network with
one long detour that longer predictions for a pair are not fitted, that the plan
counts what the limit allows and the evaluation its searches, and that
1, 3 and 8 threads give the same bits and the same refusal;
`a_list_of_pairs_beyond_its_limit_is_refused` does the same for the listed
pairs. `test_split_memory.do` runs `inference(split)` on a ring that passes
and on one that is refused and checks the point estimates and the reason.

Loads beside jointly fitted controls. `generic_jla/split_panel_loads_tests.rs`
runs the engine again with a unit's outcomes moved and compares the change of
its own estimate with the loads of the pass, with the kernel in the bound of
a flagged unit, and the control share with a dense fit.

Stayers as blocks. In `tests/split_panel.rs`,
`stayers_as_blocks_reproduce_the_dense_reference` compares the estimate, its
bound, the stayers' squares, the pairs left out, the estimate with
independent records and the leading covariance with the lines that
`make_panel_fixtures.py` writes for them. In `tests/split_panel_attachment.rs`,
`stayers_as_blocks_through_the_engine` compares the squares and the movers'
pair sum of a run with a dense calculation, and
`a_stayers_square_with_controls_is_the_change_of_the_reported_estimate`
runs the engine once more for every stayer, with its outcomes at the fit of
all other records, with controls fitted jointly and held fixed and with a
control that only one stayer identifies.

Two matches under `twomatch(bound)`. In `tests/split_panel.rs`,
`single_matches_reproduce_the_dense_reference` and
`a_single_match_enters_with_the_literal_change_of_the_estimate` compare the
squares, one or both, with the dense reference and with the literal changes
of the estimate; `matches_within_which_a_control_varies_keep_both_squares` has a
case whose variance needs both. The unit test
`the_larger_square_is_enough_only_for_loads_of_one_sign` has the outside
review's example against the larger square in every case, and
`test_panel_split.py` the same on a panel of four movers. The value of a
contrast at the coefficients without its worker is compared with the dense
refit in `split_panel_attachment.rs`, and
`a_control_does_not_take_a_movers_own_error_out_of_its_square` (native and dense)
has a control that takes up the whole error of a mover.

Pairs beside jointly fitted controls. `the_pairs_have_the_kernel_of_the_joint_estimate`
(`split_panel_loads_tests.rs`) compares every third entry between two units with second
differences of the exact estimator, for controls that vary within matches and for others.
`the_kernel_of_the_joint_estimate_reproduces_the_dense_reference` (`tests/split_panel.rs`)
puts the dense reference's joint kernel into the pair term and the corrections, and
`the_pair_term_beside_joint_loads_takes_out_no_more_than_they_hold` runs the outside
review's design.

Numerical error. `the_numerical_error_is_the_spread_over_the_seeds`
(`tests/split_panel_attachment.rs`) compares the report with the spread over 60
seeds, and `the_numerical_error_holds_the_ratios_of_an_unusual_stayer` over 20
on a panel where one stayer's own ratios make most of it.

Observation deletion. `tests/split_observation_units.rs`:
`routes_agree_on_a_two_period_panel` and `routes_agree_on_a_longer_panel`
run the observation route and the match route on panels whose units are
listed alike (two periods under all three centerings; movers with two to
four single-record matches and stayers with two to five records under `q =
0` and `q = 1`), with and without a control, and compare point estimates,
the unit state by stored row, the whole report, counts and receipts to
1e-10; the two-period test also compares the reports from exact kernel
entries. `stored_row_order_does_not_matter` shuffles the stored rows;
`a_two_record_mover_match_is_refused` checks the refusal at preparation and
in the engine before any solve; and
`the_other_conditions_of_observation_units_hold` covers unit frequency
weights, target weights and the joint model. `split_sample_standard_errors_carry_observation_units`
in `engine_ffi.rs` crosses the C ABI with observation units.
`fevc/tests/stata/test_split_inference.do` runs `deletion(observation)` on a
two-year panel against `deletion(match)` (same `e(sample)`, standard errors
equal to 1e-10) and the refusal on a panel with mover matches of two
observations; `test_default_inference.do` covers `inference(auto)` on both.

Thread count. `the_report_does_not_depend_on_the_threads_or_the_batch_widths`
in `tests/split_panel_attachment.rs` runs the pass in rayon pools of 1, 3 and
8 threads (batches of probes of different widths, solver calls of widths 8,
3 and 2), with and without a control, under `q = 0` and `q = 1`, on the
resolved route and on the direct solver, and requires the point estimate,
the covariance, the loads, the whole report but its timings and the leading
pieces to be the same bits; the test of that name in
`tests/split_observation_units.rs` does the same for observation units.
`entries_do_not_depend_on_the_batch_widths` in `split_panel::estimator`
records 45 probes (halves of 22 and 23) in batches of widths 1, 3, 8, 13,
21 and 2, 5, 17 and 1, and 22 and 23 and checks every entry bitwise against
one batch and against the sums over each half to 1e-5, and that a batch out
of order is refused. `fixed_sums_do_not_depend_on_the_threads` in
`split_panel::pairs` checks the sums behind the sampling probabilities in
pools of 1, 3 and 8 threads. In `engine_ffi.rs`,
`split_sample_standard_errors_do_not_depend_on_the_threads` solves through
`vckss_rust_engine_solve_v7` with automatic component batches on both
executors with 1, 3 and 8 threads and compares the exports bitwise.
`the_report_does_not_depend_on_the_solver_capacity`, in both test files,
runs the pass on the diagonal queue with admitted capacities 2, 3 and 5
(explicit batches of probes; a capacity of 1 cannot occur, as a target batch
takes two columns) and on the direct solver under a budget it cannot meet
(`memorycheck` warn), with and without a control, under `q = 1`, and
requires the report of the run without a budget bit for bit.
`test_memory_policy.do` and `test_rust_point_routes_full_cmg.do` require
split-sample standard errors from `inference(split)` under a tiny budget and
with `probes(9)`.

Variance of the leading score. `the_leave_out_variance_is_a_floor_on_the_leading_variance`
in `split_panel_attachment.rs` checks the selection of the `q = 1` covariance
(floor not binding, binding, after the bound, on a fitted value that is not
positive, and a leave-out value that is not a number);
`the_leave_out_variance_floors_the_variance_of_the_leading_score` in
`tests/split_panel_attachment.rs` finds the floor binding for three targets
on the panel of seed 20,261,218 and for none on that of 20,261,217;
`engine_ffi.rs` checks `leading_variance == max(fitted, leave_out)` across
the C ABI; and `test_leading_variance_floor` in
`cshim_error_transport_test.c` checks the shim's validation of the record.

## Test of many linear restrictions (`fevc_test`)

`split_panel/restriction/tests.rs` reads the panels that
`make_restriction_fixtures.py` writes from the dense reference: groups on two
and six years, classes, a thin network, year dummies alone and by group as
controls, and controls that rest on four movers each. With exact entries and the reference's predictions the sample, the
units, the rank, every entry of the two projections, the ratios, the loads,
the leave-out residuals, the statistic and every term of both variances agree
to 1e-8 of their scale; with controls also the correction by blocks and the
kernel between units. `projections_are_right_on_average_and_their_error_is_reported`
compares 160 seeds with the exact numbers, the statistic, the variance and
its parts, and the reported numerical errors with the spread.
`projected_ratios_have_little_bias` and `projected_pair_terms_have_little_bias`
do so on a star, over 600 to 3,000 seeds, for the jackknife, the two halves of
the projections and the entry of a unit with itself, and
`the_draws_apply_the_kernel_of_the_pairs` compares the solves of a draw with the
entries. `projected_ratios_keep_the_worker_effects_of_two_matches_out` moves the
wage level of every two-match worker, `the_trace_shows_a_wrong_restricted_model`
merges firms that the hypothesis keeps apart, `iterative_and_direct_fits_agree`
compares the two solvers, and
`the_order_of_the_records_and_the_threads_do_not_matter` compares whole reports
bit for bit. The refusals, the limit on the planning work, overlapping groups,
a single class, the rank with controls that one model absorbs and the
replacement of an estimate that is not positive have tests of their own.

`dependence_within_a_stayer_does_not_move_the_statistic` evaluates the kernel
between any two records of a stayer, which must be zero, and rejects at most 50
of 1,000 draws of the outside review's design, where a unit for every record
rejected 414. `a_control_that_rests_on_one_stayer_is_refused`,
`projections_do_not_accept_a_deletion_that_the_controls_make_impossible` (eleven
seeds, six of which passed before, and neighbours that can be estimated) and
`a_deletion_is_refused_where_the_effects_alone_leave_little_of_the_match` (both
solvers) cover the refusals. `rounding_is_not_a_test` runs five routes on
outcomes with noise from 1 down to none: no draw with noise of a thousandth or
more is withheld, every draw without noise is, and the rejections stay at the
nominal level. `the_design_ratio_is_that_of_the_reference` compares the ratio
for fitted controls, from 12,800 outcomes, with its exact value 45/68 from the
reference, and checks what it does to the variance, its errors and the test.
`the_square_of_a_match_with_one_prediction_is_free_of_the_worker_effect`
checks which square a match takes, without firm effects and with large ones,
that the match's own outcome never decides it, and that the levels of the
workers change neither the choice nor the value.
On the Python side `test_squares_of_a_match_with_one_prediction_are_enough_on_average`
enumerates all outcomes of rare shocks on a small panel with unequal matches,
under the hypothesis and under an alternative and with worker effects of two
sizes, `test_the_choice_of_the_square_does_not_use_the_match` repeats the native
check on the reference, and
`test_squares_with_controls_take_the_records_of_the_match` adds a match's
square up record by record.

The average over choices of the prediction sets: `the_average_over_choices_equals_the_reference` takes three choices of
the reference on four panels (`fixtures/restriction/choices.txt`) and compares every averaged term under both pair
rules, the variance, the number of choices replaced, the spread and the design ratio, which is that of the average and not that of
the first choice. One outcome of every panel has choices whose estimate is not positive, which enter with their first
term, beside others that keep theirs, and the variance is checked against the mean of three tests with one choice
each; `choices_of_the_planner_are_averaged` checks that one choice returns the numbers without the option,
that threads and seeds change nothing with exact entries, and over 400 seeds the draws, the reported error
and the spread with projections. `test_restriction_panel.py` has the average itself, all outcomes of two-point errors, over
which the mean of the reported variance is the mean of the single reports and not below the variance of the statistic,
and that the design ratio differs between choices.

The test crosses the plugin as mode 5 of `vckss_rust_split_inference_v3`
(split schema 11; it takes the choices of the prediction sets and returns 55 numbers), so the list of exported symbols does not change.
`cshim_error_transport_test.c` checks the columns that cross, the names of the
results and the refusals of the shim; `test_restriction_interface.py` that the
Rust, C and Stata layers name the same results in the same order; and
`fevc/tests/stata/test_restriction_test.do` runs the command.

## November 13 implementation checkpoint (historical)

Focused gates: `cargo test -p vckss-core residual_noise` now also runs the
unit tests of `residual_noise::repeat` (stayers' sample variances and the
pair term on a hand-computed case; the movers' two steps against an
independent least-squares oracle, with invariance to a common shift of the
effects; shortened bases; floors; the covariance assembly without
truncation) and, in `generic_jla::residual_noise`,
`repeat_measurement_standard_errors_match_dense_expectations` (pooled
fixed-offset match units against the dense unit oracle: variances rebuilt
independently, the trace term against its closed form within its Monte Carlo
error, the assembled covariance, the pair term on its own scale),
`repeat_measurement_standard_errors_do_not_depend_on_the_solver_route`,
`repeat_measurement_on_observation_units_matches_dense_expectations`
(physical rows with matches of one to three observations and stayers,
against dense kernels: sets by cell, the borrowed model sample, the pair
term in every entry) and
`repeat_measurement_on_observation_units_holds_joint_controls_fixed` (the
offset pass against the dense fixed-offset calculation).
`cargo test -p vckss-plugin --test engine_ffi repeat_measurement` crosses the
C ABI: source 4, fit 4, the shared and the new diagnostic export, admission
of observation units, and the refusal of a caller with another layout. The C shim's
capability scalar and the header layout are checked in
`cshim_error_transport_test.c` and `abi_header_compat_test.c`. On the Stata
side `fevc/tests/stata/test_repeat_measurement_se.do` compares the exact Mata
route with an independent dense calculation and exercises the matrix-free
Mata route, controls, the mover-only population, centering modes and the
typed refusals; `fevc/tests/python/test_repeat_measurement_interface.py` pins
the identifiers shared across layers. The same Stata file covers observation
deletion on both Mata routes and, with a plugin built from the source, on the
native route with and without controls. Leading directions:
`repeat_measurement_leading_directions_match_dense_expectations` checks the
eigenvalue against a dense power iteration, the decomposition identity, the
remainder's influence, covariance, trace and pair term, the curvature, and
that the high-rank covariance is bit-identical with and without the request;
the unit tests cover the remainder's pair term, the larger-variance rule and
the Jacobi eigen-solver; the plugin test crosses the boundary with and
without the request; and the Stata file compares the exact Mata route with
an independent dense calculation of every piece and runs the automatic and
the forced request on all three routes. Not run: any installed-plugin or
platform gate; no distributed binary has been rebuilt. The
memory forecast of the shared pass is not separately checked against the heap
for this variant.

## November 10 implementation checkpoint (historical)

Focused gates: `cargo test -p vckss-core residual_noise` (unit tests and the
`generic_jla::residual_noise` dense-oracle tests for pooled fixed-offset match
units with controls, observation units with joint controls, the automatic
route, corrected centering and both nuisance modes) and
`cargo test -p vckss-plugin --test engine_ffi leaveout_residual` (the C ABI
end to end). The default command's entry points are covered by
`v8_resolved_execution_carries_leaveout_residual_standard_errors`,
`default_request_with_controls_carries_standard_errors_through_the_offset_pass`,
`mover_only_match_request_with_standard_errors_selects_the_generic_engine`
and
`numerical_replay_and_leaveout_residual_standard_errors_share_the_default_route`
in the same test binary; the offset pass under joint nuisance is compared
with a fixed-offset run in
`generic_jla::residual_noise::joint_nuisance_with_controls_reports_the_fixed_offset_standard_errors`.
The attachment's memory forecast is checked against the process heap by
`leaveout_residual_forecast_covers_heap` in `tests/generic_jla_memory.rs`
(observation and match units, with and without stayers and the offset pass,
on the queued, direct and both automatic executors at one and seven threads)
and as the exact admission boundary by
`generic_jla::residual_noise::leaveout_residual_attachment_has_exact_memory_boundary`.
The diagnostic export is checked in `leaveout_residual_result`; the C shim's
probe transport in `cshim_error_transport_test.c`. The ignored
`default_command_on_a_panel_file` and `default_command_on_a_synthetic_panel`
in `tests/engine_ffi/default_command.rs` run the default command's native
requests on a caller-supplied panel for timing and sample output.
No Stata, installed-plugin or platform gate has been run, and no binary has
been rebuilt.

## October 10 pooled component inference binaries

All five payloads are rebuilt from `002205f2` and adopted for repository
installation under explicit owner authorization. They include pooled mover–stayer
structured component inference, mixed capability bit 17/unit receipt V2, and
bounded diagonal residual refinement. The [manifest](../native/pooled-component-20261010/manifest.json)
binds exact bytes, corresponding source and original platform receipts.
Clean Mac arm64/Rosetta thin/universal and SCC Linux full/installed qualification
pass. Windows hosted build, unit tests and PE/export audit pass; the owner
requests publication now and will test Windows later. Its
[runtime qualification remains pending](../native/pooled-component-20261010/windows-manual-adoption.json).
Authentication is left unchanged. Package installation receipts under
`../native/pooled-component-20261010/evidence/packaging/` record all 61 installed files and five binary hashes;
runtime checks apply only to the recorded platform. No tag or release is created.

## Historical CMG repair qualification

All five CMG repair payloads are rebuilt from `eec825d6` and published at
`13a98492` after registered platform qualification and explicit owner approval.
The [manifest](../native/cmg-defects-20261009/manifest.json) binds exact bytes,
original platform receipts and the common B corresponding-source archive.
Mac arm64/Rosetta thin/universal, SCC Linux and hosted/private Windows gates pass.
Local HTTP fresh/replacement checks and all four public `net`/`github`
fresh/replacement cases pass. Each public case verifies 61 installed files,
five hashes, both new regressions, eight Mean-component cells and public Veneto
automatic-batch projection on Mac arm64. The [public receipt](../native/cmg-defects-20261009/evidence/packaging/public-install-13a98492.json)
and [exact binding](../native/cmg-defects-20261009/evidence/packaging/public-install-binding-13a98492.json)
record this scope separately from other platform qualification. Earlier dated
receipts retain their original identities and limitations. No tag or release
is created.

This is the active native test plan. Dated implementation and CI snapshots are
kept under [`progress/`](https://github.com/johannes-schmieder/fevc/tree/ffca8b5cfc0ff8c495923c00d93ca292528e57d9/rust/progress) and must not be treated as current
instructions. The authoritative milestone order is
[`../fevc/PLAN.md`](../fevc/PLAN.md).

## Evidence rules

- Bind new evidence to the exact tested source SHA and profile. A later source
  may reuse unaffected claims through the compatibility review required by the
  development acceptance policy; a commit change alone does not trigger a full
  native, platform, or scale rerun.
- A licensed Stata receipt does not by itself prove Rust formatting, Clippy, or
  workspace tests; inspect the workflow jobs as well.
- A green quick profile is not plugin qualification.
- Stata batch process status is not authoritative by itself; require the
  profile receipt and explicit PASS markers.
- Preserve failures and exact diagnostics. Apply the registered
  [`development acceptance policy`](../fevc/docs/development_acceptance_v1.json):
  do not change the requested estimator merely to obtain green output, but do
  not treat harmless bitwise/ULP or legacy fixed-roundoff differences as
  promotion blockers when corrected-result equivalence and hard correctness
  pass.
- Receipt-only `[skip ci]` commits are bookkeeping, not the tested source.

## Controlled direct point integration

`v5_controlled_point_model_accounting_and_strict_rank_gates` compares legacy
and direct weighted joint/fixed-offset estimates for both deletion modes,
checks the additive 56-byte model receipt, strict per-RHS rank gates, short
buffers and stale handles. `test_rust_controlled_full_cmg.do` exercises pooled
and mover-only populations, omitted and explicit tolerances, automatic routes,
weights, declared deletion IDs, empty controls, strict budgets, caller-state
restoration and successful reuse. Run it in each Mac native profile and in
isolated installs. The separate stale-model-runtime test must reject bit-10-only
runtimes before preparation/RNG. These extend, not replace, core dense-oracle,
Q32 allocation, rank, cancellation and deliberate-refinement tests.

## Routine source gates

Match movers count distinct original deletion IDs, including parallel blocks
at one model firm. `deletion_unit_graph.rs` independently enumerates all 728
nonempty three-worker/two-firm multigraphs and checks retained rows against
literal vertex/edge removal. `test_pooled_deletion.do` checks physical-copy
and deleted-QR oracles, both populations and nuisance modes, weighted controls,
positive projection covariance, exact and randomized native routes, and old
plugin fallback before preparation/RNG. Its `full` profile adds 256 outcome
draws. Run it in native qualification and isolated installations. The match
component suite separately requires q0/q1 success for a one-firm worker with
twenty original blocks. Readiness bit 15 is additive; observation semantics,
worker-articulation pruning, rank/residual gates and ABI layouts stay fixed.

The additive native V6 execution boundary has dedicated `generic_execution`
FFI suites. Freeze the 304/328-byte request and 160-byte work receipt, validate
short buffers/headers/reserved fields, stale generations and request/solver
incompatibility, and prove old V5 flag-zero threads remain ignored. Compare
both deletion/nuisance modes, controls, explicit/automatic point widths and
1/2/3/4/7/14/28/64 threads. Test observation/joint and match/fixed-offset
structured inference with 513 Gram probes, unchanged literal seven/eight
attachment widths, strict phase gates and separate logical/refinement counts.
Projection checks preserve both successful coefficients/covariances and typed
PSD withholding; never select a different tolerance or hide failures to obtain
green results. Check exact/one-byte-short and omitted/advisory/off memory policy,
foreign callbacks confined to the caller, cancellation and reuse. Source-bound
native exports/builds must include V6. The new `test_rust_execution_paths.do`
must run in every supported Mac profile and isolated installation. It covers
72 point cells across both deletion/nuisance/population modes, 1/4/7 permitted
threads and automatic/seven/eight point batches; projection and both component
deletion modes; all 23 corrupt work fields; interruption/reuse; omitted and
explicit budget policy; and independent V3 signature vectors, including binary64
wall values. The legacy public generic suite independently rejects corrupt
capabilities before preparation and keeps its private scalar reference.
The separate stale-runtime test must reject before preparation/RNG for both
bit-11-only and FFI-only bit-12 binaries. The C transport's `execution_api=3`
is required independently of native readiness. Test absent metadata and a
cached false readiness scalar; a rejected call must have last_released=0.
Automatic inference-width intent and effective automatic-route coverage still
require implementation and qualification before the timing screen.

The subsequent internal automatic-width entrypoint has a distinct
`ComponentBatchPolicy` and borrowed prepared-data view. Its focused gate checks
literal eight versus automatic widths at 1/2/3/4/7/14/28/64 threads, independent
covariance/spectrum/Gram probe caps, the preserved legacy Gram cap, and complete
work-key multisets when wider batches change trace receipt storage order.
Unchanged-width comparisons retain their ordered check. Require identical RNG
accounting and target availability, corrected-result equivalence, every original
residual gate, q0/q1, both structured models, partial 513-Gram batches, explicit
point preservation, omitted/advisory/off/exact/intermediate budgets, pre-pool
failure, checked overflow, cancellation and reuse. Eight separate-process Q=32
heap cases cover both solvers/deletion modes at one/seven threads, separating
diagonal stack reservations from allocator payload. This source-only gate does
not qualify the still-pending native/public omission-intent handoff.

The isolated diagonal queue adds weighted degree-2--8 row-level normal-equation
oracles, zero RHSs, odd/partial work and 1/2/3/4/7/14/28/64 thread settings with
unchanged ordinary and strict phase tolerances. Check deterministic error order,
worker panic transport, caller-thread-only cancellation, parent-token handling,
successful reuse, exact-budget/one-byte-short boundaries, advisory/omitted
budgets, retained queue capacities and allocation overflow. A coordinated
four-worker test proves concurrency without requiring tiny numerical tasks to
overlap under test-suite contention. The 64-thread allocation is unit coverage,
not a 64-core performance claim. The separate tracking-allocator test bounds
incremental heap payload excluding stack reservations; it does not measure RSS
or admit the caller's prepared model. The subsequent internal estimator tests
compare both deletion modes, joint/fixed offsets, weights/controls, pooled
stayers and projection output with the existing diagonal path. They reconcile
pre-RNG fixed-k=2 widths, queue RHS counts, strict rank projections, explicit
widths, exact budgets, automatic budget reduction, omitted budgets and breaks.
A 32-control test requires strict preparation to use a four-RHS capacity, and
a separate-process tracking allocator covers the estimator lifetime in both
deletion modes at one/seven threads. V6 and the explicit public generic/diagonal
route now select the queue; historical existing-route-only native receipts do
not qualify this new dispatch.
The internal component attachment tests compare observation/joint and
match/fixed-offset inference, controls/targets and applicable frequency weights,
oracle and both structured variance models, q0/q1 results, computed versus
unavailable targets, covariance/coherent fourth target, strict per-RHS gates,
Counter counts and partial groups across all requested thread settings.
Direct residual tests include an odd 513-probe count, seven-column callbacks
split through capacity two/four, pre-pool exact-budget rejection, omitted and
advisory budgets, automatic batch reduction, cancellation and successful reuse.
A separate-process allocator checks complete inference heap at one/seven
permitted threads, with stack reservations reported separately. Direct-CMG
inference, native execution/caller-state checks and measured performance parity
remain prerequisites for public integration/paper timing. The direct-CMG
attachment continuation adds strict Q=0 and controlled oracle comparisons,
q0/q1 availability, both structured fits, partial Gram groups, joint automatic
budget planning and distinct solve accounting. Candidate-capacity forecasts must
be pure and agree with the realized workspace pool; Q=32 separate-process heap
tests force rank/Gram batches through capacity two. Weighted mixed-degree pooled
projection tests cover both deletion and nuisance modes. A deterministic signed
2-by-2 near-diagonal matrix regression requires small eigen-residuals before
and after final Ritz rotation; it protects the shared cancellation repair
without relaxing the component certification threshold. Existing public/native
routes require regression, but that does not establish native execution of the
new internal entrypoint or a performance/coverage claim.

Choose these gates by affected surface. Rust production, ABI, or native-boundary
changes require their applicable commands; documentation, tests, CI, packaging,
or evidence-workflow-only changes normally require only focused checks. Do not
run this whole list mechanically for every commit.

Generic diagonal full-residual refinement has a deterministic post-PCG
regression in `model_refinement_tests.rs`: weighted physical-row equations with
known coefficients, with/without controls, recovery after an injected error,
unchanged gate, accumulated work, cancellation/reuse, and rejection after three
attempts when the original equations are incompatible. The 240,000-row pooled
highrank/q1 failures also require a focused native reproduction on the original
synthetic input and unchanged seeds, tolerances and budgets. Preserve the old
failed performance records; new development checks have their own source and
binary identities.

Run from a clean checkout:

```bash
./.venv/bin/python -m pytest -q
./.venv/bin/python fevc/cmg/tools/assemble.py --all --check
rustup run 1.85.1 cargo fmt --manifest-path rust/Cargo.toml --all -- --check
rustup run 1.85.1 cargo clippy --manifest-path rust/Cargo.toml --workspace --all-targets \
  --locked -- -D warnings
rustup run 1.85.1 cargo test --manifest-path rust/Cargo.toml --workspace --all-targets --locked
rustup run 1.85.1 cargo test --manifest-path rust/stata_backend/Cargo.toml \
  --all-targets --locked
```

When Stata is available, also run:

```bash
./ci/run_stata_ci.sh quick
./ci/run_stata_ci.sh full
```

The integrated package command is:

```bash
./.venv/bin/python fevc/tools/run_checks.py
```

## Outcome-centering evidence

The new core unit test compares the full/two-half JLA correction map to an
independent dense construction. Exact centering and fixed-mean/increment MCSE
are checked by public Stata oracles. Existing core/plugin lifecycle, resource
and ABI suites also pass; no new centering-specific unit coverage of every
mode, memory boundary or generation configuration is claimed.
The public Stata checks in [the package testing guide](../fevc/TESTING.md)
cover both deletion modes/populations, controls/fixedoffset, literal frequency
and target weights, independent dense oracles and pre-RNG option guards.

The completed local scope includes the full Rust workspace, strict fmt/clippy,
integrated package checks, full Mac/Linux platform gates and five explicit
Rust centering checks per candidate/architecture. The small timing grid is
recorded in [CENTERING.md](../fevc/docs/CENTERING.md). The historical
[adoption record](../native/centering-20261006/manifest.json) covers four local
payloads; Windows, native Intel hardware and representative-scale evidence
remain outside that record. The [October 7 record](../native/centering-20261007/manifest.json)
preserves passing hosted Windows/source/Rust gates and two failed private
runtime attempts. The owner subsequently requested adoption for manual
testing, recorded in [the manual-test record](../native/centering-windows-manual-20261007.json).
Windows runtime qualification was pending at that cutoff. The current
[Mean-component adoption](../native/mean-component-20261008/manifest.json) includes
the qualified Windows artifact at `240ad74d`; earlier payload qualifications
retain their scope.

## Plugin qualification

A meaningful change to Rust estimator code, the plugin ABI, the Ado native
boundary, result posting, packaging, or native route tests requires:

```bash
./ci/run_ci_profile.sh plugin-build
```

The comprehensive macOS profile runs locked Rust and C gates, SPI
authentication, ABI/layout checks, thin and universal builds, binary audits,
native arm64 lifecycle and clean-install tests, and Rosetta x86_64 coverage
when available. The exact profile and source SHA must be present in
`.ci/stata/results/<sha>.json` with `status == "success"`.

This evidence qualifies only the recorded macOS candidate and routes. It does
not qualify native Intel hardware, Linux, Windows, production scale, or public
release.

## Mean component inference gate

fevc 0.6.0 removed the exact and structured component models from the
command; this gate and the matrix-free component-inference gate below
describe their retained machinery and the 0.5.2 record. Their Stata files
now drive the repeat-measurement model.

In 0.5.2 the public Mean default was accepted for highrank and q1 on every
existing component tuple. The native requirement is additive
`component_centering_api=1`, independent of point/projection centering and
numerical API capabilities. Rust readiness bit 16 uses the existing
capabilities struct/export; the C shim exposes the field only when the bit is
set. There is no new DLL export. Freeze existing ABI layouts and export
inventory. Header/readiness/C-shim checks must cover the new capability;
stale/missing metadata is zero and
probe cache state must not confer support. Test configuration both before
and after attachment, generation lifecycle, explicit None compatibility,
Corrected rejection, and continued rejection of native combined
component/projection requests for Mean and None. Combined exact-Mata requests
with Mean are checked separately. Frontend rejection must
precede preparation/RNG, with the existing strict Rust/Counter behavior.

Use independent dense fixed-c observation and physical-block/collapsed-match
oracles for centered influences, all primitive covariance entries, q1 raw
leave-out recentering, leading/remainder covariance and exact remainder
identity. Unequal match mass must use `sqrt(F_g)(ubar_g-c)` with the retained
physical-frequency mean. Native residual-moment fitting uses unchanged
residuals; Gaussian error probes remain uncentered. Exact Mata's target-specific smoothing
is a separate oracle family, not an interval-equality requirement.

Exercise structured common/leverage fits, observation and fixed-offset match
routes, ordinary/planned/direct/queued execution, diagonal/CMG solvers,
partial Gram batches, permitted thread/order/batch changes, Counter counts,
receipt and memory reconciliation, corruption, cancellation/reuse and caller
restoration. Public tests check default/explicit Mean, Mean versus None on
externally shifted outcomes, unchanged None, target accounting, active-only
centering metadata and display, source runtime identity, and pre-RNG guards.
Run them through the actual native and isolated-install profiles on final
intended binaries. A unit or quick-profile pass does not qualify a platform.

The new bounded sampling assessment separately measures the omission of
mean-estimation uncertainty, recomputing the observed mean on each outcome
draw. Freeze source/binary/input identities and semantic RNG domains; preserve
all failed cells and historical calibration limits. See the
[accepted plan](../fevc/docs/MEAN_COMPONENT_INFERENCE_PLAN.md) and
[package testing guide](../fevc/TESTING.md#mean-component-inference-checks).
No result at the older point/projection source qualifies this extension.

The [completed assessment](../fevc/docs/MEAN_COMPONENT_INFERENCE_ASSESSMENT_20261008.md)
preserves 22 exact-Mata primary availability-screen failures. Eight native
cells pass broad descriptive screens, while fixed-outcome checks show material
numerical sensitivity. The five qualified payloads are published at `66d0278b`:
Mac at `b9f80ce9`, Linux at `63757839` and Windows at `240ad74d`. The exact
Windows hosted artifact passes private smoke/full qualification, including
12 exact Mean, eight native Mean and 12 Corrected exact installed cells.
Original Mac/Linux bytes and archives retain only reviewed unchanged
public-route scope; they do not contain the lower-level serial Corrected fix
in `240ad74d`. The [adoption manifest](../native/mean-component-20261008/manifest.json)
records exact sources, compatibility and earlier failed attempts. Local HTTP
fresh/replacement checks at `240ad74d` pass on Mac arm64 with all 61 files,
five payload hashes and eight native Mean cells per case. At published source
`66d0278b`, four public `net`/`github` fresh/replacement cases have status
PASS on Mac arm64, verifying all 61 final files, five
plugin hashes and eight Mean cells per case. See the
[public-install summary](../native/mean-component-20261008/evidence/packaging/public-install-66d0278b.json)
and [exact binding](../native/mean-component-20261008/evidence/packaging/public-install-binding-66d0278b.json).
These installation checks do not extend other platform or native Intel scope.
These engineering results do not establish general coverage.

## Focused scalable-projection gate

The public default is Mean; the internal prepared-generation default remains
None until configured by the frontend. Mean projection requires
`projection_centering_api=1`. `test_projection_mean.do` supplies the independent
48-cell exact deleted-refit oracle, and `test_projection_mean_native.do`
compares eight weighted native cells with exact Mata and diagonal/CMG routes.
They check default/explicit Mean equality, original None behavior, outcome
translation invariance, unchanged coefficients and naive covariance, and
caller-state restoration. The native test runs for separate and universal
Mac binaries under arm64 and Rosetta. Core/FFI tests separately exercise the
centering guards and capability; stale-capability frontend tests must reject
before native preparation or RNG. Corrected remains unsupported with either
projection or component inference; Mean component support has its separate
gate below. Historical None comparator gates
below explicitly select None and keep their original scope.

The sparse `project()` route is deliberately bounded to explicit Rust generic
JLA, Counter-V1, observation or match deletion, the registered mover/stayer
partition, positive integer frequency weights interpreted as literal physical copies, and explicit
diagonal PCG or forced generic CMG. Automatic projection routing remains
withheld. Its affected-surface gate requires:

1. pinned formatting, strict Clippy, workspace tests, C-shim transport tests,
   and ABI-header compilation;
2. an exact-boundary native memory test charging the C and Rust project-column
   copies, coefficient-space preparation, retained RHSs, solve peak, result,
   and caller export;
3. public Stata firm/frequency and worker/target comparisons against the
   independent exact Mata route for observation and match blocks, including a
   mixed eligible-stayer case, compressed-weight versus literal-
   expansion equality, forced-CMG versus common-draw diagonal equality,
   phase-6 RHS and complete-residual, PSD, lifecycle, and existing
   `e(projection_*)` schema checks;
4. the immutable 1,002-row inference fixture with deterministic coefficient
   and covariance gates plus KSS Matlab `lincom_KSS` standard-error
   gates; and
5. pre-RNG CMG memory failure and lifecycle restoration, plus a pre-native
   failure test proving that automatic solver routing is not admitted by the
   public projection tuple; and
6. focused 6,000-, 24,000-, and 96,000-row convergence probes before any
   KSS Matlab-relative or cross-platform performance claim.

These local gates do not substitute for a source-bound `plugin-build` release
profile or establish large-data performance. The next performance evidence is
the focused six-cell FEVC/KSS Matlab protocol in
the [archived scalable-projection protocol](https://github.com/johannes-schmieder/fevc/blob/ffca8b5cfc0ff8c495923c00d93ca292528e57d9/docs/history/VCKSS_ARCHIVE.md#scalable-projection-and-inference), not a broad
SCC or platform matrix.

## Supported explicit matrix-free component-inference gate

The structured models of this gate were removed from the command in 0.6.0
(see the note under the Mean component inference gate).

The pooled mover–stayer extension additionally requires
`test_pooled_component_inference.do` for both structured models on Rust and
exact Mata, including installed candidate bytes. Independent mixed-unit dense
oracles check the point and covariance identities; public tests cover literal
frequency expansion, target weights, fixed controls, frozen Mean, memory
rejection, stale plugins, and solver/batch/thread/order invariance. Fixed-offset
stayer firm/covariance basis features must remain structural zeros across
equivalent solver reductions. ABI gates cover the additive capability bit,
80-byte V2 unit receipt, short-buffer rejection and unchanged V1 layout.
The [accepted plan](../fevc/docs/POOLED_COMPONENT_INFERENCE_PLAN.md) also requires
its registered bounded assessment, numerical sensitivity, complete-command
timing/RSS, and source-bound five-payload qualification. Historical component
evidence does not qualify these added routes.

For the individual-inference candidate, add
`test_rust_individual_inference.do` to native and isolated-install gates.
It covers both deletion modes and references at omitted/default 200 probes,
real fitter metadata, invalid-joint withholding, target-local availability,
malformed receipts and caller cleanup. The new observation geometry tests
cover outcome changes, batches, diagonal/CMG, memory admission and identical
design rows. The separately registered 64-call duplicate-ordering diagnostic
is run explicitly in release mode. These checks do not substitute for the
bounded saved-draw assessment registered in
`../fevc/docs/inference_completion_v1.json`. The current direct V4 route
also requires independent physical-row/collapsed-match moment identities,
redundant-basis and conditioning checks, independent-match support and Counter
accounting, and requested Gram solves (default 2,048) reconciled through native and Stata
receipts. Same-probe dense covariance, independent weighted collapse and
512/1,024/2,048 precision/count/point invariance checks are required.
V1–V3 augmentations retain their older policies; V4 exports retain
strict legacy semantics. Historical gate descriptions below refer to their
original interfaces, not qualification of the unified candidate.

The new explicit fixed-offset match interface also requires
`test_rust_match_component_inference.do` in the source-local native, integrated
and isolated-install profiles. It checks unchanged point results, physical
frequency-copy equivalence, target mass, declared match IDs, fixed controls,
diagonal/CMG, batch/order invariance, units and omitted-offset metadata,
pre-RNG tuple rejection, corrupted unit receipts and caller-state cleanup.
The additive native V1 unit receipt has size/capacity/signature tests; legacy
observation augmentation and statistical result V4 remain unchanged. These
are engineering gates, not a new Monte Carlo campaign or a waiver of the
corrected observation-q1 confirmation failure. Exact-source plugin-build is
required for the affected public boundary. Source
`53f22a109effee87467b4ef0602b21d0b8ec1ca9` passes those macOS arm64/Rosetta
and isolated-install gates; the current result and limitations are in
`../fevc/docs/FIXED_OFFSET_MATCH_INTERFACE_2026-09-05.md`.

The oracle-variance layer is internal; the structured-variance observation-
deletion attachment was a supported explicit public route in 0.5.2 and is
unreachable from the command since 0.6.0. Its
focused source gate requires independent dense identities for `H^{-1}`, `P`,
the three `B_t` and zero-diagonal `C_t` kernels, combined influence vectors,
and the common one-solve Gaussian scalar; joint trace-covariance Monte Carlo
agreement within reported MCSE; bitwise unchanged point results; exact three-
to-four covariance coherence; inference-probe batch invariance; explicit
diagonal and CMG residual gates; typed rejection of every out-of-scope tuple;
cancellation; and the admitted-memory boundary. The spectral extension also
requires dense generalized-eigen and trace-square agreement, leading and
remainder concentration cases, numerical residual receipts, probe doubling,
and batch invariance. The `q=1` route additionally requires dense rank-one
remainder influence/probe/covariance identities, exact point decomposition,
critical-value determinism, and the confidence-ellipse image. Both references
report maximum linear-influence concentration. A bounded deterministic
heteroskedastic conditional experiment checks oracle-variance `q=0` coverage;
the fitted structured model requires a separate misspecification and coverage
gate.
Grouped-match work begins with two independent dense oracles: one constructs
the original physical-row match blocks and one constructs a single collapsed
scalar row per declared match. Under `nuisance(fixedoffset)` they must agree on
the FE fit, plug-ins, whole-match deleted residual contraction, point
correction, and zero-block-diagonal kernels. The first matrix-free `q=0` slice
then requires one Gaussian draw per independent match (never one per unit of
`F_g`), exact point-estimate invariance, structured match-variance fitting,
match-mass and influence diagnostics, spectrum/residual/PSD gates, and typed
failure for cross-coordinate or nonestimable matches. The supported
observation route retains the registered positive common regression,
leverage-only sensitivity, versioned plugin/Stata lifecycle, return, spectral,
misspecification, and typed-failure source gates.

## Performance and platform qualification

Select new runs using the affected-surface rules in
[`../fevc/TESTING.md`](../fevc/TESTING.md). Use independent oracles and
complete-command measurements. Freeze the source, input identities, semantic
RNG keys, repetitions, acceptance thresholds, and output inventory before a
confirmation campaign. Historical failures remain failures.

Use the real macOS/Linux/Windows installation paths and test the final binary
bytes, not only a build-tree library. Require licensed-Stata success markers,
clean native installation, ABI/lifecycle checks, and source/binary hashes.
Public workflows must not run on licensed self-hosted runners.

Completed milestone narratives and per-run receipts are outside the active
checkout; see [historical material](../docs/ARCHIVE.md). The complete previous
test plan, including the in-progress engineering notes, was also preserved in
the local cleanup archive's `previous-guides/rust/TEST_PLAN.md`.

## Hard acceptance contracts

Differential promotion uses the four corrected targets and the registered
`development_acceptance_v1.json` thresholds. Plug-in/correction path identity,
bitwise/ULP equality, equal iterations, and internal reduction order are
secondary diagnostics. They do not replace the hard contracts below and do
not block a statistically equivalent faster candidate.

All accepted native routes must preserve:

- the retained sample, target population, deletion unit, nuisance convention,
  frequency and target semantics, and four target columns;
- identification, control-basis, deletion-rank, reciprocal/maker, accounting,
  and finite-output gates;
- the complete original-system residual for every RHS at
  `max(1e-11,10*effective_phase_tolerance)`, using the receipted fit or probe
  tolerance as applicable;
- structural pre-RNG algorithm, engine, route, fallback, batch, memory, wall,
  and Counter receipts;
- optional budget presence and `warn`/`error`/`off` policy reconciliation;
  forecast rejection only for an explicit `memory_gib()` with
  `memorycheck(error)`, no memory-based planning when omitted, and exact
  preservation of explicit batches;
- exact request/selection/result-family reconciliation; and
- caller data, `e(sample)`, RNG algorithm/stream/state, sort state, release,
  and idle registry restoration on success, error, and UserBreak.

Point-only requests (`inference(none)`, or a default request that cannot
carry standard errors) must not post `e(V)`. Since 0.6.0 the capability-gated
standard errors of the components are the default (`inference(auto)`); they
post econometric covariance as `e(V)` under their documented assumptions only
when every component has a normal interval. Projection inference uses
separate `e(projection_*)` returns. Probe dispersion is numerical Monte Carlo
error, never an econometric standard error.

## Qualification and release boundary

The five 0.6.0 payloads are built from `2082f209`, qualified on every
claimed platform and published at `b861a368`, as recorded
[above](#current-060-binaries). The `240ad74d` Windows artifact and the
payloads published at `66d0278b` retain their original source identities,
qualification and documented reuse limits.
Native Intel hardware qualification and a command-surviving native cache remain
deferred.
Current platform status is recorded in the
[capability ledger](../fevc/docs/RUST_MATA_PARITY.md); historical qualification
receipts retain their original tested sources and scope.

The human package-boundary, corresponding-source, notice, provenance, and
data-exclusion review was completed on August 29, 2026; see
[the code license](../CODE_LICENSE.md). Tagging and release remain separate
owner decisions, with a fresh review of the exact distribution, corresponding
source, and notices required before conveyance. The
[native payload guide](../fevc/docs/RC_BINARY_PAYLOAD.md) records those checks.
