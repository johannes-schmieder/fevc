# Branch plan: native split-sample SEs in `fevc` — December 16, 2026

Owner's goal (December 16): the split-sample SEs become the default of `fevc`, at a speed close to
the model-based SEs, for any two-way panel and all four components. The default changes only on the
owner's decision after the paper's benchmarks.

Status (December 21, after the second outside review; development measurements, not a campaign):
- **Second outside review of 84a262fd** and of the designs for the stayer bound, the imputed standard error
  and the restriction test. Its recommendation: keep `inference(split)` an option and do not make it the
  default yet. It confirms the part taken from KSS (units with two predictions, no controls), the
  order-independent treatment of a stayer's records, the restriction statistic without estimated controls
  and the stayer bound in its ideal form. It shows by counterexample that the extensions can fail: the rule
  for a worker with exactly two matches needs zero third moments and tails at least as heavy as the
  normal; with fitted controls the scalar joint ratio, the two-way pair kernel, the flagged unit's bound,
  the choice of the smaller square and the leading score's variance have no one-sided guarantee; the
  off-diagonal entries of `e(V)` can be wrong to first order; a variance under the null for the restriction
  test can reject a third of true nulls; the reported numerical error can miss most of the seed variation.
- **Verification.** Three independent checks reproduced every counterexample. On dense panels calibrated to
  the application the failures are small or absent except three: the two-match rule on two-period panels
  with skewness against the wage level or light tails (the sum's variance estimate down to 0.85 of the
  truth at moderate skewness); the reported numerical error (the standard error moves 9 to 15 per cent by
  seed on 2,684 units at 200 projections); and the leverage flag, which with 20 to 50 dummies catches 14 to
  96 per cent of the units and about doubles the standard error. The control-related failures stay within
  about 1 per cent of the standard error there and have exact remedies without further solves. `e(V)` did
  not understate for the correlation, the shares and differences of components. KSS's own restriction test
  rejected 0.6 to 4.4 per cent at a nominal 5 on 56 cells.
- **Done since** (5dab32b6). `stayernoise(bound|independent)`, default `bound`: a stayer is one block with
  the squared change of the reported estimate when its outcomes are replaced by a centre free of all of
  them; with controls the centre comes from a fit without the stayer and the change uses the kernel of the
  reported estimate. Through the native pass the standard error is 1.34 to 2.01 times the independent one
  for the worker variance, 1.84 to 3.16 times for the sum, 1.07 to 1.32 times for the covariance, and equal
  for the firm variance; no measurable time or memory on a million records.
- **Done since, second part** (37010d24, b25e29f5, 037f4404). `twomatch(bound|symmetric)`, default `bound`:
  where the kernel joins the two matches of a two-match worker (worker variance, sum, the q = 1 remainder of
  the covariance), each match enters with the squared change of the estimate when its outcome is replaced by
  its leave-out prediction, which needs no condition on the errors' third and fourth moments; `symmetric`
  keeps the earlier rule to the bit. In development runs the lowest mean variance estimate over the truth
  under `symmetric` was 0.53 (sum, two periods, skewed two-point errors); under `bound` none was below 1.80.
  The price: beside stayers as blocks the standard error of the sum widens by 2 to 5 per cent and that of
  the worker variance by 4 to 13 (16 to 31 and 38 to 45 with four times the error variance); on a panel of
  movers only by 36 to 66 and 37 to 60 per cent. The choice of the smaller square of a contrast with one
  prediction is made at control coefficients fitted without the contrast's worker (the review's examples
  return to 1.12 and 1.01 of the truth; no visible change on realistic panels). An independent review of the
  stayer bound found one bug, fixed: a movers' part that is not positive was hidden by the stayers' squares
  (4.6 per cent of covariance draws changed, all upwards); its other findings are worked into the texts,
  and one is open (the joint loads where a control varies within a mover's match, next item).
- **Done since, third part** (53c64772, 549dbf56). Where a control varies within a mover's match the loads
  of the joint estimate are now the derivative of the engine's own estimate (to 1e-12), in the estimate, the
  q = 1 remainder and the stayers' changes; no solve is added. The reviews' examples return to the truth
  (three-worker case: 0.0133 and 0.0141 against 0.0123, from 0.0016; stayers' squares over the truth 1.00
  where they were 0.0001); on realistic small panels the standard errors move by at most 0.7 per cent in
  the mean, nearly always downwards. A flagged unit takes the squared change of the joint estimate under
  `nuisance(joint)` (three solves, only where a unit is flagged); under `nuisance(fixedoffset)` that would
  cost three solves per control and is a documented limit. The largest share of a control direction held
  by one match or stayer is reported, with a line above 0.10.
- **Done since, fourth part** (89bec0d6, a074a6c7, 5db0ca41). The reported numerical error covers the whole
  variance estimate: the first term is evaluated again without each of eight groups of projections (24
  solves; 7 to 10 per cent more time on a million records). At 200 projections its mean is 0.81 to 1.15
  times the spread over 120 seeds on eight simulated panels (the pair sum alone had 5 to 16 per cent of
  it); at 50 projections it falls to 0.74 on a six-year panel. No estimate changes. On a panel of at most
  2,000 coefficients and 10,000 deletion units the split pass takes exact leave-out ratios and kernel
  entries, so its standard errors do not depend on seeds or `probes()` (within 1.4 per cent of the mean of
  runs with 16,000 projections; 0.2 to 2 seconds more); the point estimate keeps its projections.
  `algorithm(exact)` and `algorithm(auto)` still return point estimates only under `inference(split)`:
  joining them needs a change of the exact route's result layout and is open. The planning work has a
  limit that depends on the network alone (long detours, as on a ring of many hundred firms); beyond it the
  command returns point estimates with the reason, and no path is cut.
- **Done since, fifth part** (10c065e2, 6579ddfd, 554ec379). With fitted controls the leave-out variance of
  the leading score is formed with the outcomes net of the controls at the fit without the unit (four
  solves): its mean over the truth goes from 0.945 to 0.999 to 1.000 to 1.064 on the checked designs, and
  in the review's 12-control design the q = 1 intervals cover 99 per cent where they covered 89 to 91, at
  1.8 times the length. The leading direction is searched in the matrix of the estimate with its controls
  fitted (it differed for the worker variance on 2 of 60 panels, both two-period with age squared), and a
  second search from an independent start refuses a direction that is not the leading one (status 8, the
  normal interval is kept; 54 of 61 wrong directions caught on 4,420 mirror-symmetric panels, the seven
  missed within 0.5 per cent of the largest eigenvalue; no false refusal; about 3 to 4 per cent more work
  on a million records). The sum's lead share with controls is reported, with a line above 10 per cent
  (0.10 to 0.13 on two-period panels with age squared, 0.39 on one of 800 records); its normal interval
  covered 98.0 to 98.7 per cent on the three panels simulated. A q = 1 interval for the sum needs no new
  mathematics and is not switched on. The failures on rings were legitimate results refused by checks
  that were too tight: the adding-up check of the covariance matrix is now relative to its largest entry
  and the remainder's check to the sum of the absolute products. The first check is shared with the
  repeat-measurement standard errors, which failed on 2 of 18 rings and now report there too; no number
  reported before changes. A refused result now carries a sentence in place of a return code.
- **Found in passing, open.** For a given seed the
  point estimate is a quadratic form in the outcomes only while the order and ties of otherwise identical
  records are fixed, since records are ranked partly by outcome before projection draws are assigned
  (shifts of 2e-5 to 2.4e-4 when one stayer record passes another; no effect on unbiasedness over the
  projections). The default's own check of the remainder has the same form as the one relaxed for the
  split pass and was left alone.
- **Done since, sixth part** (d96e3d6e, 5d687ee9, 9a386390). `combinations()` gives split-sample standard
  errors of up to four linear combinations of the three primitive components, of the correlation of
  worker and firm effects and of the shares of the sum (the last two by the delta method at the reported
  estimates), each as one quadratic form with the rules of the sum; no solve is added and one to four
  combinations cost about 9 per cent more work on a million records. (1, 1, 2) equals the sum and
  (1, 0, 0), (0, 1, 0), (0, 0, 1) the three components. In development runs the mean variance estimate was
  at or above the truth in every cell (lowest 1.01) and often wide: 1.7 to 6 times the truth for the
  correlation and the shares with stayers as blocks, where `e(V)` was usually closer. On the outside
  review's contrast W - 4C the direct interval covers 96 per cent where `e(V)` covers 82 (`symmetric`) or
  93 (`bound`). Weak spots: F - 2C under `stayernoise(independent)` on panels of 14 and 22 firms covers
  89 to 94 per cent; the delta method fails for the correlation where the firm variance is weakly
  identified; a combination whose loads cancel can have a variance far above the truth. The texts now
  say what `e(V)` holds under split and point to the option; `e(V)` itself is unchanged. Found and fixed:
  the C shim's transport test had not compiled since 5dab32b6.
- **Done since, seventh part** (53473c72, 79a6b6a5, 4abaeb0d). `fevc_test`, a command of its own: KSS's
  test of many linear restrictions on the firm effects, for equality across groups of workers
  (`equalgroups()`) and within classes of firms (`equalwithin()`), on a general panel, with controls in
  both models and joint leave-out blocks, the variance with products made for a pair (KSS's pair rules as
  `pairrule(kss)`), the upper tail of the normal distribution, exact geometry on small panels, a
  numerical error and the planning limit. No variance under the null is offered. Given the reference's
  predictions every term agrees with the dense reference to 1e-8 on six fixtures, two with controls;
  26 deliberate breaks of the code are each caught by a test. Development runs through the native route,
  56 cells of 5,000 null draws: rejection at a nominal 5 per cent 1.5 to 5.0 with the default rule and 0.8
  to 3.3 with KSS's; power at 1, 2 and 4 null standard deviations about 14, 36 and 80 per cent; with year
  and year-by-group controls 2.6 to 4.0. On a panel of 102,911 matches with 5,277 restrictions the test
  takes 2.3 seconds on 24 threads and is very conservative (variance estimate 1.7 times the truth with
  normal errors, 4.3 and 6.9 with skewed ones). `fevc` reports the same numbers bit for bit, and the
  plugin exports the same symbols. Open: the name of the command is a working name; the result depends on
  the order of the identifiers through ties between equally short predictions; KSS's published statistic
  is not reproduced; no run on Linux, Windows or Intel.
- **Done since, eighth part** (e33a4375). `sensitivity` adds a labelled block of diagnostics for the
  matches whose error variance the data do not identify, under the assumption that they are like the
  movers' matches that have two predictions: imputed standard errors for the four components, and for
  the worker variance and the sum two imputed estimates, one that transports the variance of a match
  mean by length (a range where no stayer has donors of its length, as on two periods) and one that
  transports the variance of a single record. They are not bounds and enter no interval or `e(V)`.
  Development runs (800 draws per cell): with serial correlation or a match shock the reported worker
  variance is 5 to 9 per cent too high and the by-record estimate within 1 per cent; where stayers'
  errors have twice the movers' variance the reported estimate is right and the by-record one 10 to 15
  per cent too high; the by-length estimate is 1 to 3 per cent too low on six years. The imputed
  variance of the sum averages 1.1 to 1.9 times the truth where the default bound has 3.9 to 12.9 times,
  and is withheld in 6 to 30 per cent of draws on small six-year panels (a donor average that is not
  positive). No estimate changes without the option; about 0.1 to 0.3 per cent more work with it.
- **Done since, ninth part** (5ea6d8c9, d7f30456). `algorithm(exact)` and `algorithm(auto)` now work with
  `inference(split)`: one native call gives the dense estimator's point estimates (equal to
  `inference(none)` to the bit) and the split pass's standard errors with exact geometry (equal to those
  under `algorithm(jla)` to the bit); above 10,000 deletion units the standard errors use projected
  ratios with their numerical error. An explicit `exact_limit(500)` is now told from the default. With
  controls and split standard errors the sum gets the q = 1 interval by its lead share, as the other
  components do: on an 800-record two-period panel with age squared (development runs) the q = 1 interval
  never covered less than 96.4 per cent, where the normal interval missed 5.2 per cent on one side in one
  cell and covered 94.8; under the default options both cover 98 per cent or more. The rule fires in 96
  to 100 per cent of draws on that panel, 23 to 29 on one of 2,500 records, and never on six years or
  with a year dummy alone; `e(V)` is then not posted. Without controls nothing changes for the sum.
