# Changelog

## 0.7.0 — 2026-12-21

On the branch `claude/fevc-split-inference`. No version, plugin or release
is attached to these changes. The default, `inference(auto)`, is unchanged
from 0.6.1: repeat-measurement standard errors with the same numbers and the
same display, but for the standard errors of `centering(none)` with controls
(the first entry). Split-sample standard errors are a new option,
`inference(split)`; the distributed plugins predate them, so with those
plugins `inference(split)` returns point estimates and says why.

- Under `centering(none)` with controls and `nuisance(joint)` the default
  standard errors no longer depend on where a control has its zero. On a
  simulated panel of 120,000 records, with a year and age squared as controls, the
  standard error of the worker variance was 0.00084 with the year counted from
  one and 0.0493 with the calendar year, and that of the firm variance 0.0008 and
  0.0022; now both origins give 0.00084 and 0.0008. On small panels a control
  far from zero could also leave no standard errors at all. Point estimates do not
  change. The standard errors, and the intervals and `e(V)` made from them, change
  for this combination of options only, on both backends: where the controls have
  a mean near zero by little (0.03 per cent on that panel with the year from
  one). All other calls keep their numbers.
- New option `inference(split)`: split-sample standard errors (Kline,
  Saggio and Sølvsten 2020; no model of the error variances) on panels of
  any length, with or without controls, with one interval per component by
  the lead-share rule. They are carried by the native backend with
  every `algorithm()`, no weights, `targetweight()`,
  `deletionid()` or `project()`, an even `inferencedraws()` of at least 4,
  no `inferencemodel()`, and a plugin that carries them. The option is
  strict: for a request it does not carry it returns point estimates with a
  reason that names the option, and it never reports another kind of
  standard error. A request that the native preflight moves to the Mata
  backend returns point estimates as well; the development option reported
  the variance of another method there. If the run with split-sample
  standard errors stops, the command says so and runs once more without
  standard errors.
- Split-sample standard errors are carried under `deletion(observation)`
  as well when the model has `nuisance(joint)` and every mover match has
  one observation, as on a two-year panel with one observation per worker
  and year. The command checks the estimation sample before any native
  call. Where a mover match has two or more observations,
  `inference(split)` returns point estimates with the reason "split-sample
  standard errors under deletion(observation) need every mover match to
  have one observation"; with `nuisance(fixedoffset)` the reason says that
  they need `nuisance(joint)`. On the same two-year data the two deletion
  modes keep the same sample, and their standard errors agree to rounding
  only where both list the units alike; otherwise, as with real data in
  which a stayer's wage repeats, up to the noise of the random projections.
- New option `stayernoise(bound|independent)` for `inference(split)`. The
  default, `bound`, lets the observations of a stayer (a worker with one
  firm) depend on each other in any way, as those of a mover's match may:
  each stayer adds the square of the change of the estimate when its outcomes
  are replaced by a value that does not depend on them. This widens the
  standard errors of the worker variance and the sum, and to a smaller
  extent that of the covariance. With controls the replacement value comes from
  the fit without the stayer, at one linear solve per control.
  `independent` takes every observation of a stayer as a unit of its own, as
  this branch did before; its numbers move by the noise of the projections,
  since each observation now keeps its own leave-out ratio. The point
  estimates of the worker variance and the sum still use products within a
  stayer for their bias correction, so under dependence within a job they
  are biased with either value. The lead share does not use the bound. The option is returned in
  `e(stayernoise)`, `e(split_panel)` has four more columns (`stayers`,
  `share_variance`, `share_replaced`, `share_score`), and any other
  `inference()` refuses it with return code 198.
- New option `twomatch(bound|symmetric)` for `inference(split)`. An outside
  review showed that the rule for a worker with exactly two matches needs
  errors with zero third moments and a fourth moment of at least three times the
  squared variance, as normal errors have. In simulated two-period panels with errors skewed against
  the worker's wage level or with light tails the variance estimate of the sum
  fell to 0.85, 0.86 and, in an extreme case, 0.54 of the true variance. The
  new default, `bound`, takes each of the two matches by itself in the worker
  variance and the sum, with the square of the change of the estimate when its
  outcomes are replaced by their leave-out prediction, and needs neither
  condition. In simulations it widens the standard errors under
  `stayernoise(bound)` by 2 to 5 per cent (sum) and 4 to 13 per cent (worker
  variance), and by up to 31 and 45 per cent with four times the error
  variance. On a two-period panel of movers only it widens them by 36 to 66
  per cent, and under `stayernoise(independent)`, where it applies to stayers
  with two observations as well, by 17 to 90 per cent and more with larger
  errors. `symmetric` keeps the earlier rule and its
  numbers. The standard errors of the firm variance and the covariance, the
  point estimates and the lead shares do not change; the q = 1 interval of the
  covariance can. The option is returned in `e(twomatch)`, named under
  the table, and refused with return code 198 by any other `inference()`.
- New options `predictionsets(#)` and `predictionseed(#)` for `inference(split)`. The
  two predictions of a match come from short paths in the network, and where
  several are equally short the order of the worker and firm identifiers
  decided, so that renumbering workers and firms moved the standard errors.
  The variance estimates are now averages over several choices of the prediction
  sets, the one of the identifiers and further ones after random renumberings: 8
  where the leave-out ratios are exact, 2 on other networks with at most 5,000 moves and 1
  above. On simulated panels of 300 and 1,500 workers the standard deviation
  of the standard error of the firm variance over random numberings falls from 27 and 10
  per cent to 7 and 2 per cent; it does not vanish. Standard errors on these small and
  medium panels change; `predictionsets(1)` gives the earlier numbers bit for bit, and so
  does every larger panel. The options take 1 to 16 choices and
  a seed that nothing else depends on. `e(prediction_sets)`, `e(prediction_seed)`, the
  column `choice_spread` of `e(split_panel)` (the spread of the variance over the choices,
  not part of the numerical error), two columns of `e(split_panel_design)` and a line of
  `estat inference` report them. Calls on the panels
  with several choices take 5 to 40 per cent longer. The plugin interface moves to
  `component_split_api` 15.
- New option `combinations()` for `inference(split)`: standard errors of up
  to four linear combinations of the components, given as rows of weights on
  the worker variance, the firm variance and the covariance, for example
  `combinations(1 -1 0 \ 0 1 -2)`. The estimate of a combination is one
  quadratic form in the outcomes, and its variance is estimated for that form
  as the variance of the sum is, with the same rules, replacements and
  numerical error. The combinations are listed
  under the table with normal intervals, with a line for those that load on
  a component with a q = 1 interval, in `estat inference` and in
  `e(combinations)`. No other number changes and no linear solve is added; on
  a million records the option takes about 10 per cent more instructions,
  the same for one combination as for four. Any other `inference()` refuses
  it with return code 198. The plugin interface moves to
  `component_split_api` 11.
- `combinations(correlation \ shares)` adds the correlation of the worker
  and firm effects and the shares of the worker variance, the firm variance and twice the
  covariance in their sum, with standard errors by the delta method: those of the
  combinations whose weights are the derivatives at the reported estimates.
  Without a positive estimate in the denominator the row is missing and a
  line says why. In simulated panels of ordinary shape the variances are on
  average 1.7 to 6 times the true ones and the intervals cover 97 per cent or more; where the
  firm variance is poorly identified the standard error of the correlation is of no
  use, and the help file says so. The plugin interface moves to
  `component_split_api` 12.
- New option `sensitivity` for `inference(split)`: a block of diagnostics after the
  table that shows how much rests on the matches whose error variance the data do not
  identify, a mover's match with one prediction and every stayer's match. Averages
  over the movers' matches with two predictions take their place: in the standard errors of the
  four components, and in the estimates of the worker variance and of the sum, which are too large when the
  errors within a stayer's job are positively correlated. The
  estimates come in two versions, one with the variance of a match mean from
  movers' matches of the same length and one with the variance of a single
  observation. Both rest on the assumption that the matches are alike. They are
  not bounds, can be off in either direction, and enter no interval. A number
  that cannot be formed is withheld with the reason. The
  results are in `e(sensitivity)`, `e(sensitivity_donors)` and
  `e(sensitivity_totals)`. No other number changes and no linear solve is
  added. Any other `inference()` refuses the option with return code 198. The plugin
  interface moves to `component_split_api` 13.
- `inference(split)` reports standard errors with `algorithm(exact)` and
  `algorithm(auto)`, which returned point estimates only. The point estimates of
  an exact calculation are those of `inference(none)` to the last bit, the
  intervals are centred at them, and the standard errors are the numbers of
  `algorithm(jla)`, from exact leave-out ratios. No standard error then depends on a
  seed, unless the panel has more than two million exceptional pairs of units of a kind. On a panel of more
  than 10,000 deletion units the ratios behind the standard errors are projected, with
  their numerical error reported, and the point estimate stays exact. On simulated
  panels of 400 to 1,200 coefficients the standard errors add at most about a second to the
  exact calculation. Both need `preconditioner(auto)` and `batch(auto)`, the defaults.
- `exact_limit(500)` typed by the user now holds for the leave-out ratios behind
  split-sample standard errors, as any other value does; before, it could not be told from the
  default, which leaves them exact up to 2,000 coefficients. The plugin interface moves to
  `component_split_api` 14.
- `inference(split)` posts no `e(V)`: the method has a variance for each component and
  for each combination, and no estimate of the covariance of two components. An earlier
  version on this branch filled a matrix up with approximations, which could
  have the wrong sign. `combinations()` gives the standard errors of
  contrasts, of the correlation and of the shares; `test`, `lincom` and `nlcom` stop
  with return code 321. `e(inference_joint_status)` is 4 and the display says it in one
  line. The default method keeps its `e(V)`.
- With controls, the choice between two squares for a two-match worker whose
  match difference has a single prediction no longer sees the worker's own
  outcomes through the fitted coefficients. On simulated panels of realistic
  shape the split-sample standard errors move by at most 0.002 per cent in
  the mean; without controls they do not change.
- Under `stayernoise(bound)` a variance estimate that is not positive is
  now recognized from the movers' part alone, which is replaced on its own
  before the stayers' part is added; the matrix behind the q = 1 interval
  follows the same rule. The stayers' part could hide such a value, and the
  reported variance was then far too small (a median of 0.23 of the true
  variance in 2.9 per cent of the draws of a sparse simulated panel, now
  1.54). The line under the table now names a component also where only the
  estimate behind the choice of the interval was not positive, as `estat
  inference` does. `stayernoise(independent)` is unchanged.
- With controls that vary within a mover's match, split-sample standard
  errors under `nuisance(joint)` now take the correction of the point
  estimate record by record. One leave-out ratio per match stood in for it,
  and on very small panels the variance estimate could then miss most of the
  true variance (0.13 of it in a three-worker example of an outside review,
  now 1.1; 0.10 to 0.20 for the firm variance on three panels of four movers,
  now 2.2 or more). On simulated panels of about 2,600 records the standard
  errors move by at most 0.7 per cent in the mean, and on one of 816 by 1.2,
  nearly always down. `stayernoise(bound)` now covers what the stayers add also
  where controls vary within movers' matches. No linear solve is added.
  Without controls, with `nuisance(fixedoffset)`, and where no control
  varies within a match, nothing changes.
- A unit on whose products the fitted controls have a large leverage enters
  the split-sample standard errors under `nuisance(joint)` with the full
  squared change of the estimate when its outcomes are replaced by their
  leave-out prediction; a term of order one over the number of records was
  missing. This takes three more solves where there is such a unit and
  matters on very small panels only (at most 0.03 per cent in the mean on
  panels of 816 records). Under `nuisance(fixedoffset)` the square leaves out how the
  unit moves the coefficients and can be too small; the help file says so.
- Split-sample standard errors with controls report the largest share of the
  variation behind a coefficient of the controls that one match or one stayer
  holds, and a line under the table warns above 10 per cent: the leave-out
  products of all movers then share that unit's error, and the variance
  estimate can be too small. No number changes. `e(split_panel_design)` has
  two more columns, `flagged_solves` and `control_share`, and the plugin
  interface moves to `component_split_api` 6.