- **Found, open.** (1) The standard errors depend on the labels of workers and firms, through the
  choice among equally short predictions: with exact geometry the standard error of the firm variance
  has a standard deviation of 13 to 40 per cent over random relabellings on panels of 121 to 449
  coefficients and 1.6 on one of 1,039; with projections 14 per cent at 6,000 workers and 300 firms on
  two years, 4 at 20,000 workers, against about 2 from the seed. Every labelling gives a valid estimate;
  the reported numerical error does not contain this noise. The texts now say so (6ee69558).
  (2) `fevc_test` has the same dependence: its standard error has a standard deviation of 8 to 24 per
  cent over relabellings on four panels, with no decline in size, and z ran from -3.3 to -1.2 on one.
  (3) `algorithm(auto) engine(generic)` stops with return code 498 on small panels, also without
  standard errors; the released version has the same defect (the ado admits an automatic exact choice
  only with `engine(auto)`); a one-line fix is in work.
- **Done since, tenth part** (3a15f670, 6ee69558). `inference(split)` with its defaults stopped on panels
  with very long stayers (1 of 12 seeds at 320 records per stayer, 12 of 12 at 1,000) through an
  unsettled right-hand side at rounding level; every right-hand side of the pass is now settled. The
  advice after a failed exact estimate no longer names `algorithm(exact)`.
- **Measured, development runs.** Averaging the variance estimate over K random choices of the
  prediction sets (by relabelling, four panels, 200 to 500 outcome draws): the label noise falls as
  1/sqrt(K) and the mean does not move. On panels of 330 and 278 movers with exact geometry K = 8 lowers
  the standard deviation of the firm variance's standard error over outcome draws from 37 to 26 and from
  31 to 24 per cent and raises the normal interval's coverage from 92.8 to 96.4 and from 92.7 to 93.0 per
  cent; on panels of 2,400 and 3,300 movers it moves little (12.8 to 11.8 and 8.4 to 7.0 per cent). The
  worker variance and the sum do not gain under the defaults: their stayers' and two-match squares do
  not depend on the labels. Not built yet; the third review is asked whether it is the right device.
- **Speed: the plan's gate is met with year dummies and missed by 9 per cent without** (2b3e5616,
  605b4196). On the simulated panel of 1.06 million records at 16 threads (medians of three interleaved
  runs, shared machine) `inference(split)` now adds 1.09 times the point estimate's time (5.4 seconds in
  place of 11.6; before 2.25) and 0.83 with year dummies (8.0 in place of 17.3; before 1.75); the
  default adds 0.81 and 0.60 (before 0.85 and 0.85). The gate of December 16 is 1.0, the target 0.5,
  and campaign 5 measured 0.51 on the paper's inputs. What changed: a step of the search for the leading
  directions shares its solver call with a step of the second search, the exact rows, the replicates of
  the first term and the pseudo-noise; with controls the pass with fixed-offset units takes the solves
  the point estimate made. What is left without controls: about 30 search steps that must follow one
  another, half of the added time. No reported number changed: the author's harnesses (1,664 cases at
  1, 8 and 16 threads) and my own comparison of 46 Stata calls on two simulated panels (default and
  split-sample options, none, five year dummies, and age squared; 667,082 stored values) differ only in
  seconds, bytes, memory forecasts and the solver's counts of calls; right-hand sides and iterations are
  the same. Changed behaviour: under split the execution receipt may show more solves than the pass
  used (the second search can run past its end), and when a solve for an exact row fails the receipts'
  counts can differ from before (the estimates are tested to depend only on which units keep their
  rows; old against new was not run on a failing panel). Also fixed: `algorithm(auto) engine(generic)`
  stopped with return code 498 on panels small enough for the exact calculation, in 0.6.1 too.
- **Third outside review of 6ee69558** (December 22; verified, see the next two items). Its verdict:
  keep `inference(split)` an option, do not switch the default, and withhold the claim that
  `fevc_test` allows any dependence within a match. It confirms as repaired or correct: the
  two-match bound under a fixed centre, the stayers' blocks, the exact correction by record for controls
  that vary within a match, the flagged unit's change of the joint estimate, exact point estimates beside
  the split pass, direct standard errors of fixed combinations, the joint projections, rank and sample of
  the restriction test. Its new counterexamples: (1) with controls `fevc_test` takes a stayer's records
  as separate units, so dependence among them moves the null mean (59.6 per cent rejection in a design
  with persistent errors and market-specific controls); (2) the leave-out variance of the leading score
  with controls changes with the origin of a control (I confirmed the stored variance moves when 2,001 is
  added to a control), which undoes the case for the sum's q = 1 interval; (3) with fitted controls the
  variance of the restriction statistic, the square of a two-match worker's match and the pair term can
  each be too small, also under independent normal errors and small measured control shares (0.625,
  0.0003 and 0.54 of the truth in constructed designs); (4) centring at the sample mean leaves a term of
  order 1/N outside the bound, large on tiny designs; (5) an off-diagonal entry of `e(V)` can have the
  wrong sign (27.6 per cent rejection for one contrast, 5 with `combinations()`); (6) the projected route
  of the test can accept a deletion that is not estimable, and rounding can become a significant test in
  a nearly deterministic design; (7) the numerical error misses the stayers' ratios and the random
  weights of the delta-method rows; the planning limit misses rerouted fits; two failure modes discard
  usable results. It also gives a tighter two-match rule that needs no moment condition (only the larger
  square where the two loads have the same sign; 14 to 15 per cent off the first terms on 100 movers),
  shows that short prediction sets can understate the variance when wages depart from additivity in a
  structured way (0.86 of the true standard deviation against 1.04 with wider sets in a constructed
  example, which is the size of the gap to KSS's code on the observed samples), and judges averaging over
  prediction sets sound.
- **The third review, verified** (December 22; three independent checks, development runs). Every
  counterexample reproduces. *Defects with an exact or cheap remedy:* a stayer's records as separate
  units in `fevc_test` (the whole stayer becomes one block); the leave-out variance of the leading score,
  which moves with a control's origin (with the year entered as a calendar number the q = 1 intervals
  were 6 to 46 per cent longer on a small panel and the kind of interval changed in up to 29 per cent of
  draws; coverage held; the remedy is to centre the controls), and, found in the check, the same
  dependence of the ordinary variances under `centering(none)` with controls; the balanced two-firm
  network that loses its results; the warning about a dominant unit, computed by record where it should
  be by match or whole stayer (wrong for the sum by a factor of 1.3 to 2.6); the deletion accepted
  without being estimable and the rounding case in the test; rerouted fits outside the planning limit;
  the stayers' ratios outside the numerical error. *No general remedy, so a diagnostic and plain words:*
  the variance of the restriction statistic with fitted controls; the pair term with controls on large
  panels (exact on small ones; on the calibrated panels the standard error errs on the safe side).
  *Negligible on calibrated panels:* a two-match worker's square beside a control (at most 0.004 per
  cent of the standard error) and the centring term (at most 0.06 per cent of the variance). *Taken as
  improvements:* the tighter two-match rule, with both squares kept where a control varies within a
  match, for flagged units and in the q = 1 matrices; a one-prediction unit's own centred square in the
  test; averaging over choices of prediction sets on small panels and in the test. The prediction sets
  themselves stay: the constructed example does not account for the gap to KSS's code on the observed
  samples. The sum's q = 1 interval with controls stays only if it passes a coverage criterion written
  down before the rerun.
- **Decided by the owner** (December 22). `inference(split)` no longer posts `e(V)`; `combinations()`
  gives the standard errors of combinations. This replaces the December 21 choice to repair and keep
  the matrix. The grounds: under the default options it was posted in 0 to 36 per cent of draws, the
  signs of its off-diagonal entries often disagreed with the truth, and on calibrated panels it gave no
  test that `combinations()` does not give at least as well. The next registered campaign is planned at
  about 3,500 slot-hours (campaign 6: about 1,870): every judged cell keeps its 200 or 800 draws; on the
  six-year panel designs only `inference(split)` with its defaults runs, the two comparison arms stay
  on the two-period designs; one of four control designs is dropped; a null-signal design, a design
  with two comparable leading directions and observation deletion on the two-period samples are added.
- **Done since, eleventh part** (d36624ce, d5e80319, 86a5185f, df435bb1, 8805e9fb). First fixes after
  the third outside review. The split pass takes the controls less their means, so a constant added to
  a control changes no standard error or interval (before, the variance of the leading score could be
  off by a factor of 2.6 on a six-year panel with a calendar year, and negative on a small one); with
  `centering(none) nuisance(fixedoffset)` the point estimate itself depends on the level, and the help
  says so. The sum has the normal interval again with controls: by the criterion written beforehand
  (32 cells, 600 draws each) the normal interval covers at least 94.3 per cent and misses at most 3.5
  on one side, so the q = 1 rule only lengthened intervals; the panels that had motivated the rule,
  with a part along age squared added to the true effects, were not among the criterion's; remeasured
  on 8805e9fb (2,000 draws a cell, development): with the default options the normal interval of the
  sum covers at least 97.5 per cent in every such cell, skewed errors included; with
  `stayernoise(independent) twomatch(symmetric)` at a score mean of 3 it covers 94.8 and 95.5 per cent
  with 5.0 and 4.5 per cent of intervals wholly below the target, and 93.4 and 92.0 with skewed
  errors, which that option does not allow for (the q = 1 interval: 96.7 to 97.7). The decision
  stands; a design of this kind gets a cell in the registered round. Components without a variance
  are withheld one by one, and
  the others keep their standard errors. `max_weight_sq` is taken over independent units (a mover's
  match, a whole stayer under `bound`). `inference(split)` posts no `e(V)`; joint status 4, and
  `combinations()` gives the standard errors of combinations.
- **Checked on the eleventh part** (development). Two simulated panels (1,500 and 20,000 workers, six
  years) with a linear year and age squared against the calendar year, and against the calendar year
  with age squared plus 300: split-sample intervals differed by 3 to 5 per cent between the origins
  before and agree to 5e-8 with exact ratios and 3e-12 with projections now; under `centering(none)`
  the split-sample standard errors differed by a factor of 5 to 10 and agree to 3e-9 now. Against
  605b4196 on 46 calls, the default method and `inference(none)` return the same bits but timings;
  `inference(split)` without controls returns the same bits but `e(V)` and its status; with year
  dummies and age squared its standard errors are the same bits, the q = 1 interval ends move by at
  most 1e-5 and no kind of interval changes.
- **Found, open.** (1) The default method has the same dependence on a control's origin under
  `centering(none)` with controls: on the 20,000-worker panel its standard error of the worker
  variance is 0.00084 with the year from one and 0.0493 with the calendar year (58 times; the firm
  variance 2.8 times), with equal point estimates (the released 0.6.1 as well; the default
  `centering(mean)` agrees to 1e-12). (2) On the 1,500-worker panel the calendar year
  together with age squared plus 300 is refused with `AMBIGUOUS_CONTROL_BASIS` (return code 498) for
  every `inference()`, before and after; centring the controls before the basis is certified would
  change bits of every estimate and is not part of this work. (3) `engine(compressed)` still ends with
  return code 498 on the panel whose movers' wages do not change, and with projected ratios a
  covariance that is zero by design is reported with a standard error that is noise of the projections.
  (1) and (3) are closed in the thirteenth part below.