- The numerical error of split-sample standard errors now covers every random
  input of the variance estimate. It covered the pair sum alone; on a
  simulated six-year panel of 2,684 units at 200 projections that was 5 to
  16 per cent of what the seed moves the estimates of the worker variance, the
  firm variance and the covariance by. The first term is now evaluated again
  without each of eight groups of projections, at 24 linear solves. On eight
  simulated panels the mean reported error at 200 projections is 0.8 to 1.2
  times the spread over 120 seeds for all four components. No estimate
  changes. The line under the table that names components with a numerical
  error above 5 per cent of the standard error appears more often on small
  panels. `e(split_panel)` has the new column `pair_error`, the part of the
  pair sum, `e(split_panel_design)` the new column `replicate_solves`, and the
  plugin interface moves to `component_split_api` 7.
- On a panel of at most 2,000 coefficients and 10,000 deletion units
  split-sample standard errors now rest on exact leave-out ratios and kernel
  entries. They do not change with the seeds or with `probes()`, and their
  numerical error is zero. They still depend on how workers and firms are
  numbered, as on every panel, which the numerical error does not contain
  (help `fevc`, "Numbering of workers and firms"). On a simulated panel of 766 coefficients the seed
  moved the four standard errors by 2 to 12 per cent before; the exact
  variance estimates are within 1.4 per cent of the mean of four runs with
  16,000 projections on six
  panels. The point estimate and its numerical MCSE do not change. At the
  limit the pass takes about 2 seconds more on two threads. A value given in
  `exact_limit()` replaces the 2,000, and
  `exact_limit(2)` gives the projections as before.
  `e(split_panel_design)` has the new column `exact_geometry`, and the plugin
  interface moves to `component_split_api` 8.
- The planning work of split-sample standard errors has a limit. On a network
  whose moves have very long detours only, as a ring of firms, this work grows
  with a high power of their length. Beyond the limit `inference(split)`
  returns the point estimates and says that the standard errors "need more
  planning work than allowed (long detours)", before the first projection. No path is cut
  and no other method is used. A ring with one mover between neighbours passes up to about 880 firms; simulated
  panels of the usual shape, with up to 6 million workers, stay well below
  the limit, and no number changes where the plan is allowed.
- With controls under `nuisance(joint)` the q = 1 interval of split-sample
  standard errors takes the variance of the leading score from the joint fit
  without each unit, and recentres the leading square with the same number.
  The variance used the leave-out factors of the worker and firm effects
  alone and was 0.1 to 5.5 per cent too low on simulated panels of about 2,600
  records, most with some 50 dummies on two periods; it is now 0.1 to 6.4 per
  cent above the truth there. In an example of the outside review with 12
  controls on 80 records the interval of the firm variance covers 99 in place
  of 91 per cent and is nearly twice as long; on three simulated panels of
  about 800 records the coverage changes by at most 0.1 points. This takes
  four more solves (`score_solves`, a new column of
  `e(split_panel_design)`); the plugin interface moves to
  `component_split_api` 9. Standard errors, intervals without controls and
  everything under `nuisance(fixedoffset)` are unchanged.
- Adding a constant to a control no longer changes anything that
  `inference(split)` reports. The variance of the leading score, and with it the q = 1
  intervals and the choice of the interval, depended on where a control has
  its zero: entering the calendar year in place of the year from 1 made
  intervals up to 52 per cent longer on a simulated panel of 816 records. Under
  `centering(none)` with controls all standard errors depended on it.
  The pass now takes the controls less their means. With
  `centering(none) nuisance(fixedoffset)` the estimate itself depends on the level
  of the controls, for every kind of standard error, and the help file says so.
- The figure behind the warning that a q = 1 direction rests on few units
  (`max_weight_sq` in `e(inference_intervals)` and `e(inference_leading)`) is taken over
  independent units with split-sample standard errors: over all observations of a
  mover's match, and of a stayer unless `stayernoise(independent)` is set. It looked at
  one observation of a stayer at a time and left out what a control adds within a
  match, and could be 20 times too small. The warning names matches and
  stayers. No estimate or interval changes.
- `twomatch(bound)` keeps only the larger of the squares of a worker's two matches where
  the estimate gives the two weights of the same sign, which needs no new
  condition on the errors. On simulated panels the standard errors of the
  worker variance and the sum fall by 0.2 to 1.1 per cent under the defaults, and by
  1 to 10 per cent with movers only or `stayernoise(independent)`; the mean
  variance estimate stays well above the true variance. Both squares are kept where a
  control varies within either match and in the q = 1 interval.
  `twomatch(symmetric)` does not change.
- With controls, the square of a two-match worker's wage change now rests on the
  coefficients of the fit without the worker. A control could take up the
  worker's own error, and in an example of an outside review the variance
  estimate of the sum was then 0.0003 of the true variance. Matches of workers
  with three or more matches take their single residual from the joint fit
  without the match. On simulated panels of realistic shape the mean standard errors
  move by 0.002 per cent or less, and by up to 0.2 where such matches have one
  prediction. Without controls nothing changes.
- With controls under `nuisance(joint)`, split-sample standard errors on panels
  with exact leave-out ratios (up to 2,000 coefficients) take the products of the
  errors of two matches from the kernel of the joint estimate, as the rest of
  the variance estimate does. In a design of an outside review with two noisy
  matches the variance estimate of the firm variance was 0.47 of the true variance and is 1.17
  now. On simulated panels of ordinary shape the standard errors fall slightly. Larger
  panels keep the products of an estimate with known coefficients; the help file
  says when that can be too small.
- The numerical error of split-sample standard errors now holds the noise of the
  stayers' own leave-out ratios, for the stayers with the most unusual outcomes. On a
  simulated panel of an outside review with one such stayer it was 1.5 per
  cent of what the seed moves the estimates by and is 92 per cent now. No estimate or standard
  error changes, no solve is added, and the memory it takes is below 3 MB. The help
  file says that the error does not hold the seed's effect on the weights of the
  correlation and the shares.
- The limit on the planning work of split-sample standard errors now bounds the
  predictions that are made for a pair of matches as well. Such a prediction
  uses at most 24 matches, or as many as the match's own larger set; a pair with
  longer detours only takes KSS's rule for pairs without such a prediction. The
  searches for these predictions count toward the limit. On simulated panels of
  up to 215,000 workers none had more than 17 matches, and no number changes.
- On small panels an exact check replaces the second search for a leading
  direction with a larger eigenvalue. Two searches can agree on a direction that
  is not the leading one: this happened once on 1,413 simulated panels with a
  mirror symmetry. A direction that fails the check has `q1_status` 8 and the
  component keeps the normal interval, as before. Larger panels keep the two searches.
- `inference(split)` reports the standard errors that exist where another
  component has none. The covariance of the worker and firm effects has no
  sampling error where all workers are at the same firms, and the firm
  variance has no variance estimate where all movers' wages stay the same. Either
  stopped the calculation of all standard errors. The component without one is
  now named under the table. On panels with projected leave-out ratios such a
  covariance had a standard error that was only noise of the projections; it is
  withheld there as well.
- On a panel on which the random projections add no noise to a component the
  native backend stopped with return code 498, with every `inference()`,
  because a check of the numerical standard errors took the sign of a
  rounding error for a disagreement. It returns the estimates now.
- The leading directions of split-sample standard errors beside controls are
  those of the estimate with the controls' coefficients fitted. For the firm
  variance and the covariance they are those from before on simulated panels; for
  the worker variance they differ with age squared on some two-period
  panels. The variance of the sum has a direction of its own where the worker and firm effects
  take up most of a control. Its share of the estimated sampling variance is in
  `e(inference_intervals)`, and above 10 per cent a line under the table says
  that the normal interval of the sum may be too short or skewed; the interval
  does not change. The q = 1 interval was tried for the sum in such cases and
  dropped: on 16 simulated panels with controls the normal interval covered 94 per
  cent or more, and the other one was only longer.
- A second search from another start checks that no direction has a larger
  eigenvalue than the one found. Where it finds one, or does not settle, the
  component keeps the normal interval, with `q1_status` 8 and a line under the
  table. On 180 simulated panels one of 1,620 directions failed the check, and on
  panels with a mirror symmetry two in a thousand. No number changes otherwise without
  controls. The second search takes about 3 to 4 per cent more work on a
  million records. The plugin interface moves to `component_split_api` 10.
  Repeat-measurement standard errors have neither change.
- On weakly connected networks, such as a ring of firms with one mover between
  neighbours, `inference(split)` reported point estimates with "return code
  498", or the status `TARGET_IDENTITY_FAILED`, though the standard errors were
  right to rounding. Two checks measured rounding against a small number that is left when
  large ones cancel: the variance of the sum in the one, a component and its
  remainder in the other. They now measure it against the large ones. The
  first is shared with repeat-measurement standard errors, which had the same
  failure on such networks, less often; no number that was reported before
  changes. Results that do fail a check have the status
  `INFERENCE_RESULT_REFUSED`, and the command says why in a sentence.
- After `inference(split)` with stayers in the estimate
  `e(inference_population)` is "movers and stayers", and `e(inference_deletion)`,
  `e(inference_kss_scope)` and `e(inference_frequency)` say that a stayer is one
  block, or one unit per observation under `stayernoise(independent)`. They named
  the movers alone, or single observations in either case. The column `Num. err.` of
  `estat inference` is described as what it holds, the numerical standard error of
  the reported variance. The three population results of the default
  repeat-measurement standard errors are "movers and stayers" as well under match
  deletion with stayers in the estimate, where they were "movers". No number
  changes.
- `stayernoise()` can change the kind of interval, though seldom, and the
  help file says so.
- Split-sample standard errors are usually larger than repeat-measurement
  ones, and each of the four variances is bounded on its own. The command takes 10 to 17
  per cent longer with them on large data and can need up to about one and a half times the memory on
  networks where every record is a mover's: in the benchmark of December
  20, 2026 the limit of 1.5 times was missed on two of ten synthetic
  graphs (1.53, 1.54), and the Veneto inputs needed 1.09 to 1.14 times.
  In the same benchmark the standard error of the covariance under
  observation deletion changed with the seed by 3.3 per cent on the
  two-year Veneto sample, above the limit of 3. The benchmark campaigns
  ran `inference(split)` by name; campaign 5 also checked the routing that
  is now behind the test switch below. [docs/SPLIT_INFERENCE.md](docs/SPLIT_INFERENCE.md) records the
  method's evidence and limits.
- Split-sample standard errors need an even `inferencedraws()` of at least
  4: the draws are used in pairs, and one pair gives no estimate of the
  numerical error. `inference(split)` stops with return code 198
  otherwise.
- With controls, split-sample standard errors describe the estimate that is
  reported: under `nuisance(joint)`, the default, the jointly fitted one,
  under `nuisance(fixedoffset)` the fixed-offset one. The
  repeat-measurement standard errors remain those of the fixed-offset
  estimate (`help fevc##assumptions`, condition 4).
- The split-sample pass accepts each of its solves by the complete residual
  of the model operator, and a solve for an exact row of the kernel that
  fails costs that row only; `e(split_panel_design)` has four more columns
  (`exact_units`, `deferred_solves`, `deferred_residual`,
  `accurate_residual`).
- Split-sample standard errors no longer depend on `nativethreads()` or
  on the memory budget: `nativethreads(1)` and `nativethreads(8)` give
  the same numbers bit for bit. Against the earlier numbers they move by
  rounding, at most 3.4e-9 relative.
- Split-sample standard errors no longer stop with "statistical queue
  exceeds solver admission" when a memory budget or few `probes()` leave
  the solver room for fewer columns than the pass's calls; the numbers are
  the same as without the budget.
- With split-sample standard errors the `q = 1` interval uses as the
  variance of the leading score the leave-out estimate, as KSS's own
  interval does, wherever it is positive and gives a positive definite
  matrix with the method's covariance and remainder variance; otherwise
  the larger of the method's own estimate and the leave-out one.
  Repeat-measurement standard errors keep the larger of the two. Normal
  intervals and `e(b)` do not depend on the rule. In
  `e(inference_leading)`, `var_b1_fitted` is the method's own estimate,
  `var_b1_leaveout` the leave-out one and `var_b1` the value used.