- **Done since, twelfth part** (b387df69, 7249a21c, fc8503ae, df5d4915, c13bc9d8, e03643fe). Six more
  points of the third outside review. A worker with two matches whose loads have the same sign keeps
  one square, unless a control varies within a match (mean standard errors of the worker variance and
  the sum 0.2 to 1.1 per cent lower under the defaults without controls, the mean variance estimate
  still at least 1.5 times the truth on six panels; with year dummies a control varies within every
  match of two or more years and nothing changes). The square of a worker's wage change uses
  coefficients that do not hold its own error, and a match of a worker with three or more matches
  takes its single residual from the joint fit without it. On panels with exact ratios the pair term
  has the kernel of the joint estimate (0.47 to 1.17 of the truth in the review's design); larger
  panels keep the two-way kernel, and the help says when that can be too small. The numerical error
  holds the ratios of the stayers with the most unusual outcomes, up to 4,096 records (0.015 to 0.92
  of the actual spread in the review's panel). Predictions made for a pair of matches have at most
  24 matches, or as many as the match's own larger set, and the planning limit counts them. On
  panels with exact ratios two Cholesky factorizations certify the leading direction in place of the
  second search; above that it rests on two searches that agree. df5d4915 alone fails the lint
  check; c13bc9d8 repairs it.
- **Checked on the twelfth part** (development). Against 8805e9fb on the same 46 calls, the default
  method and `inference(none)` return the same bits but timings. `inference(split)` with its defaults
  and without controls: the standard errors of the worker variance and the sum fall by at most 2.0
  per cent, the point estimates are the same bits. With year dummies and age squared: on the panel
  with exact ratios the standard errors move by at most 1e-4 (3e-4 with independent stayers and
  `twomatch(symmetric)`); on the 20,000-worker panel only the bound on every unit (3e-5), the
  numerical error and the memory forecast (0.2 per cent) move. Under `nuisance(fixedoffset)` and
  under `stayernoise(independent) twomatch(symmetric)` without controls nothing but timings moves.
  The control-origin check gives the same numbers as before. Split call on the 20,000-worker panel,
  medians of 15 interleaved runs: 3.77 s before and after without controls, 5.94 to 6.02 s (1.4 per
  cent) with six controls; peak memory unchanged within its noise.
- **Done since, thirteenth part** (35be95e7, e7725ee5, 3e842c7e, c68393b2, b98d6b24). The rest of the
  third review's points on `fevc` itself. Under `centering(none)` with jointly fitted controls the
  default method takes the controls less their means, on both backends: on the 20,000-worker panel
  its standard error of the worker variance is 0.00084 with either origin of the year (0.0493 with
  the calendar year before). Point estimates do not change, and every other call of the default
  method keeps its bits. A covariance that the network makes zero is withheld with projected ratios
  as with exact ones, recognized by the eigenvalue zero of the search for the leading direction.
  `engine(compressed)` does not fail on the panel whose movers' wages do not change: the request
  that was refused there is refused on every panel. The design that seemed to leave the firm
  variance at 0.85 of the truth beside three controls has an exact mean of 1.04 (1.05 in 20,000
  draws; 1.10 with a standard error of 0.03 in 6,000 draws of a second seed): the 0.85 was noise of
  200 draws. A match just below the limit of the controls' leverage loses at most 14 per cent of its
  own error variance where it holds a tenth of a control direction (7 at most on ten simulated
  panels), and the part of its wage change within the match keeps at least 0.90 of its variance.
  Under `nuisance(fixedoffset)` that part is not zero (1 to 5 per cent of the change), so both
  squares of a two-match worker stay there. The stored labels name the stayers and their units, the
  legend of the numerical error says what the column holds, and the help, the guide and the note
  carry the review's corrections; the sum keeps the normal interval, with the table measured again.
- **Checked on the thirteenth part** (development). Against e03643fe on the same 46 calls, the default
  method and `inference(none)` return the same bits but timings, and `inference(split)` the same
  numbers with the corrected labels. The control-origin check: the default method under
  `centering(none)` agrees between the origins to 4e-12 on the 20,000-worker panel and 6e-9 on the
  1,500-worker one (0.93 to 1.0 before); every other comparison is as before. Split call on the
  20,000-worker panel, medians of 33 interleaved runs in two sets: 3.78 s before and 3.71 to 3.80 s
  after without controls, 5.95 to 6.07 s before and 5.80 to 6.05 s after with six controls; peak
  memory 700 to 775 MB before and 705 to 805 MB after (medians of the two sets), within its noise.
- **Open after the thirteenth part.** (1) On panels with projected ratios the pair term beside
  jointly fitted controls keeps the two-way kernel; the joint one would take three solves for every
  control. On simulated panels of ordinary shape the two-way kernel errs on the large side (by up to
  0.08 of the variance); the failure needs noise concentrated in a few matches along which a control
  moves one way. Not built. (2) Controls far from zero: `AMBIGUOUS_CONTROL_BASIS` on small panels,
  as before, and the Mata backend refuses a control shifted by 300 at a gate of the point estimate
  (`CONTROL_SCHUR_RESIDUAL_FAILED`). (3) Under the default centring the search for the leading
  direction leaves a trace of a control's origin in the default method: 1e-7 of the ends of a q = 1
  interval, no standard error. Not repaired, because the repair would move last digits of every
  call with controls. (4) `e(inference_population)` of the default method says "movers" with
  stayers in the estimate. (5) The designs with noise in two matches for each control were not run
  through the native code: the projected route refuses them (one record for each match) and the
  exact one is slow there; the dense reference stands for them.
- **Done since, fourteenth part** (b6cdcc7b, 88647f2a, 9c8396ff, 21611add, 8d6a74f2, 0f7df200,
  fcc97aee). `fevc_test` after the third outside review. A whole stayer is one deletion block, so
  dependence within it no longer moves the mean (in the batch's runs the review's design rejects 0.4
  per cent where it rejected 41). A deletion that the controls make impossible is refused with every
  seed: where the controls take more than half of what the effects leave to a match, its share is
  solved for exactly (`r(exact_ratios)`). A statistic within rounding has no z and no p-value
  (`r(withheld)`, `r(rounding)`). A match with one prediction, of a worker with three matches or
  more, enters the variance with the square of its own outcome less the sample mean. With controls
  the largest share of one control direction in one worker is reported; above 0.1 a design ratio
  from simulated normal outcomes divides the variance where it is below one (the review's design
  rejects 4.7 per cent where it rejected 9.9), which is exact for equal normal errors under the
  hypothesis only. Mode 5 returns 51 numbers, the split schema is 9 and `fevc_test` asks for it; the
  exported symbols are the same 160. The default standard errors name "movers and stayers" as their
  population under match deletion on the native backend, which closes point (4) above; the Mata
  backend posts no population.
- **Checked on the fourteenth part** (development). Against b98d6b24 on the same 46 calls:
  `inference(none)` returns the same bits, the default method the same but the three population
  results, `inference(split)` the same but timings; the split call takes 3.8 s and 6.1 s as before.
  `fevc_test` on the 20,000-worker panel, medians of nine interleaved runs: without controls the
  statistic and its standard error agree to every printed digit and the call takes 1.3 to 1.5 s
  before and after; with six controls the statistic moves by 1e-5 of its standard error (the
  stayers' blocks) and the call takes 3.0 to 3.3 s where it took 4.7 to 4.9. The rule for a match
  with one prediction does not hold up where the levels of the workers differ by much more than the
  errors, as they do in wage data. On the batch's thin network (857 units, 175 of them with one
  prediction; errors with a standard deviation near 0.2; 2,000 draws), with worker effects of
  standard deviation 0.3, 0.6 and 1.0: the variance estimate is 5.2, 4.9 and 4.3 times the truth
  with the leave-out square and 3.2, 6.7 and 15.7 times with the own square under normal errors, and
  the power at two standard deviations 10, 14 and 18 per cent against 21, 4 and 0.2; under lognormal
  errors the estimate is 37, 31 and 23 times the truth against 4.8, 7.9 and 16.2. The batch's panels
  have worker effects of 0.3 and less.
- **Done since, fifteenth part** (1d00caed). The square of a match with one prediction in
  `fevc_test`, repairing 21611add. Such a match, of a worker with three matches or more, enters the
  variance with the square of its leave-out residual, or with that of its deviation from the mean of
  the worker's other records where that is expected to be smaller. It is the rule that the contrasts
  of workers with two matches already have, applied to the outcome without the worker effect. What
  is expected is estimated from the matches with two predictions whose predictions and deviations do
  not use the match, so the choice does not depend on the match's own error; given all other units
  the mean of either square is at least the match's part of the variance, under the hypothesis and
  under the alternative. No constant is tuned. The reference has the three squares side by side
  (`own_match`), the native code agrees with it, and three fixtures were regenerated.
- **Checked on the fifteenth part** (development). The gates ran on the tree of the commit's code;
  after them one document changed, and on the commit the Python tests and the assembly check pass
  again. Against fcc97aee on the same 46 calls: `inference(none)` and the default method return the
  same bits, `inference(split)` the same but timings. `fevc_test` on the 20,000-worker panel, which
  has no unit with one prediction: the same statistic and standard error to every printed digit,
  and 1.4 to 1.8 s without and 3.3 to 3.4 s with six controls before and after, on a loaded machine.
  On the thin network of the fourteenth part's check (857 units, 175 of them with one prediction;
  2,000 draws; the production code, built apart from the batch's programs), with worker effects of
  standard deviation 0.3, 0.6 and 1.0: the variance estimate is 2.5, 2.5 and 2.4 times the truth
  (5.2, 4.9 and 4.3 with the leave-out square, 3.2, 6.7 and 15.7 with the own square), the power at
  two standard deviations 27, 28 and 28 per cent (10, 14 and 18; 21, 4 and 0.2), and the rejection
  rates under the hypothesis 1.3 to 3.3 per cent over six laws of the errors. In the batch's runs:
  at most 4.98 per cent (simulation error 0.31) over 330 cells under the hypothesis, with worker
  effects up to 1.0 and errors by match and by record; with firm effects of standard deviation 0.6
  the rule takes the leave-out residual and has its power (20 per cent, where the deviation alone
  has 1); against the leave-out residual with normal errors 2 of 160 cells lose just under one
  point, both on networks of 20 firms; with skewed errors and worker effects near zero it keeps 43
  per cent of the power that the own square had gained, and all of it from 0.3 on. On 10,028
  matches with worker effects of 0.8 and errors by record the variance estimate is 1.6, 1.9 and 2.1
  times the truth for normal, lognormal and rare one-sided errors. One run of the batch's simulation
  program overflowed a thread stack. That program enters a thread pool of its own for every
  evaluation from a worker of another pool, which takes further draws onto its stack while it
  waits; the command does not (the plugin is called from Stata's thread, and the nested loops of the
  design ratio run in one pool). On stacks of 64 KiB, a thirty-second of the default, 2,000 draws
  on the 10,028-match panel overflow in the program's arrangement and complete with the loops in
  one pool.
- **Open after the fifteenth part.** (1) Units with one prediction still cost power on thin
  networks: in the batch's runs the variance estimate is 1.8 to 3.7 times the variance of the
  statistic with normal errors and up to 32 times with the most skewed ones. (2) The rule was chosen
  after runs on panels of this kind, so these runs do not confirm it; the registered campaign has
  to, with thin networks that have large worker effects, large firm effects and errors by record
  among its cells. (3) A contrast with one prediction keeps KSS's choice of square and still brings
  fourth moments: 3.8 and 6.1 times the truth on the 1,035-unit panel with skewed errors. (4) The
  statistic and the loads of workers with three matches or more still hold the worker effects, as
  KSS's leave-out estimator does, so its variance grows with them; not changed. (5) The limits of
  the fourteenth part (a share of 0.1, one half of what the effects leave, 1,000 times the rounding,
  three standard errors of the ratio) rest on development runs. (6) The size run with controls on
  102,911 matches was not finished, and the times and the memory in the record of `fevc_test` are
  those of December 22. Points (1), (2), (3) and (5) of the thirteenth part stand.
- **Done since, sixteenth part** (797d0c8c, 70adbb19, b88033ae). `inference(split)` averages complete
  variance estimates over K choices of the prediction sets: the one of the identifiers, and the same
  planner after random renumberings of workers and firms with a seed of their own, which no outcome,
  other seed or thread count affects (`predictionsets()`, `predictionseed()`). Every choice has its
  own products, corrections and sample of pairs; the estimate, its first term and the bound are
  averaged and a replacement is decided once, on the averages; for a q = 1 interval the matrices and
  the share's variance are averaged and the kind of interval is decided once. No solve is added: the
  draws of the pair sum are dealt to the choices. K is 8 where the leave-out ratios are exact, 2 on
  other networks up to 5,000 moves and 1 above, and less where the plans together would take more
  than a tenth of a planning limit. The spread over the choices is stored beside the numerical error
  (`choice_spread`), with `e(prediction_sets)` and `e(prediction_seed)`. `fevc_test` has the two
  options and keeps one choice as its default. The plugin's `component_split_api` is 15, the split
  schema 10 (the test returns 54 numbers).
- **Checked on the sixteenth part** (development). With `predictionsets(1)` on the split calls the 46
  calls return the bits of 1d00caed; only timings, the stored command line and the new results
  differ. With the defaults `inference(none)` and the default method return the same bits on both
  panels, and `inference(split)` on the 20,000-worker panel (14,047 moves) the same but timings, in
  3.7 s and 5.8 s before and after; on the 1,500-worker panel, which has exact ratios and so eight
  choices, the standard errors move by up to 7 per cent and the memory forecast counts all plans.
  `fevc_test` on the 20,000-worker panel prints the same digits in the same time. Renumbering workers
  and firms of the 1,500-worker panel at random 16 times at fixed outcomes moves the standard errors
  of the worker variance, the firm variance, the covariance and the sum by 1.0, 6.7, 3.7 and 0.3 per
  cent (standard deviations) with one choice and by 0.2, 2.3, 1.1 and 0.15 with the default. In the
  batch's runs: the native numbers agree with the dense reference to 1e-8 on three panels with three
  choices; the standard deviation of the firm variance's standard error over numberings falls from
  27 and 10 per cent to 7 and 2 with eight choices (300 and 1,500 workers) and from 5 and 3 to 4 and
  2 with two (2,400 and 5,000 workers), for calls that take 5 to 10 per cent longer with two and 20
  to 40 with eight; on four panels with 200 outcomes and 8 numberings each the mean of the variance
  estimate over the truth and the coverage do not move (firm variance 1.02, 1.09, 1.06 and 0.98 of
  the truth, covering 90, 93, 95 and 95 per cent), and two numberings disagree on the kind of
  interval in 1.5 to 2.6 per cent of the cases on the small panels where they did in 5.8 to 8.6; the
  reported numerical error is 0.96 to 1.41 times the spread over 60 seeds.
- **Open after the sixteenth part.** (1) `fevc_test` keeps one choice, and its standard error then
  moves with the numbering by 6 to 13 per cent, on large panels as on small ones. With the average
  replaced once the rejection rate fell in 234 of 320 cells of the record (2.25 per cent on average
  against 2.43) but rose in two designs of three movers per firm, where the test rejects too often
  already: from 8.0 and 6.9 to 8.7 per cent with eight choices. There the mean of several estimates,
  some of them negative, is a small positive number that nothing replaces. Replacing within each
  choice and then averaging is to be measured. (2) The dependence on the numbering falls like one
  over the root of K and stays; panels above 5,000 moves keep one choice (2.7 per cent for the firm
  variance at 14,047 moves in the batch's run). (3) In `fevc` an average is less often replaced by
  its larger first term than one estimate, so the reported variances are slightly smaller on
  average; whether that costs coverage on very small panels is for the campaign and the review.
  (4) With projected ratios `choice_spread` leaves out a part that is quadratic in the differences
  between the choices. (5) The campaign needs cells for the average. (6) Found on the way and older
  than this part: the plugin in Stata needs thread stacks of at least 512 KiB, a quarter of the
  default.
- **Done since, seventeenth part** (a5476f7d). The order of averaging and replacing in `fevc_test`,
  which settles open point (1) of the sixteenth part by conditions fixed before the runs. With
  `predictionsets()` above one every choice now replaces its own estimate where it is not positive,
  and the variance is the mean of what the choices report (`r(replaced_sets)` counts them); the
  design ratio for controls stays that of the mean of the estimates before any replacement. One
  choice stays the default and returns the same numbers as before. The split schema is 11 and the
  test returns 55 numbers. `inference(split)` keeps its rule.
- **Checked on the seventeenth part** (development). All gates pass on the commit; against b88033ae
  the 46 calls with the defaults differ in timings only, `fevc_test` on the 20,000-worker panel
  prints the same digits in the same time, and the thirteen further Stata tests pass. In the
  batch's runs, with one choice 162 calls of `fevc_test` return every stored result of b88033ae
  (39 with a replaced estimate, 9 with projections). The two designs of three movers per firm,
  60,000 draws: the rejection rate under the hypothesis is 8.0 and 6.9 per cent with one choice;
  averaged first and replaced once it rises to 8.7 in both with eight choices; replaced within each
  choice it falls to 5.0 and 3.4. Over the 320 cells of the record the mean rate with eight choices
  is 0.95 per cent against 2.43 with one, and the highest 2.9 against 5.0. The condition on power
  failed: with eight choices up to 4 points are lost on the eight panels and 4 to 6 on average on
  the thin networks (9 on one), because a draw in which any one choice is replaced gets a larger
  variance. The standard error of the test moves with the numbering by 5 to 15 per cent with one
  choice on panels of 300 to 10,000 units or matches and by 2.4 per cent on 102,911 matches, and by
  1.5 to 6 and 1.0 per cent with eight, for 0.04 to 0.5 s more on the smaller panels and 4.0 s and
  2.7 times the memory on the largest. The estimate of `fevc` was replaced in at most 1.9 per cent
  of the draws of the sixteenth part's four panels with one choice and in at most 1.0 with the
  default number.
- **Open after the seventeenth part.** (1) `fevc_test` has no default that takes the numbering out:
  averaging first raises the rate where it is too high already, replacing first costs power, and
  with one choice the standard error moves by 5 to 15 per cent on small and medium panels. A device
  with neither cost is a question for the review. (2) With one choice the test rejects 8.0 and 6.9
  per cent in the two designs of three movers per firm (36 workers, 11 restrictions); the record
  states this as a limit of the test on very small panels. (3) With projected entries the estimate
  of one choice uses all draws and is off by a term that is quadratic in the differences between
  the choices; the estimates are shifted so that their mean is the unbiased one, and a replacement
  only raises the variance. Points (2) to (6) of the sixteenth part stand.
- **Next, in this order.** A fourth review of the changes since the third; then a newly registered
  campaign, before any decision on the default.
- **Tracing against KSS's code.** On the older leave-two-out sample our arithmetic with KSS's stored
  prediction weights and pair rule gives 0.983 of their standard error; the first terms differ by 0.4 per
  cent and the gap of 17 per cent sits in the pair term, that is in the prediction sets and the rule for
  pairs without an unbiased product. On the younger sample our arithmetic with their weights reproduces
  their standard error (ratio 1.000; every stored pair record agrees), two short paths with exact entries
  give 0.924 and `inference(split)` 0.862; there 93 per cent of the difference is in the first term, that
  is in which movers predict which. On 200 simulated draws on the younger network (development; the design
  approximates the real wages) the replay of their weights averages 1.06 times the true standard deviation
  and covers 96 per cent; their real-sample value lies at the 88th percentile of that distribution and ours
  would lie at the 31st. The paired comparison on the same 200 draws with the code of ce5e2171 (development;
  to be repeated on the final code): our standard error of the firm variance averages 0.993 of the replay's
  by draw (standard error 0.006; 5th to 95th percentile 0.87 to 1.11), 1.05 times the true standard
  deviation and 1.02 times the standard deviation of our 200 estimates; the reported interval covers in 96.0
  per cent and the plain normal one in 94.5 (163 q = 1 intervals, 37 normal; no draw failed, none replaced).
  The two methods therefore agree on average on this network, and the real-sample ratio of 0.86 lies at the
  4th percentile of the simulated ratios. For the worker variance, the covariance and the sum the standard
  errors are 2.2, 1.4 and 6.1 times the standard deviation of the estimates in this design, which gives the
  stayers no noise, so the bounds guard against noise that is absent there.
- **Checks at a5476f7d.** 1,402 Python tests and the CMG assembly check pass; the Rust core suite passes
  (753 tests) and the plugin crate's (132), with `cargo fmt` and `clippy` clean, and the C shim's own
  three checks; the Stata tests of the split path, of `fevc_test` and of the exact route pass on a
  development plugin built from the commit, and thirteen further Stata tests (display, default
  inference, help examples, replay, split memory, memory policy, stayer options, failures; the
  repeat-measurement standard errors, component centring on the exact and the native route, centring
  options, centring at the mean). Not run: the rest of the Stata suite, an MSVC build, a Linux build.

Status (December 21, after the outside review; the owner's statements of December 21 are in
[docs/DECISIONS.md](docs/DECISIONS.md)):
- **Direction.** The owner wants split-sample standard errors as the default again once the implementation
  is strong ("Once we are confident that we have a very strong SE implementation I'm happy to make it the
  default"), with the objections that KSS's authors are likely to raise answered. Version 0.7.0 is set
  (a4606a04).
  The owner authorized plugin binaries and then stopped their qualification until the review is dealt with;
  nothing is built, merged, tagged or released.
- **Outside review of 8be03a09** (recorded in [docs/SPLIT_INFERENCE.md](docs/SPLIT_INFERENCE.md)). The
  idealized estimator's algebra is confirmed. Ten defects of the production pass were found, reproduced and
  sized: none lowers a standard error on realistic panels, two raise the variance estimate by a few per
  cent. Fixed and pushed (4b32aff3 to ca99d861): the control-adjusted leave-out variance of the leading
  score, the last-resort bound with controls, the residuals behind `e(V)`, two guards of the exact rows and
  the pair list, no q = 1 interval from a search that stopped at its cap, and an MSVC compile error.
- **Fixed since** (8981cb54, ca407334, db8c40c1, 3bd57a77, 6a118def). A stayer's records enter as the mean
  over every balanced split of the others, which does not depend on their order; the smaller square of a
  contrast with one prediction is chosen from averages that leave the contrast's users out; the controls'
  leverage is checked on a unit's whole block, and a unit that fails the check has its bound and no pair
  products; with jointly fitted controls the standard error has the loads of the joint estimate (three more
  solves; the q = 1 remainder too); `e(V)` has the reported variances on its diagonal and adds up.
- **Open from the review.** A check that the leading direction is the leading one (shared with the
  default); the bias and the reported numerical error of the projected entries, which on small panels come
  from the point estimate's projected leverages; a cap on the length of first paths; a stayer's ratio.
- **Decided by the owner** (December 21, second entry in [docs/DECISIONS.md](docs/DECISIONS.md)). Stayers:
  the bound is the default, independence across a stayer's records an option. Controls: the joint fit stays
  the default, the fixed offset an option, and the standard error gets the joint estimate's loads. `e(V)` is
  repaired, not withheld. The test of many linear restrictions is implemented.
- **Measured in the dense reference** (20 simulated cells, two and six years, independent, serially
  correlated, match-correlated and heteroskedastic errors; development runs). The stayer bound holds in
  every cell. Its standard error is 1.35 to 1.99 times the present one for the worker variance, 1.84 to 3.21
  times for the sum, 1.11 to 1.33 times for the covariance, and equal for the firm variance. Under
  dependence within a match the present method's intervals for the sum cover the estimator's mean in 82 to
  90 per cent of draws; no standard error repairs the bias of the worker variance and of the sum there.
  KSS's restriction test rejects 0.6 to 4.2 per cent at a nominal 5 per cent on 16 panels of 10 to 196
  restrictions.
- **Next, in this order.** The stayer bound as the default, with the option, and the imputed ("connected
  at random") standard error beside it; the projected leverages on small panels and split-sample standard
  errors under `algorithm(exact)`; the restriction test.
- **After the fixes.** A second outside review; a table that traces the gaps of 14 and 17 per cent to KSS's
  code on the leave-two-out samples; a newly registered campaign on the final code, since campaigns 5 and
  6 describe the versions they ran; then the default, the plugins and the memo.
- **Checks at 6a118def.** 1,224 Python tests and the CMG assembly check pass; the Rust core suite passes
  (663 tests) and the plugin crate's (130), with `cargo fmt` and `clippy` clean; the Stata test of the split
  path passes on a development plugin built from the same sources. Not run: an MSVC build.

Status (December 21, after campaign 6; the owner's decision of December 20: "a version that we can release
where the new is an option, but not yet the default"; decisions with their evidence are in
[docs/DECISIONS.md](docs/DECISIONS.md), three entries of December 20):
- **The candidate.** `inference(auto)`, the default, reports the repeat-measurement standard errors of
  0.6.1 again, with the numbers of `inference(model)` bit for bit (3bd70cfd). `inference(split)` is a strict
  option: split-sample standard errors where the request carries them, otherwise point estimates with a
  one-line reason. The routing of December 18 stays in the code behind the test switch
  `FEVC_DEFAULT_INFERENCE=split_first`, tested, so that the default can be changed in one place.
- **The variance of the leading score** (e4cb403a, ef420df9). The q = 1 interval of split-sample standard
  errors takes the leave-out estimate where it is usable, in place of the larger of two estimates. Recomputed
  from campaign 5's stored pieces (1,600 draws) the reported intervals cover 0.969 to 0.996 with it, 0.974 to
  0.999 with the larger of the two and 0.930 to 0.999 with the split-sample estimate alone, and are 8 to 13
  per cent shorter than with the larger of the two for the worker variance and the covariance. On the younger
  leave-two-out sample the earlier rule had replaced the whole matrix by a bound; the firm variance's interval
  is now .0211 to .0235 beside KSS's published .0209 to .0234. It is KSS's entry where every mover has two
  predictions; for movers with one their supplement uses a conservative square, and no ordering of the
  matrix is claimed. Standard errors, estimates and normal intervals are unchanged bit for bit.
- **Against KSS's own code** (firm variance, the 300 simulated draws both ran on; development draws). Mean
  standard error 0.00169 against 0.00169 (older leave-two-out network) and 0.00240 against 0.00237
  (leave-one-out); correlation 0.80 and 0.93; equal coverage of the normal intervals; reported interval 1.80
  and 1.61 times 3.92 SDs of the estimates against 1.76 and 1.63 for KSS's q = 1 interval. On a single draw the
  ratio of the two standard errors lies between 0.54 and 1.67 on the leave-two-out network, which places the
  17 per cent gap on the real older leave-two-out sample at the 20th percentile. The 14 per cent gap on the
  younger leave-two-out sample is not traced: one run of KSS's code takes ten hours there.
- **Serial correlation within a job** (development simulation, `.local/serial-20261220/`; AR(1) within every
  match, rho 0, 0.3, 0.6; a two-year and a six-year synthetic panel; 2,400 calls, none failed). The firm
  variance and the covariance stay unbiased and their intervals cover 0.965 to 1.000 (split) and 0.935 to
  0.995 (repeat-measurement). The point estimate of the worker variance is biased upward by 7 and 14 per cent
  in the two-year and by 3 and 7 per cent in the six-year panel, so neither method's interval contains the
  truth; around the estimator's own mean split covers 0.985 or more for the worker variance and 0.905 to 0.975
  for the sum, repeat-measurement 0.895 to 0.940 and 0.815 to 0.920.
- **Campaign 6** (SCC, December 20 and 21; source 38b955f9; manifest `c0b189b0...76d5` frozen before its
  first job; harness, receipt and tables in `.local/bench-20261221/`; recorded in
  [docs/SPLIT_INFERENCE.md](docs/SPLIT_INFERENCE.md)). All 5,683 calls ran and all 5,952 files are present.
  **Verdict "criterion not met": 25 of 26.** Met: coverage of the candidate on 2,000 draws that no version
  had been run on, in all six cells (0.954 to 1.000 by design and component, means 0.971 to 0.994; on the
  older leave-two-out design 0.954, 0.969 and 0.963 for the three components with the q = 1 interval, whose
  normal intervals would cover 0.89 to 0.91); a call without `inference()` against `inference(model)`, bit
  for bit; 4 against 28 threads; and 16 of 17 identity cells against campaign 5's records of 79 real-sample
  calls. Missed: one identity cell. With repeat-measurement standard errors on the older leave-one-out
  sample, one of ten seeds stores a standard error of the sum that differs from campaign 5's in the 13th
  digit. The two campaigns ran that sample on processors of different generations; a diagnostic job with
  the candidate's build on the older generation reproduces campaign 5's records of all ten seeds in every
  stored result. All 41 calls with split-sample standard errors are equal in every judged digit. The cell was
  the registered condition for carrying campaign 5's results on seed noise, time and memory (with their
  three misses) to the candidate; they now rest on a compatibility review recorded with the campaign, and
  whether that suffices or the two parts are rerun on the candidate is the owner's decision.
- **Memo for the authors of KSS** (untracked, `.local/memo-20261220/split_vs_kss.pdf`): what the
  implementation keeps and changes relative to the paper and its Table IV code, the head-to-head numbers, the
  scope. One outside review round is applied (prompt, response and the edit script are in its `review/`),
  and campaign 6's results are in it (December 21).
- **Checks at 38b955f9.** 1,213 Python tests, the CMG assembly check and the parity check pass; Rust core and
  plugin-interface suites pass (776 tests) with `cargo fmt` and `clippy` clean in both workspaces; the full
  Stata suite passes with and without `default` with a development plugin (a clone of this commit). One
  plugin unit test of the progress display failed in release builds on this Mac for a fault in the test
  itself (it read through a reference what the callback writes through a pointer); the test is corrected.
- **For a release with the option, still open, all the owner's.** The version number and the version
  commit; rebuilt and qualified plugins (macOS through `qualify_macos.sh`, which now avoids the stripping
  that macOS 27 rejects; Linux on SCC, whose deploy script expects `main` or a snapshot; Windows through the
  hosted build workflow and the private runner, whose export list predates the split functions); the
  adoption commit with its manifest and the tests pinned to it; merge, tag and release. A preview that an
  outside reader can install needs plugin binaries on a public ref, which the repository rules reserve to
  the owner; with the 0.6.1 binaries `inference(split)` returns point estimates and says that the plugin
  predates it.

Status (December 19, after a pass over the open points of December 18; decisions with their evidence are
in [docs/DECISIONS.md](docs/DECISIONS.md), entries of December 18 and 19):
- **The default on this branch.** `inference(auto)` reports split-sample standard errors wherever the
  request carries them, and otherwise the repeat-measurement standard errors of 0.6.1 with unchanged numbers
  and one line under the table that gives the reason; where neither can be carried it returns point
  estimates with a reason. This is one commit (18edbbd2). Whether it becomes the package's default is the
  owner's decision.
- **The five open points below.**
  1. Requests that split does not carry are answered by that routing. The same command still reports
     different standard errors with a plugin that carries split and without one.
  2. Observation deletion is carried where the model has `nuisance(joint)` and every mover match has one
     observation, as on the two-year Veneto sample; elsewhere the default reports repeat-measurement standard
     errors with the reason.
  3. Memory: the pair list is no longer stored, which lowers the forecast (1.15 against 1.49 GB at about one
     million records, 4.18 against 5.42 GB at about five million). Campaign 5 still misses the limit of 1.5
     on two of the five largest graphs of movers only (1.53 and 1.54; campaign 4: 1.51, 1.57, 1.58 on three).
  4. The small older-worker samples: every solve of the pass is accepted by the complete residual of the
     model operator, and a failed solve for an exact row costs that row only, with tests of that fallback.
     The q = 1 interval takes as the variance of the leading score the larger of the pass's own estimate and
     the leave-out one, as the default does; on draws used in development this raised coverage on the
     leave-two-out design (0.940, 0.985, 0.950 to 0.975, 0.995, 0.980) and brought the intervals on the real
     sample from 0.57 to 0.76 of the default's to 0.86 to 1.01. In campaign 5 split covers on 800 new draws
     of each older-worker design (0.974 to 1.000). On the real older leave-one-out sample its standard errors
     of the firm variance and the covariance still change with the seed, by 4.3 and 5.6 per cent.
  5. Plugins and release checks are as below: no Windows or release plugin, and `run_checks.py` still stops
     on this Mac because the tracked macOS plugin does not load.
- **Also changed.** Split-sample standard errors no longer depend on `nativethreads()` or the memory budget
  (bit for bit at 1 and 8 threads on the panels checked; on the direct solver the point estimate's own
  leverage values can depend on the batch width at about 1e-14, as in 0.6.1). The pass keeps its solver calls
  within the width the solver admits, which under a tight `memory_gib()` or few probes had stopped it.
  A constant added to every outcome (a wage in levels) no longer stops the standard errors of either
  method. Three defects that 0.6.1 has too are fixed: `fevc` typed alone redisplays the estimates, an
  explicit `preconditioner(cmg)` keeps its standard errors, and a design in which every worker is at every
  firm no longer fails in the search for the leading direction. A memory refusal names `memory_gib()`, and
  two failures of very small panels say what to try.
- **Checks at 4b92be9c on this Mac.** 1,213 Python tests, the CMG assembly check, `cargo fmt` and `clippy`
  in both workspaces, 647 core and 92 plugin-boundary tests pass. With a development plugin built from that
  commit the full Stata suite passes under the old default and, with `run_all.do full default`, under the
  new one. `inference(none)` and `inference(model)` are unchanged bit for bit against the commit before each
  change.
- **Campaign 5** (SCC, December 19 and 20; commit b1d0ac8f; limits and task manifest frozen before the main
  run; tables in the record, [docs/SPLIT_INFERENCE.md](docs/SPLIT_INFERENCE.md)). All 5,821 calls completed.
  **Its verdict is "criterion not met": 23 of 26 criteria hold, three are missed.**
  - Met: coverage on 2,000 new draws in all six cells, including L1 and L2 under observation deletion
    (reported intervals cover 0.965 to 1.000); seed noise under match deletion on the two-year sample and
    the 1996-2001 panel (0.3 to 2.2 per cent, limit 3); time on all thirteen inputs (1.10 to 1.17 times the
    repeat-measurement method's, limit 1.2); `inference(auto)` equal to `inference(split)` bit for bit, and
    with weights to `inference(model)`; 4 against 28 threads (largest relative difference 4.3e-10).
  - Missed: seed noise of the covariance's standard error under observation deletion on the two-year
    sample (3.3 per cent; 2.2 under match deletion); memory on two graphs of 6.4 million rows (1.53 and
    1.54 times, limit 1.5; the Veneto inputs need 1.09 to 1.14).
  - How conservative: split's standard errors are 1.15 to 1.55 true SDs for the two variances and the
    covariance on L1 and the two six-year designs and 1.45 to 2.22 for the sum; the repeat-measurement
    method's are 0.96 to 1.11 and 1.06 to 1.37 there, and its intervals cover too (lowest 0.930). On the
    real samples split's standard errors are 1.1 to 1.7 times the repeat-measurement ones, except three
    values of 0.65 to 0.85 on the leave-two-out samples of younger and older workers; the longest interval
    relative to the repeat-measurement one is 2.35 times (covariance, younger workers, leave-two-out).
  - Not shown: a design in which split covers and the repeat-measurement method does not; errors that are
    dependent across matches or across a stayer's years; observation deletion beyond two-year panels.

Status (December 18):
- **Native estimator and command.** `inference(split)` (development) reports all four components on
  any panel length, with controls, with the normal or the q = 1 interval by the default's rule. The
  record with files, checks, timings and coverage is the first section of
  [docs/SPLIT_INFERENCE.md](docs/SPLIT_INFERENCE.md); the method is Section 8 of the note.
- **Campaign 4 on SCC** (commit 9d46a065; limits and criteria written before its first run; tables in the
  record). Coverage is met on all four designs with known truth: 2,000 draws that no version had been run on,
  every draw with standard errors of all four components, reported intervals covering 0.943 to 1.000, standard
  errors of 0.97 to 1.53 true SDs for the two variances and the covariance and 1.44 to 2.23 for the sum.
  Numerical noise through the command is 0.3 to 2.2 per cent on the two-year sample and the 1996-2001 panel
  (limit 3). Time is 1.09 to 1.14 times the default's on all twelve inputs (limit 1.2). The memory limit of
  1.5 times the default's is missed on three synthetic graphs (1.51, 1.57, 1.58); the two Veneto inputs need
  1.12 and 1.15 times.
- **Campaigns 1 to 3 and the numerical noise.** The version of campaign 3 (bbf98436) passed coverage, but on
  real wages its standard errors changed with the seed (the covariance's by 14 per cent on the two-year sample
  and by more than its size on the 1996-2001 panel), which simulated normal errors had hidden. Cause and the
  rules against it are under "Numerical noise" in the record.
- **Review.** Four independent reviewers with a verifier each, and a dense test written by a fifth, found a
  downward bias in a first form of the new first-term rule, a selection that used its own noise, solves wider
  than the memory forecast, a one-sided centering in the exact rows, and false advice in the display. All
  are fixed and tested.
- **What the campaign does not show.** The default's reported intervals covered in all four designs too, and
  split's are 1.20 to 1.49 times as long as the default's on the 1996-2001 designs: no confirmation design has
  split covering where the default does not. That case (a few matches with extreme errors on small two-year
  panels) rests on development runs, in which split degraded less than the default but was not immune. The
  agreement with KSS's own standard errors is for the firm variance on draws used in development. Every design
  has independent errors across matches and across a stayer's years.
- **Open, for the owner's decision on the default.**
  1. What `inference(auto)` does for a request that split does not carry: a machine where the native plugin
     does not load (the default method then runs on the Mata runtime, which split does not have; on this branch
     split plugins exist for the development Mac and for Linux only), weights, `targetweight()`,
     `deletionid()`, `project()`, observation deletion, `algorithm(exact)`, `rng(stata)`, the Mata backend.
     With a fallback to the model-based method the same command reports different standard errors with and
     without the plugin.
  2. Observation deletion, which the paper's main-text benchmark on the two-year Veneto sample uses (the
     supplement reports both deletion rules): split does not carry it, the extension is not sized, and the
     campaign timed both methods with match deletion only.
  3. Memory on graphs where every record belongs to a mover (1.34 to 1.58 times the default's).
  4. The two small older-worker samples: split's standard errors of the firm variance and the covariance vary
     by 4 to 8 per cent with the seed, the solver often certifies no exact row of the kernel there, and that
     fallback has no automated test. On the older leave-two-out sample split's standard errors of the worker
     variance and the covariance are 0.65 and 0.66 of the default's, which the simulation on that network (1.15)
     does not reproduce.
  5. Windows and release plugins, and the release checks, which wait for the decision. Side finding of December
     16 on this development Mac (macOS 27.2.1): the tracked macOS plugin does not load (`fevc_rust probe` returns
     9999); a build without symbol stripping loads. On December 18 `fevc/tools/run_checks.py` therefore stopped in
     the Stata quick suite at `test_backend_routing.do` (a stale probe scalar after the failed load), on this
     branch and in the same place on a clean export of `main`; its audits, the Python tests and the CMG checks
     passed, and the full Stata suite and the install tests behind it did not run. It needs its own check before
     a release.

# Branch plan: split-sample SEs for the full decomposition on general panels — December 12, 2026

Owner's goal (December 12): standard errors taken from the KSS (2020) paper, model-free, for the
firm variance, the worker variance and their covariance, fast enough for very large data.
Conservative fallbacks for units that cannot be split are acceptable; a standard error that is
very conservative for every unit is not a user-facing result. The repeat-measurement model stays
as the alternative. Owner decisions: the SE uses the point estimator's own assumption for stayers
(independent yearly records); the method is written up, reviewed and built as a dense reference
before any native work.

Status (December 12):
- **Method.** KSS's Lemma 5 and the supplement's rules on fevc's deletion units (a mover's
  collapsed match, a stayer's record). A two-match mover enters through the contrast of its two
  match means, with a maximum over the two matches in the first term. Note:
  [docs/split_panel/panel_split_note.tex](docs/split_panel/panel_split_note.tex).
- **Dense reference.** `tools/split_inference/panel_split.py`, synthetic panels in
  `panel_design.py`, tests in `tests/python/test_panel_split.py`. Simulation driver
  `tools/split_inference/panel_split_sim.py` (`run`, `grid`, `table`, and `run-controls`,
  `grid --controls`, `table-controls` for the panels with controls); its records are in
  `docs/split_panel/sim/`.
- **Review.** One GPT Pro round and an independent numerical check found the first statement of
  the bound wrong (branch of the maximum, an uncorrected term, the sample-mean centre, one-path
  movers). The estimator and the note are corrected. A second round (Astra, extra-high effort; the
  owner's reviewer from December 12 on) re-derived the corrected proposition and proof and found
  them correct; its clarifications and its conditions for exact correction products are in.
- **Simulations** (six-year synthetic panels, about 2,400 units, 400 draws, twelve cases): mean of
  the variance estimate at least 1.05 V, coverage 0.94 to 1.00; SE over true SD 1.00 to 1.43 on a
  dense network, 1.12 to 1.91 on a medium one, 1.57 to 2.18 on a sparse one (firm variance 1.00 to
  1.64, worker variance 1.33 to 2.18). The fallback on every unit gives 1.5 to 3.0.
- **Controls** (Section 7 of the note). Wages enter net of the fitted controls and their mean; the
  loads are the record loads of fevc's own point estimate (joint fit, centred), and a unit enters
  through its load-weighted residual. The bound is proved for known coefficients and fixed load
  shifts (Proposition 2; confirmed by a third review, Astra). With fitted controls no bound holds
  in general: the fit absorbs part of the errors, by an amount governed by the leverage of the
  controls on the predictions (the review's counterexample is a control on two records of one
  stayer). Ten simulated panels with year dummies: coverage 0.94 to 1.00, SE over true SD 1.04 to
  2.09, leverage at most 0.073, implied loss -1.4 to -0.3 per cent of V. The record loads cover
  the joint estimate's extra variance when the control index is large (up to 1.99 times the
  two-way variance at a year trend of 0.30), which fevc's current SEs leave out. The Efron-Stein
  fallback, which holds with fitted controls, gives SE over true SD 1.48 to 2.63.
- **Open.** The native route (it needs the record loads of the joint estimate; the current SE
  pass computes those of the fixed-offset estimate), a leverage check for the controls with a
  fallback for units that fail it, real data, tighter fallback products for the term Lambda (the
  exact products apply to few pairs in small panels; the correction still costs most of the
  worker-variance excess), `q = 1` intervals, a replacement for non-positive estimates, many
  controls.

# Branch plan: qualified split SEs and the multi-match alternative — November 22, 2026

Owner request (November 22): make the split-sample route a usable alternative to the
model-based SEs under independence across full worker–firm matches.

1. Qualify the KSS split SE for fevc's two-period firm variance: the same point (retained
   set, person-year weights, centering, year treatment, leverages), the year change in the
   variance, KSS q = 1 intervals for a dominant firm contrast, fresh Veneto draws against
   fevc's reported intervals and the known-DGP oracle, and an opt-in fevc path.
2. Known-mean breakdown of the match bound (true sampling variance, the quadratic term
   counted twice, the cost of predicting match wages), then the next improvement validated
   on fresh draws, including the shrinkage chosen on the earlier draws.
3. Six-year panel (1996–2001): counts and variance shares of matches with two
   match-disjoint predictors, and a hybrid that estimates identifiable terms and bounds the
   rest, where the shares justify it.

The repeat-measurement model stays fevc's default; everything here is opt-in.

Status (November 23, 2026):
- **Item 1 is done.** `fevc_split` reports fevc's own two-period point (`nuisance(joint)`;
  exact points equal fevc's to 1e-15), adds the first-order year-change variance and KSS q = 1
  intervals (`interval(auto)`). `estat split` after `fevc` is the opt-in path. Fresh Veneto draws
  compare it with fevc's reported intervals and the oracle.
- **Item 2 is done.** The known-mean breakdown runs on the earlier and on fresh draws. The
  shrinkage holds up on the fresh draws, and the worker-level max bound (`fevc_match, maxbound`)
  is the next improvement where it is justified (firm variance, covariance).
- **Item 3 is assessed.** Full-panel counts and graph checks are done, as are the variance shares
  and the bound on eight connected subsamples. The hybrid was not prototyped: unbiased terms for
  workers with three or more matches would cut the subsample bound by 18–49%, and two-match
  movers carry most of the rest.
- See [the record](docs/SPLIT_INFERENCE.md).

# Branch plan: match-independent bounds — November 21, 2026

Owner decision: errors are independent across full worker–firm matches
(return spells included); wages within a match may be arbitrarily dependent.
The match is the independence unit even when the computational deletion unit
is a spell, record or custom `deletionid()`.

Plan, in order (opt-in only; the repeat-measurement model stays the default):

1. Dense reference and tests: certificates for the actual point operator
   (`X'CX = A`, `C_gg = 0` at the true match), the eligibility test, the
   fine-deletion repair, the bound `U = 4 Σ_g [(Cy)_g'(y_g − b_g)]²` with a
   whole-match leave-out predictor and prespecified shrinkage, the joint
   matrix, and the two-match refinement.
2. Native two-period levels route, exact and uncentered: firm variance and
   worker–firm covariance on all records with eligible stayers; worker
   variance, firm variance, covariance and their sum on movers.
3. Opt-in Stata path, labelled as an estimated conservative scale with its
   population and eligibility.
4. Audit default centering, controls, weights and randomized projections
   before any equivalence claim for public settings.
5. Older Veneto networks with persistent within-match shocks: FEVC
   model-based against this route and the known-DGP truth, with paired
   whole-command times.

The raw two-prediction product is not shipped as a bound. A single-match
stayer cannot supply an unbiased quadratic worker-variance contribution.

Status (November 22, 2026): steps 1–5 are done for the two-period design. The
opt-in command `fevc_match` passes dense-reference and Stata parity. On 200
draws per older Veneto network with persistent stayer shocks the scale is
1.5–2.4× the sampling SD with the leverage shrinkage and covers 97.5–100%,
at 0.30× and 0.97× usual `fevc` point-only time. Open: general panels and
weights natively, integration into `fevc`, weak-direction intervals, and
validating the shrinkage on independent designs. See
[the record](docs/SPLIT_INFERENCE.md).

# Branch checkpoint: split-sample inference prototype — November 21, 2026

Branch `claude/fevc-split-inference` (from `89ff518a`) implements the KSS
(2020, Section 5.2) split-sample standard error for the two-period
differenced design in the separate command `fevc_split` (plugin schema 4).
By default each mover's two predictions are local least-squares fits on two
disjoint sets of other movers, built as in KSS's replication code: a second
prediction exists whenever Menger's condition holds, and the choices are
deterministic. A nonpositive estimate gets KSS's replacement. The route uses
1,000 random projections. The module also has a dense reference with exact
oracles, witness-path predictions, the supplement's missing-split rule,
Kline's mixed pair ordering, and restriction tests.

On 200 and 100 known-DGP draws on the older Veneto networks the default
route covers 95.0% and 100%, against 95.5% and 100% for KSS's own code and
94.5% and 99% for FEVC's model-based SE. The command takes 4.9–5.0× a
matched point-only run and 0.38–0.41× public `fevc` levels point-only. Status, evidence and open
items are in [the split-inference record](docs/SPLIT_INFERENCE.md). Nothing
here changes `fevc`, the package manifest or the distributed plugins; merging
and any default are owner decisions.

# 0.6.1 published — November 18, 2026

Release [v0.6.1](https://github.com/johannes-schmieder/fevc/releases/tag/v0.6.1)
tags `f3d9f312` after PR #11. It adds the component inference display,
`estat inference` and leading-direction diagnostics under `inference(highrank)`.
The [compatibility review](../native/inference-display-20261118/compatibility.json)
records reuse of the five 0.6.0 binaries and their corresponding source.
The [publication record](../native/inference-display-20261118/publication.json)
covers the four downloaded assets, local and hosted checks, and fresh and
replacement installations through the tag, main, GitHub installer and ZIP.

Current contracts are in the [inference guide](docs/INFERENCE.md) and
[decision record](docs/DECISIONS.md). Candidate promotion follows the
[development acceptance policy](docs/development_acceptance_v1.json).

[Earlier checkpoints through 0.6.0](https://github.com/johannes-schmieder/fevc/blob/ef0ef9b4b083711ed11bb14e3dc04436bb998e38/fevc/PLAN.md#060-published--november-15-2026)
record the preceding release and qualification work.