- `inference(split)` takes less time, and with the `cmg` preconditioner and
  controls under `nuisance(joint)` so do the other standard errors. The
  solves for the leading directions, the exact rows of the kernel, the
  replicates of the first term and the pseudo-noise share calls of the solver,
  and the further pass with fixed-offset units takes the solves that the point estimate
  made. No reported number changes. `docs/SPLIT_INFERENCE.md` has the times.
- `algorithm(auto) engine(generic)` no longer stops with return code 498 on
  a panel small enough for the exact calculation. It takes that calculation,
  as `engine(auto)` does, with the same numbers. 0.6.1 has the defect too.
- `inference(model)` asks for repeat-measurement standard errors with the
  lead-share rule by name. It is `inference(auto)`, number for number, as
  in 0.6.0 and 0.6.1.
- When `memorycheck(error)` refuses an attempt with standard errors by
  its memory forecast, the command prints a note instead of the failure
  block and reruns it as before; the reason names `memory_gib()` ("the
  calculation that carried them needs more memory than memory_gib()
  allows") instead of "stopped (RESOURCE_LIMIT)".
- An explicit `preconditioner(cmg)` with standard errors no longer stops
  with "the solved generation did not use CMG_FULL_V2" and reruns without
  them. The default numerical MCSE on the CMG route asked the plugin for a
  full-CMG receipt that this route does not produce; 0.6.1 had the same
  defect.
- `fevc` typed alone after an estimate redisplays the table and the notes
  under it from `e()` and leaves `e()` unchanged. In 0.6.1 it failed with
  r(100) and replaced the estimates with a failure record; without `fevc`
  estimates it is now r(301), as for `estat`.
- Two failures of the standard-error passes now say what to try: when the
  repeat-measurement variance model cannot be fitted, `inference(split)` or
  `inference(none)`; when the projection estimate of a match's adjustment is
  not positive, more `probes()` or `algorithm(exact)`. After a failure of
  `algorithm(exact)` itself, or of the standard errors beside it, the advice
  no longer names it.
- A constant added to every outcome (a wage in levels) no longer stops the
  standard errors of either method at an internal compatibility check
  while the point estimates run; a call that passed before is unchanged
  bit for bit. Stayers with hundreds of records no longer stop
  `inference(split)` at the same check.
- A design in which every worker is observed at every firm, where the
  covariance target is exactly zero, no longer stops the standard errors
  with `FULL_RESIDUAL_FAILED` in the search for the leading direction;
  0.6.1 had the same defect.
- New stored results: `e(inference_request)` (`auto`, `split` or `model`
  after those requests; it was set after `inference(split)` only).
  `e(inference_model)` and `e(inference_variance_fit)` name the method of
  the fit, `split_sample` or `repeat_measurement`. With split-sample
  standard errors `e(inference)` is `split`, the status is
  `FEVC_SPLIT_SAMPLE_SE`, `FEVC_SPLIT_SAMPLE_Q1` or
  `FEVC_SPLIT_SAMPLE_SE_PARTIAL`, and `e(split_panel)`,
  `e(split_panel_design)` and `e(inference_split_replaced)` hold the
  method's report.
- `estat inference` names the request and the method, and after
  split-sample standard errors lists the parts of every variance estimate.
  The notes of `inference(highrank)` now say "the lead-share rule" where
  they said "the default rule".
- An `inferenceseed()` outside [1, 2147483629] stops every request with
  standard errors with return code 198, the default and `inference(split)`
  included. 0.6.1 checked it under `inference(highrank)` and
  `inference(q1)` only.
- The test switch `FEVC_DEFAULT_INFERENCE`, in the environment or as a
  global macro: `model` makes an omitted `inference()` mean
  `inference(model)`; `none` keeps its meaning and wins. `split_first`
  makes `inference(auto)`, named or omitted, take the routing that was the
  default on this branch from December 18 to 20, 2026: split-sample
  standard errors where the request carries them, and otherwise
  repeat-measurement ones with the reason in `e(inference_split_reason)`
  and in a line under the table; a run with split-sample standard errors
  that stops is followed by one with repeat-measurement ones and then, if
  that stops too, by one without standard errors. It keeps that routing
  tested so that the default can be changed in one place
  (`docs/DECISIONS.md`, 2026-12-20).
- The help's Example 8 names `inference(model)`, whose numbers its text
  describes.
- New command `fevc_test`: the test of many linear restrictions on the firm
  effects of Kline, Saggio and Sølvsten (2020, Remark 6) on panels of any
  length, with their split-sample variance and the upper tail of the normal
  distribution. `equalgroups()` tests that the firm effects of groups of
  workers differ by constants only, `equalwithin()` that firm effects are
  equal within classes of firms. The sample is the leave-out set of `fevc`,
  for every group by itself. Controls enter both models and the correction
  leaves out whole matches and whole stayers, so the statistic is centred also
  with controls that differ between groups and with any dependence of the
  errors within a match or a stayer. A control that rests on one match or one
  stayer is refused, on larger panels whatever the seed. The variance takes the
  fitted coefficients of the controls as known, which can make it too small
  where a control rests on few movers: the output has the largest share of a
  direction of the controls in one worker, and above 0.1 the variance is
  divided by a ratio from simulations where that is below one. A match with one
  prediction enters the variance with the square of its leave-out residual or of
  its deviation from the worker's other matches, whichever is expected to be
  smaller. Where the statistic is rounding error, or
  the variance cannot be corrected for the controls, there is no z and no
  p-value and `r(withheld)` says why. `pairrule(kss)` takes the pair rules of KSS's
  supplement. On small panels nothing is random; on larger ones the output
  states the numerical error. The standard error depends on how workers and
  firms are numbered, on panels of any size. `predictionsets()` averages the variance over
  choices of the prediction sets, each with its own replacement of an estimate that is not
  positive (`r(replaced_sets)` counts them), which removes a part of this and lowers the rejection
  rate; one choice stays the default, because the average costs power on sparse networks (20 instead
  of 25 per cent on average in simulations). The test rejects fewer true hypotheses than its nominal
  level in the simulations, which is not a guarantee (`docs/RESTRICTION_TEST.md`).
  It needs a native plugin with split schema 11; no symbol is added to the
  plugin's interface, and no number of the other commands changes.

## 0.6.1 — 2026-11-18

The estimator, the standard errors, `e(V)` and the native plugins are those
of 0.6.0; the display, `inference(highrank)`'s search and the postestimation
commands change.

- One table of the components in every mode, with the same columns:
  estimate, standard error (blank for a `q = 1` component), the interval at
  `level()`, which interval it is (`normal` or `q = 1`, marked `*` when
  `inference(highrank)` or `inference(q1)` requested it) and the lead share,
  the leading direction's share of the estimated sampling variance (the
  statistic of the default rule; `>100%` above one; `.` for the variance of
  the sum). The heading states the rule ("q = 1 interval when the lead share
  exceeds 10%") or the request. 80 columns.
- `inference(highrank)` runs the leading-direction search, as the other two
  modes do, through the same request on every route (no native or plugin
  change), and keeps the normal interval of every component and `e(V)`. It
  now posts `e(inference_intervals)` and `e(inference_leading)`, with
  `e(inference_leading_request)` equal to `highrank`; its standard errors,
  `e(V)` and estimates are bitwise those of 0.6.0. The search costs about 55
  linear solves more with the default eight draws (about 90 in all where
  0.6.0 took 35); the display says how many components the default rule
  would report with the `q = 1` interval. The search never stops
  `inference(highrank)`: if the run that carries it stops, the command runs
  once more without it (the 0.6.0 pass, same intervals, `e(V)` and status),
  records status 7 (no direction) and `e(inference_leading_failure)`, and
  shows no lead share; an unresolved direction shows none either. As in
  0.6.0, highrank stops only when a normal interval is unavailable (on Mata,
  a component variance estimate that is not positive).
- No p-values (`P>|z|`) in the component display; `test` and `lincom` give
  them from `e(V)` when it is posted.
- At most a few lines under the table: what the lead share and the `q = 1`
  interval are, whether `e(V)` is posted and why not. The method text (the
  repeat-measurement sets, the fitted model for movers, the independence
  assumption), the Andrews-Mikusheva description and the effective-rank
  warning move to the new `estat inference`.
- New `estat inference`: per component the estimate, the normal-form
  standard error and interval, the `q = 1` interval with curvature, critical
  value and status, the interval reported and why, the lead share,
  `lambda1` and `lambda2`, KSS's Lindeberg statistic `max w_i1^2`, the
  effective rank and the convergence and solves of the search; then the
  method, its assumptions and the warnings that apply. After a fit without
  standard errors it says why there are none.
- The numerical MCSE is one line (two when needed) under the decomposition
  table in every mode, including `inference(none)`, with its largest share
  of a standard error (the normal-form one for a `q = 1` component); above
  10% it names the components and suggests more probes (`probes(2000)` or
  more). Exact leverages say that there is no numerical MCSE from
  projections. `estat diagnostics` keeps its method, status, conditional
  values and exclusions. The native exact and compressed point routes now
  display after the MCSE and the population metadata are posted, so their
  display shows the MCSE and the combined target population.
- No live progress by default: the native "Total elapsed | phase" lines,
  the prepared-sample, pruning and stayer lines appear under `verbose` only
  (the default shows the results, whose header and `estat sample` carry the
  retained sample and the exclusions). `nolog`, `nodisplay` and `quietly`
  are unchanged. The Stata stayer line fits in 80 columns, and the padding
  of the deletion-unit count is fixed.
- Help: Examples 1 to 3 show the command only; the new Example 8 walks
  through `estat decomposition, full`, `estat diagnostics` and
  `estat inference`. The help describes the table, the overrides, the cost,
  the MCSE line and its warning, and `estat inference`.

Earlier unreleased documentation changes:

- Help: Examples 6 and 7 show `inference(highrank)` (normal intervals and
  `e(V)`, read from `e(component_inference)`, on `ex2`) and `inference(q1)`
  (the `q = 1` interval and no `e(V)`, read from `e(inference_intervals)`,
  on the bottleneck of `ex4`). The help then said that the two overrides fix
  the interval, that `inference(highrank)` posts neither
  `e(inference_intervals)` nor `e(inference_leading)` (superseded above), that
  `algorithm(exact)` and an explicit `engine(compressed)` carry the
  standard errors only with `backend(mata)` (or `rng(stata)`), and that the
  Windows plugin passes native Stata qualification; it points to the
  standard-error document.
- `docs/repeat_measurement/` holds the method note of November 13, 2026,
  its control-term addendum, the prototype's code and aggregate results, and
  the unified standard-error document of November 16
  (`unified/se_unified_20261116.pdf`): the derivation, the implementation in
  0.6.0 and a comparison with the standard errors of KSS.

## 0.6.0 — 2026-11-14

- Rebuild all five plugins from common source `2082f209`. Mac arm64/Rosetta,
  SCC Linux and all 18 private Windows groups pass; Stata 15.1 full and
  installed-native qualification passes. Exact receipts and scope:
  `../native/repeat-measurement-20261115/manifest.json`.
- Preserve requested repeat-measurement inference on Windows explicit generic
  JLA with a diagonal preconditioner; backend, solver and point-only dispatch
  retain their existing choices. The failed first confirmation is retained.

- Support Stata 15 diagnostic tables beyond its legacy matrix-write limit,
  retaining every native RHS receipt on generic and compressed routes.

- Lower the minimum runtime to Stata 15, with compatibility for sort-state
  restoration, matrix limits and data preservation; retain runtime-specific
  Mata RNG identities. Scale exact symmetric eigensolves and select a
  reproducible direction for repeated eigenvalues.

- Report standard errors for the four components by default
  (`inference(auto)`); 0.5.2 reported point estimates only unless component
  inference was requested. They come from one method, the
  repeat-measurement model, under match and observation deletion: deletion
  units that share a worker-firm cell (a stayer's observations; under
  observation deletion also a mover's match of two or more observations)
  receive the sample variance of their outcomes; the remaining units
  receive a two-step fitted model (a scale on the ranks of leverage and
  match size times a quadratic in the standardised estimated worker and
  firm effects, limited to three standard deviations); the covariance is
  the KSS high-rank form, its quadratic part estimated from pseudo-noise
  draws passed through the estimator, plus a closed-form term for the pairs
  of units of one cell, reported without truncation. Available with
  `deletionid()`, both populations, controls under either nuisance mode,
  `targetweight()` and every `centering()` mode (under `centering(mean)`
  the pseudo-noise is centred as the outcome, so no fixed-mean
  approximation is made; under `centering(corrected)` the standard error is
  that of the mean-centred estimate), on the native and Mata backends with
  `algorithm(jla)` and on Mata `algorithm(exact)`. Under observation
  deletion with jointly estimated controls the native route adds an offset
  pass so that the control index is held fixed.
- One interval per component: the pass also finds the leading direction of
  every component (a Lanczos iteration, a few dozen linear solves) and the
  `q = 1` decomposition along it, and reports the normal interval or, when
  the direction carries more than ten per cent of the estimated sampling
  variance or the variance estimate is not positive, the Andrews-Mikusheva
  interval of KSS Section 7.1. A `q = 1` component has no standard error,
  `e(V)` is posted only when every component is normal, and the display
  explains which interval each component received. `inference(highrank)`
  gives normal intervals only and `inference(q1)` the `q = 1` interval
  wherever it exists; both are strict. `inference(none)` gives point
  estimates only, `inferencedraws(#)` sets the pseudo-noise draws (default
  8) and `inferencemodel(repeat_measurement)` names the method. New returns:
  `e(inference_intervals)`, `e(inference_leading)`, `e(inference_repeat)`
  and their scalars; new statuses `FEVC_REPEAT_MEASUREMENT_SE`,
  `FEVC_REPEAT_MEASUREMENT_SE_PARTIAL` and `FEVC_REPEAT_MEASUREMENT_Q1`.
- The rule was developed on simulations through the command (16 designs,
  both deletion modes, 32,000 fits) and then put to a registered
  confirmation on 20 new designs with tolerances fixed beforehand: the
  first run failed on the bookkeeping of one fit that returned point
  estimates; the second, with package, designs and tolerances unchanged,
  passed (40,000 fits; lowest coverage 0.930, mean 0.959;
  `docs/INFERENCE.md`). On three Veneto panels the default adds 24% to 30%
  to the time of the point estimates.
- With controls, the standard errors and the `q = 1` pieces include the
  estimation of the control coefficients to first order: the variance is
  that of the fixed-offset estimate under the noise of the
  control-adjusted outcome, its linear part from the influences projected
  off the controls with the realised within-unit products, its quadratic
  part from pseudo-noise transformed as the data are (under match deletion
  one further standard normal per unit and draw, from its own stream and
  counted in the random-number receipt). Both Mata routes and the native
  engine; no further linear solve. `e(inference_nuisance_omitted)` is zero
  with controls; without controls the term vanishes. In a development check
  on the designs where treating the coefficients as known falls short, the
  term raises the coverage of the variance of the sum from 0.904-0.920 to
  0.938-0.956 with the same outcome draws (26,000 development fits with
  controls, none failed). A registered confirmation of the plain command
  with controls in every one of 20 new designs passed (40,000 fits; lowest
  coverage 0.923, mean 0.960). Not covered: the joint estimate's additional
  term in the control index (with an index as large as the effects, the
  covariance under match deletion covers 0.918; under
  `nuisance(fixedoffset)` 0.948-0.962), error variances that move with a
  control inside a worker-firm cell, and coefficients the data identify
  poorly; `docs/INFERENCE.md` gives the formulas and limits.
- The default never changes the selected backend, algorithm or solver route,
  and a failed attempt is repeated without standard errors, so point
  estimates never depend on them. Not covered, with point estimates and a
  reason under the default and an error under `inference(highrank|q1)`:
  `project()` in the same call, observation deletion with a fixed offset or
  (native) frequency weights, `algorithm(auto)`, and `algorithm(exact)` or
  an explicit `engine(compressed)` without `backend(mata)` (or
  `rng(stata)`).
- Cost on the native backend: 35 linear solves at the default eight draws
  for the standard errors and a few dozen for the leading directions and
  the `q = 1` pieces, plus two per probe when controls stay in the operator
  under joint nuisance. On Mata `algorithm(jla)` the standard errors are a
  separate stage of about the cost of the point estimates. A mover-only
  request without controls runs on the generic engine when standard errors
  are attached.
- Native capability bits 18 and 19, variance-source code 4 and the
  diagnostic exports `vckss_rust_engine_leaveout_residual_diagnostic_v1`
  and `vckss_rust_engine_repeat_measurement_diagnostic_v1` are additive;
  `e(component_inference_receipt)` widens to 78 columns (39 to 64 the
  diagnostic of the pass, 65 to 78 the shape of the variances). The
  attachment's memory forecast is its own lifetime tally; the heap check on
  every executor covers the pass in its leave-out residual configuration,
  not separately the repeat-measurement variant. The Mata runtime build is
  `vckss-residual-se-api7`. Exact Mata results agree with an independent
  dense calculation under both deletion modes; the Rust core is covered by
  unit tests with independent oracles, dense end-to-end tests for match and
  observation units and a plugin-boundary test. All five distributed plugins now include the method and pass their
  source-bound platform qualification. Unsupported default requests return
  point estimates with an explanation.
- Removed: the experimental variance models of 0.5.2,
  `inferencemodel(target_lowess)`, `inferencemodel(structured_common)` and
  `inferencemodel(structured_leverage)`, and
  `inferencemodel(leaveout_residual)`, a development model never released;
  the options `inferencesimulations()`, `inferencebins()` and
  `inferencegramprobes()`, which served only them; and component inference
  with `project()` in one call (exact Mata in 0.5.2). A removed model stops
  with `INFERENCE_MODEL_REMOVED`, a removed option with
  `INFERENCE_OPTION_REMOVED` (return code 198), and `inference(highrank|q1)`
  with `project()` with `COMPONENT_PROJECTION_COMBINATION_UNSUPPORTED`
  (return code 498). `inference(highrank)` and `inference(q1)`, which in
  0.5.2 selected `target_lowess` without a named model, now use the
  repeat-measurement model. The statuses and returns that only the removed
  models produced (among them `FEVC_STRUCTURED_Q0_INFERENCE`,
  `FEVC_STRUCTURED_Q1_INFERENCE`, `KSS_HIGHRANK_INFERENCE`,
  `KSS_Q1_INFERENCE`, `STRUCTURED_INFERENCE_TUPLE_REQUIRED`,
  `INFERENCE_GRAM_TUPLE_REQUIRED`, `e(q1_inference)` and
  `e(structured_variance_summary)`) are no longer reachable
  (`docs/FAILURES_AND_RETURNS.md`). Their Mata and Rust machinery stays,
  unreachable from the command; their documentation is that of the tag
  `v0.5.2`.
- Fix: native failures in five helper files (present since 0.5.2) called
  programs private to `fevc.ado` and so stopped with "unrecognized" and
  posted no withholding status. The new package files `fevc__rust_abort.ado`
  and `fevc__post_failure.ado` serve every helper, which now posts its
  status and releases the native handle.
- The registered Stata suites and qualifiers keep the point-only default
  they were written for: `FEVC_DEFAULT_INFERENCE=none` is set where each
  starts (as a global in `run_all.do` and the Windows runtime driver, in
  the environment of the macOS and Linux qualifiers, the local CI runner
  and the portability job). `test_default_inference.do` checks the
  command's own default natively and in Mata and runs in the quick suite,
  both qualifiers and the installer verification; the macOS qualifier also
  runs the standard-error regression file on each architecture.
- The Monte Carlo harness for the default interval is in
  `tools/default_interval/` (designs, driver, aggregation, verdict, tests);
  compact records of every run are in `docs/default_interval/`. Its
  requirement `pandas` is pinned in `requirements/dev.txt`.
- Technical supplement: `docs/standard_errors/standard_errors.tex`, the
  pass the standard errors use, including the term by which the joint and
  the fixed-offset estimates differ.

## 0.5.2 — 2026-11-07

- Enable shared full-CMG point estimation and supported projection/component
  execution on Windows, including automatic routing and default numerical MCSE.
- Preserve the common unmodified CMG revision, explicit 128-level configuration,
  exact selection boundaries, and explicitly selected diagonal execution.
- Add bounded Windows qualification groups, source/binary-bound receipts,
  one/two-worker native tests, and fixed complete-command comparisons.
- Rebuild all five distributed plugins from the same source. Mac arm64,
  Rosetta x86-64, SCC Linux and private Windows native/installed checks pass.
  All 18 Windows groups and all 12 registered scientific/performance cells pass;
  qualification covers one/two Windows workers and excludes native Intel Mac hardware.

## 0.5.1 — 2026-11-06

- Adopt unmodified CMG 0.2.0, with an exact source pin and reproducible vendor
  checks. Preserve the established 128-level setting explicitly.
- Move the host pool, dynamic RHS queue, warm-start buffers and cancellation
  integration into FEVC, using public CMG construction and solve contexts.
- Apply the core workspace release profile to standalone native plugins,
  including link-time optimization and checked integer arithmetic.
- Account separately for CMG storage, FEVC batch buffers and host runtime
  allowances. Preserve pre-RNG admission and original-system certification.

- Change the covered package code, Mata CMG component, and adapted Rust CMG
  copy to MIT after permission from CMG's developers via Ioannis Koutis,
  confirmed by Johannes Schmieder on 2026-11-03. Preserve third-party notices,
  source pins, historical evidence, and the numerical implementation.

## 0.5.0 — 2026-10-14

- First public GitHub release of `fevc` for Stata 18 and 19.
- Installable runtime ZIP and repository catalogs for `github install` and
  `net install`, including macOS, Linux x86-64, and Windows x86-64 plugins.
- Includes exact and randomized point estimation, numerical MCSE, projections,
  and supported structured component inference, including pooled movers/stayers.
- Reuses the existing native binaries from `002205f2`. Windows is included at
  the owner's request; Windows Stata runtime testing remains pending.
- Updates version metadata, installation instructions, and source readability.
  Estimators, numerical tolerances, and inference assumptions are unchanged.

The development entries below retain their original dates and evidence scope.

## October 10, 2026 — pooled inference package adoption

- Update the help for small exact-Mata and scalable Rust/JLA component inference,
  independent stayers, structured variance models, and numerical failures.
- Rebuild all five plugins from `002205f2`, including pooled inference and bounded
  diagonal residual refinement. Mac arm64/Rosetta and Linux qualification pass.
- Adopt the Windows hosted build at the owner's explicit request; Windows Stata
  runtime testing remains pending with the owner. Authentication is unchanged.
- Bind package bytes, corresponding source and installation evidence in the
  [adoption manifest](../native/pooled-component-20261010/manifest.json).

## October 10, 2026 — diagonal solver residual refinement

- Refine Rust generic diagonal solves that miss the complete original-equation
  residual gate, with at most three corrections through the same solver.
  Preserve the acceptance threshold, passing-column arithmetic, hard failure
  on exhaustion, cancellation, and logical RHS/RNG counts.
- Include correction work and memory in numerical receipts and forecasts;
  test recovery against independent physical-row equations and a known solution.

## October 9, 2026 — pooled component inference development

- Add explicit structured pooled match inference to exact Mata and scalable
  Rust/JLA, with independent physical stayer observations, fixed nuisance
  offsets and separate type variance coefficients in a joint moment system.
- Preserve original sample/deletion units, frequency copies and pooled targets;
  distinguish individual intervals from joint covariance availability.
- Add native mixed capability, unit receipt V2 and early old-plugin rejection.
- Add dense oracles, public weighted regressions and a registered bounded
  assessment. Distribution and platform status remain in PLAN.md.


## October 9, 2026 — CMG replay, refinement and stayer reporting

- Reviewed/pushed `a8617882` aligns CMG_FULL_V2 replay with its posted phase
  gate and distinguishes original and included stayers in `estat sample`.
  Existing native payload identities are unaffected by A.
- Reviewed/pushed `eec825d6` uses an absolute warm-start refinement target
  matching the residual acceptance norm, with full-system certification
  unchanged. Add stopping-option and weighted-grid/hub regressions.
- Rebuild, qualify and locally adopt all five payloads from B. Registered
  Mac arm64/Rosetta thin/universal, SCC Linux job `7981653`, hosted Windows
  and private smoke/full checks pass; Windows cleanup and stopped state verify.
- Complete-profile validation, exact corresponding source and HTTP local
  fresh/replacement checks pass: 61 files, five hashes, new regressions,
  Mean-component checks and public Veneto automatic-batch projection per case.
  [The manifest](../native/cmg-defects-20261009/manifest.json) retains exact
  sources and qualification failures. Publish the qualified payloads at `13a98492`
  after owner approval. All four public `net`/`github` fresh/replacement cases
  pass on Mac arm64 with 61 files, five hashes, eight Mean cells and the public
  Veneto automatic-batch projection per case. The [exact public binding](../native/cmg-defects-20261009/evidence/packaging/public-install-binding-13a98492.json)
  records the published package source and unchanged B build identities.
  Frozen prior evidence remains unchanged. The [publication checkpoint](../native/cmg-defects-20261009/public-checkpoint.json)
  preserves the final source-check failure and successful 890-test rerun.
  No tag or release is created.

## October 9, 2026 (UTC) — Mean component native adoption

- Adopt and publish five qualified payloads at `66d0278b`: Mac at `b9f80ce9`,
  Linux at `63757839` and Windows at `240ad74d`, with actual source archives and exact-byte
  provenance. All expose component-centering API 1. Windows private smoke and
  full qualification pass after four authorized infrastructure repair cycles.
  Earlier failed attempts remain unchanged.
- Repair serial exact Corrected accounting by materializing the scalar total
  before checked addition, preserving final reconstruction and numerical
  gates. The new Windows binary contains this repair. Original Mac/Linux bytes
  are retained only for unchanged public routes under explicit compatibility
  review; their lower-level serial Corrected route remains outside reuse.
- Local HTTP fresh/replacement checks at `240ad74d` pass on Mac arm64 with all
  61 installed files, five plugin hashes and eight Mean-component cells per
  case. The published `66d0278b` package has public `net`/`github`
  fresh/replacement status PASS: four cases on Mac arm64,
  all 61 final files and five plugin hashes, and eight Mean cells per case.
  See [the public-install summary](../native/mean-component-20261008/evidence/packaging/public-install-66d0278b.json)
  and [exact binding](../native/mean-component-20261008/evidence/packaging/public-install-binding-66d0278b.json).
  Original platform qualification remains bound to each build source.
- Preserve all 22 exact-Mata availability-screen failures, native numerical
  sensitivity and prior calibration limitations. Native qualification does
  not establish general coverage. No tag or hosted release is implied.

## October 8, 2026 — Mean component inference candidate (historical checkpoint)

- Permit Mean (the default) and explicit None for `inference(highrank|q1)` on
  every existing supported tuple. Treat the observed retained physical-
  frequency working-outcome mean as fixed; report omitted mean-estimation
  uncertainty in output and `e(inference_centering)` /
  `e(inference_mean_omitted)`. Corrected inference remains unsupported.
- Center realized influence, exact-Mata variance-proxy and q1 leading/remainder
  terms. Retain native residual-moment fitting on unchanged residuals and
  leave Gaussian error probes uncentered; preserve raw q1 recentering and its
  remainder-identity gate.
- Add native `component_centering_api=1` without changing existing ABI
  structures. Existing combined exact-Mata requests support Mean; native
  combined component/projection requests remain unsupported for Mean and None.
  Each separate native attachment retains its own centering capability.
- Repair the shared native q1 remainder certificate for None and Mean: account
  for the independently computed signed normal-equation residual contributions
  of both accepted solves. Keep solver/arithmetic tolerances and all reported
  point, influence, covariance and interval values unchanged. The public
  remainder-identity diagnostic remains the raw discrepancy. This numerical
  repair is separate from the observed-mean statistical approximation.
- Complete independent algebra/source checks and the registered bounded
  assessment. Preserve all 22 exact-Mata primary availability-screen failures
  across three cells. The eight native primary cells have 100% interval
  availability and pass broad descriptive screens; separate fixed-outcome
  checks show material numerical sensitivity. See
  [the assessment](docs/MEAN_COMPONENT_INFERENCE_ASSESSMENT_20261008.md).
- Preserve new qualified Mac/Linux candidates, including installed Mean checks,
  without adoption while Windows is blocked after two source-build smokes.
  The prepared hosted-build alternative passed 81 offline tests and independent
  review. The owner approved the GitHub-hosted build, source-first publication
  and bounded private retry; preparation is underway. Windows remains
  unqualified, and the new candidates remain unadopted. Earlier receipts and
  statistical failures retain their scope. No general coverage guarantee,
  tag or hosted release is claimed.

## October 7, 2026 — Mean projection covariance

- Permit Mean (the default) and None with `project()`; Corrected remains
  unsupported. At this checkpoint component inference still required explicit
  None, including combined requests; the October 8 entry extends that scope.
- Center only the projection variance-proxy outcome factor using the retained
  working-outcome mean weighted by frequency mass. Target/projection weights
  do not redefine this mean. Projection coefficients and naive covariance
  remain unchanged. Mean does not correct estimated-mean bias.
- Add native projection-centering API 1 to distinguish matching development
  builds from previously adopted point-centering plugins. Previous native
  receipts do not qualify Mean projection.

## October 7, 2026 — Mean centering by default

- Make `centering(mean)` the default for both exact and JLA. Explicit
  `centering(none)` reproduces the former default; Corrected remains opt-in.
- At this checkpoint, keep active inference/projection unsupported with
  Mean or Corrected (projection support is extended above). These requests
  need explicit `centering(none)`; omitted centering does
  not select an inference-specific exception. Update help and examples.
- Preserve estimator formulas, MCSE conventions, native interfaces and
  historical source-bound evidence.

## October 6, 2026 — small outcome-centering implementation

- Add `centering(none|mean|corrected)` to exact/JLA point estimation in Mata
  and matching Rust builds. None is the initial default, superseded by the
  October 7 change above. Mean changes only the bias-correction outcome factor
  using the retained frequency-weighted mean.
- Corrected exact reuses fit/inverse/deletion work and adds one shared system.
  Corrected JLA reuses the full leverage pool and two equal halves, requiring
  even probes of at least four. No additional random pool or target solves.
- Mean MCSE treats the observed mean as fixed. Corrected returns Mean's
  MCSE/covariance and excludes uncertainty in the added increment. Off is
  unavailable/missing; enabled exact MCSE is zero.
- Record `e(centering)` and `e(mcse_centering)`. Reject active centering with
  inference/projection before RNG; correction failures do not change modes.
- Add centering API 1 without changing existing ABI structures. Refresh the
  four Mac/Linux plugins after full platform and explicit Rust centering
  qualification. Owner-authorized source/docs and four payloads are committed
  and pushed on October 7. The Windows hosted build passes after a local C
  identifier rename for MSVC; two private runtime attempts fail. The owner then
  requests adoption of the exact Windows build for manual testing. Its plugin
  is updated with centering API 1; runtime qualification remains pending.
  No release is implied. See
  [the centering guide](docs/CENTERING.md) and [native provenance](../native/README.md).

## September 30, 2026 — consistent MCSE stored results

- Make `e(mcse)` the selected numerical diagnostic, all-probe by default,
  with matching mode, method, status and availability. The `mcse` row of
  `e(results)` and legacy general aliases report the same vector.
- Add four-target raw/usable `e(mcse_cov_raw)` and `e(mcse_cov)`; preserve
  conditional calculations in the explicit developer `e(mcse_conditional)`.
  Off and unavailable diagnostics remain missing; exact all results are zero.
- Align display, diagnostics, examples, help and active exporters with the
  canonical returns. Preserve point/RNG contracts, numerical calculations,
  native ABI and binaries.

## September 30, 2026 — numerical MCSE interface follow-up

- Default `mcse(all)` reports approximate all-point-probe numerical MCSE;
  `mcse(off)` omits additional work and display. `numericalmcse()` remains an
  alias, and conditional MCSE remains a developer option.
- Supported projection/inference requests may accompany main-point MCSE.
  Their extra results receive no MCSE.
- Native numerical V2 preserves point executors, adds separate replay work,
  and enables existing Windows point routes in source. Exact-artifact platform
  qualification and binary adoption are recorded separately.
- Refresh all five plugins after Mac/Rosetta, SCC Linux and exact hosted
  Windows/private Stata installation and runtime qualification. Preserve
  original development receipts through a recorded source compatibility review.

## Mata all-probe MCSE performance — 2026-09-30

- Batch analytic copy derivatives, prepare bounded panel gathers, and use quad
  reductions and crossproducts for target folds and whole-probe replay scores.
  Allocate observation folds only for the observation/stayer portion.
- Replay up to eight admitted directions and batch compressed cursor state
  management while retaining the original per-probe RNG calls. Increase Mata
  admission reserves for the bounded buffers and fixed copy-fold weights.
- Preserve point/conditional results, scientific gates, RNG and caller state.
  The private Mata module advances to API 4; the public syntax and native
  numerical V1 interface are unchanged.

## All-probe MCSE performance — 2026-09-30

- Load native covariance validation through a small Mata module. Replay up to four existing directions per solve in Rust and Mata, reuse scratch, pack Counter-V1 words, fuse observation RHS/pullbacks, cache target predictions and allocate observation derivatives only when needed.
- Preserve point/conditional results and RNG semantics; failed batches retain explicit attempted, completed and certified work counts. Calibration, performance and local native reruns are recorded separately.

## Opt-in all-point-probe numerical MCSE — 2026-09-29

- Add `numericalmcse(all)` with separate conditional, signed leverage and raw/usable all-probe covariance, two logical target folds and bounded-memory original-probe replay. Preserve point estimates, conditional MCSE, RNG and scientific gates.
- Add Mata and versioned native request/result/RHS/work transport, typed diagnostic unavailability, memory charging and caller-state checks. No numerical covariance is posted in `e(V)`.
- Qualification remains in progress; see `docs/ALL_PROBE_MCSE_STATUS.md`. Distributed binaries, releases and CI policy are unchanged.

## Installation, timer and interrupt-check repairs — 2026-09-29

- Add `fevc__native_threads.ado` and `fevc__control_failure_post.ado` to the
  repository-root install catalog. From `08c51adc` until this repair, a fresh
  `net install` from `main` omitted them and every estimation stopped with
  `INVALID_NATIVE_THREADS`. The root catalog is now rendered from the portable
  manifest, and a test compares the two byte for byte.
- Stop clearing or reusing Stata timers that are in use; the Mata routes
  previously reset timers 85–99. Profiling borrows only idle timers and
  releases them on success, error and Break. Without a free timer, estimation
  continues and the affected timing fields, such as `e(fit_seconds)`, are
  missing. A session with the previous Mata runtime loaded must run `discard`
  or restart Stata.
- Reject an excess marked row in the native C transport before writing it.
  Rust model-operator loops check for interruption once per 4,096 elements
  instead of testing every element; results are bitwise identical, and the
  recorded command screen took 4.2–26.6% less time. The current payloads,
  built from `eec825d6`, include both changes.
- Run Rust CI's stable jobs on stable Rust and select 1.85.1 in documented
  local commands. Tests no longer depend on the checkout's branch, and
  history-bound audits skip on shallow clones unless `FEVC_REQUIRE_HISTORY=1`,
  which source CI sets. See [the repair record](docs/REVIEW_FIXES_2026-09-29.md)
  and [interrupt chunks](docs/INTERRUPT_CHUNKS_2026-09-29.md).
- October 9 follow-up: remove the unused `vckss__timer_seconds` Mata helper.
  Two Stata test harnesses read their own timers with `timer_value()`.

## Direct control-basis certification — 2026-09-27

- Certify the final canonical controls from an independent inverse/reconstruction
  residual in Mata and Rust. Preserve anchor decisions, coefficients, samples,
  rank/residual gates, and the downstream accuracy ceiling.
- Add shared high-precision error-bound fixtures and a public age/year-control
  regression covering exact and JLA, both supported match populations,
  coordinate changes, target weights, and an independent OLS oracle.
- Native layouts are unchanged; Mata runtime identity advances to API 25.
  Qualification of rebuilt binaries is recorded separately.

## Repeated-eigenvalue rotation ties — 2026-09-27

- Preserve signed zero when selecting Jacobi rotation direction. This resolves
  stagnation in repeated eigenspaces while retaining the 128-sweep limit,
  residual thresholds, spectral error bounds, and identification checks.
- Add a failing-then-passing 21-dimensional analytic-spectrum regression and
  twenty coordinate permutations. Preserve nested exact-estimator failure
  details so future numerical refusals identify their underlying cause.

## Frozen subsample boundaries — 2026-09-26

- Keep combined mover–stayer samples and stayer counts inside the requested
  `if`/`in` sample in both Mata and Rust dispatch. Excluded rows, including
  rows with missing values, cannot enter through a missing logical indicator.
- Stabilize JLA stayer ordering in both dispatch paths against incidental Stata sorts so fitting
  selected rows agrees with fitting the same rows as a separate dataset.
- Add paired subsample/compact-data regressions for exact and JLA, controls,
  weights, pooled deletion IDs, graph exclusions, and caller restoration.
  Preserve deletion-unit mover eligibility and missing-input failures within
  the requested match sample. Compiled plugin files are unchanged.

## Original deletion-unit mover eligibility — 2026-09-26

- Count original declared match blocks for match-mode mover eligibility and
  fixed-point support, including parallel blocks at pooled model employers.
  Keep effect IDs separate from deletion IDs and freeze one-block stayer
  eligibility before physical-observation augmentation. Default match and
  observation-mode populations retain their meanings.
- Apply deletion-unit support in Mata and Rust, including final graph
  certification and supported match-component/projection inference. Native
  readiness bit 15 protects users with older plugins: automatic requests may
  use Mata, while strict requests require the updated plugin.
- Add literal-refit, weighted/control, JLA, sample/partition, restoration,
  failure and focused correlated-block Monte Carlo regressions.

## Applied help and example data — 2026-09-22

- Shorten the help, place a runnable example first, explain the leave-out sample
  and main options, and group advanced options by purpose. Refer technical
  discussion to the companion paper and existing implementation guides.
- Add `fevc, simulate_data(ex1)` through `ex5`, with readable installed source,
  true realized variance components, seed control for random examples, explicit
  data replacement, RNG restoration, and data rollback on failure. Keep all
  five clickable examples and their data-restoration behavior.

## Command-wide runtime progress — 2026-09-19

- Label one command-wide wall clock as `Total elapsed`, spanning Stata and
  native work, with a completion line after successful cleanup.
- Show leverage and target probe counts together, marking targets pending
  until they begin. Preserve throttling, quiet modes, and older plugin support.

## Rust runtime reporting — 2026-09-18

- Add default sample, planning, memory, and coarse phase/probe progress messages.
- Add `nolog` and `verbose`; respect public `nodisplay` and `quietly` while
  preserving memory warnings, errors, and all estimator decisions.
- Add an optional synchronous reporting ABI with caller-thread-only Stata
  output, bounded stack storage, and unchanged legacy entrypoints. Older
  compatible binaries continue estimating without live reporting.


## Package-prefixed helper filenames — 2026-09-18

- Rename all 28 shipped `_fevc*.ado` helpers and their entrypoints to
  `fevc__*.ado`, keeping SSC runtime files in the package's `f/` directory.
- Preserve public commands, numerical code, private backend identities and
  native plugin filenames. Update maintained callers, package inventories,
  tests and qualification tooling together; ship no old-name wrappers.
- Before upgrading an older development installation, uninstall its registered
  package, install the current package, and restart Stata. `replace` alone
  leaves obsolete helper files behind. See the installation guide.

## Symmetric stayer population options — 2026-09-12

- Default to `stayers(both)` for observation and match deletion. Observation
  deletion keeps its existing full retained population and physical-row
  corrections; it does not use the match/stayer mixed correction.
- Make explicit `stayers(movers)` exclude original one-firm workers in both
  modes. This intentionally changes explicit observation/movers calls from
  earlier prereleases; omission or `stayers(both)` retains the prior population.
- Preserve native ABI and raw receipts; reconcile public population, option
  presence and pre-graph exclusion counts independently. Correct display and
  `estat sample` so observation/both is not described as mixed deletion.
- Qualify supported point/projection surfaces without changing solver kernels,
  tolerances, inference algorithms, fusion, installed binaries or paper figures.

## Observation/match solver symmetry — 2026-09-12

- Share degree-four full CMG, thread-aware batching and the ordered unfused
  queue beneath eligible observation and match JLA point estimation. Preserve
  the separate statistical probes, deletion units and correction formulas.
- Add generic-route pool, output and construction-peak accounting; preserve
  optional budgets, phase-specific residual gates and cancellation/reuse.
- Test both modes on repeated-match and weighted mixed-degree fixtures across
  eight thread counts. Keep controlled/inference capabilities and fusion
  unchanged. See the [implementation report](docs/DELETION_SYMMETRY_2026-09-12.md)
  for source-bound qualification and bounded comparison evidence.

## Thread-aware full-CMG batching and queue — 2026-09-12

- Integrate the tested k=2 automatic batching policy for full CMG, scaling
  leverage/target widths with permitted native threads and probe counts.
- Drain independent scalar RHSs through an ordered workspace queue. Preserve
  output/error order, cancellation, complete residuals and scalar refinement.
- Admit selected fallible workspace pools and checked queue storage before
  probe RNG; preserve omitted/explicit memory policy and frozen ABI layouts.
- Keep fused RHS experimental and outside normal builds. Other solver routes,
  public options, statistical targets and default tolerances are unchanged.
- Qualify exact runtime source on Mac arm64/Rosetta and SCC Linux, plus the
  integrated package and clean installs. Record evidence and limitations in
  the [integration report](https://github.com/johannes-schmieder/fevc/blob/ffca8b5cfc0ff8c495923c00d93ca292528e57d9/fevc/docs/BATCH_QUEUE_2026-09-12.md).

## Exact degree-four full CMG — 2026-09-11

- Eliminate degree-four workers through their exact weighted Schur clique in
  the full-CMG route; retain generic/inference routing and higher-degree stars.
- Charge a checked conservative edge bound before construction and preserve
  optional-memory, residual, RNG, cancellation and lifecycle contracts.
- Add independent weighted Schur and edge-forecast regressions. Selected
  1.6m/6.4m SCC checks pass; see the [development report](https://github.com/johannes-schmieder/fevc/blob/ffca8b5cfc0ff8c495923c00d93ca292528e57d9/fevc/docs/DEGREE_FOUR_CMG_2026-09-11.md).
- Leave scheduling, smaller aligned batches and fused RHS experimental rather
  than assuming their earlier gains compose with the reduced graph.

## Control preparation with 256 lanes — 2026-09-10

- Register the owner AKM example in the manual inventory, restore the frozen
  historical README bytes, and regenerate parity wording from its JSON source.
- Increase only Mata's compensated control-product block to 256 lanes; retain
  the error coefficient, estimator, tolerances, selection and native arithmetic.
- Price control preparation before allocation and in the generic solver's
  overlapping resource forecast. Advance the Mata runtime to API 24 and the
  resource runtime to API 12 so older loaded implementations are rejected.
- Preserve real control-preparation UserBreak as return code 1, clear estimates
  and run ordinary caller-state cleanup; do not report a runtime mismatch.
  Preserve the captured ordinary exact-Mata return code as well as JLA's.
- The [follow-up validation](https://github.com/johannes-schmieder/fevc/blob/ffca8b5cfc0ff8c495923c00d93ca292528e57d9/fevc/docs/CONTROL_LANES_256_2026-09-10.md) records
  passing audits, arithmetic/invariance/lifecycle/memory gates, integrated
  Stata checks, Rosetta coverage and measured 64/256-lane comparisons.

## Certified control basis — 2026-09-10

- Certify the selected anchor and its predecessors while preserving the global
  maximum, semantic order, eligibility rule and all numerical gates.
- Retain Rust Neumaier sums; add compensated Mata canonical cross products and
  explicit product, second-order summation and underflow error bounds.
- Preserve control-Gram inverse failures as public control-basis ambiguity with
  measured cause detail; add specific troubleshooting and independent oracles.
- Advance only Mata runtime identity to API 23,
  `vckss-api23-certified-control-basis`; command and native layouts are unchanged.
- Validate the original 50,000-row AKM example through Mata, Rust and automatic
  routing, with local arm64/Rosetta qualification. The
  [checkpoint report](https://github.com/johannes-schmieder/fevc/blob/ffca8b5cfc0ff8c495923c00d93ca292528e57d9/fevc/docs/CONTROL_BASIS_REPAIR_2026-09-10.md) records unrelated
  aggregate-audit failures and remaining large-control Mata performance cost.


## Optional memory budgets and measured preparation — 2026-09-10

- Remove the public 4-GiB default. Omission forecasts without memory-based
  execution changes; explicit budgets default to warning and support error/off.
- Refine CMG forecasts from the constructed solver and selected phase batches;
  separate expected allocations from conditional refinement reserve.
- Measure Rust preparation allocations, remove duplicate/wrong-solver CMG
  charges, and remove fixed historical RSS allowances from public Mata forecasts.
- Add versioned native policy/forecast transport and bump changed Mata runtime
  identities. Legacy native entrypoints keep their strict numeric behavior.

## Direct residual Gram candidate — 2026-09-08

- Use half the centered residual-probe moment covariance for the current Gram
  calculation, default 2,048; add `inferencegramprobes()` separately from the
  unchanged 200 point probes. Preserve model, positivity, rank and q safeguards.
- Add V4 augmentation with an explicit count, preserve V1–V3 native semantics
  and the V5 result layout, and reconcile the chosen count throughout Stata.
- Retain historical calibration failures and document approximate-inference
  limitations under `inference_completion_v1.json`. No release is included.

## Unified-fitter candidate — 2026-09-07, not qualified

- Use the residual-moment fitter for both observation and fixed-offset match
  component inference. Match residuals and FE projection use one weighted
  aggregate per declared match; regression mass is not independent replication.
- Reduce only outcome-free redundant variance predictors, preserving the
  model span and existing conditioning and positivity safeguards.
- Add V3 augmentation entrypoints, retain V1/V2 semantics and V5 result layout,
  and report actual match Gram work instead of inapplicable cross-fit metadata.
- Bounded development comparisons, final native/Stata qualification and the
  companion-paper update remain pending; old coverage passes do not transfer.

## Individual-inference candidate — 2026-09-06, not qualified

- Increase the pre-RNG public match-q0 spectral budget from 128 to 512
  iterations to certify near-tied diffuse modes. Keep match q1 at 128,
  observation at 512, JLA probes at 200 and every residual gate unchanged.
  Saved-draw numerical checks pass; the original scientific FAIL remains.
- Attach the small residual-moment variance fitter to explicit observation
  inference. Retain match cross-fitting, the exact Mata family, point-only
  defaults and 200 JLA probes; introduce no new user option.
- Add V2 augmentation/V5 result transport with separate q0 target and joint
  covariance statuses. Withhold invalid joint matrices without suppressing
  computable individual intervals. q1 never posts a Gaussian `e(V)`.
- Report actual variance-fit, Gram, solver, memory and Counter diagnostics;
  use outcome-free observation ordering and document finite-probe ties.
- Add native/Stata regressions and a source-bound default-setting experiment.
  Fresh validation, platform qualification and release promotion remain pending.

## 0.5.0-rc.1 — 2026-09-05

- Prepare the first fixed-offset match inference release candidate. Match q0
  and eligible one-mode q1 are explicit, approximate structured-model options;
  they omit nuisance-control estimation uncertainty. Point defaults are unchanged.
- Retain the corrected observation-q1 confirmation failure and calibration
  warning. No scientific cutoff is waived and no new coverage claim is made.
- Synchronize public version identifiers. The owner requests a complete native
  installation payload for macOS arm64/x86_64, Linux x86_64 and Windows x86_64.
  Platform qualification and exact-artifact installation must finish before
  that payload is accepted; version assignment alone is not a public release.

## Explicit fixed-offset match inference — 2026-09-05

- Expose the separately confirmed grouped q0 and eligible q1 kernels through
  explicit Rust generic-JLA/Counter-V1, match deletion, fixedoffset nuisance,
  mover-only population, structured model and diagonal/CMG options. Preserve
  point defaults, declared match IDs, target mass and frequency semantics.
- Add an explicit match augmentation entrypoint and additive V1 unit receipt
  without changing the frozen statistical-result ABI or estimator formulas.
  Reconcile and display independent/effective match counts, mass share,
  leverage, maker denominator and omitted nuisance-estimation uncertainty.
- Preserve target-specific q1 withholding and structural fail-closed behavior.
  Add native, public Stata, corruption, copy-equivalence and clean-install gates.
- Record the owner-approved integration scope. The corrected observation-q1
  confirmation remains FAIL with a known calibration shortfall; no new
  simulation, scientific waiver, release or binary distribution is implied.

## Q1 inference repair — 2026-09-04

- Correct maximal curvature to use the leading variance, not its square root,
  and certify q1 covariance using a dimensionless correlation determinant.
- Align Mata recentering with the raw leave-out leading product and check its
  direct remainder identity. Component point estimation is unchanged.
- Add target-specific q1 availability, native result ABI V4, missing Stata AM
  endpoints and status diagnostics, actual critical-draw/solve accounting,
  and explicit rejection of partial exports through legacy result interfaces.
- Diagnose historical covariance-target failures without suppressing valid
  worker, firm, or total intervals. Preserve historical receipts and require
  fresh q1 qualification.
- Describe fixed-offset match inference as approximate uncertainty that omits
  nuisance estimation, not proven conditional inference given estimated controls.

## Internal fixed-offset match q1 foundation — 2026-09-04

- Register the separate grouped `q=1` construction after the accepted q0
  development result. The raw leave-match product recenters one leading mode;
  the structured aggregate-match variance fit is used only for covariance and
  studentization.
- Add independent frequency-expanded physical-block and collapsed-scalar
  dense oracles for the leading eigenmode and score, raw recenter, direct
  rank-one remainder, physical-to-scalar kernel compression, and joint
  leading/remainder covariance under four within-match covariance patterns.
- Extend only the internal Rust attachment to grouped `q=1`, using the existing
  KSS/Andrews--Mikusheva maximal-curvature critical radius and ellipse-image
  map. Diagonal and CMG routes preserve the point estimate, Counter-V1 batch
  invariance, complete-system residual gates, and typed null-signal and
  delete-match failures.
- Keep the parser, plugin ABI, Stata returns, automatic routing, and public
  capability registry unchanged. Numerical success remains distinct from a
  target having one dominant mode and a diffuse remainder; no concentration
  cutoff or grouped q1 campaign is introduced.
- Record a pre-result registration amendment that corrects only the notation
  distinguishing population plus-trace variance from the realized-influence
  minus-trace covariance estimator.
- Register the first bounded q1 development campaign before any outcome is
  inspected. Its target-specific contract treats worker, firm, and total as
  eligible only in one-mode cells with a diffuse remainder; the deliberately
  multi-mode covariance target remains outside the coverage claim.
- Add a source-bound 14-cell generator, high-resolution outcome-free design
  preflight, production Counter-V1 critical-value execution, atomic Python
  manifest/task/aggregate receipts, adversarial validators, and one-core SCC
  build/task/aggregate launchers. These remain internal development tools and
  do not change the parser, plugin ABI, Stata surface, or point estimator.
- Record the clean-source 56-row local tiny pipeline and the exact-source
  one-core SCC Linux build/task/aggregate smoke. Both reconcile completely;
  this authorizes only the frozen bounded q1 development profile, not a
  scientific coverage claim or public match-inference route.
- Complete the frozen 280-task, 22,400-attempt q1 development profile at exact
  source `c4e9f36` and retain its untuned `FAIL` decision. Equal-mass
  structured-common and leverage-only cells miss the registered 0.98 success
  rate, and structured-common worker coverage among successful fits is
  `0.9820`, just outside the frozen upper tolerance. Unequal-mass q1 cells,
  the diffuse q0 comparator, mild-omission gate, severe-omission limitation,
  multi-mode exclusion, weak/null withholding, numerical identities, and the
  complete scheduler/output inventory otherwise behave as registered. This
  blocks confirmation, a larger experiment, and public q1 match routing until
  a separate bounded diagnosis; it changes no production or public code.

## Internal fixed-offset match q=0 foundation — 2026-09-04

- Add an internal-only Rust generic-JLA `q=0` attachment that conditions on
  the full-sample estimated control offset and treats each declared match as
  one collapsed scalar inferential observation. Positive integer frequency
  weights remain regression mass rather than independent inference copies;
  target mass remains separate.
- Register and test the exact scalar-collapse identities against independent
  original-row block-maker and collapsed-scalar dense oracles, including
  whole-match deletion, point correction, zero-block-diagonal kernels, and
  Gaussian covariance under unrestricted within-match dependence.
- Fit the primary structured aggregate-match variance model from outcome-free
  ranks of match leverage, the three primitive target diagonals, and match
  regression mass, while retaining leverage-only sensitivity results.
- Keep the path outside the parser, plugin ABI, Stata returns, and automatic
  routing. At this q0 checkpoint grouped `q=1`, eligible stayers,
  joint-nuisance uncertainty, and every public support claim remained staged
  pending separate evidence.
- Register the first bounded q0 campaign with semantic Counter-style seeds,
  outcome-free target-specific regime checks, exact source/file bindings,
  atomic per-task outputs and receipts, complete attempt classification, and
  frozen coverage/misspecification gates. Its tiny and one-task SCC profiles
  are execution checks only.
- Generate physical-row errors under independent, common-shock, serial, and
  equal-aggregate-variance covariance shapes while making the correct
  aggregate variance exactly affine in the structured model's normalized
  match-mass midrank. Controls vary within matches before fixed-offset removal;
  that cell is diagnostic and not coverage-eligible.
- Pass the campaign's complete 14-task local tiny pipeline and its clean-source
  one-core SCC Linux build/task/aggregate smoke with exact manifest, binary,
  receipt, scheduler-accounting, and output-inventory reconciliation. These
  are execution checks only.
- Complete the frozen 280-task, 22,400-attempt development profile at exact
  source `c26a7ee`. All registered gates pass: correct-model coverage is
  `0.9325`--`0.9775`, empirical-to-estimated SE ratios are
  `0.9324`--`1.0437`, mild omission passes, severe omission visibly
  invalidates the total interval, and weak/null failures remain typed and
  fully counted. This accepts the internal q0 foundation for a separate q1
  derivation/oracle slice; it does not expose or promote match inference.

## Structured observation-inference promotion — 2026-09-04

- Promote only the explicit Rust generic-JLA/Counter-V1 observation-deletion
  `q=0` and eligible one-mode `q=1` structured capabilities after the clean
  preregistered V5 confirmation passed every frozen scientific, spectral,
  execution, and inventory gate. Point estimation and automatic/default
  inference routing are unchanged.
- Keep `inferencemodel(structured_common|structured_leverage)` as the sole
  explicit structured-model selection. Do not add an unrestricted-KSS alias,
  redirect exact Mata requests, or admit match deletion, eligible stayers,
  nonunit frequency weights, within-match dependence, or general `q>1`.
- Expose supported-capability, selected-reference, population, variance-model,
  and asymptotic-scope metadata. The default display and `estat diagnostics`
  show target-specific leading, remainder, mode-weight, and influence
  concentration together with prominent misspecification warnings.
- State that `q=0` needs diffuse spectral and influence contributions and
  `q=1` removes one leading mode but needs a diffuse remainder. A completed
  calculation is not evidence that these conditions hold, and no post-hoc
  concentration cutoff or automatic `q` choice is introduced.
- Preserve typed atomic withholding for weak/null, nonpositive-covariance,
  unidentified, singular, nonconverged, malformed, or inadmissible requests.
  Severe omitted variance drivers can invalidate inference without changing
  the established component point estimates.
- Carry V5 scientific claims to the promotion source only through the recorded
  compatibility review and exact-source native/Stata qualification. No release,
  tag, binary distribution, or version change is implied.

## Structured component q=1 correction — 2026-09-03

- Keep every component point estimate unchanged, but recenter the explicit
  Rust q=1 leading square with its raw observation leave-out mode variance
  product. The positive cross-fitted structured variance vector now enters
  only joint covariance estimation and studentization.
- Add a fail-closed direct-remainder identity, result ABI V3 diagnostics for
  the raw recenter and critical-draw count, independent critical-value and
  ellipse-image numerical oracles, and a 100,000-draw public q=1 minimum.
- Register the corrected factorized moderate-dimension campaign before new
  coverage evidence. At that historical checkpoint the structured routes
  remained experimental pending the later V4 diagnosis and V5 confirmation;
  they were never unrestricted-heteroskedastic KSS inference.
- Record the clean source-bound V3 smoke and 20,000-attempt development run.
  The correction satisfies its direct-remainder identity, but the oracle t8
  firm cell at dimension 64 still covers 0.972 and fails the frozen gate;
  confirmation and promotion therefore remain withheld.

## Projection inference repair — 2026-09-02

- Replace the biased centered observation proxy with uncentered cross fitting
  and a symmetrized block identity for unrestricted within-match covariance.
  Exact Mata and sparse Rust/JLA now honor the default match-deletion
  mover/stayer partition; explicit observation deletion remains supported.
- Projection slopes are location-normalization invariant. The automatic
  intercept is normalization-dependent under last-firm-zero grounding.
- Replace the repetitive default result display with one additive table that
  jointly reports plug-in values, estimated bias, KSS-corrected values, and
  corrected outcome-variance shares. Preserve component and projection
  inference tables, add conditional sample/routing warnings, and expose the
  complete accounting through `estat decomposition, full`, `estat sample`,
  `estat computation`, and `estat diagnostics`.
- Reorganize and expand the Stata help around the effective estimator,
  deletion, inference, and projection contracts. Add executable component-
  inference and mixed mover/stayer projection examples.
- Prepare the repository for public source development: replace privileged
  runner workflows with read-only hosted source checks, pin workflow actions,
  align ignore and cleanup policy, and move paper-specific coefficient-one
  material to the companion paper repository.

# Changelog

## 0.5.0-alpha.1 — 2026-08-30

- Match the maintained MATLAB package's default match-deletion population:
  retained movers plus eligible attached one-firm stayers in one pooled fit
  and target. Movers retain declared match deletion; stayers use literal
  physical-observation deletion and are explicitly not match-robust.
  `stayers(movers)` is the mover-only opt-out.
- Make the combined result the primary `e(results)`, `e(b)`, `e(kss)`, and
  `e(sample)` contract, while retaining exact mover intermediates under
  `e(mover_*)` and compatibility aliases under `e(stayer_hybrid_*)`.
- Implement the mixed convention in Mata and Rust generic JLA, including
  joint leverage sketches, deterministic rank checks, memory admission,
  zero-stayer reduction, and exact-oracle regression coverage.

- Rename the public Stata command, package, help topic, and repository from
  `vckss` to `fevc` as a hard cut. No compatibility command or wrapper is
  installed.
- Keep the version at `0.5.0-alpha.1` and preserve the estimator, returned
  results, numerical gates, and routing behavior.
- Normalize every distributed Mata/runtime, private Ado-helper, and native
  plugin artifact filename to `fevc`; private Stata programs now use
  `_fevc_*`. Retain the established internal `vckss__*`, `__vckss_*`,
  `VCKSS_*`, CMG, Rust crate, C ABI, build, runner, and SCC identities.
- Install the result table as the autoloadable `_fevc_display.ado` helper so
  exact and Rust postprocessors remain display-safe after an in-session
  development-package replacement.
- Extract the planned-route projection receipt check into its existing private
  namespace so Stata can skip the no-projection branch without misparsing
  nested braces; numerical checks and posted results are unchanged.
- Preserve predecessor reports, receipts, reviews, migration records, and the
  earlier changelog under their original identities. Remove the duplicate
  `vckss/` working tree after pinning its complete Git tree and adding a
  browsable archive index; retain the unique CMG source-review manifest in the
  active vendor provenance directory.
- Add a deterministic, non-publishing portable source-archive builder driven
  by `fevc.pkg`, with exact file, metadata, receipt, and reproducibility tests.
- Harden clean-install coverage for help lookup and missing-plugin preflight
  fallback, and protect source-bound evidence logs from workspace cleanup.
- Reconcile the active plan with the completed rename qualification and close
  the repaired scale-bundle and Stata 19 harness issues without changing any
  estimator, routing, fallback, inference, RNG, or numerical semantics.

## 0.5.0-alpha.1 — in development

- Add opt-in Mata exact inference for unit-weight observation deletion.
  `inference(highrank)` posts a polarized joint covariance for the four
  established component targets; point-only calls remain unchanged and post no
  `e(V)`.
- Add `inference(q1)` rank-one weak-identification diagnostics and
  Anderson--Rubin-style intervals. Critical values and interval mapping are
  independently implemented from the published KSS formulas; no MATLAB source
  or table is distributed.
- Add worker- or firm-effect projections on an automatic constant and numeric
  covariates, with frequency- or target-mass weighting and separate KSS and
  naive covariance returns under `e(projection_*)`.
- Add an explicit scalable `project()` route for observation deletion and
  positive integer frequency weights through qualified Rust generic JLA with
  either diagonal PCG or forced CMG. Frequency weights are literal physical-
  copy counts. Both routes reuse the retained sparse solver, solve one
  coefficient-space loading per projection column, stream KSS and naive
  covariance accumulation, and reconcile complete-system residual,
  conditioning, PSD, memory, and result-schema receipts. Forced CMG reuses one
  admitted hierarchy across the full and fixed-effect solves and fails closed;
  automatic projection routing remains withheld.
- Add fail-closed capability routing, smoothing/covariance/eigen gates,
  deterministic inference seeds, caller-RNG restoration, an independent dense
  projection oracle, and focused tests for default compatibility, q=1 critical
  values, target identities, typed failures, and clean packaging.
- Keep component inference on Mata exact, and keep match-cluster projection,
  projection stayer hybrids, and non-generic Rust projection routes outside
  the initial scalable projection capability.

- Import standalone CMG `761a0f0` as the immutable pre-routing comparison
  checkpoint while preserving VCkss cancellation, memory admission, warm
  starts, and the contiguous-RHS bridge.
- Integrate the `d9fef06` connected vector-only routing candidate, source-bound
  at descendant `92a12f2` after its arithmetic-order-preserving strict-Clippy
  repair and identifiable-Laplacian benchmark correction, for non-regression
  qualification against the `761a0f0` checkpoint.
- Parallelize independent Schur-RHS assembly for multi-column full-CMG batches
  on the solver-owned thread pool while preserving each column's arithmetic
  order, the one-column/one-thread path, cooperative worker cancellation, and
  `CMG_FULL_V2`. Extend the checked pre-RNG batch-vector forecast for every
  concurrently live worker-scaled temporary.
- Fail candidate qualification, pilot, production, retry, and aggregation
  closed unless a hash-bound preparation receipt proves that Stata/MP licenses
  the four Stata processors needed by the benchmark; this distinguishes the
  16 scheduler slots and Rust/MATLAB target from the capped Stata/Mata
  application entitlement before launching large SCC arrays.
- Version the comparative input receipt at V6 and use a degree-three shallow
  hub-tree leaf-panel graph for the weak connected-vector cell. Five panels
  share each leaf and select spokes in a diameter-four tree with 1,601 hubs;
  the largest cell has 655,360 workers, 132,673 firms, and 788,032 canonical
  edges. It clears CMG's frozen 131,072-vertex and 350,000-edge vector floors
  while contracting completely in one level with zero plan bytes. Earlier
  cycle, chord, block, offset-ring, hub-ring, and six-hub repairs either failed
  the unchanged residual gate, built the same plan in both sources, or could
  not reach the vector floor. The final mapping passed a full local one-core
  200-probe estimator screen at maximum complete residual `6.5084e-6`. The
  registered graph/row/core/repetition matrix and scientific gates remain
  unchanged.

## 0.4.0-alpha.1 — in development

- Make corrected statistical-result equivalence and end-to-end MATLAB
  competitiveness the primary development gates. Register a scale- and
  numerical-MCSE-aware comparison policy; retain bitwise/ULP equality, equal
  iterations, and legacy fixed roundoff thresholds as nonblocking diagnostics
  while keeping estimator, residual, finite-output, accounting, memory,
  failure, and caller-state safety hard.
- Replace the alpha benchmark's exact-repeatability and Mata-speed promotion
  gates with V2 corrected-result equivalence and MATLAB-primary performance
  status. Until a source-bound maintained-MATLAB timing receipt is integrated,
  the analyzer reports `INCOMPLETE` rather than making an alpha claim.
- Begin the private performance-first alpha milestone for macOS arm64/Rosetta and
  SCC Linux x86-64; Windows and public release remain deferred.
- Register Rust-preferred automatic backend and MATLAB-like JLA/200-probe
  defaults as the alpha target, with Mata fallback limited to missing-runtime
  or unsupported-request preflight.
- Qualify the Rust-preferred default and effective-option planned JLA routes on
  macOS arm64, universal, and Rosetta at source `daca3e2`; omitted `rng()`
  resolves to Counter-V1 on Rust and Stata RNG on a preflight Mata fallback.
- Qualify semantic `probeorder()` tie breaking for public compressed and
  generic Rust JLA at source `3bc6a89`, including a versioned preparation ABI,
  exact memory accounting, receipt reconciliation, permutation/batch
  invariance, and clean installation.
- Qualify exact `stayers(both)` through a versioned native augmentation
  lifecycle at source `c199bf0`, including dense/Mata differential oracles,
  zero-RNG reconciliation, typed failures, and arm64/Rosetta clean installs.
- Qualify the Linux x86-64 candidate on BU SCC under Stata MP 19 at source
  `86e0711`, with successful Rust/C/ABI gates, full public suite, isolated
  clean installation, candidate/source hashes, and SGE job accounting.
- Add source-bound bounded Miri, C-shim ASan/UBSan, malformed-ABI libFuzzer,
  RustSec audit, license-inventory, and deterministic CycloneDX 1.5 SBOM
  evidence. Windows and final human public-release review remain deferred.
- Add a generated Rust/Mata parity ledger and a protected dry-run/apply cleanup
  tool. The initial cleanup removed 42,120 ignored files and 3.98 GB without
  touching tracked source or source-bound evidence.
- Stop byte-locking the mutable latest-CI pointer while retaining immutable
  per-SHA receipt protection.
- Preserve the private direct full-CMG performance wave and its registered
  hard-case decisions. The fixed-CZ18 alternating matrix reaches 2.0667x
  maintained MATLAB, while the synthetic alternating matrix reaches 1.4803x
  and modestly exceeds MATLAB peak RSS. Both pass the statistical, residual,
  and state gates; at that checkpoint the route remained private because the
  synthetic performance and memory gates failed. Official full-CMG repeated
  solves were the registered next bottleneck; the subsequent scalar
  production wave supersedes that decision without rewriting its evidence.
- Vendor and pin standalone CMG `dbefbc5`, adopt Rust 1.85.1, and promote the
  scalar direct hybrid solver as `CMG_FULL_V2` with checked whole-command
  pre-RNG memory admission, actual-retained reconciliation, deterministic
  same-route residual refinement, cooperative UserBreak cancellation, and
  exactly-once lifecycle cleanup.
- Qualify the registered no-control match-JLA cell through explicit Rust and
  automatic backend selection on macOS and Linux. Runtime source `4b6874e` is
  1.397x matched MATLAB on the macOS headline and 1.731x MATLAB on SCC's fixed
  CZ18 case while remaining faster than the private winner in both matrices.
  Unsupported cells retain their prior routes; errors
  after full-CMG selection never fall back. Windows and public release remain
  deferred.
- Preserve exact-source macOS, SCC, supply-chain, timing, memory, residual,
  and statistical receipts and publish the source-bound CMG-style benchmark
  report. No 2x-MATLAB, Windows, tag, or public-release claim is made.
- Inventory and remove 26,310 obsolete regenerable build, cache, CI-scratch,
  and local-plugin files totaling 4.187 GB while preserving tracked reports,
  failures, benchmark receipts, and qualification evidence.

## 0.4.0-dev — 2026-08-24

- Make a hard-cut public rename from `varcomp_kss` to `vckss`: install only
  `vckss.ado`, `vckss.sthlp`, and `vckss.pkg`, and post
  `e(cmd) == "vckss"` without a predecessor wrapper.
- Rename active developer/runtime entrypoints, plugin artifacts, CI markers,
  environment variables, package metadata, repository URLs, and build IDs to
  the `vckss` identity while retaining established private `_vckss_*`,
  `vckss__*`, and `VCKSS_*` interfaces.
- Retain archived reports, receipts, reviews, progress snapshots, manifests,
  and completed qualification evidence byte-for-byte. The unchanged v1 frozen
  inventory and source-bound v2 relocation inventory enforce that boundary.
- Record CMG ownership API 8 and generator API 5 for the renamed generated
  package target without changing its numerical implementation.
- Repair exact-V7 batch-applicability and poster plan-reason reconciliation
  without weakening any request, plan, residual, accounting, memory, or
  pre-RNG counter check.
- Admit explicit `backend(rust) rng(counter_v1) algorithm(auto) engine(auto)`
  requests through the frozen native V3/V4/V7 plan. When that plan selects
  exact, reconcile and post the exact family directly with zero estimator RNG,
  exact direct-memory admission, and exactly-once lifecycle cleanup.

## Unreleased — 2026-08-24

- Add the optional strict Rust backend with compositional request-capability,
  preparation, solve, result, release, and typed-error boundaries.
- Add deterministic exact, compressed-JLA, and generic-JLA result families,
  Counter-V1 randomized execution, complete original-system residual
  certification, and V7 pre-RNG execution-plan receipts.
- Add structural `engine(auto)`, route, CMG/diagonal fallback, batch, memory,
  wall-advisory, and counter-accounting receipts. Automatic choices are frozen
  before estimator RNG and never reroute after a later numerical or resource
  failure.
- Package the planned exact-V7 reconciler and poster and bind exact-limit,
  selection-reason, selected-engine, plan-memory, and zero pre-RNG counter
  fields in their tests.
- Expand source-local macOS plugin, clean-install, arm64/universal, exact,
  generic, compressed, routing, shared-atom, and differential test coverage.
- Preserve explicit `backend(mata)` and `rng(stata)` while making omitted and
  automatic backend requests Rust-preferred after capability preflight.
- Consolidate active documentation around one package README, one current plan,
  one testing guide, and an indexed contract/evidence directory. Remove
  redundant single-use trusted-patch staging after the exact-V7 helpers were
  already present in the package manifest.

## 0.3.0-dev — 2026-08-20

- Rework the help file in the `cellgraph` SMCL style and add three
  deterministic, self-contained AKM examples that execute from the Stata help
  browser through the installed `varcomp_kss_run` helper while preserving the
  caller's data.
- Add an applied default display and `e(decomposition)`, separating raw
  covariance from the additive `2 x covariance` sorting contribution and
  reporting plug-in and corrected shares of target-weighted outcome variance
  and worker--firm totals.
- Use fixed-width display tables with explicit column headers and readable
  component labels. Each executable example reports the population worker and
  firm variances, covariance, and total implied by its DGP before estimation.
- Add retained target- and frequency-weighted outcome variances, residual
  variance, and the descriptive full-model explained variance and share. The
  full-model fit includes controls and remains distinct from the KSS-corrected
  worker--firm target.
- Standardize recognized failure output with a plain-language reason,
  actionable remedy, technical status, troubleshooting link, and
  `e(withholding_detail)`, `e(withholding_reason)`, and
  `e(withholding_suggestion)` metadata.
- Extend source, clean-install, package-layout, output-identity, failure, and
  executable-help tests without changing the estimator or established result
  matrices.
- Rename the public Stata command, package, help topic, and shipped files to
  `varcomp_kss`; do not install a predecessor-command alias.
- Rename active private Ado/Mata namespaces and runtime build identifiers to
  the `vckss` family while preserving estimator and numerical contracts.
- Internalize CMG under `varcomp_kss/cmg`, expose only the package and test
  generator targets, and remove the unused non-KSS pullback.
- Record CMG API 7 and generator API 4 as ownership/interface boundaries over
  the numerically qualified API 6 implementation.

The byte-exact predecessor changelog is preserved under `docs/history/`.
