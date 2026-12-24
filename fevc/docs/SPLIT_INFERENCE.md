# Split-sample inference

Development record for branch `claude/fevc-split-inference`. The first section describes
`inference(split)`, the split-sample standard errors of `fevc` for general panels, an option beside
the default `inference(auto)`, which reports the repeat-measurement standard errors of 0.6.1. The sections after it
record the two-period prototype of November 2026: the KSS (2020) split-sample standard error and
the KSS Remark 6 test of many restrictions for the **two-period first-differenced design**. The
prototype is not part of the package: `fevc_split.ado` and `fevc_match.ado` are not listed in
`fevc.pkg`. From a `fevc` fit it is reached only through `estat split`, which calls `fevc_split`
where that file is installed (as in the source tree) and otherwise stops with a message. The
distributed plugins are not rebuilt; a merge, a package default or a release are owner decisions.

## `inference(split)`: the general-panel estimator in `fevc` (December 17, 2026)

`fevc ..., inference(split)` reports split-sample standard errors for the worker variance, the
firm variance, their covariance and the variance of the sum, on panels of any length, with or
without controls. They are an option; the default, `inference(auto)`, stays the repeat-measurement
standard errors of 0.6.1 ([DECISIONS.md](DECISIONS.md), December 20, 2026). From December 18 to 20 the
default on this branch reported them wherever the request carried them; that routing is kept behind the
test switch `FEVC_DEFAULT_INFERENCE=split_first`. The benchmark campaigns below ran `inference(split)`
by name; campaign 5 also checked that routing, and campaign 6 the present default. The distributed
plugins predate the method. The method is in
[split_panel/panel_split_note.tex](split_panel/panel_split_note.tex) (Sections 2 to 8). The
two-period prototype described in the rest of this file is separate code.

**How it runs.** Before the first projection the command builds, from the mobility network alone,
two disjoint prediction sets for every match and a list of unit pairs. The point estimate's own
leverage and target projections then supply the kernel entries of these pairs, in two halves, so
that a product of two entries stays unbiased. What the pass adds is three solves for the loads (three more
where the point estimate fits controls jointly), six per pseudo-noise draw (the model-based pass needs four; the firm variance has its own pseudo-noise
here), four for each unit with an exact row of the kernel (8 to 40 units, and three to seven solves for
the centering of these rows), and the search for the leading directions with its remainder solves.

**Calls of the solver.** The search for the leading directions is a chain: each of its solves needs the one
before, and one solve keeps one thread busy. Most other solves of the pass do not wait for it. So a step of the first
search shares its call with a step of the second search and, where threads are left, with the solves for the exact
rows, the replicates of the first term and the pseudo-noise. Beside controls the pass needs the solutions of the point
estimate's target projections without the controls. With the `cmg` preconditioner these are an intermediate result
of the solves that the point estimate made, and are kept from there; so are those of the repeat-measurement
pass. The direct solver refines the columns of a call to a target that they have in common, so a wide call carries
the groups in which its columns would have been solved, and each group has its own target. The numbers are then those
of separate calls, bit for bit. The eigenvalue of a direction can end the second search at a step that it has
already passed. Such a solve, which nothing takes, is in the work of `e(rust_execution_receipt)` and not in
`e(inference_solver_columns)`. When a solve for an exact row fails, the solves made by then can be others than in
the order of the units: `exact_solves` and the largest residuals of the receipts, not the estimates, can depend on this.

**Numerical noise.** Real wages have a few extreme values and a network has a few pairs of matches that it
ties closely together. Four rules keep one of them from deciding the standard error.

- The exceptional pairs of units (hundreds of millions on large panels) are sampled to two million of each
  kind, each pair with a probability in proportion to a guess of its correction: the sizes of the two
  units' leave-out products times the weights with which the predictions tie them together. The weighted
  sum is unbiased for the full one. With equal probabilities, used before December 17, a single sampled
  pair could make up most of the sum on real data.
- The pseudo-noise are random signs, not normal draws. The eight movers' units with the largest part in its
  noise (by the size of the leave-out product, the leave-out ratio and the leverage) are left out of the draws,
  and so are the units of the next rule; their pairs are summed exactly from the rows of the kernel that the
  solves for them give. A dense calculation on a panel of 96 workers checks this sum
  (`rust/crates/vckss-core/tests/split_panel_attachment.rs`).
- The kernel entries of at most 16 matches (or pairs of matches of one worker) are solved exactly: those whose
  pairs carry most of the noise that the projections leave, predicted without the entries themselves, until
  it is below one per cent of the standard error.
- Where the estimate takes the larger of two bounds, or a product that depends on the sign of a coefficient,
  noise in the entries would push it up. In the pair sum the averaged entries decide and the product of the
  two halves is evaluated. In the first term of the two-match workers the result is the mean of three
  versions: each assignment of the halves evaluated at the choice of the other, and the averaged one. On
  the dense and the medium reference panel (60 and 106 workers) the variance is on average 0 to 2 per cent
  above the one with exact entries at 800 projections and 1 to 9 per cent at 200; on the sparse one (88 workers,
  20 firms) 1 to 4 and 11 to 54 per cent. On simulated two-year and six-year panels of about 110,000 and 277,000
  mover matches the standard errors at 200 projections are 1 to 6 per cent above those at 3,200.

The exact rows are a refinement and can fail: the matches that need them most bridge weakly joined parts of
the network, and the solution for such a unit vector is large against its right-hand side. Two rules decide
which solves the pass accepts.

- **Certificate.** Every solve of the split-sample pass is accepted by the complete residual of the model
  operator at the general gate (1e-9), which forms the prediction of each record before it subtracts. The
  direct solver's own check computes the same residual from sums by firm; at firms with many records it
  cancels, and it can stand above the gate for a column whose residual formed record by record is far below
  it (1.5e-7 against 1.2e-10 on a synthetic network of 2.7 million records). The pass sets the direct
  solver's verdict aside; only a residual that is not finite is still refused there. `e(split_panel_design)`
  counts these columns in `deferred_solves` and gives the largest residual of each check among them in
  `deferred_residual` and `accurate_residual`. The point estimate and the repeat-measurement pass keep the
  direct solver's check, and the full-CMG receipt's maximum residual covers the columns it certified itself.
- **No exact row.** When one of the solves for exact rows (the centering of the rows, the fits of the unit
  vectors and their images) fails because a residual stays above the gate (`FullResidualFailed`),
  the iteration limit is reached (`PcgMaxIterations`), or the iteration stagnates or breaks down
  (`PcgStagnation`, `PcgCurvatureBreakdown`, `PcgPreconditionerBreakdown`), that unit and every unit after
  it have no exact row: they stay in the draws with their projected entries, the units solved before keep
  their rows, and the command goes on. A call of several columns that fails so is first made again in calls
  of the planned width (three for the images), and one of these that fails one column at a time. The unit
  of the first column that fails alone is the one that ends the rows, so the units with exact rows do not
  depend on the width of the calls. Any other error, and any failure of another solve of the pass (loads,
  pseudo-noise, the leading directions and their remainders), stops the attempt. When a call that the
  searches share with other solves fails, the searches first go on without these. A caught iteration-limit
  failure first runs its 10,000 iterations; these solves have no cap of their own.

**Thread count.** The results do not depend on the number of threads or on the memory budget, which
set the widths of the batches of projections and of the solver calls of the pass. The products of a pair's
values are summed in blocks of eight consecutive projections, counted from the first of each half, each
block in one fixed order, and the blocks are added to the entry in their order; the projections of a block
that a batch leaves incomplete, at most seven, wait for the next batch, and the last block of each half
is shorter. The pair sum of the exact rows is added over the units in their order, whatever calls
their solves ran in, and the sums that set the sampling probabilities of the exceptional pairs run over
blocks of fixed size. This rests on each solver column not depending on the other columns of its call,
as on the diagonal queue and, on the inputs checked, the direct solver; where it does not, the point
estimate's leverage values already depend on the batch width (about 1e-14 relative in one synthetic
benchmark panel on the direct solver), and so does what the pass computes from them. Through the command,
`nativethreads(1)` and `nativethreads(8)` give identical `e(b)`, `e(V)`, `e(inference_intervals)`,
`e(split_panel)` and `e(split_panel_design)` but its times, on six-year panels with stayers on the
diagonal queue and on the direct solver, and on a two-year panel under `deletion(match)` and
`deletion(observation)`, each with and without a control. Against the package before this change the
standard errors moved by at most 3.4e-9 relative and the interval bounds by at most 1.8e-9;
`inference(none)` and `inference(model)` are unchanged bit for bit. Recording the projections takes 15
to 30 per cent longer (the leverage projections alone up to 53 per cent on a small panel), the whole pass
about 1 per cent.

**The variance of the leading score.** The q = 1 interval uses as the variance of the leading score
the leave-out estimate that recentres the leading square, which is the 11 entry of KSS's own covariance
estimate (their Section 6.2; for observations without a second prediction their supplement uses the centred
square there, and the leave-out estimate is kept here; with the controls fitted jointly it is that of the joint
fit without each unit, and the same number recentres the square, see finding 6 of the second outside review; under
`nuisance(fixedoffset)` it is formed, as on the default route, with the control-adjusted weights of the score,
their within-unit terms and the two-way leave-out factors, and the leave-out estimate with the direction itself
recentres the square), wherever it is positive and gives a positive definite matrix with the pass's
estimates of the covariance and of the remainder's variance. Where it does not, the matrix is the pass's
estimate, or its bound if that is not positive definite, with the variance of the score raised to the
leave-out estimate where that is larger. Both estimates of the score's variance rest on the few units that
carry the direction, the pass's own on products of two residuals of those units. Recomputed from the
stored pieces of campaign 5 (1,600 draws on the two older-worker designs), the reported intervals of the
worker variance, the firm variance and the covariance cover 0.969 to 0.996 with the leave-out estimate,
0.930 to 0.999 with the pass's own estimate alone and 0.974 to 0.999 with the larger of the two, which was
the rule from December 19 to 20 and the one campaign 5 ran; with the leave-out estimate the intervals of
the worker variance and the covariance are 8 to 13 per cent shorter than with the larger of the two. On the
younger leave-two-out sample the earlier rule had replaced the whole matrix by the bound; with the
leave-out estimate the reported interval of the firm variance is 0.80 and that of the covariance 0.47
times as long, and the firm variance's interval, .0211 to .0235, is next to KSS's published q = 1 interval,
.0209 to .0234 (development evidence; see [DECISIONS.md](DECISIONS.md), December 20, 2026). Campaign 6
then ran the rule on 2,000 draws that no version had been run on and met every coverage criterion (0.954 to
1.000; below).

**A search that did not converge.** A leading direction whose search stopped at its cap of solves without
converging is not certified, so the component gets no q = 1 interval: its `q1_status` in
`e(inference_intervals)` is 6, as for an uncertified mode, and it keeps the normal interval, with the
warning of `estat inference` where the rule calls for the q = 1 interval. Repeat-measurement standard
errors keep the q = 1 interval of such a search.

**A direction that is not the leading one.** A small residual shows that a direction is an eigenvector, not that its
eigenvalue is the largest. Each search after the first starts from the direction of the component before it, and on a
network with a symmetry that start can have almost no part in the leading direction. The split-sample pass therefore
searches again for the worker variance, the firm variance and the covariance from a fixed start of their own. The
second search is a Lanczos iteration of two vectors whose largest value never exceeds the largest eigenvalue. If it passes the
first search's eigenvalue by more than the tolerance (0.2 per cent), or does not settle within 80 steps (twice the first search's cap), the
component gets no q = 1 interval: `q1_status` is 8 and a line under the table says so. On small panels a certificate
decides in its place (finding 18 of the third outside review, below). Repeat-measurement standard errors
have no such check. For the variance of the sum the eigenvalues are known (finding 20 of the second outside review, below).

In the benchmark program (direct solver, 8 threads), on eight weakly joined synthetic networks of 54,000
workers and 4,200 firms on which no exact row was certified before these rules, 25 to 31 units now have exact
rows; three more runs (169,488 records, and two of 2.7 million records with 1,000 firms) that stopped with
`FullResidualFailed` now complete, with 17 to 30. Per run 6 to 63 columns are deferred, with largest accurate
residuals of 2.4e-11 to 1.2e-10. On four inputs whose rows were certified before, the reported variances move
by at most 8.8e-12 relative, from the image calls of one unit each. In campaign 4 (commit 9d46a065, before these rules) no row was certified in 74 per cent of the
draws on the leave-two-out network of older workers and in 16 per cent on the leave-one-out network; their
rejections (residuals of 2e-9 to 6e-9) are of the kind the certificate now accepts, which is inferred from
the synthetic networks and not yet measured on these networks. `rust/crates/vckss-core/tests/split_panel_attachment.rs`
injects solver failures into the exact-row solves of a 96-worker panel and checks which units keep their rows.

**The reported numerical error.** `numerical_error` in `e(split_panel)` is the numerical standard error of the
reported variance estimate from the random inputs of the pass, but for those named below; that of the standard error is half as large in
relative terms. It has two parts. `pair_error` is the error of the pair sum: the spread over the pairs of
pseudo-noise draws, the sampled pairs of units and the projected entries of these pairs. The other part is that of
the first term, whose loads and leave-out residuals rest on the point estimate's projected leave-out ratios. The
pass keeps the sums behind the diagonal entries of every mover unit, and of the 4,096 records of stayers in which the noise of
the ratio can matter most, for eight groups of consecutive projections,
evaluates the first term again without each group, and takes the jackknife spread. The loads are linear in the
ratios, so a replicate takes three solves (24 in all, `replicate_solves`), with or without controls. The two parts are
added as if they were independent. A variance that was replaced holds no pair sum, and its error is the second part
alone. Held at their values in the replicates are the choice of the units with exact rows, the flags of the
controls, the effect of the ratios on the pair sum and on the corrections of a two-match worker's branches, the
ratios of the other stayers, the weights with which `combinations()` forms the correlation and the shares, which
come from the projected point estimates, and, for matches within which a control varies, the change of the correction across the
match sum. The noise of the joint fit's target diagonals is taken to be that of the two-way ones, which come from
the same projections. The error of the q = 1 interval's further inputs is not reported. The estimates themselves are
the same bits as before. The command names the components where the numerical error exceeds 5 per cent of the
standard error: a standard error off by 5 per cent moves the coverage of a 95 per cent interval by about one point.
Measurements are under finding 12 of the second outside review, below.

**Exact leave-out ratios on small panels.** On a panel of at most 2,000 coefficients (workers, firms less one, and
controls) and at most 10,000 deletion units the pass takes nothing from the projections: the leverages, the target
diagonals and every kernel entry come from dense matrices over the worker and firm effects, and the pair sum runs
over all pairs of units instead of pseudo-noise draws. This holds with and without controls and for both values of
`nuisance()`. The point estimate keeps its own projections, `probes()` and numerical MCSE, so `e(b)` is what
it is without exact ratios, and the standard errors describe the leave-out estimate with exact ratios. They do not change with
`seed()`, `inferenceseed()` or `probes()`, `numerical_error` is zero, and `exact_geometry` in
`e(split_panel_design)` is 1. Four things can still depend on a seed. The start of the search for the leading
direction and the simulated critical value of the q = 1 interval move that interval, not the standard error. The
sample of exceptional pairs moves the standard error where a kind has more than two million of them; its error is
then in `numerical_error`. And the interval is centred on the point estimate, which has its projections. The standard errors still
depend on the numbering of workers and firms, below.

`exact_limit(#)` moves the limit, as it does for the exact point estimate. Its default there is 500 coefficients. The pass
goes to 2,000, the largest value the option accepts, because the projections are at their worst just above 500: on the
six-year panel of 766 coefficients they leave noise of 6, 12, 12 and 2 per cent in the four standard errors at 200
projections, and the exact entries cost 0.2 seconds more. A value that is given holds for both, so `exact_limit(2)` gives the projections
on any panel and `exact_limit(500)` gives them above 500. Where the matrix of the network cannot be
inverted to a residual of 1e-9 the pass keeps the projections, and the report says so.

**The numbering of workers and firms.** The standard errors depend on one more arbitrary input, on panels of every size and
with exact ratios as well: the order of the worker and firm identifiers. The two predictions of a unit come from short paths, and
where several are equally short the order of the identifiers decides. KSS's estimator has the same
choice. Every numbering gives a valid estimate; the difference is noise of the estimator from one choice of the
prediction sets, and `numerical_error` does not contain it. On small and medium panels the command therefore averages
the estimate over several choices of the sets, eight with exact ratios and two on other panels of at most 5,000 moves, which
takes out most or some of this noise ("Averages over choices of the prediction sets", next). The numbers in this paragraph are those of
one choice, which larger panels keep and `predictionsets(1)` gives on every panel. The order of the rows is something else: shuffling the
rows leaves every standard error the same to the last bit.

Under the defaults two parts of the variance estimate do not depend on the numbering: the stayers' squares and the
squares of the matches of two-match workers. Where many movers have two matches these are most of the estimate for the
worker variance and the sum, whose standard errors then hardly move; on an earlier panel of 380 coefficients without such workers
they moved by 13 and 10 per cent. For the firm variance everything depends on it, and the estimate is the
difference of two larger numbers: on the first panel below the first term is 4.4 times and the pair sum 3.4 times
the estimate.

*Development runs* (simulated panels without controls, normal errors; the 300-firm panels with 200 projections, where a new
numbering also draws new projections). The standard deviation of the standard error over random numberings, in
per cent of its mean, for given outcomes: under the defaults for the four components, the mean over five draws of the outcomes and 160
numberings (three and 96 on the larger panels); and for the firm variance over more draws of the outcomes (500, 300, 200 and
200, eight numberings each) the median, the 90th percentile and the largest. The last column is the standard deviation over the seeds
for the firm variance, at one numbering.

| Panel | Movers | Coefficients | Worker | Firm | Covariance | Sum | Firm: median, 90th, largest | Seeds, firm |
|---|---|---|---|---|---|---|---|---|
| two years, 60 firms | 330 | 959 | 0.3 | 34 | 13 | 0.0 | 22, 44, 94 | 0 |
| six years, 50 firms | 278 | 449 | 2.0 | 21 | 9.6 | 1.8 | 19, 36, 63 | 0 |
| two years, 300 firms | 2,394 | 6,299 | 0.6 | 5.3 | 3.9 | 0.3 | 6.3, 11, 24 | 2.4 |
| six years, 300 firms | 3,334 | 6,299 | 0.5 | 6.4 | 3.3 | 0.4 | 4.5, 6.6, 8.6 | 1.5 |

It is larger for outcomes whose standard error comes out small. With `stayernoise(independent)` and `twomatch(symmetric)` it is the
same for the firm variance, 5 to 16 per cent for the covariance, and 1 to 7 for the worker variance and the sum. On earlier panels, each
with one draw of the outcomes and 16 to 40 numberings, it was for the firm variance 13 to 40 per cent on three panels of 121 to 449
coefficients, 1.6 on a two-period panel of 1,039 with 600 movers, 14 on the third panel above, 4.0 with 7,925 movers and 1,000 firms
on two periods and 5.8 on the fourth panel above (1,000 projections on the last three). In these runs it was smaller on the
panels with more movers; no rate is established. The kind of interval can change too: on the two small panels two numberings disagree on it in 14 to 18 per cent of the draws
for the firm variance and in 8 to 12 for the covariance.

**Averages over choices of the prediction sets.** `predictionsets(#)` sets the number K of choices, 1 to 16. The first is the
one that the identifiers give; every further one is what the same planner finds after workers and firms are renumbered at
random, with `predictionseed()` (default 1) as the seed. The choices depend on the network and this seed, never on the outcomes, the
other seeds or the number of threads. Without the option K is 8 where the leave-out ratios are exact, 2 on other panels with at most
5,000 moves (a match of a worker with three or more, or a worker with two), and 1 above; it is smaller, down to 1, where the choices together
would take more than a tenth of a limit on the planning work.

*The rule.* Let V_k be the estimate for the movers under choice k, F_k its first term and B_k the bound with one square for every
unit, each computed completely, with the predictions, the products, the corrections and the sample of pairs of
choice k. V_k, F_k and B_k are averaged; no prediction and no residual is. The mean of the V_k is reported if it is positive, otherwise that of
the F_k, otherwise that of the B_k, and the stayers' squares are added. For a q = 1 interval there is one direction; the entries of the
covariance of the leading score and the remainder, those of its bound and the variance behind the lead share are averaged, and then the kind of interval
is decided once. If the mean of every V_k is at least the variance, so is that of their average, with any errors. The point estimate, the projections and
the exact rows are common to all k. The average takes no more solves: the draws of the pair sum are shared out over the choices.

*What it does to the reported variance.* The average is replaced less often than one estimate, and a replacement makes the variance larger.
The mean of the reported variance is therefore usually a little smaller than with one choice, while that of the
estimate before replacement is the same on average over the numberings.

*What it leaves.* The part of the noise that comes from the sets falls like one over the root of K and does not vanish: with other identifiers all K choices
are others. The noise that the outcomes bring into a standard error stays. `choice_spread` in `e(split_panel)` is
the standard deviation of the variance estimate over the K choices; divided by the root of K it estimates what is left, and `estat inference`
shows both in per cent of the standard errors. It is not part of `numerical_error`.

*Development runs* (December 24, 2026; simulated panels over six years, and one of 2,400 workers over two, without controls; one draw of the outcomes). Time is the
median of nine calls on 16 threads, interleaved, with its change against K = 1; memory is the peak of the process. The last five columns are standard deviations of the
standard error in per cent of its mean: over 16 random numberings, and for the firm variance over 16 seeds.

| Workers | Moves | Ratios | K | Seconds | Memory, MB | Worker | Firm | Covariance | Sum | Seeds, firm |
|---|---|---|---|---|---|---|---|---|---|---|
| 300 | 194 | exact | 1 | 0.51 | 68 | 1.6 | 27 | 13 | 0.4 | 0 |
| | | | 2 | 0.53 (+3%) | 68 | 0.8 | 15 | 5.2 | 0.3 | 0 |
| | | | 4 | 0.56 (+11%) | 73 | 0.5 | 13 | 5.2 | 0.2 | 0 |
| | | | **8** | 0.62 (+21%) | 78 | 0.4 | 6.7 | 2.7 | 0.1 | 0 |
| 1,500 | 1,086 | exact | 1 | 0.84 | 173 | 0.8 | 10 | 2.5 | 0.5 | 0 |
| | | | 2 | 0.88 (+5%) | 182 | 0.6 | 6.2 | 2.0 | 0.3 | 0 |
| | | | 4 | 0.98 (+16%) | 196 | 0.4 | 3.4 | 1.2 | 0.2 | 0 |
| | | | **8** | 1.16 (+38%) | 225 | 0.3 | 1.6 | 0.8 | 0.2 | 0 |
| 2,400, two years | 911 | projected | 1 | 0.70 | 102 | 0.8 | 5.2 | 4.7 | 0.4 | 0.8 |
| | | | **2** | 0.76 (+9%) | 112 | 0.8 | 4.3 | 4.1 | 0.4 | 0.8 |
| | | | 4 | 0.89 (+27%) | 126 | 0.7 | 2.3 | 3.2 | 0.4 | 1.1 |
| | | | 8 | 1.14 (+63%) | 159 | 0.8 | 2.1 | 2.7 | 0.5 | 1.0 |
| 5,000 | 3,504 | projected | 1 | 1.21 | 186 | 0.6 | 3.0 | 1.4 | 0.5 | 0.3 |
| | | | **2** | 1.31 (+8%) | 212 | 0.5 | 2.3 | 1.1 | 0.4 | 0.3 |
| | | | 4 | 1.53 (+26%) | 253 | 0.5 | 1.7 | 1.0 | 0.3 | 0.3 |
| | | | 8 | 1.94 (+60%) | 332 | 0.5 | 1.2 | 0.6 | 0.3 | 0.3 |
| 20,000 | 14,047 | projected | **1** | 3.39 | 536 | 0.4 | 2.7 | 0.9 | 0.2 | 0.2 |
| | | | 2 | 3.71 (+10%) | 656 | 0.3 | 1.8 | 0.7 | 0.2 | 0.1 |
| | | | 4 | 4.35 (+28%) | 825 | 0.2 | 1.3 | 0.6 | 0.1 | 0.1 |
| | | | 8 | 5.68 (+68%) | 1,174 | 0.2 | 1.2 | 0.4 | 0.1 | 0.1 |

The number without the option is in bold. With year dummies and age squared the columns are much the same, but for the firm variance on the smallest panel (8.7, 6.0, 4.6 and 3.2 per
cent); the added time is a smaller share of a longer call: 5 to 7 per cent for two choices on the three panels with projections. On those panels a new numbering
also draws new projections, whose part does not fall with K. Two choices would stay within a tenth of the time on the largest panel
too, for a fifth more memory; a panel of this size and above keeps the time, the memory and the numbers of one choice.

*What it buys*, over the outcomes (development runs; four simulated panels without controls, independent normal errors; 200 draws of the
outcomes with eight random numberings each, and the true variance from 2,000 draws of the point estimate, 7,000 for the last panel). For
one choice and for the number without the option: the mean of the reported variance over the true variance, the share of the reported
intervals that cover, the standard deviation of the standard error over the numberings for given outcomes and over the outcomes, in per
cent of its mean, and the share of pairs of numberings of the same outcomes that disagree on the kind of interval.

| Panel | Component | Choices | Variance over truth | Coverage | Over numberings | Over outcomes | Kinds disagree |
|---|---|---|---|---|---|---|---|
| 900 workers, 60 firms, two years (exact) | firm | 1 | 1.02 | 90 | 10.9 | 21 | 5.8 |
| | | 8 | 1.02 | 90 | 3.7 | 18 | 2.6 |
| | covariance | 1 | 1.66 | 99 | 9.8 | 21 | 8.1 |
| | | 8 | 1.66 | 99 | 3.5 | 19 | 2.4 |
| 400 workers, 50 firms, six years (exact) | firm | 1 | 1.11 | 94 | 17.2 | 24 | 6.2 |
| | | 8 | 1.09 | 93 | 7.4 | 20 | 1.5 |
| | covariance | 1 | 2.39 | 100 | 9.8 | 15 | 8.6 |
| | | 8 | 2.36 | 100 | 3.8 | 13 | 2.5 |
| 6,000 workers, 300 firms, two years | firm | 1 | 1.06 | 95 | 3.4 | 8 | 1.7 |
| | | 2 | 1.06 | 95 | 2.6 | 8 | 1.2 |
| | covariance | 1 | 1.97 | 99 | 3.3 | 10 | 4.3 |
| | | 2 | 1.97 | 99 | 2.7 | 10 | 4.2 |
| 5,000 workers, 250 firms, six years | firm | 1 | 0.98 | 95 | 4.5 | 6 | 0 |
| | | 2 | 0.98 | 95 | 3.2 | 6 | 0 |
| | covariance | 1 | 2.11 | 99 | 2.7 | 5 | 0 |
| | | 2 | 2.11 | 99 | 2.0 | 4 | 0 |

For the worker variance and the sum the reported variance is 3.1 to 5.2 times the truth with either number, all intervals cover, and the numbering moves the
standard error by at most 3 per cent with one choice and 1 with the average. The mean of the variance and the coverage hardly change; the standard errors of the
firm variance and the covariance depend on the numbering a third to a half as much with eight choices and about three quarters as much with two. Most of
what moves a standard error is the outcomes, which no choice of the sets changes. Simulation error: 3 per cent in the true variance (1.6 for the last panel),
1 to 2 points in the coverage of the firm variance.

**An exact point estimate.** `algorithm(exact)` carries split-sample standard errors, and so does `algorithm(auto)`. The
second takes the exact estimate up to `exact_limit()` coefficients and projections above, as it does without
standard errors. The dense estimator gives the point estimate and everything that is reported about it: `e(b)`, `e(results)` and the
decomposition are those of `inference(none)` to the last bit, `e(algorithm)` is `exact`, `e(probes)` is zero and the numerical MCSE
is `exact_zero`. A run of the generic engine beside it, in the same native call, gives the standard errors: the numbers of
`algorithm(jla)`, bit for bit. That run has a point estimate from projections, which is not reported. The correlation, the shares, the
combinations and the sensitivity diagnostics are formed at the exact estimate inside the run, since the weights of the first two depend
on it.

*The intervals.* The normal intervals are centred at the exact estimate. A q = 1 interval is built from the recentred leading square and the
remainder of one decomposition, whose sum is the pass's own estimate with exact ratios; the command shifts it by the
difference to the reported estimate, as on the other routes. Without controls and under `nuisance(fixedoffset)` that difference is
rounding (at most 3e-11 on the test panels, 3e-9 under `centering(corrected)`). With jointly fitted controls the decomposition is that of the fixed-offset estimate,
and the shift is the difference of the two estimators, as before.

*The size of the panel.* The dense estimate exists up to 2,000 coefficients, within the limit of the exact ratios. Their second limit, 10,000
deletion units, can be passed, when a few workers have very many records. The standard errors then rest on projected ratios, with
`exact_geometry` at 0 and their noise in `numerical_error`, and the point estimate stays exact. A refusal would withhold usable standard errors for a noise
that is reported.

*Identified deletions.* The generic engine certifies from sums within matches that every deletion leaves the coefficients of the
controls identified. That condition is sufficient only: movers alone, whose matches cover the same years, fail it with year dummies.
The dense estimator checks every deletion itself, so the run beside it does not repeat the certificate, and such panels have standard
errors under `algorithm(exact)` where `algorithm(jla)` gives no estimate at all.

*Development runs* (simulated two-period panels without controls, one run each, a machine with other work on it). Seconds of the whole command and
forecast memory. The dense estimator takes nearly all of the time; the standard errors add at most about a second.

| Coefficients | exact, no standard errors | exact, `split` | `algorithm(jla)`, `split` | Memory, exact and `jla` (MB) |
|---|---|---|---|---|
| 419 | 2.7 | 2.7 | 0.5 | 103, 38 |
| 579 | 6.8 | 6.8 | 0.6 | 180, 53 |
| 1,219 | 73 | 72 | 1.0 | 734, 133 |

`algorithm(exact)` and `algorithm(auto)` choose the preconditioner and the batch width themselves. With `preconditioner()` or `batch()` set they
return point estimates with that reason.

*Development runs* (native pass, one draw of the outcomes on each fixed panel, 2 threads, 200 projections, a machine
with other work on it). The exact variance estimate over the mean of four runs with 16,000 projections, for the worker
variance, the firm variance, the covariance and the sum; the standard deviation across the four runs of the first panel
is 0.013, 0.026, 0.025 and 0.007. The first seconds below are with 200 projections.

| Panel | Exact over projected |
|---|---|
| six years (770 mover matches, 319 stayers) | 1.006, 1.014, 1.009, 1.005 |
| the same with year dummies | 1.004, 1.010, 1.007, 1.004 |
| the same with a control that varies within matches | 1.003, 1.012, 1.006, 1.005 |
| the same with that control and `nuisance(fixedoffset)` | 1.005, 1.013, 1.009, 1.005 |
| two periods, 400 workers | 0.997, 0.993, 1.010, 0.998 |
| the same with the control | 0.998, 0.993, 1.011, 0.998 |

| Coefficients | Projections (s) | Exact (s) |
|---|---|---|
| 595 | 0.12 | 0.19 |
| 766 | 0.19 | 0.35 |
| 1,208 | 0.24 | 0.77 |
| about 1,980 | 0.43 | 2.3 to 2.5 |

At 1,980 coefficients the peak memory is 0.16 to 0.18 GB against 0.04. The command's forecast holds the matrices.

**A limit on the planning work.** A prediction uses a whole path between the two firms of a move. Where the only
detours are long, as on a ring of firms, the fit of a prediction costs the cube of its length, and so do the
searches that the evaluation repeats for pairs of moves that use each other. A path is never cut: a prediction from a
part of it would not have the mean of the match it predicts, and the products built on it would be biased. The plan
therefore counts its steps (edges visited by the searches, and a sixth of the cube of a set's size for its fit) and is
refused where

- the steps of the predictions, with one more fit for every edge in the sets of a move with two
  predictions (of 24 matches, or of the size of the larger set if that is more), exceed 1e11 plus 500,000 for every move
  of the network (a two-match worker, or a match of a worker with more); the edges that the further searches visit
  count too, as the evaluation makes them;
- one prediction needs more than 2,000 matches, whose matrix alone takes 32 MB per thread; or
- the pairs of units whose kernel entries the projections fill exceed 20 million plus 500 for every move.

A prediction made for a pair of moves that use each other has at most the 24 matches, or the size of the larger set, that the plan
counts. Where the detour that avoids the other move is longer, its fit is not begun and the pair takes KSS's rule for pairs without
such a prediction, which is valid too. Before (finding 16 of the third outside review) the plan counted a fit of the size of the
larger set, while the detour could be many times longer, so that the work was not bounded. On simulated panels of 20,000 and 215,000 workers
none of the 68,594 and 704,329 predictions made for pairs had more than 11 and 17 matches, so nothing changes there.

The rules on the plan look at the network and nothing else and apply before the first projection. Which pairs are searched for depends on the sample of
pairs, so a network very close to the limit can be refused later, in the evaluation. The number of threads never matters. `inference(split)` then returns the point estimates with the reason "the
calculation that carried them needs more planning work than allowed (long detours)"; it does not change the method or the
predictions. The limits are far from panels of the usual shape:

*Development runs* (simulated panels, 16 threads on a machine with other work on it).

| Network (moves) | Steps per move: predictions, further searches | Listed pairs per move | Plan |
|---|---|---|---|
| 2,000 workers, 200 firms (1,322) | 300, 3,100 | 100 | 0.01 s |
| 215,000 workers, 17,000 firms (137,805) | 5,600, 6,700 | 71 | 0.3 s |
| 2 million workers, 200,000 firms (1.27 million) | 24,600, 7,200 | 48 | 3.8 s |
| 6 million workers, 400,000 firms (3.86 million) | 46,000, 7,900 | 50 | 17 s |
| ring of 400 firms, one mover between neighbours | 10.7 million, 0 | 1,600 | 0.5 s |
| ring of 880 firms, about the largest that passes | 114 million, 0 | 3,500 | 11 s |
| ring of 950 firms | refused | | 8 s; 95 s on one thread |
| ring of 170 firms, two movers between neighbours | passes | | 0.1 s |
| ring of 180 firms, two movers between neighbours | refused for the further searches | | 0.1 s |

A refusal for the steps of the predictions comes only once they are spent, so it can take as long as the limit
lets a plan run. The number of further searches is an upper bound, so some networks are refused whose searches would
have ended sooner. By its running time on 8 threads (90 seconds on a loaded machine) the evaluation of a ring of 300 firms with
two movers between neighbours took roughly half its forecast; that ring is now refused.

**Rounding on rings.** Rings within that limit could still end with point estimates and "return code 498", or with
`TARGET_IDENTITY_FAILED`. The standard errors were right in both cases, and a check was too tight. The command checks
that the 4 × 4 covariance matrix adds up, to 1e-12 of the variance of the sum. On a ring the variances of the worker variance and
the firm variance are thousands of times that of the sum, in which they cancel (1.8e9 and 1e5 on 800 firms), so the rounding of the
large entries, 1e-16 of their size, failed it. The check is now relative to the largest entry of the matrix. Of 24 rings of 100 to 600
firms with one mover between neighbours 13 failed before, and of 36 rings of 200 to 400 firms with `exact_limit(2)` 8; all 60 now
have standard errors. The check is shared with repeat-measurement standard errors, which failed on two of 18 such rings and
now have standard errors there too. The second check compares two routes to the remainder of the q = 1 interval, to 1e-7 of the
estimate or the remainder. On a ring of 800 firms with `exact_limit(2)` (one seed; 14 others passed) both were small and the products
that cancel in them large, and the solver's error of 1e-6 failed it. It is now relative to the sum of the absolute products of loads
and outcomes. Results that fail a check of the command now give the reason in a sentence (`INFERENCE_RESULT_REFUSED`). On networks
like these the intervals are so wide that they say little.

`fevc_split`, the development tool for two periods, has a limit of its own, 200 million pairs of moves that share a
move in their predictions (`max_pair_frame`). It is an error, not an exclusion: the command stops with return code 198
and the message "shared-support pair frame ... exceeds the budget 200000000", and returns no numbers. A harness that
drops failed runs therefore drops those networks. `inference(split)` does not use that list; it samples the pairs of
each kind to two million.

| Piece | Path |
|---|---|
| Exact ratios and entries of a small panel, and the kernel of the joint estimate | `rust/crates/vckss-core/src/generic_jla/split_panel_exact.rs`, `split_panel_joint_pairs.rs` in the same folder |
| Network, predictions, pairs, entries, estimator | `rust/crates/vckss-core/src/split_panel/` |
| Attachment to the point estimate | `rust/crates/vckss-core/src/generic_jla/split_panel_attachment.rs` |
| Stayers as blocks beside controls | `rust/crates/vckss-core/src/generic_jla/split_panel_stayers.rs` |
| Parity with the dense reference | `rust/crates/vckss-core/tests/split_panel.rs`, fixtures from `fevc/tools/split_inference/make_panel_fixtures.py` |
| Dense reference | `fevc/tools/split_inference/panel_split.py` |
| Timing and coverage benchmark | `rust/crates/vckss-core/examples/split_panel_bench.rs` |
| Command, transport, posting, display | `fevc.ado`, `fevc__component_model_route.ado`, `fevc__rust_component_attach.ado`, `fevc_rust.ado`, `fevc__rust_component_fetch.ado`, `fevc__rust_component_post.ado`, `fevc__residual_se_post.ado`, `fevc__display.ado`, `fevc_estat.ado` (`estat inference`) |
| Plugin boundary (variance source 5) | `rust/crates/vckss-plugin/src/ffi_engine.rs`, `ffi_component_v5.rs` and `session_retained.rs` in the same folder, `rust/stata_backend/include/vckss_rust.h`, `rust/stata_backend/cshim/stata_entry.c` |
| Stata test | `fevc/tests/stata/test_split_inference.do`, run by `fevc/tests/stata/run_all.do` |
| Checks of the identifiers the layers share | `fevc/tests/python/test_split_inference_interface.py` |

**Rules beyond the note's reference estimator.** Pairs of matches that use each other in their
predictions get predictions made for the pair; a record of a stayer with three or more records takes
the mean of its residual product over every split of the other records into two halves, which does not
depend on the order of the records; stayers with four or more records get unbiased products for every
pair of records; a two-match worker may use either of its two contrast
predictions in a pair. Each match of a two-match worker enters the worker variance and the sum with its own
square, or the two with the larger one where their loads have the same sign (`twomatch(bound)`; see finding 1 of the second
outside review and finding 11 of the third). The firm variance takes the contrast of a two-match worker as one unit with
KSS's pair rules, as in their first-difference design. A unit with one prediction, and the bound on
every unit, use the residual from the fit without the unit, or the contrast itself where its expected
square is smaller, judged from averages over the contrasts whose predictions do not use it. With controls the loads are those of the point estimate that is
reported: of the joint estimate under the default `nuisance(joint)` (see finding 3 below, and finding 7 of the
second outside review for controls that vary within a match), of the
fixed-offset estimate under `nuisance(fixedoffset)`. The kernel of the pair term is that of the joint estimate
where the leave-out ratios are exact, and otherwise, and under `nuisance(fixedoffset)`, the two-way one (finding 5 of the
third outside review; in the panels of the note the variance that the two-way one describes is 0.996 to 1.000 times the joint
estimate's). A unit on whose products the fitted controls have a leverage above 0.05 (on its residuals or on its records' deviations from their match mean)
takes one square and has no pair products: in the joint fit the squared change of the estimate when the unit's
outcomes are replaced by their prediction from the fit without it, under `nuisance(fixedoffset)` the squared load-weighted
leave-out residual (finding 9 of the second outside review). A variance estimate that is not positive is replaced by its first term, then by the bound
with one squared residual per unit. With the stayers as blocks the rule looks at the movers' part alone, and the
stayers' squares are added to what it gives.

**Stayers (`stayernoise()`).** The records of one stayer share a job, so their errors may depend on each
other as those of a mover's match may. `stayernoise(bound)`, the default, allows any such dependence. The
stayers' records then have no products, pairs or corrections; the movers' part is as before, with the full
loads. Each stayer g adds D_g², with

    D_g = 2 d'(Cy)_g − d'C_gg d,    d = y_g − b_g,

the change of the reported estimate when the stayer's outcomes are replaced by a centre b_g. Without
controls the movers' part covers its variance conditional on the stayers; the Efron–Stein inequality and
Jensen's cover the variance of what is left (the proposition on stayers as blocks in the note). With fitted
controls the movers' part is no bound conditional on the stayers in general, under either option: a stayer's
outcomes move the fitted coefficients, and the leave-out products of all movers share that error. The review
of this rule has an example (77 movers, two firms, two stayers with 72 per cent of the residual variation of the
control, only the stayers random) in which the mean of the movers' part is -5,157 times the variance for the joint
and -0.89 times for the fixed-offset estimate; the replacement of values that are not positive brings the
mean of what is reported to at least 1.46 times the variance there. Two conditions matter. The
centre must be free of all of the stayer's outcomes: it is the firm effect plus the record-weighted mean of
the other workers' effects, with controls plus their fitted part, from the fit to all other records (a
downdate of the q × q cross product of the q controls), or the mean outcome of the other records where these
do not identify the coefficients. And D_g must be the change of the estimate that is reported, so with
controls C_gg is the block of the joint or the fixed-offset kernel, centring included. The pass meets both, also
where a control varies within movers' matches (finding 1 of the review of this bound, below). Under `centering(corrected)` the change is that of the mean-centred
statistic, off by up to 6e-4 of the squares, and 7e-3 for the firm variance with controls that vary within matches.
`stayernoise(independent)` takes every record of a stayer as a unit, as this branch did until December 21.
The bound widens the standard errors because d holds the stayer's own effect, not only its error. Without
controls its part in the firm variance is zero with exact leave-out ratios and negligible with projected ones
and the default centring (4.9e-9 in a check); with controls stayers enter through the fitted coefficients, and in a
design where one stayer identifies the control all of the variance comes from it. For the q = 1 interval each stayer
adds the outer product of the changes of the leading score and of the remainder, and its leave-out products leave
the variance of the score. Which matrix is usable is judged for the movers' part, before these products are added. The
bound matrix (every unit by itself) is above the true one in expectation without controls; the matrix that is usually
taken, with the leave-out variance of the score, is not ordered in general, so the q = 1 interval under blocks is a
construction without a proof of coverage. The lead share and the test for a replaced estimate behind the choice of the
interval are formed with independent records under either option (columns `share_variance`, `share_replaced` and
`share_score` of `e(split_panel)`), at no extra solve, so that the bound does not hide a leading direction. The point
estimates do not change with the option: they
correct the worker variance and the sum with products within a stayer, which dependence within a job biases. The option
`sensitivity` puts numbers on that bias under an assumption (findings 11 and 22 of the second outside review, below).

*Checks.* The engine run again for every stayer with its outcomes at the centre gives the same sum of
squares to 1e-12 relative for the joint and the fixed-offset estimate, also where one stayer alone
identifies a control (`a_stayers_square_with_controls_is_the_change_of_the_reported_estimate`). The same test
compares the changes of the leading score and of the remainder with the engine's, and the score's variance with the
movers' leave-out part plus the squares. It holds as closely (1e-10) with controls drawn per record, which vary
within movers' matches, with the default centring and with none. Two
examples of an outside review, in which an earlier version with full-sample controls and the two-way block
returned 0.00 and 0.04 of the true variance, are regressions of the dense reference and come out at 1.01 or
above.

*With the option came two corrections from the same review.* The records of one stayer have different
projected leave-out ratios, and the terms of independent records now use each record's own instead of the first
record's, so the numbers of `stayernoise(independent)` differ from those of the branch before it by that
noise. And the leverage of the controls that flags a unit is summed over the controls before the larger of the two
residuals is taken, so it does not depend on the basis of the controls. The bound of a flagged unit
came later (finding 9 of the second outside review, below).

*Cost.* With q controls, one linear solve per control, a Cholesky factorization of a q × q matrix per stayer, about
q² products per record for the q = 1 remainder, and q numbers of memory per worker, firm and stayer.

On a simulated six-year panel of 1.06 million records (619,512 of them stayers'), 16 threads, medians
of five interleaved runs on a machine with other load, the whole call takes 13.8 seconds before the
change, 14.3 with `independent` and 14.3 with `bound`, and 23.1, 22.6 and 23.0 with year dummies; peak
memory is 3.9 and 4.5 GB in all three.

*Development runs* (native pass, 200 projections, 8 draws, normal errors with variances that differ by match,
400 draws each on four fixed panels of a dense prototype: one two-year and one dense six-year panel, a
sparse one, and the six-year one with a trend as control; no registered protocol). Errors within a match are
A independent, B first-order autoregressive with 0.6, C equicorrelated with 0.5, D independent with the
stayers' variance doubled. Ranges over the panels of the mean variance estimate over the true variance:

| Component, option | A | B | C | D |
|---|---|---|---|---|
| Worker variance, `independent` | 1.51 to 3.36 | 0.98 to 3.01 | 1.08 to 2.64 | 1.31 to 2.97 |
| Worker variance, `bound` | 4.26 to 8.17 | 3.79 to 5.15 | 3.89 to 4.75 | 3.08 to 6.38 |
| Covariance, `independent` | 1.32 to 3.78 | 1.16 to 3.98 | 1.23 to 3.50 | 1.23 to 3.66 |
| Covariance, `bound` | 1.88 to 4.53 | 1.75 to 4.50 | 1.81 to 4.01 | 1.75 to 4.34 |
| Sum, `independent` | 1.13 to 1.92 | 0.53 to 1.21 | 0.58 to 1.03 | 1.08 to 1.66 |
| Sum, `bound` | 5.80 to 12.38 | 4.70 to 6.47 | 4.83 to 5.77 | 3.65 to 8.15 |
| Firm variance, either | 1.04 to 2.52 | 1.02 to 2.82 | 1.03 to 2.54 | 1.02 to 2.51 |

In the native pass the standard errors with `bound` are 1.34 to 2.01 times those with `independent` for the worker
variance, 1.07 to 1.32 times for the covariance and 1.84 to 3.16 times for the sum; in the dense prototype on the same
panels, whose ranges the note gives, 1.35 to 1.99, 1.11 to 1.33 and 1.84 to 3.21 times. With independent records the normal interval of
the sum around the mean of its estimate covers 84 to 90 per cent under B and C on three of the panels; with
`bound` it always covers. The bound is loose: for the sum the standard error is 1.9 to 3.5 times the true one.
The two options gave a component different kinds of interval in 69 of 6,400 draws for the worker variance, 55 for
the covariance and none for the firm variance, near the threshold or where the matrix of the score and the
remainder is usable under one option only. Shares formed from the reported variances would have changed 1,037 and
811. These counts are from before the matrix was judged for the movers' part alone; the review section below has the
present ones.

**Observation deletion.** Under `deletion(observation)` every observation is a unit. Where every mover
match has one observation the units are those of match deletion, each a match of one record, and the
pass runs on them as on matches: the engine lists the movers' records first, in the order of their
classes, collapses the per-record vectors onto that list, draws the pseudo-noise by the grouped
addresses of match deletion, and returns leverage, maker inverse, target diagonals and influence by
stored row. The rule is therefore `nuisance(joint)` and one observation in every mover match; a stayer may
have any number. The command checks it on the complete-case sample before any native call
(`_fevc_split_units_check` in `fevc.ado`). Pruning removes whole workers, so a sample that passes the
check passes after pruning; on panels of three or more years the check can refuse a sample whose
retained part would pass. The plugin checks the retained sample again before any solve and refuses with
the same reason. Where the sample fails, `inference(auto)` reports repeat-measurement standard errors in
the same attempt and `inference(split)` returns the point estimates, both with the reason "split-sample
standard errors under deletion(observation) need every mover match to have one observation". On a
two-year panel the two deletion modes keep the same sample. Their reports agree to rounding where both
list the units alike: the stayers' identifiers above the movers', each stayer's records in one order,
and no two equal rows of one stayer (on the Stata test's panel of 2,000 records, with and without a
control, the standard errors are identical). Otherwise the target probes are addressed differently and
the two agree only up to the noise of the random projections, as on real two-year data in which a
stayer's wage repeats and no control varies over time. The unit receipt of observation deletion holds
records only: `e(inference_mover_units)` is the movers' records (`mover_units` of
`e(split_panel_design)`) and `e(inference_stayer_units)` the remaining units, while the column
`stayers` counts stayers. `rust/crates/vckss-core/tests/split_observation_units.rs` compares the two
routes on two-period and longer panels, with and without a control, and against exact kernel entries.

**Not supported** (the command returns point estimates with a reason): weights, `targetweight()`,
`deletionid()`, `project()`, observation deletion with `nuisance(fixedoffset)` or with a mover match of
two or more observations, `algorithm(exact)` or `algorithm(auto)` with `preconditioner()` or `batch()` set, `rng(stata)`,
`engine(compressed)`, the Mata backend, a plugin built before the method, and
any run without the native plugin (the default method then runs on the Mata runtime; split has none).
`inferencemodel()` in the same call, and an `inferencedraws()` that is odd or below 4, stop the command
with return code 198.

**Checks.** With exact entries the native terms equal the dense reference to 1e-8 on four panels
(one with year dummies and tenure), and so does the covariance of the leading score with the
remainder on three. The products made for a pair and the stayer products are unbiased in
simulation with skewed errors and unequal variances, and permuting the records of every stayer changes
no number of the pass. `inference(auto)`, `none`, `highrank` and `q1`
are bitwise unchanged against the package before this work (every stored matrix and scalar except
elapsed times and the capability flag; one example, match and observation deletion, with and without
year dummies; repeated for commit 9d46a065 on December 18: 16 calls, 226,265 of 226,416 stored values
identical, the others solver timings, the phase profile and the capability flag).

**Time** (one Mac, 16 threads, 200 projections, 8 draws, medians of three; point estimate = 1; version of
December 16, before the rules under "Numerical noise", which add 35 to 167 solves).

| Input | Point estimate (s) | Model, no search | Split, no search | Default (model, search) | Split (search) |
|---|---:|---:|---:|---:|---:|
| Veneto-like six years, 0.27 million records | 1.2 | 1.29 | 1.60 | 1.92 | 2.39 |
| same, 1.06 million | 4.9 | 1.28 | 1.44 | 1.85 | 2.13 |
| same with year dummies | 9.7 | 1.50 | 1.56 | 1.84 | 1.92 |
| movers only, well mixed, 0.8 million | 5.5 | 1.26 | 1.52 | 2.45 | 2.70 |
| movers only, unequal firm sizes, 0.8 million | 5.3 | 1.26 | 1.70 | 2.32 | 2.83 |
| movers only, local moves, 0.8 million | 5.4 | 1.27 | 1.32 | 1.64 | 1.63 |

**Time since the solves share calls** (development measurements on a shared machine: 16 threads, 200 projections, 8 draws,
medians of three interleaved runs of the benchmark program on the simulated six-year panel of 1.06 million records;
before = commit 6ee69558). The added time is that over the point estimate of the same version; its multiple of the point
estimate's time is in parentheses. Instructions are of the whole program, in 10^9.

| Panel, version | Point estimate (s) | Default adds (s) | Split adds (s) | Instructions: point, default, split |
|---|---:|---:|---:|---:|
| no controls, before | 5.15 | 4.39 (0.85) | 11.61 (2.25) | 503, 618, 1,039 |
| no controls, after | 4.93 | 3.98 (0.81) | 5.39 (1.09) | 481, 568, 935 |
| year dummies, before | 9.86 | 8.38 (0.85) | 17.26 (1.75) | 687, 1,155, 1,659 |
| year dummies, after | 9.65 | 5.79 (0.60) | 7.97 (0.83) | 665, 905, 1,355 |

Peak memory with split-sample standard errors goes from 3.9 to 3.7 GB, and from 4.8 to 4.6 GB with year dummies; the
default's goes from 2.4 to 2.2 and to 2.6 GB. On a panel of 21,000 workers the call takes 1.07 seconds in place of 1.49 (point
estimate 0.43 and 0.45), on one of 3,000 workers 0.29 in place of 0.32. The largest part of what is left without
controls is the search for the leading directions, about 30 steps one after another, with half of the added time.
No number changes: see "Calls of the solver" above.

Numerical noise of the current version in the benchmark program (the campaign's numbers through the command
are below): with 10 to 12 seeds for the projections, the pseudo-noise and the sample of pairs, the standard
errors of the worker variance, the firm variance, the covariance and the sum vary by 0.8, 0.9, 1.6 and 0.2
per cent on a simulated two-year panel (109,000 mover matches) and by 0.9, 0.7, 2.5 and 0.3 per cent on the
pooled two-year Veneto sample. The version before these rules gave 5.7, 1.8, 14.5 and 1.7
per cent on that sample and 36, 17, 187 and 13 per cent on the 1996-2001 panel; the default gives 0.1 to 1.0.
With five times the projections and four times the draws the covariance's standard error on the two-year
sample is 7 per cent smaller than at the defaults.

**Coverage with known truth** (synthetic six-year panel, 98,819 records, 300 draws; nominal 0.95; version of
December 16).

| Component | Split: SE over true SD | Coverage | Model-based: SE over true SD | Coverage |
|---|---:|---:|---:|---:|
| Worker variance | 1.43 | 0.997 | 1.01 | 0.943 |
| Firm variance | 1.16 | 0.977 | 1.09 | 0.970 |
| Covariance | 1.50 | 0.997 | 1.01 | 0.960 |
| Sum | 1.36 | 0.990 | 1.17 | 0.970 |

The excess has two sources. For a two-match worker only the sum of its two error variances has a product of two residuals with
independent prediction errors (the product of a match's wage and its leave-out residual is unbiased for one of them, but its noise grows with the wage level), and
the bound on the rest costs most where the two matches differ in length (worker variance,
covariance). Some pairs of matches allow no unbiased product.

On eight further designs (two, six and fifteen years, 700 to 8,000 workers, two weakly joined regions,
year dummies; four networks each, 200 draws) the reported interval covers 0.931 to 1.000 by design and
component, with 0.920 as the lowest single network.

The estimate can be small and still positive: its first term and its pair term can nearly cancel. The
normal interval is then too short. KSS's own split-sample standard error does the same.

Development runs of the version with the first three noise rules and the final rule for the first term (25
designs: six-year panels of 700 to 20,000 workers, two-year panels of 1,500 to 30,000, two weakly joined
regions, year dummies, and one match in 500 with ten times the error scale; 100 to 300 draws, the benchmark
program, no registered protocol; output in the worktree's `.local/seeds-20261217/coverage_fix2.txt`): the
reported interval covers 0.917 to 1.000 by design and component, with standard errors of 0.94 to 1.84 true
SDs. The default's interval covers 0.810 to 1.000; its seven values below 0.92 are on three of the four two-year
panels of 1,500 and 3,000 workers with the extreme errors. Split's lowest values are on the same panels, for the sum
(0.917 and 0.940, with standard errors of 0.94 and 0.96 true SDs on the two smallest): it degrades less than
the default there, but it is not immune. On the two-year panel of 30,000 workers with the same errors both
methods cover 0.955 or more.

### Outside review of the mathematics and the code (December 21, 2026)

An outside reviewer read the method note, the dense reference and the Rust and Stata code of commit
8be03a09 and ran its own programs against them. It confirmed the algebra of the idealized estimator (KSS's
six cases, the two-match branch, the corrections of the first term, the pieces of the q = 1 interval) and
reproduced all 32 cells of campaigns 5 and 6 from the stored draws. It found ten defects in how the
production pass departs from that estimator and recommended that `inference(split)` not be published before
they are dealt with. Three independent checks then reproduced every finding and measured it on simulated
panels of realistic shape (two-period and six-year panels, year dummies, trends, an age profile). The
request, the answer, the reviewer's programs and the checks are in the worktree's `.local/review-20261221/`.

| # | Finding | Size on realistic panels | State |
|---|---|---|---|
| 1 | With controls, the leave-out variance of the leading score in the q = 1 interval had the weights without the control adjustment (the default's has them) | 0.94 to 1.02 of the true variance; a constructed case gave 0.99 against 5 and coverage of 80 in 120 draws | fixed, d4d2b510 |
| 2 | A stayer's records reach the pass sorted by wage, and the two predictions of a record are the means of alternate records | mean variance estimate over true variance higher by 0.043 (worker variance), 0.010 to 0.015 (covariance), 0.084 to 0.090 (sum); none for the firm variance | fixed, 8981cb54: the mean over every balanced split, which does not depend on the order (see below) |
| 3 | The point estimate fits the controls jointly; the standard error has the loads of the estimate with the fitted controls held fixed | none in two periods; six years with a trend of 0.30: the variance described is 0.90 (worker variance) and 0.93 (sum) of the joint estimate's, and the split-sample estimate stays above both; the default has the same loads | fixed for split 3bd57a77: the loads of the joint estimate (see below); the default is unchanged and its help says so |
| 4 | The check of the controls' leverage on the predictions ignores the controls' variation within a match, and a unit that fails it keeps its overlap corrections | largest full leverage 0.0004 to 0.0016 against the limit 0.05 | fixed, db8c40c1 (see below) |
| 5 | The smaller of two squares for a contrast with one prediction is chosen from averages that contain the contrast's own outcome through other contrasts' predictions | none above about 100 pooled contrasts | fixed, ca407334: averages over the contrasts that do not use it (see below) |
| 6 | With controls the last-resort bound of a two-match worker could be negative, reported as "no variation left" | needs controls and a path taken in 1 of 1,600 draws without them | fixed, 70a2b870 |
| 7 | The search for the leading direction can stop at an eigenvalue that is not the leading one; a search that stopped at its cap was accepted | no miss in 180 searches on 60 panels; no search of campaign 6 stopped at the cap | cap: fixed for split, ca99d861; the eigenvalue itself: checked for split by a second search (finding 20 of the second outside review, below); the default has no check |
| 8 | The entries taken from the point estimate's projections are not exactly unbiased, and the reported numerical error leaves part of the noise out | variance estimate 0.9 to 3.9 per cent above the exact one in two periods and 3.6 to 8.0 per cent on a six-year panel of 2,684 units at 200 projections; there the standard error varies by seed far more than the reported numerical error says | the reported error: fixed (finding 12 of the second outside review, below); the bias: none up to 2,000 coefficients, where the ratios and entries are exact, and open above |
| 9 | `e(V)` under split-sample standard errors is a rescaled matrix of outer products that has a null contrast other than the adding-up identity; its residuals were recovered by dividing by the outcome | the null contrast is always there | residuals: fixed, b9617cc2; `e(V)`: its off-diagonal entries were calibrated to the reported variance of the sum (6a118def, see below); it is no longer posted (finding 7 of the third review) |
| 10 | A failed solve in a call of several columns cost the whole call's exact rows; support positions were packed into 32 bits unchecked; a stayer takes the ratio of its first record; first paths have no cap on their length | edge cases; a ring of 800 firms takes 35 seconds to plan | first two: fixed, 36d03ef7; the ratio: fixed with `stayernoise()`, every record keeps its own; the paths: a limit on the planning work, beyond which the command returns point estimates (see "A limit on the planning work" above) |

No finding lowers a standard error on the realistic panels; 2 and 8 raise the variance estimate by a few per
cent. The coverage results of campaigns 5 and 6 are those of the versions they ran. A build of a4606a04 with
MSVC also failed on a receipt that one branch could read unset (fixed, 4b32aff3). The fixes change
nothing without `inference(split)`; each has a test that fails on the code before it.

**Finding 2, the fix.** A record k of a stayer with n >= 3 records no longer takes the means of alternate
records as its two predictions. With m = n - 1 other records of mean x and centred sum of squares S, it
takes their mean over every split of the others into groups of ceil(m/2) and floor(m/2) records: the
residual d = y_k - x wherever one residual enters linearly (and y_k d as the leave-out product), and
q = d^2 - S / (m (m - 1)) in place of the product of the two residuals. q is unbiased for the record's
error variance when the records are independent with a common mean, and neither depends on the order of
the records, so the sort by wage in `fevc.ado` no longer matters. Two records of one stayer share every
other record in their leave-out products: their pair coefficient becomes C^2 (1 + 4 / (n - 1)), and the
product of their variances is ((y_i - x_R)^2 - S_R / (r (r - 1))) y_l (y_l - x_R) over the other r = n - 2
records, unbiased for any skewness, with four or more records and zero (a larger estimate) with three.
The same rule gives the stayer's part of the q = 1 interval and of the check of the controls' leverage.
The dense reference averages over the splits by enumeration. On the 400 draws of each of the four
six-year panels of the check (1,494 workers with normal, two-point and uniform errors, and 2,973 workers
with normal errors), the mean variance estimate over the true variance, with the records in a fixed order
and sorted by wage:

| Panel | Component | Before, fixed | Before, by wage | After, fixed | After, by wage |
|---|---|---|---|---|---|
| 1,494 workers, normal | worker variance | 1.834 | 1.877 | 1.834 | 1.833 |
| | covariance | 1.687 | 1.697 | 1.687 | 1.684 |
| | sum | 1.328 | 1.418 | 1.327 | 1.327 |
| 1,494 workers, two-point | worker variance | 1.813 | 1.852 | 1.814 | 1.813 |
| | covariance | 1.566 | 1.578 | 1.566 | 1.565 |
| | sum | 1.312 | 1.393 | 1.312 | 1.312 |
| 1,494 workers, uniform | worker variance | 1.833 | 1.878 | 1.833 | 1.832 |
| | covariance | 1.667 | 1.679 | 1.667 | 1.665 |
| | sum | 1.315 | 1.411 | 1.316 | 1.315 |
| 2,973 workers, normal | worker variance | 1.771 | 1.813 | 1.771 | 1.771 |
| | covariance | 1.993 | 2.007 | 1.993 | 1.992 |
| | sum | 1.326 | 1.410 | 1.326 | 1.326 |

The firm variance has no stayer terms and does not change. After the fix the two orders give the same mean,
at the old fixed-order value (the paired difference from it is at most 0.0006). They are not identical draw
by draw: the pseudo-noise draws of the pair sum are addressed by record, so the order
moves them, by at most 0.31 of the reported numerical error in 30 draws of the first panel. With exact
entries the pass gives the same numbers to 1e-11 in either order (`the_order_of_a_stayers_records_changes_nothing`
in `rust/crates/vckss-core/tests/split_panel.rs`).

**Finding 5, the fix.** For a contrast e with one prediction, the averages that decide between the leave-out
residual and the contrast itself now run over the contrasts with two predictions that neither prediction of
which uses e (the global sums less those of e's users, which the pass lists once). The choice then depends
on the other units' outcomes only, and given those either square has expectation at least e's error
variance, so the bound holds exactly for known control coefficients. Where no such contrast is left the
leave-out residual is used. In the reviewer's case of four workers (AB, BC, AC, AC) the mean of the firm
variance estimate over the four outcomes goes from 52.27 to 100.25 against a true variance of 54.63, in the
native pass and the dense reference alike (`a_contrast_with_one_prediction_keeps_the_bound`). In the four
fixtures of the dense reference one contrast of eight draws changes its choice (the panel with controls, to
the contrast); its estimates move by -1.11 per cent (worker variance), 0.00 (firm), -0.05 (covariance) and
-6.16 per cent (sum), and nothing else changes.

**Finding 4, the fix.** The check of the controls' leverage now adds, for every unit, the trace of the
controls' hat matrix on the deviations of its records from their match mean: the sum of squares of these
deviations in the basis in which the residualized controls are orthonormal, both matches' for a two-match
worker. It bounds the leverage on any combination of the deviations, which the unit's within-match terms
are, and it does not depend on the basis or on the order of the records. A unit flagged by the check
enters with its bound alone: the separable sum, the listed and sampled pairs, the corrections of its own
first term (its H term and its share of the corrected coefficients of other pairs) and the separable sums
of the q = 1 remainders leave it out. In the reviewer's case of six records (workers AAB and ABB, a control
whose unit sums have no leverage on the predictions while the first match holds 90 per cent of its
information) every unit is now flagged and the firm variance estimates average 6.36 against a true variance
of 5.14 (5.76 for the estimate with the controls held fixed); they averaged 0.13. Where no unit is flagged
every number of the pass is the same to the bit as before the fix (the four fixtures, with and without
products made for pairs and the q = 1 pieces; the full pass on panels without controls). On the test panels
of `split_panel_attachment.rs` with one control drawn per record, 3 to 5 more of about 290 units are
flagged; on the realistic panels of the check the largest full leverage is 0.0016, so nothing changes there.
The dense reference had no check and no flagged units; it now takes the flags and bounds as inputs, drops
the rows and columns of a flagged unit from the kernel of the pair term and gives it 4 F^2, and the fixture
with controls compares both on flagged units of every kind.

**Finding 3, the fix.** Under `nuisance(joint)` the pass now uses the loads of the joint estimate. With
R y the wage net of the fitted controls, M_J the residual maker of the joint fit, e its residuals, c the
centring of the correction outcome and D_J the ratios of the joint correction, the joint estimate's loads are
C_J y = R'B_0 R y - (1/2) c(D_J e) - (1/2) M_J D_J c(y), with B_0 the two-way plug-in matrix. The
fixed-offset loads the pass used have the two-way ratios D in place of D_J and c(R y) in place of c(y), and
keep a mean-zero term of the control fit. The term along the fitted controls, -(1/2) M_J D_J c(Z delta-hat),
is of first order. The ratios matter as well where the controls have leverage: in the reviewer's case the
two-way ratios give 4 per cent of the slope of the firm variance's true variance in d^2. The correction costs three
solves, one per primitive target. The remainder of the q = 1 interval, which is the estimate less the
recentred leading square, gets the same correction. The joint ratios entered as one number per
unit, for the sum of its records (until finding 7 of the second outside review, below): exact for units of one record; with year dummies that vary within a match
the largest error is 1.5 per cent of the largest load on two small panels (centred outcome), and on a dense six-year panel of 1,800
records the variance the loads describe is 0.9999 to 1.0005 times the joint estimate's (0.76 to 0.92 with the
fixed-offset loads). The pair term keeps the two-way kernel. Under `nuisance(fixedoffset)`, and without
controls, every number is the same to the bit.

In the reviewer's case (three AB movers, two stayers, one control, y = d z plus standard normal errors) the pass flags
every unit for the control's leverage, so its estimate is the bound. Its exact expectation over the true variance
0.080752 + 0.40400331 d^2 of the firm variance is 33.1, 8.8, 4.6 and 4.0 for d = 0, 1, 3 and 10; with the
fixed-offset loads it is 11.8, 1.96, 0.26 and 0.02. On simulated panels (300 draws each; the design of the
checks), the mean variance estimate over the variance of the joint estimates across the draws, with bootstrap
standard errors for the last column:

| Panel | Component | Before | After | After over before |
|---|---|---|---|---|
| six years, trend 0.30 | worker variance | 1.34 | 1.50 | 1.114 (0.002) |
|  | firm variance | 1.22 | 1.23 | 1.007 (0.001) |
|  | covariance | 1.42 | 1.47 | 1.030 (0.001) |
|  | sum | 1.39 | 1.56 | 1.122 (0.001) |
| two years, year effect 0.30 | worker variance | 1.52 | 1.56 | 1.023 (0.000) |
|  | firm variance | 1.14 | 1.14 | 1.002 (0.001) |
|  | covariance | 1.58 | 1.61 | 1.017 (0.001) |
|  | sum | 1.13 | 1.14 | 1.015 (0.000) |
| six years, trend 0.03 | worker variance | 1.49 | 1.49 | 1.001 (0.000) |
|  | firm variance | 1.21 | 1.21 | 1.000 (0.000) |
|  | covariance | 1.44 | 1.44 | 1.001 (0.000) |
|  | sum | 1.50 | 1.50 | 1.001 (0.000) |
| six years, trend 0.03 and age | worker variance | 1.43 | 1.58 | 1.109 (0.002) |
|  | firm variance | 1.21 | 1.21 | 1.000 (0.000) |
|  | covariance | 1.44 | 1.45 | 1.002 (0.000) |
|  | sum | 1.46 | 1.66 | 1.141 (0.002) |

Both columns divide by the same simulated variance, whose error gives either a standard error of about 0.1. The six-year
panels have 2,000 workers and 60 firms, the two-period panel 4,000 and 80; the controls are year dummies, in
the last panel also a square in age with a coefficient of -0.30.

**Finding 9, the fix, since withdrawn.** `inference(split)` no longer posts `e(V)` (finding 7 of the third review, below). This
paragraph describes the matrix that it posted from December 21 to 22. The diagonal of `e(V)` kept the four reported variances. A split-sample estimate of the
covariance of two components does not exist here: for a worker with two matches the method uses an estimate of the sum of the two error
variances, and the variances are bounds that differ by component, so a covariance formed from
the variances of a sum and its parts would be a difference of bounds. The entries off the diagonal are therefore
first-order approximations. With s the standard errors of the worker variance, the firm variance and the
covariance, w = (s_1, s_2, 2 s_3) and R the correlations of the units' influences on the three, R implies the
variance w'Rw for the sum. If the reported variance of the sum is larger, R is mixed with the matrix of ones, for
which w'Rw is largest; if it is smaller, with the correlation matrix for which w'Rw is smallest (zero where
lengths w close to a triangle, otherwise the square of the longest less the other two). The weight is the one that
gives the reported variance of the sum, whose row and column then follow from sum = worker + firm + 2 covariance. A
mixture of correlation matrices is one, so the result is positive semidefinite; it has the four reported variances
and the adding-up identity exactly. That is all it guarantees. Unless R itself is singular or the reported variance of the
sum is at an end of its range, no other contrast has a variance of exactly zero, but the variance that the matrix gives
a contrast can be well below the true one: for W - 4C on the design of the second outside review it is 0.45 of it with
`twomatch(symmetric)` and 0.79 with `bound`. A contrast has a standard error of its own with `combinations()` (finding 5 of
the second review, below). Outside the range no covariance matrix has the four variances. In 2,400 draws of the simulated panels
above, before and after, this never happened; the reported variance
of the sum was between 7 and 32 per cent of the largest possible one.

### Second outside review (December 21, 2026)

The same reviewer read commit 84a262fd, which has the fixes above, and the design notes for the stayer
bound, two imputation ideas and the restriction test. It recommended that `inference(split)` stay an
option and not become the default yet. It confirmed the balanced stayer splits, the restriction kernel
without controls and the adding-up matrix, and it showed by counterexample that several extensions beyond KSS's
own estimator can fail. Three independent checks reproduced every counterexample, most of them to the digit,
and measured each on dense panels of about 2,500 records calibrated to the application (variance of the
worker effects 0.09, of the firm effects 0.02, of the errors 0.02; two periods and six years). The request, the
answer and the checks are in the worktree's `.local/review2-20261221/`. The failures are failures of a
guarantee; on these panels they are small or absent except for the rule for two matches on two-period panels (1),
the reported numerical error (12) and the leverage flag with many controls (9).

| # | Finding | Size on realistic panels | State |
|---|---|---|---|
| 1 | The rule for a worker with two matches, and for a stayer with two independent records, needs errors with zero third moments and tails at least as heavy as the normal; on 100 movers between two firms the intervals of the sum cover 48 and 68 per cent | none with normal or symmetric heavy-tailed errors, or with skewness of one sign; two periods, the sum's variance estimate over the truth: 0.85 with lognormal(0.5) errors skewed against the worker's level, 0.86 with two-point errors of variance 0.08, 0.54 with skewed Bernoulli(1/8) errors; at least 1.13 on six years; firm variance and covariance not affected | fixed: `twomatch(bound)`, the default (see below) |
| 2 | The proposed stayer bound with controls: the centre came from the fit to all records, and the change from the two-way kernel | the design only, never in a commit | avoided in 5dab32b6: a centre free of all the stayer's outcomes and the kernel of the reported estimate |
| 3 | A variance under the null for the restriction test is biased down through a third-moment term (34 per cent rejection at a nominal 5) | 4.1 to 6.1 per cent rejection on 56 cells; fails with rare one-sided shocks | not offered: `fevc_test` has KSS's variance only ([RESTRICTION_TEST.md](RESTRICTION_TEST.md)) |
| 4 | Controls partialled out on the same outcomes miscentre the restriction statistic | a shift of 0.01 to 0.05 standard deviations with common year dummies, 0.12 with year-by-group dummies on two periods | fixed in `fevc_test`: the controls are in both fits and the correction leaves out whole matches, which centres the statistic exactly; partialling out first is not offered |
| 5 | Tests across components with `e(V)` can reject far too often (22 per cent for one contrast) | matrix variance 0.99 to 4.4 times the true one for the correlation, the shares and differences of components; coverage 90 to 100 per cent | `e(V)` is no longer posted (finding 7 of the third review); a combination, the correlation and the shares have standard errors of their own with `combinations()` (see below) |
| 6 | The leave-out variance of the leading score with controls uses the two-way deletion geometry, and the remainder is recentred with a third number | 0.1 to 6.6 per cent low, most with about 50 dummies on two periods; the centre off by at most 0.036 standard errors | fixed for the joint estimate: the variance from the joint fit without each unit, which also recentres the square (see below); as before under `nuisance(fixedoffset)` |
| 7 | One joint ratio per match in the loads with controls | at most -1.2 per cent of the standard error, usually too large | fixed: the exact correction by record on matches within which a control varies (see below) |
| 8 | The pair term has the two-way kernel beside the joint loads | the present standard error is up to 3.3 per cent too large; never too small on 60 designs and seeds | documented: it stays the two-way kernel (see below) |
| 9 | The bound of a flagged unit is none with fitted controls, and the flag depended on the basis of the controls | within 1.2 per cent for the joint estimate; with 20 to 50 dummies the old flag caught 14 to 96 per cent of the units and about doubled the standard error | the flag: fixed, 5dab32b6; the bound: fixed for the joint estimate (see below), a documented limit under `nuisance(fixedoffset)` |
| 10 | The choice of the smaller square for a contrast with one prediction sees the contrast's own outcome through the fitted controls (22 and 2 per cent of the truth in an example) | no detectable effect | fixed: the choice is made at the coefficients of the fit without the contrast's worker (see below) |
| 11 | An imputed standard error misses higher moments: with comparable donors and very skewed errors common to a match it has 0.52 of the true variance | on the panels of the check its mean is 1.1 to 2.2 times the true variance of the sum and of the worker variance, and it is withheld in up to 30 per cent of the draws of the sparse one | a labelled diagnostic only, with the option `sensitivity`: not a bound, in no interval and not in `e(V)` (see below) |
| 12 | The reported numerical error can be zero while the standard error varies by the seed | 2,684 units at 200 projections: the standard error moves 9 to 15 per cent by seed, and the reported error is 5 to 15 per cent of that | fixed: the reported error covers the first term too (see below), and up to 2,000 coefficients exact ratios leave none |
| 13 | Projected ratios in the restriction statistic break its invariances | an offset of at most 0.005 standard deviations | fixed in `fevc_test`: one ratio per two-match worker, from the contrast, the jackknife over the projections and a centred outcome; no projections on small panels, and the error of the statistic is reported |
| 14 | The draft of the stayer bound overwrote its groups of stayers when products were made for pairs | a bug of the draft | not in 5dab32b6; a regression test there |
| 15 | The balanced stayer splits are right for three or more records | | confirmed |
| 16 | The ideal stayer bound is valid when the proof conditions on the stayers first | | that proof is in the note, 5dab32b6 |
| 17 | KSS's restriction test is undersized in simulations but not conservative in general | 0.6 to 4.4 per cent rejection on 56 cells | documented: the help file and RESTRICTION_TEST.md call it conservative in the simulations, not in general, and name the case that fails |
| 18 | Production issues of the restriction reference | its sample rule agrees with the production rule on 70 of 120 thin panels | fixed in the reference; `fevc_test` takes the sample from `graph.rs`, group by group, counts the rank for any number of groups, keeps the matches of workers with three or more apart and handles a single class |
| 19 | The chi-square reference of the variance in 3 has no general justification, and its power can vanish | | not offered: `fevc_test` uses the upper tail of the normal distribution |
| 20 | A small residual does not show that a direction is the leading one, and the search takes the plug-in matrix without the controls | no miss in 447 searches; with age squared on two periods the sum's leading share rises from 0.002 to 0.75 | fixed for split: a second search from another start, and the matrix with the controls' fit (see below); the sum keeps the normal interval, with a warning where its lead share is above 10 per cent |
| 21 | A stayer took the leave-out ratio of its first record, and first paths have no cap on their length | 0.003 to 0.03 per cent of the variance estimate with six records | the ratio: fixed, 5dab32b6; the paths: a limit on the planning work, never a cut path |
| 22 | An imputed point estimate for the bias from dependence within a stayer has the right algebra and rests on an assumption; a second version, with the variance of one record, needs no matches of equal length | the reported worker variance is 5 to 9 per cent too high with dependent errors; the versions are off by -3.4 to +1.1 per cent where their assumption holds about right, and the second by +13 to +15 where stayers' errors have twice the variance | both are diagnostics of the option `sensitivity`, with a range where the lengths differ (see below) |

**Finding 1, the fix.** For the worker variance and the sum, and for the q = 1 remainder of the covariance, the
kernel joins the two matches of a two-match worker. Under `twomatch(bound)`, the default, each of the two then
enters the first term by itself with (2 d g - C_uu d²)², where d is its residual from the fit without it and g its
load: the squared change of the estimate when the match's outcome is replaced by its prediction. C_uu is the
entry that a projected leave-out ratio leaves on the diagonal; the pass knows it for the units with exact kernel
entries and takes zero elsewhere, as the exact ratio gives. The maximum of the two branches and its corrections
drop out; the pairs with other units keep their products, and the pair of the two matches keeps none. Given the
other outcomes the load is fixed and d² has a mean of at least the error variance, so the bound holds for
any distribution of independent errors with finite fourth moments, for known coefficients of the controls (the proposition on two-unit
workers unit by unit in the note). Workers whose contrast has one prediction had this rule before. Under
`stayernoise(independent)` the two records of a stayer with two are treated alike. `twomatch(symmetric)` keeps
the earlier rule, whose numbers are the same to the bit. The firm variance and the covariance keep the
contrast, which has no moment condition. The lead share and the test for a replaced estimate are formed with the
earlier rule under either value. No solve is added.

*Development runs* (native pass, 200 projections, 8 pseudo-noise draws, 400 draws of the errors on each fixed panel; no
registered protocol). The panels are two-period (30 per cent movers and stayers with two records; movers only;
the first with four times the error variance) and six-year (the Veneto mix of matches; most movers with
two matches). The errors are normal, Student t with 5 degrees of freedom, two-point, and lognormal(0.5) and
Bernoulli(1/8) skewed against the worker's wage level. The entries are the mean variance estimate over the true
variance and, in parentheses, the coverage of the normal interval in per cent, for the sum. With 400 draws a coverage of 95 has a
standard error of 1.1; the ratios have standard errors of up to 0.03 for normal and two-point errors and up to 0.3
for the others.

| Panel, errors | `independent`, `symmetric` | `independent`, `bound` | `bound`, `symmetric` | `bound`, `bound` |
|---|---|---|---|---|
| two periods, normal | 1.14 (94.5) | 2.72 (100) | 5.83 (100) | 6.32 (100) |
| two periods, t | 1.43 (97.8) | 3.79 (100) | 5.89 (100) | 6.54 (100) |
| two periods, lognormal | 0.84 (91.2) | 2.69 (99.8) | 5.73 (100) | 6.36 (100) |
| two periods, two-point | 1.04 (95.8) | 2.33 (99.8) | 5.81 (100) | 6.20 (100) |
| two periods, Bernoulli | 0.54 (84.8) | 1.95 (99.0) | 5.61 (100) | 6.11 (100) |
| movers only, normal | 1.50 (98.2) | 2.94 (99.8) | no stayers | no stayers |
| movers only, t | 1.74 (98.8) | 3.87 (100) | no stayers | no stayers |
| movers only, lognormal | 1.21 (96.0) | 3.21 (99.5) | no stayers | no stayers |
| movers only, two-point | 1.38 (97.8) | 2.53 (99.2) | no stayers | no stayers |
| movers only, Bernoulli | 0.85 (94.0) | 2.35 (99.2) | no stayers | no stayers |
| two periods, larger errors, normal | 1.18 (96.2) | 4.06 (100) | 2.10 (98.5) | 3.06 (100) |
| two periods, larger errors, lognormal | 1.19 (96.2) | 5.82 (100) | 2.13 (99.5) | 3.68 (100) |
| two periods, larger errors, two-point | 0.88 (92.0) | 2.89 (100) | 1.98 (99.2) | 2.68 (99.8) |
| two periods, larger errors, Bernoulli | 0.53 (81.2) | 3.89 (100) | 1.90 (98.2) | 3.12 (99.8) |
| six years, all five laws | 1.15 to 1.49 (96.2 to 97.8) | 1.80 to 2.49 (98.8 to 99.8) | 12.21 to 12.50 (100) | 12.84 to 13.47 (100) |
| six years, two matches, all five laws | 1.18 to 1.62 (96.2 to 99.2) | 2.09 to 2.86 (99.0 to 100) | 10.43 to 10.84 (100) | 11.33 to 12.05 (100) |

The worker variance falls below the truth under `symmetric` in one cell only (movers only, Bernoulli: 0.92); under
`bound` its ratio is 2.35 or more. The firm variance and the covariance are the same numbers under either rule.
The price is the width of the standard errors. With `stayernoise(bound)`, `twomatch(bound)` widens those of the sum
by 2 to 5 per cent and those of the worker variance by 4 to 13 on the panels with errors of the calibrated size,
and by 16 to 31 and 38 to 45 per cent with four times the error variance. Where nothing else is bounded it is
much larger: 36 to 66 per cent for the sum and 37 to 60 for the worker variance on the panel of movers only,
and with `stayernoise(independent)` 18 to 90 and 17 to 67 per cent, up to 171 and 98 with the larger errors. The
dense form of the estimator with exact kernel entries gives the ratios of the sum on the same draws within 5 per cent.
On the simulated panel of 1.06 million records of the first section, with 16 threads and stayers as blocks, the call takes as
long as before (medians of five interleaved runs: 14.6 seconds before, 14.4 with `symmetric` and 14.1 with `bound`; 23.2, 22.8
and 22.9 with year dummies; peak memory 3.9 to 4.0 and 4.4 to 4.5 GB), and the standard error of the worker variance is
7 per cent larger than with `symmetric` and that of the sum 4 per cent.

**Finding 5, standard errors of combinations.** The estimate of a_W W + a_F F + a_C C, with W the worker variance, F the
firm variance and C the covariance, is one quadratic form in the outcomes. Its kernel, its loads and its leave-out ratios are the
same combination of those of the three components, so the split-sample estimate of its variance is made as that of any
component. The variance of the sum has always been computed this way, as the combination (1, 1, 2). `combinations()` gives
up to four others. The rules follow from the kernel. With a weight on W the kernel joins the two matches of a two-match worker and
the records of a stayer, and the combination takes the rules of the sum: `twomatch()`, `stayernoise()`, the replacement of
an estimate that is not positive, and the bound of a flagged unit. Without one the kernel has no such entry, and the combination
keeps the contrast of the two matches as the covariance does, which has no condition on the errors and is the tighter of the two
rules. A combination of F alone is a multiple of it and takes its variance times the square of the weight.
The numerical error is made as for the components: the draws, the sampled pairs and the projected entries of the pair sum, and
the eight evaluations of the first term without a group of projections.

A second evaluation of the pass's formulas takes the combinations, four at a time, beside the evaluation of the four components.
It adds no solve: loads, kernel images of the pseudo-noise and exact rows of the kernel of the primitive components are at hand, and a
combination is formed unit by unit. Which units get exact entries is decided for the four components alone, so that no number of theirs
depends on the option. The alternative, a longer list of targets in one evaluation, was not taken: it could share no more than the
network's part of the pair loops, a fraction of the 0.3 seconds that the second evaluation takes on the panel below,
and every run without the option would carry the longer arrays. (1, 1, 2) gives the sum's variance, replacement and numerical error to the last
bit, and (1, 0, 0) those of the worker variance. (0, 0, 1) gives the variance of the covariance to the last bit, and its numerical error to rounding.

*Development runs* (native pass, 8 pseudo-noise draws; no registered protocol). On the reviewer's design (64 movers between
four firms, 64 stayers with two records, normal errors, 1,000 draws) with `twomatch(symmetric)`, as in the review, the matrix gives W - 4C
0.45 of its true variance and an interval that covers 81.6 per cent; the direct standard error gives 1.03 and
95.9. With `twomatch(bound)` the matrix gives 0.79 and 92.7 per cent, the direct one 1.09 and 96.5. The direct one can also be much too
large: for W - F on this design the estimate is some 400 times the true variance, and the matrix 300 times. There the loads of W and F cancel on the matches with the
large errors, but of a worker with two matches the variance estimate has only the sum of the two error variances, and the bound sets it against the other match.

*Cost* on the simulated six-year panel of 1.06 million records, 16 threads, 200 projections, stayers as blocks, two interleaved runs on a machine with other load:

| | no option, before | no option | one combination | four |
|---|---|---|---|---|
| no controls: seconds | 17.1, 17.2 | 17.2, 18.3 | 18.2, 19.3 | 17.7, 18.7 |
| instructions, 10^12 | 1.023 | 1.028 | 1.123 | 1.123 |
| peak memory, GB | 3.9 to 4.0 | 3.9 to 4.0 | 4.0 | 4.0 |
| year dummies: seconds | 27.9, 27.6 | 28.0, 29.0 | 29.8, 30.0 | 29.5, 29.1 |
| instructions, 10^12 | 1.634 | 1.638 | 1.750 | 1.749 |
| peak memory, GB | 4.3 to 4.4 | 4.5 to 4.6 | 4.5 | 4.4 to 4.5 |

*The correlation and the shares.* `combinations(correlation \ shares)` gives C / sqrt(W F) and the shares of W, F and 2C in
S = W + F + 2C, by the delta method: each takes the standard error of the combination whose weights are its derivatives at the
reported estimates. They are asked for by name because they need a second evaluation when four rows are taken already, and because the
approximation behind them can fail. The correlation is refused where the estimate of W or F is not positive, and the shares where
that of S is not.

*Simulations* (development runs, native pass; no registered protocol). Mean variance estimate over the true variance, with
the coverage of the 95 per cent interval in per cent, for the direct standard error and then for the one that `lincom` or `nlcom` computed from
`e(V)`, which was posted then, on the same draws. The true variance is the exact one of the quadratic form for normal errors, for the correlation and the
shares that of the linear approximation at the true values. `stayernoise(bound)`, `twomatch(bound)`, normal errors, 1,000 draws (400 on the two
large panels). The review's design is the one above; the others have firm sizes with a heavy tail and error variances that differ by match.

| Panel (movers' and stayers' records) | W - F | F - 2C | W - 4C | correlation | share of W | share of F | share of 2C |
|---|---|---|---|---|---|---|---|
| the review's (128; 128), direct | 416, 100 | 1.01, 95.7 | 1.09, 96.5 | 2.18, 99.2 | 214, 100 | 6.67, 100 | 2.17, 99.2 |
| through `e(V)` | 295, 100 | 0.98, 95.3 | 0.79, 92.7 | 1.11, 96.4 | 153, 100 | 3.53, 100 | 1.11, 96.6 |
| two periods, 14 firms (298; 702), direct | 3.10, 99.8 | 1.35, 94.0 | 4.73, 100 | 4.18, 99.9 | 4.75, 100 | 2.78, 99.4 | 4.29, 100 |
| through `e(V)` | 2.23, 99.7 | 1.41, 95.2 | 2.75, 99.6 | 1.87, 99.0 | 2.81, 99.8 | 1.03, 90.4 | 1.98, 98.5 |
| six years, 22 firms (692; 1,487), direct | 6.41, 100 | 2.09, 99.2 | 5.11, 100 | 4.19, 100 | 6.10, 100 | 2.35, 99.6 | 4.49, 100 |
| through `e(V)` | 5.58, 100 | 2.13, 99.3 | 4.60, 100 | 3.37, 100 | 5.18, 100 | 1.35, 97.2 | 3.68, 100 |
| two periods, 70 firms, projected ratios (1,644; 3,556), direct | 3.14, 100 | 1.40, 96.2 | 4.37, 100 | 3.54, 99.8 | 3.90, 100 | 2.54, 99.5 | 3.87, 99.8 |
| through `e(V)` | 2.30, 99.2 | 1.43, 96.8 | 2.90, 99.8 | 1.85, 98.2 | 2.58, 100 | 1.08, 95.5 | 2.12, 98.8 |
| six years, 60 firms (3,523; 5,298), direct | 3.20, 99.8 | 1.40, 98.2 | 4.27, 100 | 2.72, 100 | 5.03, 100 | 1.83, 99.8 | 3.14, 100 |
| through `e(V)` | 2.70, 99.8 | 1.46, 98.2 | 3.60, 100 | 2.15, 99.5 | 3.64, 100 | 1.19, 97.0 | 2.53, 100 |
| two periods, six regions joined by few movers, 46 firms (334; 732), direct | 4.16, 100 | 2.94, 99.8 | 6.01, 100 | 1006, 100 | 6.06, 100 | 5.82, 99.9 | 6.01, 100 |
| through `e(V)` | 31.4, 99.6 | 2.68, 99.8 | 3.38, 100 | 477, 99.1 | 5.73, 100 | 2.82, 99.1 | 3.02, 100 |

The direct standard error is an upper bound in the mean for every quantity in every design, as the theory says for combinations. Its price is
width: for the correlation and the shares the variance is on average two to six times the true one (1.7 to 3.8 times with
`stayernoise(independent)`, the same two panels apart), most of it from the bounds on the units that the network
does not let the method split. The matrix is closer to the truth on ordinary panels and too small where the bounds of the components and that of the
contrast differ in the other direction: on the review's design with W - 4C. With `stayernoise(independent)` the matrix has 0.95 to 1.08 of the true variance for the share
of F and coverage of 89.6 to 95.5 per cent (the review's and the six-region panel apart), where the direct one covers 97.5 per cent or more.

An upper bound for the mean does not guarantee coverage. For F - 2C with `stayernoise(independent)` on the panel with 14 firms the variance
estimate has a mean of 1.17 times the truth but a median of 0.80, and the interval covers 90.6 per cent with normal errors and 89.1 with
errors skewed against the wage level (standardized log-normal, shape 0.5); on the one with 22 firms it covers 93.5 and 91.9. The
matrix does no better there (90.4 and 89.9; 94.9 and 91.9). The skewed errors move the coverage of the direct interval by at most
two points in every case.

*Cost* on the panel of 1.06 million records above, two interleaved runs with other load on the machine: the correlation and the shares take
as much as four combinations (1.13 against 1.03 x 10^12 instructions, 18.3 and 20.0 against 18.1 and 19.6 seconds without
controls; 1.76 against 1.64 and 32.2 and 32.8 against 31.3 and 31.0 with year dummies), and all eight together twice as much (1.22 and
1.87 x 10^12; one of the four runs was disturbed). Peak memory rises by at most 0.1 GB of 4.0 and 4.4.

*Where the delta method is poor.* On the panel with six weakly joined regions the standard error of F (0.019) is nearly as large as F (0.020), and
that of C (0.018) is six times C. In 15 per cent of the draws F is not positive and there is no correlation; in the others the mean variance is a
thousand times that of the linear approximation, because the derivatives grow without bound as F approaches zero, and the
median 1.3 times. Coverage near 100 per cent says nothing there: in half of these draws the interval is wider than the range of a
correlation, and in 3 per cent the estimate itself is outside it. The shares, whose
denominator is well measured, do not break down.

**Finding 10, the fix.** With fitted controls the averages that choose between the two squares of a contrast with
one prediction run over the other contrasts, but the wages in them are net of controls whose coefficients hold
the contrast's own outcome. The choice is now made at the coefficients of the fit without the contrast's worker.
They are a downdate of the controls' cross product by the worker's records, with the leave-out factor of the contrast,
and the averages are quadratic forms in the change of the coefficients, whose p × p sums over the contrasts are
formed once: no solve is added. Where the other records do not identify the coefficients the leave-out
residual is taken. The choice then depends on the other workers' outcomes only, up to the noise of the projected
leave-out factor; the bound itself stays one for known coefficients. In the reviewer's example (two AB movers, BC movers, one
control, one stochastic wage) the mean of the firm variance's estimate goes from 0.224 to 1.120 of the truth for
a rare outcome of probability 0.1 and from 0.022 to 1.007 for 0.01 in the dense reference; the native pass with 20,000
projections, on the example with two stayers added, gives 1.10 and 0.99 (0.22 at p = 0.1 before). On six sparse panels of the
check (two periods and six years; a trend, year dummies, age squared, 47 and 51 occupation-by-year dummies; 21 or 31 such
contrasts, 60 draws each; two dense panels have none) the choice changes for at most 0.3 per cent of these contrasts and the standard errors move by at most 0.002 per
cent in the mean and 0.11 per cent in one draw. Without controls nothing changes.

**Finding 7, the fix.** The joint point estimate subtracts, for every mover's match g, z_g' B_gg T_g e_g with z the
outcome of the correction, e the joint residuals, B_gg the mean over the target probes of the products of their two
predictions on the match's records, and T_g the inverse of the match's residual maker with the terms for the finite
number of leverage probes. The estimate itself uses the full matrices; only the loads took B_gg T_g as a multiple of the
projector on the match mean. The loads now hold the two vectors B_gg T_g e_g and T_g B_gg z_g on every match within
which a control varies. The target probes accumulate B_gg on the leave-out residuals, on z_g and on a vector
of ones (for the centring term of the stayers' kernel), and T_g is then applied by a Cholesky factorization of the size of
the match or of one more than the number of controls, whichever is smaller. The parts of the two vectors along the match
mean take the place of the ratios; the rest enters the loads record by record and the fit of the controls to the loads.
The remainder of the q = 1 interval and the kernel of the stayers' changes use the same vectors. Matches of one record,
or without variation of a control, keep the ratio, which is exact for them.

No solve is added. The memory is at most 224 bytes per record of such a match. On the simulated panel of 1.06 million
records of the first section with year dummies, 16 threads and the default options, the call takes 27.0 seconds before and
25.3 after (medians of five interleaved runs on a machine with other load, from 23.7 to 32.0) and 4.6 GB in
both, with the same standard errors to five digits.

*Checks.* The dense reference has the matrices (`joint_blocks`), and its loads equal the symmetric differences of an estimate
computed from least-squares fits without each match, for controls that vary within matches of two to four records, with
and without centring (1e-10 relative). The native loads equal the reference on the fixture with year dummies and
tenure, now also without centring. In the engine the products of the loads that the pass uses equal the change of the
engine's own estimate, and of its remainder, when a unit's outcomes move along the match mean, along their deviations or
along the leave-out residuals: to 1e-12 of the largest over all units, on matches of one to six rows, some of
frequency two, with centring and without. In the reviewer's three-worker case the
dense estimates are 0.0133333 and 0.0141235 against a variance of 0.0123457 (0.00164609 before); the native ones
are 1.07 and 1.18 times the variance of the projected estimate with 200 probes and 1.07 and 1.15 times with 16,000 (0.17
and 0.13 before). Where no control varies within a match, without controls and under `nuisance(fixedoffset)` every
number is the same bit for bit.

*Development runs.* The native pass before and after on the same draws (panels of the kind the second review was checked
on, 200 projections, 8 pseudo-noise draws, 100 draws of normal errors; no registered protocol). The entries are the
change of the root of the mean variance estimate in per cent, with `stayernoise(independent)` and `twomatch(symmetric)`,
and in parentheses with the defaults:

| Panel, controls | Records | Worker variance | Firm variance | Covariance | Sum |
|---|---:|---|---|---|---|
| six years, year dummies | 2,605 | -0.01 (-0.01) | -0.01 (-0.01) | -0.02 (-0.01) | -0.00 (-0.00) |
| six years, trend | 2,605 | -0.01 (-0.00) | -0.01 (-0.01) | -0.01 (-0.01) | -0.00 (-0.00) |
| six years, year dummies and age squared | 2,605 | -0.15 (-0.06) | -0.01 (-0.01) | -0.03 (-0.01) | -0.20 (-0.03) |
| six years, 23 occupation-by-year dummies | 2,605 | -0.26 (-0.07) | -0.00 (-0.00) | -0.04 (-0.02) | -0.24 (-0.03) |
| sparse six years, year dummies | 2,743 | 0.00 (-0.01) | 0.00 (0.00) | 0.01 (0.01) | 0.00 (-0.00) |
| sparse six years, year dummies and age squared | 2,743 | -0.08 (-0.10) | -0.02 (-0.02) | 0.01 (0.01) | -0.29 (-0.10) |
| sparse six years, 29 occupation-by-year dummies | 2,743 | -0.36 (-0.19) | -0.09 (-0.09) | -0.11 (-0.09) | -0.71 (-0.13) |
| small six years, year dummies and age squared | 816 | -0.77 (-0.19) | -0.01 (-0.01) | -0.03 (-0.01) | -1.18 (-0.12) |
| two years, age squared; 19 dummies | 2,500 | 0 | 0 | 0 | 0 |

On two years every match has one record and the numbers are the same. The changes without parentheses agree with the dense
measurements of the check of finding 7 on the same panels (-0.14, 0.00, -0.03 and -0.21 with age squared, -0.21, 0.00, -0.02 and
-0.21 with 23 dummies). A single draw moves by up to 7 per cent of its standard error. The
mean variance estimate over the exact variance of the joint estimate stays as it was, for the firm variance 0.98 to 1.01 on
the dense six-year panels with up to 6 controls and larger elsewhere.

**Finding 6, the fix.** With the controls fitted jointly the score of a leading direction w is a'y with a = R'w, R y the wage net of
the fitted controls. Its variance is the sum over the units g of a_g'Ω_g a_g. The pass now estimates it by the sum of
[a_g'(y_g − Z_g δ_(−g))] [a_g'r_g], with r_g the residuals of the unit from the joint fit without it and δ_(−g) that fit's
coefficients of the controls, δ less (Z'M_0 Z)^-1 (M_0 Z)_g'r_g. No solve is needed: about q² products for every unit and
direction, and a system of the size of the match, or of one more than the number of controls, where a control varies
within a match. Net of the controls both factors hold the error of the fit without the unit, so the mean is slightly
above the variance. The raw wage in the first factor would remove that and bring in the level of the controls' part as
noise (with a year effect of 0.30 the check found a coefficient of variation of 2.3 against 0.8, and 205 in place of 291 usable
draws of 300).

The same number V now recentres the leading square, λ(b² − V), and what is left of the joint estimate is the remainder. The
remainder's loads follow from the derivative of V, at one solve for each of the four directions (`score_solves` of
`e(split_panel_design)`; none with exact ratios), and so does the change of the remainder at a stayer's centre. Under
`nuisance(fixedoffset)` nothing changes: that pass has no joint fit without a unit, its point estimate is
corrected with the two-way ratios, and the variance of its score stays 0.1 to 6.6 per cent low on such panels.

*Checks.* The dense reference (`score_products`) equals least-squares fits without each unit, for controls that vary within
matches, and has the exact means below. In the engine with exact ratios V equals such fits to 1e-8 on matches of one to six
rows, some of frequency two, with centring and without; with projections the remainder's loads equal the symmetric
differences of the engine's own remainder to 1e-5 of the largest, the accuracy of the direction, and the changes at the stayers'
centres equal those of the engine run again. In the reviewer's design (64 movers and 96 stayers, a score of
variance 5) the mean of the variance goes from 4.958 to 5.042 with one control and from 3 to 9 with 48; there the controls
take half of the stayers' residual variation, and what the two-way form lacks the joint one now has too much. On panels of
realistic shape (four panels of about 2,600 records, two seeds, four components) the exact mean over the true variance and
the largest error of the centre in standard errors of the component are:

| Controls | Mean over truth, before | After | Centre, before | After |
|---|---|---|---|---|
| trend, year dummies | 0.997 to 0.999 | 1.000 to 1.004 | 0.001 | 0.001 |
| year dummies and age squared | 0.996 to 0.999 | 1.001 to 1.005 | 0.002 | 0.001 |
| 19 to 23 occupation-by-year dummies | 0.978 to 0.990 | 1.012 to 1.030 | 0.019 | 0.011 |
| 47 to 51 occupation-by-year dummies | 0.945 to 0.979 | 1.023 to 1.064 | 0.036 | 0.022 |

*Development runs.* The native pass before and after on the same draws, 2,000 for each panel with normal errors, with exact
leave-out ratios (all four panels have fewer than 2,000 coefficients), `stayernoise(independent)` and
`twomatch(symmetric)`. The entries are the coverage of the q = 1 interval, taken in every draw, in per cent for the worker variance, the
firm variance and the covariance, and its median length in true standard deviations. A coverage of 95 has a standard error of 0.5.

| Panel, controls | Coverage, before | After | Length, before | After |
|---|---|---|---|---|
| the reviewer's design, 80 records, 12 controls | 89.2, 90.8, 90.5 | 99.1, 99.2, 99.1 | 3.2, 3.4, 3.3 | 6.1, 6.0, 6.0 |
| six years, 816 records, 23 dummies | 99.3, 98.7, 99.9 | 99.4, 98.7, 99.8 | 5.5, 5.1, 6.5 | 5.6, 5.2, 6.7 |
| six years, 816 records, year dummies | 98.7, 96.3, 97.8 | 98.7, 96.4, 97.8 | 4.9, 4.7, 5.5 | 4.9, 4.7, 5.5 |
| two years, 800 records, year and age squared | 99.7, 96.0, 97.6 | 99.7, 96.1, 97.6 | 5.8, 4.2, 4.9 | 5.9, 4.2, 5.0 |

With 200 projections in place of the exact ratios the first 400 of these draws give the same picture (88.2 to 90.7 before and 99.3 after on
the first panel, within 0.5 points of each other on the others). The interval of the first panel is now too long: 1.8
times the true variance of the score on average. The standard errors, the intervals without controls and all results under
`nuisance(fixedoffset)` are the same bit for bit. The pass takes four more solves. On the simulated panel of 1.06 million records with year
dummies and 8 threads the call takes 172 seconds of processor time before and 174 after (medians of five interleaved runs from 162 to
198, on a machine with other load; 39 and 42 seconds of elapsed time) and 3.2 to 3.8 GB in either version.

**Finding 8, what stays.** The kernel of the pair term stays that of the two-way fit, C_0, beside the loads of the joint estimate.
The second-order part of the joint estimate's own kernel was at least that of C_0 on all 60 panels and seeds of the check, so
the present estimate, which subtracts the smaller one, errs on the large side there: by up to 3.3 per cent of the standard error (sum) and 2.5
(worker variance) on two periods with age squared, 4.7 per cent (sum) with 51 dummies and the units' flags left out, and below 0.3 on
six years. The reviewer's example, where the estimate is 0.33 and 0.46 of the variance, needs the noise to sit on the
contrasts that a control absorbs. The exact kernel would take 3q solves for C_0 Z and about q products for every listed
pair, and it has an entry between the two matches of a two-match worker where C_0 has none, which would switch workers whose
contrast has one prediction to another rule and raise the standard error by 3 to 10 per cent for no reason. That is a
large change for a small gain in width, so it is not made. (Since the third outside review, finding 5, panels with exact leave-out ratios
have the joint estimate's kernel. The entry between the two matches of a worker stays the two-way one, so no worker
changes its rule.)

**Finding 9, the fix.** A flagged unit g entered with 4 (d'(Cy)_g)², d its leave-out residuals. The squared change of the
estimate when the unit's outcomes are replaced by their prediction from the fit without it is (2 d'(Cy)_g - d'C_gg d)², whose
sum over the units is a bound by the Efron–Stein inequality. For the joint estimate d is that prediction's residual and the
leave-out correction makes C_gg zero, but for the centring of its outcome over the N records: C_gg = (1h' + h1')/2N with
h = M_J D_J'1, D_J the matrices of finding 7, so d'C_gg d = (1'd)(h'd)/N. The pass now subtracts it. It takes one solve per
primitive target, three in all, only where a unit is flagged and the correction is centred (`flagged_solves` of
`e(split_panel_design)`). As elsewhere, what the noise of the projections leaves in C_gg is not in it, and the bound of the remainder in the
q = 1 interval keeps the simpler form: the kernel of the recentred leading square within a unit would need solves per control.

In the outside review's joint example (three workers, three firms, every unit flagged) the mean of the firm variance's
estimate goes from 0.309 to 1.267 of the variance in the dense reference. With the two stayers that the engine's rank check needs it goes from
0.617 to 1.389, and in the native pass from 0.485 to 0.925 with 200 projections, 0.669 to 1.576 with 4,000 and 0.620 to 1.393 with 16,000: on 13 records
the noise of 200 projections is not small. In the engine the subtracted term equals the second
differences of its own estimate, with centring less without, to 1e-12 on 55 flagged units
(`a_flagged_units_bound_has_the_kernel_of_the_reported_joint_estimate`). On two panels of 816 records (100 draws each)
the standard errors rise by at most 0.03 per cent in the mean and 0.10 in one draw, and on three of about 2,600 with 19 to 29 dummies by at most
0.01 and 0.06. Panels without a flagged unit, runs
without centring and `nuisance(fixedoffset)` are unchanged bit for bit.

Under `nuisance(fixedoffset)` the bound stays 4 (d'(Cy)_g)² with the residual of the two-way fit at the full-sample
coefficients, and it is not a bound: d holds the unit's own outcomes through the coefficients, and C_gg = (R'C_0 R)_gg, with C_0 the two-way
kernel and R y the outcome net of the fitted controls, is of the order of the controls' leverage on the unit. In the review's example it is 0.010 of the variance and the
literal square 2.03. The literal square needs C_0 Z at the unit: one solve per control and primitive target, three per control, beside the one per
control for the controls' coefficients that stayers as blocks already take; 60 more with 20 controls. It is not
implemented; the help file states the limit. The joint leave-out residual in place of the present one would need no solve and
gives 2.07 in the example, but C_gg would still be missing, so it is no proof. On the realistic panels of the check the literal square moves the standard error by up to
0.15 per cent with year dummies or age squared, and by 3 and 7 to 17 per cent with about 50 dummies on sparse panels, where the
estimate is 2.5 to 5.9 times the variance.

**Finding 20, the fix.** *The matrix with the controls.* The estimate is a form in the wages net of the fitted controls, so its
plug-in matrix is R'B_0 R with R = I − Z(Z'M_0 Z)^-1 Z'M_0, not the two-way B_0. The leading directions beside controls, under
either value of `nuisance()`, are now those of R'B_0 R. With G the two-way coefficients of the controls the search applies the target
to v + G(Z'M_0 Z)^-1 Z'Xv in place of the coefficients v, in the inner product of the vectors R'Xv; a step still takes one solve. G takes one
solve for each control, which stayers as blocks need anyway, so by default nothing is added; `stayernoise(independent)` adds
them. The rest of the q = 1 machinery holds as it is: for the eigenvector R'w the remainder is R'(B_0 − λww')R.

*The sum.* Without controls every eigenvalue of the sum is 1/N. With them the p-dimensional part of the space that the effects
take of the controls has the eigenvalues (1 + μ)/N, μ those of (Z'M_0 Z)^-1 (the cross product of the part that the
effects take): for one control 1 + μ = 1/(1 − R²), its variance inflation. The largest and its direction follow from q × q
matrices, with G, and the search from there confirms them in one or two solves. The lead share in
`e(inference_intervals)`, in the fourth row, is that of this direction, by the rule of the other components:
(4λ² max(b² − V, 0) V + 2λ² V²) over the variance estimate. Above 10 per cent a line under the table says that the sum depends on a
weakly identified coefficient of a control and that its normal interval may be too short or skewed.

*How often it matters.* On 60 dense panels of about 2,600 records (six years and two, 25 to 130 firms, three seeds, and a trend, year dummies, age
squared, 19 to 23 and 47 to 51 occupation-by-year dummies) the direction of R'B_0 R is the one of B_0 for the firm variance and the
covariance (squared cosine between the weights of the scores of 0.994 or more). For the worker variance it differs in two panels, both with two
periods and age squared (0.02 and 0.12). For the sum it always differs. With the true variances the sum's lead share is:

| Controls | Two periods | Six years |
|---|---|---|
| trend, year dummies | below 0.001 | 0.000 to 0.010 |
| year dummies and age squared | 0.10 to 0.13 | 0.01 to 0.05 |
| 19 to 23 occupation-by-year dummies | 0.01 to 0.03 | 0.00 to 0.02 |
| 47 to 51 occupation-by-year dummies | 0.02 to 0.04 | 0.00 to 0.02 |

*What it does to the intervals.* On three two-period panels with age squared (800 records, exact ratios, 1,000 draws; two with 2,500
records, 200 projections, 400 draws; normal errors, `stayernoise(independent)`, `twomatch(symmetric)`) the reported interval of the worker variance
covers 99.7, 98.8 and 99.3 per cent with the direction of B_0 and 99.8, 99.0 and 99.3 with the new one, and the numbers of the firm
variance and the covariance do not move. The normal interval of the sum covers 98.7, 98.3 and 98.0 per cent on these panels, whose
variance estimates are 1.6 to 2.0 times the truth. The leave-out variance of the score along the new direction has a mean 0.6 per cent below to 0.2 per cent above the truth
with age squared, 4 to 5 per cent above with 23 dummies on a small panel, and with 50 dummies on two periods 4 to 5 per cent above
for three components and 21 per cent above for the sum. Along these directions the mean can thus be slightly below the
truth, which it was not along those of B_0 in the panels of finding 6.

*The interval of the sum.* The q = 1 interval of the sum needs no new mathematics: the pass forms the direction, the variance of its score and
the remainder's loads and variance for all four components alike, and the interval is in columns 5 and 6 of
`e(inference_intervals)`. It is not the reported one. For one day (commit d7f30456, December 22, 2026) the sum got it where the pass
carried controls and its lead share was above 10 per cent. The runs below spoke for that. After the third review a criterion
was written down before further runs, and the rule failed it ("The interval of the sum, decided" under that review): the sum has the
normal interval always, with the warning.

*Development runs* (native pass, exact leave-out ratios, normal errors, 1,000 or 2,000 draws in each cell, no
registered protocol). A two-period panel of 800 records with year dummies and age squared, whose direction has 0.91 of the
spectrum's squares. What decides is the mean of the leading score, in its standard deviations: how much of the true effects lies along age squared. It is
0.6 in the simulated effects; in the other rows a part along age squared is added to them. Coverage in per cent of the normal and of the q = 1 interval, and the
mean length of the second over that of the first. The options are `stayernoise()` and `twomatch()`.

| Mean of the score | Estimated share | bound, bound | independent, bound | independent, symmetric |
|---|---|---|---|---|
| 0.6 | 0.26 | 100.0, 100.0; 1.11 | 100.0, 99.7; 1.02 | 98.7, 98.9; 1.18 |
| 1.5 | 0.34 | 100.0, 100.0; 1.09 | 99.5, 99.2; 0.95 | 96.4, 98.7; 1.09 |
| 3 | 0.54 | 98.7, 99.6; 1.05 | 97.0, 97.9; 0.85 | 94.8, 97.4; 1.00 |
| 6 | 0.73 | 98.2, 98.3; 1.00 | 99.3, 96.4; 0.79 | 96.2, 96.4; 0.99 |
| 12 | 0.80 | 98.7, 98.3; 0.98 | 99.5, 96.4; 0.77 | 96.4, 96.4; 1.00 |

The normal interval is skewed. At a mean of 3 with the last pair of options its upper end lies below the true value in 5.2 per cent of the draws and
its lower end above it in 0.1, and with the default options in 1.2 and 0.1; for the q = 1 interval the numbers are 0.9 and 1.7, and 0.2 and
0.2. The normal interval holds its level as well as it does because the variance estimate of the sum is
1.2 to 4 times the true variance. The q = 1 interval covers at least 96.4 per cent in every cell. Where it covers less than the normal one, that one covers
98.7 or more and the difference is at most 0.4 points, or it is about a fifth shorter (means of 6 and 12 with the second pair). A second panel of
the same kind and one of its movers alone (398 records) at a mean of 3 give the same picture: 95.6 and 97.8, and 94.9 and 97.2 per cent, with the last pair.
With errors skewed to either side both cover 98.5 or more at a mean of 0.6; at a mean of 3 with `twomatch(bound)` the normal interval covers 98.2 to 98.7 and the q = 1
interval 97.7 to 99.4. The pair not shown, `bound` with `symmetric`, was run at means of 1.5 and more and lies between the first and the last.

The rule as it worked on other panels, with the default options and with `stayernoise(independent)`, normal and skewed errors:

| Panel (records) | Share of the spectrum | Draws with q = 1 for the sum | Normal | q = 1 |
|---|---|---|---|---|
| two periods, age squared (800, two seeds) | 0.91, 0.92 | 96 to 100 per cent | 99.9 to 100 | 99.7 to 100 |
| two periods, age squared (2,500) | 0.75 | 23 to 29 | 100 | 99.7 to 100 |
| two periods, 19 occupation-by-year dummies (800) | 0.28 | 14 to 16 | 100 | 100 |
| the same (2,500; normal errors) | 0.14 | 2 | 99.9 to 100 | 99.9 to 100 |
| six years, age squared (2,605) | 0.17 | 0 to 0.1 | 98.4 to 100 | 98.6 to 100 |
| two periods, a year dummy (2,500) | 0.001 | 0 | 99.9 to 100 | 99.9 to 100 |

*The second search.* Checked against exact spectra through the engine with exact ratios. On 180 panels (two periods, six years, and two weakly
joined clusters; 60 to 300 workers) without controls, with year dummies and with age squared, one of 1,620 directions was
not the leading one (0.72 of the largest eigenvalue; the worker variance with age squared on two clusters). The second search
caught it. On 4,420 panels that map into themselves when the firms are exchanged in pairs (3,330 of them also with controls), 61
of 33,240 were not (as low as 0.67). It caught 54 of them; the other seven are within 0.5 per cent of the largest eigenvalue. It never refused a leading
direction. `a_direction_that_is_not_the_leading_one_is_not_confirmed` holds one of these panels, twelve movers between six
firms, where the worker and the firm variance stop at 0.81 of the largest eigenvalue. The solves of both searches are the
column `steps` of `e(inference_leading)`: on the 180 panels 9.5 on average for each of the three components. On ten simulated panels of
50,000 and 215,000 workers with 1,000 to 40,000 firms (two years and six, weakly joined regions, year dummies) the second search
settled in 10 to 35 steps, three solves in one call each. On 1,062,806 records of 205,000 workers the total rises from
27 to 111 solves (109 with year dummies), which adds 3.7 per cent to the instructions of the whole command and 3.0 per cent with year dummies.
CPU time, on a busy machine, in four interleaved pairs: 132 against 118 seconds without controls and 180 against 192 with them, so
within the noise. Peak memory does not move (2.2 to 3.0 and 3.0 to 3.8 GB in both versions).

**Findings 11 and 22: the option `sensitivity`.** Two kinds of matches have an error variance that the data do not identify:
a mover's match (or the contrast of a two-match worker) with one prediction, and every stayer's match. The standard errors bound
what they add. The point estimates of the worker variance and of the sum take the noise of a stayer's mean from the differences of
its records, and are too high when the errors within the match are positively correlated; no unbiased estimate exists for workers with one match
under unrestricted dependence. The option shows how much rests on this, under the assumption that these matches are like the
movers' matches with two predictions (the donors). The numbers are diagnostics and not bounds. They can be off in either direction,
and no interval reads them. The dense reference is `fevc/tools/split_inference/stayer_sensitivity.py`.

*Donors.* A donor's product of two residuals is unbiased for n v, n its records and v the error variance of its mean (for a contrast, for the
weighted average of its two matches). v(n) is the average of v over the donors of n records, a contrast counting where its two matches
are equally long. With the centred sum of squares SS of the records, (product + SS)/n is unbiased for the average variance of one record under any
dependence; m is its average over all donors. Every average needs 30 donors. A stayer whose length has fewer takes the nearest shorter length that has them, and the
variance of one record comes from m where fewer than 30 donors have one record. Units flagged for the controls' leverage are
no donors and keep their bounds.

*The standard errors.* In the first term, taken with the contrast rule for two matches, the square of a unit with one prediction is replaced by 4 a² times the donors'
average product, a its load, and what a stayer adds by 4 (Σ L)² v(n) + 4 v(1) Σ (L − mean L)², L the loads of its records. The pair term stays that of the
reported estimate. A value that is not positive is replaced by its first term, judged for the movers' part under `stayernoise(bound)`.

*The point estimates.* A stayer g with error covariance matrix Ω moves the mean of the estimate by tr(C_gg Ω), C the record kernel.
With one variance m on the diagonal of Ω, whatever its other entries, this is m 1'C_gg1 − E q with q = Σ_r (C_gg1)_r e_r² − e'C_gg e and e the
deviations of the outcomes from their mean. For the worker variance and the sum 1'C_gg1 is ω = (n/N)(1 − n/N), with controls too, since a stayer's rows of the residualized controls
sum to zero. Without controls q = ω s², and the two versions are

    by length:  T + Σ ω (s²/n − v(n)),        by record:  T + Σ ω (s² − m).

With controls, C_gg is the kernel of the joint estimate (or of the fixed-offset one) that the stayer bound already has in closed form, and q follows from three of its
quadratic forms, with no solve. The version by length puts v(n) + (n − 1)s²/n in the place of m. Where stayers take a shorter length l there is a
range: v(n) = v(l), if the further records add nothing to the precision of the mean, and v(n) = v(l) l/n, if they add as much as independent ones. The estimate shown
is the first end. Where no stayer has donors of its own length, as on every two-period panel, only the range is given.

*Withheld.* A number is missing, with the reason in `status`, where there are fewer than 30 donors, where an average that it needs is not positive, where neither the
variance nor its first term is positive, and without stayers. The firm variance and the covariance have no point row: their ω is zero.

*Checks.* The mean of the imputed part equals the first-term target to rounding with independent records of one variance and the variance known.
With estimated averages the loads and the donors share errors, and the mean differs by 2(a'Ωb)(a'Ωc) for each donor's residuals b'y and c'y, a term of either sign
(below 10 per cent of the target on the test panel). The corrections equal tr(C_gg Ω) computed by brute force for any Ω with a constant
diagonal, for all three kernels. The outside review's examples come out as in its report: 0.52 of the true variance of the sum on 32 movers and 192 stayers with
comparable donors, and biases of the worker variance of 0.03046 (reported), −0.02793 (nearest length) and 0 (by record) on its second design, where the
other end of the range is 0.0163. In the native pass every number agrees with the dense reference to the fixtures' tolerance, and the kernel within the stayers with second
differences of the exact estimator.

*Development runs* (native pass through the engine, exact leave-out ratios behind the variances, 200 projections for the point estimate, 800 draws of normal errors on each fixed panel;
no registered protocol). The panels are those of the design study: two periods (2,600 records, 886 stayers, 414 donors, all of one record), six years
(2,572 records, 292 stayers, 199 of them with six records; about 120, 50 and 40 donors of one, two and three records) and a sparse six-year panel (2,263 records, 255 stayers). The errors are independent (A), have
serial correlation 0.6 within a match (B) or a shock common to the match with half the variance (C), or are independent with twice the variance for stayers (D). Error variances
differ across matches. The first table has the bias in per cent of the truth, for the worker variance and then for the sum; simulation errors are 0.1 to 0.3. By length the first number is the mean
over the draws in which it is given, and the range follows.

| Panel, errors | Reported | By length | Range | By record |
|---|---|---|---|---|
| two periods, A | -0.2, -0.2 | range only | -7.8 to -0.2, -5.9 to -0.1 | -0.2, -0.1 |
| two periods, B | +8.8, +6.7 | range only | -3.3 to +4.3, -2.5 to +3.2 | -0.3, -0.2 |
| two periods, C | +7.5, +5.7 | range only | -3.8 to +3.7, -2.9 to +2.8 | 0.0, 0.0 |
| two periods, D | -0.3, -0.2 | range only | -0.3 to +7.3, -0.2 to +5.5 | +14.9, +11.3 |
| six years, A | -0.1, 0.0 | -2.6, -1.9 | -2.6 to -0.4, -1.9 to -0.2 | -0.8, -0.6 |
| six years, B | +5.0, +4.0 | -2.6, -1.9 | -2.6 to +1.4, -1.9 to +1.2 | -0.9, -0.6 |
| six years, C | +6.8, +5.3 | -1.4, -1.0 | -1.4 to +2.8, -1.0 to +2.2 | -0.7, -0.5 |
| six years, D | -0.1, 0.0 | 0.0, +0.1 | 0.0 to +2.2, +0.1 to +1.8 | +12.8, +10.0 |
| sparse, A | -0.1, 0.0 | -3.4, -2.6 | -3.4 to -0.9, -2.6 to -0.7 | +0.9, +0.8 |
| sparse, B | +4.8, +3.8 | -3.3, -2.5 | -3.3 to +0.9, -2.5 to +0.7 | +0.8, +0.7 |
| sparse, C | +6.6, +5.1 | -1.5, -1.1 | -1.5 to +2.6, -1.1 to +2.1 | +1.1, +0.9 |
| sparse, D | -0.1, -0.1 | -0.9, -0.7 | -0.9 to +1.6, -0.7 to +1.3 | +14.1, +10.8 |

The second table has the mean variance estimate over the true variance of the reported estimate and the share of draws, in per cent, in which a normal interval of that width would cover the mean of the
estimate. This describes the size of the diagnostic; it is no use that it may be put to. For the worker variance and then the sum:

| Panel, errors | `stayernoise(bound)` | `stayernoise(independent)` | Diagnostic | Withheld |
|---|---|---|---|---|
| two periods, A | 5.16 (100), 6.30 (100) | 3.22 (100), 2.71 (99.9) | 1.94 (99.4), 1.87 (99.2) | 0 |
| two periods, B | 4.51 (100), 5.02 (100) | 1.91 (99.4), 1.12 (96.2) | 1.56 (97.9), 1.36 (98.1) | 0 |
| two periods, C | 4.66 (100), 5.18 (100) | 2.14 (99.8), 1.32 (97.5) | 1.65 (99.0), 1.43 (98.0) | 0 |
| two periods, D | 3.64 (100), 3.90 (99.9) | 3.43 (100), 3.05 (99.9) | 1.32 (97.2), 1.11 (96.2) | 0 |
| six years, A | 8.82 (100), 12.89 (100) | 2.83 (99.4), 1.90 (98.9) | 2.04 (99.3), 1.82 (97.9) | 15 |
| six years, B | 5.68 (99.9), 6.84 (100) | 2.19 (99.2), 1.11 (95.2) | 1.72 (98.3), 1.44 (96.4) | 6 |
| six years, C | 5.35 (100), 6.12 (100) | 1.99 (99.1), 0.93 (94.0) | 1.63 (98.0), 1.28 (95.6) | 7 |
| six years, D | 6.84 (100), 8.50 (100) | 2.41 (99.4), 1.60 (98.4) | 1.55 (98.8), 1.17 (95.6) | 15 |
| sparse, A | 6.77 (100), 11.16 (100) | 3.65 (99.8), 2.37 (99.9) | 2.23 (98.2), 2.16 (98.4) | 30 |
| sparse, B | 5.43 (100), 6.35 (100) | 3.28 (99.4), 1.53 (97.9) | 1.99 (97.3), 1.68 (96.8) | 18 |
| sparse, C | 5.42 (100), 5.80 (100) | 3.25 (99.6), 1.33 (97.5) | 1.98 (97.1), 1.48 (96.1) | 19 |
| sparse, D | 5.94 (100), 7.84 (100) | 3.29 (99.8), 1.96 (99.6) | 1.93 (97.7), 1.48 (97.0) | 30 |

For the firm variance the diagnostic covers 92 to 94 per cent against 94 to 96 for the reported standard error, and for the covariance 92 to 95 against 98 to 100. With a trend as a control the six-year
panel gives the same numbers to 0.1 per cent of the truth and 0.05 of the variance. With skewed errors (centred squares of normal draws) on the first two panels, A and B, the biases move
by at most 0.4 points and the diagnostic covers 96 per cent or more for the worker variance and the sum.

*Cost.* On the simulated panel of 1.06 million records, 8 threads, three interleaved runs on a machine with other load, the option adds 0.1 per cent to the instructions of the call without controls and 0.3 with year
dummies. Elapsed time (23 to 28 seconds, and 39 to 41 with the dummies) and peak memory (2.5 to 3.0 GB, and 3.1 to 3.4) are within the noise of the runs. No solve is added, and no other number changes by a bit.

*Where the diagnostics mislead.*

- *Stayers unlike movers.* With twice the error variance for stayers the reported estimates are right and the version by record is 10 to 15 per cent too high: it is
  the worse number, and nothing in the data says so. By length the error is smaller here only because the extrapolation errs the other way.
- *Extrapolated lengths.* With independent errors, where the reported estimates are right, the version by length is 1.9 to 3.4 per cent too low on six years, and the end of the range at the nearest
  length 5.9 to 7.8 too low on two periods. With dependent errors the truth lay in the range in every cell; with independent ones it lay 0.1 to 0.9 per cent above its upper
  end. The range is about the precision of long matches and nothing else.
- *Withheld draws are not random.* The averages rest on few donors on panels of this size (about 40 of three records), and one that is not positive withholds the standard errors and the version by
  length. In the draws that remain the average is too large: with every average taken as it is, the mean of the version by length is 1.8 per cent low on the six-year panel with
  independent errors (an exact calculation in the dense reference), not 2.6. The version by record was never withheld.
- *Moments.* The diagnostic standard error knows variances only. In the review's design with gamma errors common to both records it has half of the true variance although every donor is comparable.
- *Not always smaller.* Where stayers' matches are longer than the donors', the diagnostic standard error can exceed the reported one, since v(l) is that of a shorter and usually less precise mean.

**Finding 12, the fix.** The reported numerical error is now that of the whole variance estimate (see "The reported
numerical error" above). In the reviewer's example, two movers between two firms and one stayer, all movers' units
have exact rows, so the pair sum has no noise; the reported error was zero in every run. It is now 0.18 of the
variance estimate on average, and the spread over 200 seeds is 0.19.

*Development runs* (native pass, one draw of the outcomes on each fixed panel, 8 pseudo-noise draws, 120 seeds for
the projections, the pseudo-noise and the sample of pairs; no registered protocol). The first four columns are the
spread of the variance estimate over the seeds in per cent of the estimate, for the worker variance, the firm
variance, the covariance and the sum. The next are the mean reported error over that spread, first for the pair sum
alone, which was the number reported before, and then for the whole. With 120 seeds a spread has a sampling error
of 6 per cent.

| Panel (mover matches; stayers) | Projections | Spread, per cent | Pair sum alone | Whole estimate |
|---|---|---|---|---|
| six years, the panel of the check (770; 319) | 50 | 38, 77, 79, 7 | 0.13, 0.03, 0.05, 0.89 | 0.78, 0.74, 0.74, 1.20 |
| | 200 | 11, 24, 25, 3 | 0.16, 0.05, 0.07, 0.67 | 1.15, 1.12, 1.10, 1.11 |
| | 800 | 6, 11, 12, 1 | 0.21, 0.10, 0.14, 0.65 | 1.02, 1.14, 1.07, 1.10 |
| same, year dummies | 200 | 11, 24, 23, 3 | 0.15, 0.05, 0.07, 0.63 | 1.10, 1.01, 1.05, 0.97 |
| same, a control by record | 200 | 11, 23, 22, 3 | 0.15, 0.05, 0.07, 0.65 | 1.07, 1.00, 1.04, 0.99 |
| same, `nuisance(fixedoffset)` | 200 | 11, 24, 25, 3 | 0.16, 0.05, 0.07, 0.68 | 1.09, 1.03, 1.06, 0.99 |
| six years, a control by record (1,767; 742) | 200 | 2, 2, 2, 1 | 0.63, 0.62, 0.58, 0.68 | 1.13, 1.09, 0.91, 1.09 |
| two periods (2,160; 1,894) | 50 | 5, 3, 4, 3 | 0.23, 0.69, 0.76, 0.25 | 1.11, 1.12, 1.05, 1.20 |
| | 200 | 2, 2, 5, 1 | 0.35, 0.89, 0.73, 0.25 | 0.95, 1.02, 0.81, 0.95 |
| | 800 | 1, 2, 4, 1 | 0.56, 0.97, 0.81, 0.38 | 0.94, 1.00, 0.83, 0.98 |
| two periods, 400 workers | 200 | 6, 5, 7, 3 | 0.10, 0.33, 0.33, 0.15 | 1.01, 1.10, 1.05, 1.01 |
| same, a control by record | 200 | 6, 5, 7, 3 | 0.10, 0.32, 0.32, 0.16 | 1.00, 1.01, 0.96, 1.01 |

At 200 projections every ratio is between 0.8 and 1.25, the target set before the runs. The covariance on the
two-period panel, 0.81 to 0.83 at 200 and 800 projections, is the lowest; there the noise is that of the pair sum. At 50
projections the error is too small on the six-year panel, 0.74 to 0.78 on average, because the distribution over the
seeds has a long right tail. The number of groups was chosen on three panels at 200 projections. The coefficient of
variation of the reported error over the seeds, for the first three components of the six-year panel, is 0.91 to 1.09
with two groups, 0.63 to 0.73 with four, 0.47 to 0.53 with eight and 0.46 to 0.51 with sixteen; on the other two panels it
falls from about 0.45 to 0.3, 0.25 and 0.2. The mean hardly depends on it. Eight groups take 24 solves.

*Cost.* On a simulated six-year panel of 1.06 million records, 16 threads, medians of three interleaved runs on a machine with other
load, the whole call takes 11.4 seconds before the change and 12.5 after, and 21.4 and 22.8 with year
dummies; peak memory is the same (3.8 and 4.5 GB). The sums by group are 160 bytes for every mover unit.

### Review of the stayer bound (December 21, 2026)

A separate review read commit 5dab32b6, which brought `stayernoise(bound)`. It confirmed the change D_g without controls
and with the exact joint kernel, the centre, the proof and the native pass where the controls are constant within
movers' matches or the offset is fixed.

| # | Finding | State |
|---|---|---|
| 1 | In the joint fit with a control that varies within a mover's match, D_g is not the change of the reported estimate, and on small panels the variance estimate can be too small | fixed with finding 7 above (see below) |
| 2 | A movers' part that is not positive was hidden by the stayers' squares | fixed, see below |
| 3 | With fitted controls the movers' part is no bound given the stayers | documented; the largest share of a control direction in one match or stayer is reported, with a warning above 0.10 (see below) |
| 4 | The q = 1 matrix is not an upper bound in its usual form | documented |
| 5 | The treatment of the stayers can change the kind of interval | documented |
| 6 | Smaller statements on the firm variance, the ranges, `centering(corrected)` and the cost | corrected |

**Finding 1, the fix.** With the exact correction of finding 7 the loads and the kernel behind D_g are those of the
reported estimate also where a control varies within movers' matches. On the test panel of about 290 units with
controls drawn per record the sum of the squares equals the literal changes to 1e-10 (it was off by up to 0.14 per cent, and for
the firm variance without centring by 2.1 per cent at an outcome level of 2 and 9.6 at 10). On three of the review's small panels
(four movers without noise, one stayer with 2 to 4 records and two equiprobable outcome vectors, one control) the
native stayers' squares over the true variance are, before and after, with the reported variance in parentheses:

| Panel | Worker variance | Firm variance | Covariance | Sum |
|---|---|---|---|---|
| 115 before | 2.28 (2.55) | 0.0001 (0.10) | 1.00 (1.30) | 0.57 (0.63) |
| 115 after | 2.36 (2.46) | 1.0001 (2.71) | 1.07 (1.41) | 1.25 (1.57) |
| 117 before | 0.70 (0.78) | 0.03 (0.15) | 0.10 (0.50) | 9.90 (13.21) |
| 117 after | 1.01 (1.08) | 1.0001 (2.23) | 1.02 (2.45) | 1.31 (9.74) |
| 147 before | 0.01 (1.77) | 0.02 (0.20) | 0.29 (0.36) | 0.04 (0.73) |
| 147 after | 1.01 (3.48) | 1.0001 (2.77) | 1.00 (1.57) | 1.01 (3.89) |

`the_stayers_squares_cover_the_variance_on_the_reviews_small_panels` holds them there; it fails on the code before.
Without the fix the mean variance estimate was below the true one in 3.7 per cent of the review's dense runs with 4 to 9 movers
(lowest 0.11 of it), 1.5 per cent with 20 movers (0.83) and 0.1 per cent with 40 (0.97); with the exact joint kernel it
never was (4,554 cases).

**Finding 3, the diagnostic.** A stayer with a large leverage on the controls moves the fitted coefficients, and with
them the leave-out products of all movers together, which the flags cannot see: they look at each unit's own products.
The pass now reports the largest share, over all directions of the controls, of a direction's variation net of the worker
and firm effects that one mover's match or all records of one stayer hold: the largest eigenvalue of S^-1/2 Z_g'Z_g S^-1/2 with
Z_g the block's rows of M_0 Z and S = Z'M_0 Z (`control_share` of `e(split_panel_design)`). It does not depend on the basis of
the controls and changes no number. The trace bounds the eigenvalue, so few blocks need one, and no solve is added. Above 0.10 one
line under the table says that the standard errors can be too small.

The threshold rests on two sets of designs. In the review's search (250 small panels of 30 to 80 movers with one record per
match, one to four stayers and one control, only the stayers random; 888 cases by component) the mean of the movers' part is clearly
negative in five cases, all for the firm variance, with shares of 0.151, 0.374 (the example of the review, two stayers), 0.449,
0.593 and 0.628, and in none of the 285 with a share below 0.15. The largest shares on three seeds each of the realistic panels
of about 2,500 records are 0.001 to 0.004 with a trend or year dummies, 0.003 to 0.012 with age squared, 0.03 with 23
occupation-by-year dummies on six years and 0.07 to 0.09 with 19 on two, all without the line. With about 30 dummies they are 0.03 to 0.04 on six years
and 0.12 to 0.16 on two, where the line appears. The share falls with the number of records. A share below 0.10 is no proof that the movers' part is a
bound: several stayers can carry a control together.

**Finding 2, the fix.** The test for a value that is not positive looked at the movers' part plus the stayers' squares.
It now looks at the movers' part alone, V_M if positive, else its first term, else the bound on every mover unit, and
the squares are added to the result. The matrix of the q = 1 interval follows the same rule: the leave-out, the
estimated and the bound matrix are judged for the movers' part, and the stayers' outer products are added
to the one taken. `replaced` says what replaced the movers' part. `share_replaced`, the input of the choice of the
interval, still rests on independent records and can differ. `estat inference` reads it; the line under the table read
`replaced` only and now reads both, and says so where only `share_replaced` is set. On the
review's panel (90 workers, 22 firms, stayers' errors with correlation 0.5 within a job, exact kernel entries, 3,000
draws) the covariance's movers' part is not positive while the sum is in 2.9 per cent of the draws (87; 64
are replaced by the first term and 23 by the bound). In these draws the median reported variance goes from 0.23 to 1.54 of
the true variance, and the normal interval around the mean of the estimate misses in 2 instead of 39 per cent; over all draws
it misses in 0.8 instead of 2.1 per cent. For the worker variance the case has 0.7 per cent of the draws with
`twomatch(symmetric)` and 0.5 with `bound`. A reported variance is now never below its stayers' squares.

In the native pass on the 20 cells with stayers behind the table of the second review (four panels, five error laws,
400 draws each, the same draws before and after) the reported variance of the covariance changes in 4.6 per cent of the
8,000 draws (at most 14.5 in one cell) and that of the worker variance in 0.7 per cent (3.1 with `twomatch(symmetric)`).
Each of these values was below its stayers' squares and rises; the mean standard error rises by 2.5 per cent for the
covariance (at most 7.9 in one cell) and by 0.2 for the worker variance (0.9 with `symmetric`). The firm variance, the
sum and every number under `stayernoise(independent)` are the same bit for bit. `stayernoise(bound)` in place of
`independent` now changes the kind of interval in 29 draws for the worker variance and 19 for the covariance (147 and 89
before the fix), and together with `twomatch(bound)` in place of `symmetric` in 128 and 113 (173 and 144); never for the
firm variance.

### Third outside review (December 22, 2026)

The same reviewer read commit 6ee69558. It again recommended that `inference(split)` stay an option. Three independent checks
reproduced every counterexample and measured each on simulated panels calibrated to the application; the request, the answer and
the checks are in the worktree's `.local/review3-20261222/`. This section records what was changed for it, by the reviewer's
numbers.

**Finding 2: the origin of a control.** Adding a constant to a control, as when a calendar year stands in place of the year
from one, changes no fit. Two things in the split pass moved with it.

- *The leading score, under every `centering()`.* The leave-out variance of finding 6 of the second review took the first factor
  a_g'(y_g − Z_g δ_(−g)) with Z at its own origin, while the wage was net of its mean. As a_g'y_g is measured from the mean, the term
  Z_g'(δ − δ_(−g)) has to be as well. In the reviewer's design with 440 workers the mean of the variance over the truth
  was 0.998 with the control at zero and 0.375 at a distant origin.
- *All variances, under `centering(none)` with jointly fitted controls.* With R = I − Z (Z'M_0 Z)^-1 Z'M_0 the joint estimate is a
  form in the wage y that does not depend on the origin. The pass writes it as the two-way estimate of u = y − Zδ plus what the fit of δ
  adds, and estimates the variance of a unit by products u_g × (its leave-out residual). Moving Z by c moves u by −c'δ in every
  record. The estimate and its loads do not notice, because the second part takes back what the first gains. The products do: their
  mean stays right, since a leave-out residual has mean zero, but every one of them gains the noise
  c'δ times a residual. With the default centring the mean of u is taken out and nothing is left.

Both are gone when the pass takes Z − Z̄ in place of Z everywhere, Z̄ the means over the records: the result is then a function of
Z − Z̄ alone. The level of u under `centering(none)` is that of the wage, as without controls. The formula of the score becomes
p_g = a_g'[u_g + (Z_g − Z̄)(δ − δ_(−g))], and its counterpart at a stayer's centre follows. No solve is added.

One dependence remains and is not a defect of the standard errors. With `centering(none) nuisance(fixedoffset)` the point estimate is
itself the uncentred estimate of y − Zδ, which changes with the level of Zδ, for every kind of standard error and
without any. The pass keeps Z at its own origin there, because its loads must be those of that estimate.

*The default method.* The repeat-measurement standard errors had the second defect as well. Under `centering(none)` with jointly fitted
controls the origin entered twice: through the level of u, which is noise in the products u_g × (leave-out residual) behind the unit
variances and in the influences Ku, since the kernel K does not annihilate a constant; and through the
slopes Z'h of the first-order term of the fitted controls, since the influences h do not add up to zero. On a panel of 120,000 records
(a year and age squared; development run) the standard error of the worker variance was 0.00084 with the year from one and 0.0493 with
the calendar year. Both backends now take Z − Z̄ there, and only there. With centring u has no level and h adds up to zero, so nothing
depends on the origin but one thing too small to matter: the leading direction, which its search leaves with a residual of up to 2e-3,
is orthogonal to the constant only up to that residual, and the origin multiplies what is left. On the same panel the calendar year moves the
ends of the q = 1 interval of the worker variance by 1e-7 of their value, its lead share by 7e-5 of its value, and no
standard error. This is left as it is, since a repair would move the last digits of every call with controls.

*Checks.* With exact ratios every reported number agrees to 1e-8 between a control and the same control moved by about a thousand of its
standard deviations, under the five other pairs of `centering()` and `nuisance()`; with projections to 1e-7. The new numbers at any
origin are the old ones with centred controls. `fevc_test` did not depend on the origin and does not.

The exact mean of the score's variance over the truth, for the worker variance, the firm variance, the covariance and the sum, before and
after (dense reference; panels of about 800 to 2,700 records, seed 1; a year entered as 2010 and up where the row says so):

| Panel, controls | Before | After |
|---|---|---|
| the reviewer's design, 440 workers | 0.375, 1.000, 1.348, 0.375 | 0.998, 1.002, 1.002, 0.998 |
| the same, 20 workers | -14.6, 0.178, 10.2, -14.6 | 0.950, 1.049, 1.049, 0.950 |
| six years, 816 records, calendar year | 2.578, 2.485, 2.544, 0.900 | 1.003, 1.003, 1.003, 1.002 |
| six years, calendar year | 1.067, 1.076, 1.072, 1.028 | 1.001, 1.001, 1.001, 1.000 |
| sparse six years, calendar year | 0.859, 0.864, 0.860, 0.920 | 1.001, 1.001, 1.001, 1.000 |
| two periods, calendar year | 0.998, 1.001, 0.999, 1.001 | 1.001, 1.001, 1.001, 1.001 |
| sparse two periods, calendar year | 0.980, 1.001, 0.991, 1.000 | 1.001, 1.001, 1.001, 1.000 |
| these five, year dummies | 1.000 to 1.009 | 1.000 to 1.008 |
| the same five, year dummies and age squared | 0.998 to 1.020 | 1.000 to 1.016 |
| the same five, 23 occupation-by-year dummies | 1.012 to 1.078 | 1.012 to 1.078 |
| the same five, 50 occupation-by-year dummies | 1.024 to 1.242 | 1.024 to 1.243 |

*Development runs.* Coverage of the q = 1 interval taken in every draw, in per cent, for the four components (native pass, exact
ratios, 600 draws of normal errors on each fixed panel, the same draws before and after; a coverage of 95 has a
standard error of 0.9). The last columns are the draws in which the worker variance gets this interval by the lead-share rule.

| Panel, controls | Options | Before | After | Worker, before | After |
|---|---|---|---|---|---|
| six years, 816 records, calendar year | `independent`, `symmetric` | 99.2, 96.5, 98.2, 96.5 | 98.3, 95.3, 96.2, 96.5 | 79 | 50 |
| the same | defaults | 100, 96.3, 100, 100 | 100, 95.3, 99.8, 100 | 79 | 51 |
| the same, second seed | `independent`, `symmetric` | 99.3, 96.2, 98.3, 98.5 | 98.8, 96.5, 97.5, 98.5 | 42 | 13 |
| six years, 816 records, age squared, two seeds | `independent`, `symmetric` | 94.2 to 99.8 | the same | 48, 10 | 48, 10 |
| two periods, 800 records, calendar year | `independent`, `symmetric` | 98.2, 94.7, 97.8, 98.0 | 98.0, 94.7, 97.7, 98.0 | 77 | 74 |
| the same | defaults | 100, 94.7, 98.8, 100 | the same | 77 | 74 |

On the first panel the intervals were 25, 46 and 52 per cent longer than now for the first three components. The origin cost length and
moved the kind of interval, not coverage.

**Finding 5: the pair term beside the loads of the joint estimate.** *On panels with exact leave-out ratios (at most 2,000 coefficients by default) the
pair term now has the kernel of the joint estimate. On larger panels it keeps the two-way kernel, and the variance estimate can be too small
where the noise sits on a few matches along which a control moves one way.* The first term holds the products of the errors
of any two units twice, and the pair term takes one of the two out. With jointly fitted controls the first term has had the loads of the joint estimate since the
second review, and with them its pairs; the pair term took out those of the two-way estimate. In the reviewer's design of 100 movers between two
firms, one control and two noisy records it took out more than was there: the mean variance estimate of the firm variance was 0.47 of the truth in the native
pass, and is 1.17 now. In designs with several destinations, a control for each and two noisy matches per control the dense form gives:

| Movers, controls | First term | Pair term: two-way, joint | Estimate: two-way, joint | Coverage of the normal interval |
|---|---|---|---|---|
| 492, 6 (82 movers each) | 2.21 | 1.51, 1.01 | 0.70, 1.20 | 88.7, 99.3 |
| 768, 3 (256 each) | 2.05 | 1.54, 1.02 | 0.51, 1.04 | 91.0, 99.5 |

(development runs, in units of the true variance; the means are exact, computed over the two normal errors of every control, the coverage is from 200 to 300 draws). The gap does not fade with more movers per control. With 16 movers per control every unit is flagged and
the estimate is 7.6 times the variance. It needs concentrated noise: with variances that differ by a factor of two along the control the ratio
stayed at 1.4 or more. On simulated panels of ordinary shape the two-way kernel takes out less than the joint one, so the
standard errors err on the large side: by up to 0.08 of the variance for the worker variance and the sum on two periods with age squared, and by
less than 0.001 for the firm variance.

*No shortfall is left in these designs.* The table first had 0.85 for the joint kernel in the second design, from 200 draws. That was simulation noise: the errors of such
a design sit in six matches, so a mean of 200 draws has a standard error of 0.09. The exact mean is 1.04, and 20,000 draws give 1.05 (standard error 0.014); in the first design it is
1.20, and 10,000 draws give 1.18 (0.014). For the covariance the exact means are 1.73 and 1.42. For the worker variance and the sum the estimate is many thousands of times the
variance there, because the noise sits in one of a worker's two matches: the variance is then tiny, while the squares of `twomatch(bound)` are not.
With the coefficients of the controls held at their true values the means for the firm variance are 1.00 in both designs. So fitting the controls raises the estimate, by 0.04 at a
leverage of 0.016 and by 0.20 at 0.049: the errors of the noisy matches enter both residuals of all other matches through the coefficients.

*What a match just below the limit of the leverage can lose.* Both residuals of a match also hold a share of its own error, through the coefficients. With z its controls net of the worker and firm
effects, in a basis in which these are orthonormal, and a and b the same for its two residuals, the product keeps the share (1 − a'z)(1 − b'z) of the match's own error variance. The flag
bounds a'a and b'b by 0.05, so at most 2√(0.05 s) is lost, s = z'z the share of a direction of the controls that the worker's two matches hold: 14 per cent at s = 0.1. On ten simulated panels (two periods and six years;
a trend, year dummies, age squared, about 20 and about 50 occupation-by-year dummies) the smallest share kept by a match that is not flagged is 0.927 with 50 dummies, 0.94 with
20 and 0.97 with the others, and 0.967 in the first design above. With an error in one match alone, the case in which nothing else makes up for the loss, the lowest mean of the
estimate over the truth was 0.97 (firm variance, the eight matches that keep least on each of four panels). Forming the products at coefficients without the match would remove the loss. It is not
done: the loss is small, and the coefficients without the match are formed only for contrasts with one prediction.

The entries of the joint kernel take no solve where the ratios are exact: they differ from the two-way ones by products of
two vectors over the controls for every unit (`split_panel_joint_pairs.rs`). The entry between the two matches of a two-match worker, whose pair has no
product, stays the two-way one, and so do those between two stayers' records. The remainder of the q = 1 interval follows, with the direction of the joint score. With projections the same entries for the
listed pairs would take three solves per control; they are not made. Under `nuisance(fixedoffset)` the pair term keeps the two-way
kernel on every panel.

**Finding 7: no `e(V)`.** `inference(split)` posts no covariance matrix, and `combinations()` gives the standard errors of combinations of the components
(owner's decision, December 22, 2026, [DECISIONS.md](DECISIONS.md)). The method has a variance for every component and for every
combination, and no estimate of the covariance of two components. The matrix posted before was filled up with approximations. The reviewer showed that such an
entry can have the wrong sign: for F − 10C in a design of his a nominal 5 per cent test through the matrix rejected 27.6 per cent of
true hypotheses, and one with the direct standard error 5. On panels calibrated to the application (300 draws on small panels, 80 on panels of about
2,600 records) the matrix was seldom there, in 0 to 36 per cent of the draws with the default options, because it needs a normal interval for every
component. The mean of at least one of its off-diagonal entries often had the opposite sign to the true covariance, hidden by a diagonal that is too large. And it gave no test that the
direct standard error does not give at least as well.

`e(b)`, the standard errors, `e(inference_intervals)`, `e(split_panel)` and `e(combinations)` are the same bits as before.
`e(inference_joint_status)` is 4 and `e(inference_joint_status_codes)` says why there is no matrix. `test`, `lincom` and `nlcom` stop with
Stata's message for results without a covariance matrix (return code 321). `combinations()` never read the matrix: its
variances come from the loads and the kernel of the combination itself.

**Finding 4: a control that takes up a worker's own error.** A two-match worker whose wage change has one prediction can take the square of the change
itself. After the second review the choice of this square rested on the coefficients of the controls from the fit without the worker; the
change that was squared was still net of the controls at the coefficients of the full sample. These move with the worker's own
error, and in the reviewer's design (84 movers, one control, no unit flagged, a control share of 0.006) by exactly as much as
the change does: nothing of the error was left in the square, and the mean variance estimate of the sum was 0.0003 of the truth. The change is now taken
at the coefficients without the worker, which the choice had formed already. The ratio is 2.0 with both squares of a worker's two matches and
1.001 with the rule of finding 11, for which such a design, with one noisy match, is the limiting case. No solve is added.

For the same reason a match of a worker with three or more matches takes its single residual, where it has one prediction and in the bound on every unit, from the joint fit
without the match, which the pass has. The one before came from the two-way fit net of the controls at the full-sample coefficients; it was too
small by the leverage of the controls on the match, at most 5 per cent for a unit that is not flagged.

The part of a match's change that comes from a control that varies within it is still formed at the full-sample coefficients. The flag bounds what is lost there. It adds the trace d of the
controls' hat matrix on the deviations of the match's records from their mean to the leverage of the residuals, and the within part keeps at least (1 − d)² of its variance, so a match that is not flagged
keeps at least 0.90. The worst case is an error that follows the control's own deviations. On a panel of 720 records with one such match and no other error (exact means, dense form)
the estimate of the firm variance is 1.02 and 1.00 times the truth at d = 0.02 and 0.03, and 1.08 at 0.045, where the match is flagged; with the flag switched off it is
0.94 at 0.045, 0.84 at 0.10 and 0.59 at 0.25. For the sum it is 1.04 or more. On the simulated panels above the smallest share kept within an unflagged match is 0.95. The code stays as it is.

*Development runs* (dense form with exact entries, 60 draws on each fixed panel, default options). Change of the mean standard error in per cent, for the worker variance, the firm
variance, the covariance and the sum:

| Panel, controls | From the contrast | With the joint residuals |
|---|---|---|
| sparse two periods, 1,704 records, 30 of 281 contrasts with one prediction, year dummies and age squared | 0.001, 0.001, 0.002, 0.000 | the same |
| the same, year dummies | 0.001, 0.001, 0.002, 0.000 | the same |
| sparse six years, 1,412 records, 9 of 90 contrasts, year dummies and age squared | 0.002, 0.002, 0.001, 0.001 | 0.03, 0.18, 0.12, 0.00 |

The largest change in one draw is 0.1 per cent on the first two panels and 2.1 on the third. Panels on which every match has two predictions change in the bound alone.

**Finding 10: the weight of one unit in the leading direction.** The q = 1 interval assumes that no independent unit dominates the score a'y of the
leading direction, and `max_weight_sq` in `e(inference_intervals)` is to show it: above 0.1 a line warns. It was the largest squared
weight of a unit sum, one record for a stayer. That leaves out the weights within a mover's match, where a control varies, and
takes the records of a stayer one by one also where they may depend on each other. It is now the largest ‖a_g‖² over the independent units as the
variance takes them: a mover's match with all its records, and a whole stayer under `stayernoise(bound)` or one of its records under
`independent`. Over all units these add up to one. In the reviewer's design with a control that varies within matches the sum has
0.155 (0.079 before) and the worker variance the same; with two stayers of 20 records beside 30 movers the worker variance has 0.30 (0.015 before)
and the covariance 0.092 (0.014). On simulated panels of realistic shape the sum's figure grows by a factor of 1.0 to 2.6 (0.005 to 0.009 and
0.020 to 0.052, for example) and stays below 0.1; those of the others move by at most 0.0003. No estimate, standard error or interval
changes, and no solve is added.

**Finding 11: one square for two matches.** Under `twomatch(bound)` each of the two matches of a worker with two adds the square of the change of the
estimate at its prediction, 4 g² d² and 4 h² d² with g and h the loads of the two means and d the residual of their difference. Where g and h have
the same sign the larger one is enough, and the smaller is now left out: 4 max(g², h²) d². No condition on the errors is added; the note has the statement and
the proof (the proposition on the larger square). Both squares stay where the loads have opposite signs, where a control varies within either match, for units that take a
bound for the leverage of the controls, and in the matrices of the q = 1 interval. A control that varies within a match keeps both squares under `nuisance(fixedoffset)` too: the loads there are
those of the two-way estimate of y − Zδ with δ estimated, so they differ between the records of a match and leave a part within it (1 to 5 per cent of the change
on a simulated six-year panel, about as under `nuisance(joint)`), and only known coefficients would make it zero. The stayers' squares under `stayernoise(bound)` are as before; the
two records of a stayer with independent records follow the rule. The larger square in every case would not do: in the reviewer's example
with loads of opposite sign it supplies 0.84 of what is needed, and on a panel of four movers (AB, ABC, ABC, BC) the mean estimate for the sum is 0.95 of the variance, against 1.41
with the rule.

*Development runs* (dense form of the estimator with exact entries, 300 draws on each fixed panel, no controls). The mean variance estimate over the true variance with
both squares and with the rule, and the change of the mean standard error in per cent; simulation errors of the ratios are 0.01 to 0.13. The panels have 1,800 records on two periods
(900 workers), 568 (movers only) and 2,173 on six years.

| Panel, errors | Stayers | Worker: before, after | Change | Sum: before, after | Change |
|---|---|---|---|---|---|
| two periods, normal | `bound` | 4.88, 4.84 | -0.3 | 7.03, 6.92 | -0.8 |
| two periods, normal | `independent` | 3.32, 3.14 | -3.0 | 2.68, 2.19 | -9.5 |
| two periods, lognormal | `bound` | 4.79, 4.77 | -0.2 | 7.00, 6.93 | -0.5 |
| two periods, lognormal | `independent` | 3.24, 3.12 | -1.9 | 2.63, 2.32 | -6.3 |
| two periods, normal, four times the error variance | `bound` | 4.24, 4.22 | -0.2 | 3.18, 3.11 | -1.1 |
| two periods, normal, four times the error variance | `independent` | 4.64, 4.55 | -1.1 | 4.07, 3.79 | -3.6 |
| movers only, normal | none | 3.27, 2.89 | -5.9 | 3.02, 2.59 | -7.5 |
| movers only, Bernoulli | none | 2.58, 2.44 | -2.7 | 2.31, 2.14 | -3.7 |
| six years, normal | `bound` | 9.86, 9.73 | -0.6 | 13.15, 12.94 | -0.8 |
| six years, normal | `independent` | 1.92, 1.79 | -3.5 | 1.71, 1.50 | -6.4 |

The firm variance and the covariance do not have this rule and do not change. Beside controls the gain is smaller: with year dummies every match of two or more
years has a control that varies within it, and only workers whose two matches have one record each can lose a square.

**Finding 14: the noise of the stayers' ratios.** The numerical error left the stayers' own projected leave-out ratios out. For most panels that is
nothing, because a stayer's ratio enters its own load alone. In the reviewer's panel of 1,024 movers and 1,024 stayers, one of whom has outcomes at +2 and -2
around its level, the seed moves the standard errors of the worker variance and the sum by 7.7 and 7.1 per cent, and the reported error was 1.5
per cent of that. It is 92 per cent now (80 seeds; for the same panel without the unusual stayer 1.02 to 1.07 for the four components, as before).

A record's ratio is B/M. The noise of B comes from the target projections and that of 1/M from the leverage projections, and both are needed: the first alone
gives 63 per cent. For all stayers they would take 160 bytes for a record to the end of the pass and some 400 more at the end,
9 GB with 4 million stayers of four records each. So the pass keeps those of the stayers with the largest sum of squared outcomes (net of the controls and
the mean) over the number of records less one, up to 4,096 records: less than 3 MB on panels of any size. On panels with more records than that, the noise of
the others is not in the reported error; it is a sum of many small independent parts.

Two rows of `combinations()`, the correlation and the shares, have weights that are derivatives at the projected point estimates. The numerical
error holds these weights fixed. On small panels with exact ratios it is therefore zero for these rows while their standard errors move with the seed,
by 0.1 to 1.2 per cent on simulated panels; on larger ones the weights add nothing visible (reported over actual 0.88 to 1.26 on five
simulated panels, 30 seeds each).

**Finding 18: a certificate of the leading direction.** Two searches that agree do not prove that no eigenvalue is larger. On a panel with exact
geometry the pass now proves it. The largest eigenvalue in size of a component is below l if and only if l X'X - A and l X'X + A are positive definite, with X the design
of the effects and the fitted controls and A the matrix of the component, and two Cholesky factorizations decide that. The workers are
eliminated first, so their order is the number of firms and controls. Here l is the eigenvalue found, raised by the tolerance of the searches (0.2 per cent), and
the matrices are reduced by a margin for the rounding of the calculation, about 1e-8 in relative terms on the largest such panels
(`split_panel_certificate.rs` has the derivation). The answer replaces that of the second search, both ways: a direction that fails has `q1_status` 8 and
the normal interval, and one that the second search only did not settle on keeps its q = 1 interval. In a search of 1,413 small panels with a mirror
symmetry (1,500 drawn, 87 without a connected network or a leave-out prediction) 16 directions were not the leading ones; the second search found 15 of them and the certificate the last, a covariance with an
eigenvalue 0.989 of the largest. Above the limit of the exact geometry a direction rests on two independent searches and no more.

**The interval of the sum, decided.** *The sum keeps the normal interval, with controls as without.* The variance of the leading score, on
which the q = 1 interval of the sum rested, had moved with a control's origin. So a criterion for keeping that interval was written
before the repair and before any further run: 32 cells (eight kinds of panel with controls, two seeds, two pairs of options), 600 draws
each, exact ratios, the interval measured against the mean of the estimator. The rule was to stay only if (1) with it the reported interval
covered at least 92 per cent in every cell and 94 on average; (2) it covered no less than the normal interval, by two standard
errors, wherever it fired in at least 5 per cent of the draws; (3) there was at least one cell in which the normal interval covered below 94
or missed more than 5 on one side and the rule's interval covered 94 or more; and (4) a control's origin did not matter. It meets (1), (2) and
(4). It fails (3): the normal interval covers at least 94.3 per cent and misses at most 3.5 on one side in every cell, so the
rule has nothing to repair and only lengthens intervals. The line under the table that warns of a large lead share is back.

*The 32 cells* (development runs). Coverage in per cent with the rule and without it, the draws in which it fires in per cent, the
draws in which the whole interval lies below its target and above it, with the rule and without it, and the median length of the q = 1 interval over that of the normal one; the two
seeds in turn. With the default options every interval covered in every draw, so the table has `stayernoise(independent)`
`twomatch(symmetric)`; there the rule fired equally often and the ratios of the lengths were 1.03 to 1.13. Errors are normal but in the
last row: Bernoulli(1/8), skewed against the worker's effect.

| Panel, controls | Coverage | Fires | Misses with the rule | Without it | Length |
|---|---|---|---|---|---|
| two periods, 800 records, age squared | 99.5, 98.7; 99.7, 98.7 | 100; 100 | 0.0, 0.5; 0.0, 0.3 | 1.2, 0.2; 1.3, 0.0 | 1.23; 1.26 |
| the same, calendar year | 94.3, 94.3; 96.3, 96.3 | 0; 0 | 3.0, 2.7; 2.0, 1.7 | 3.0, 2.7; 2.0, 1.7 | 1.22; 1.23 |
| two periods, 2,500 records, age squared | 98.2, 98.0; 98.7, 98.2 | 29; 31 | 1.3, 0.5; 1.0, 0.3 | 1.5, 0.5; 1.5, 0.3 | 1.26; 1.25 |
| six years, 816 records, calendar year | 95.8, 95.8; 97.5, 97.5 | 0; 0 | 1.8, 2.3; 1.5, 1.0 | 1.8, 2.3; 1.5, 1.0 | 1.08; 1.07 |
| the same, age squared | 97.8, 97.8; 98.7, 98.7 | 12; 1 | 1.0, 1.2; 0.5, 0.8 | 1.0, 1.2; 0.5, 0.8 | 1.06; 1.06 |
| the same, year dummies | 96.3, 96.3; 98.2, 98.2 | 0; 0 | 1.8, 1.8; 1.0, 0.8 | 1.8, 1.8; 1.0, 0.8 | 1.06; 1.06 |
| the same, 23 occupation-by-year dummies | 98.5, 98.3; 99.7, 99.7 | 0; 0 | 1.0, 0.5; 0.2, 0.2 | 1.0, 0.7; 0.2, 0.2 | 1.04; 1.04 |
| two periods, 800 records, age squared, skewed errors | 97.2, 95.7; 96.7, 95.8 | 100; 100 | 0.0, 2.8; 0.0, 3.3 | 3.3, 1.0; 3.5, 0.7 | 1.28; 1.31 |

The panels where the normal interval did worst before (above, under the second review) had a part along age squared added to the true effects. They were not
among the criterion's, and were run again after the repair (development runs, 2,000 draws in each cell, two seeds, exact ratios; the target is the exact mean of the estimator).
Coverage of the normal interval, the draws in which it lies wholly below the target, the coverage of the q = 1 interval, all in per cent, and the median length of the
second over that of the first; the two seeds in turn. The mean is that of the leading score in its standard deviations.

| `stayernoise()`, `twomatch()` | Errors | Mean | Normal: covers | Below | q = 1: covers | Length |
|---|---|---|---|---|---|---|
| bound, bound (the defaults) | normal | 3 | 98.4; 99.6 | 1.6; 0.4 | 99.4; 99.8 | 1.06; 1.04 |
| | normal | 6 | 97.6; 98.2 | 2.3; 1.8 | 98.6; 98.7 | 1.00; 0.99 |
| | normal | 12 | 98.4; 98.6 | 1.3; 1.2 | 98.5; 98.4 | 0.99; 0.97 |
| | skewed | 3 | 98.5; 99.4 | 1.5; 0.5 | 99.2; 99.8 | 1.05; 1.04 |
| | skewed | 6 | 97.6; 98.3 | 2.3; 1.5 | 98.5; 98.7 | 1.00; 0.98 |
| independent, bound | normal | 3 | 97.3; 97.9 | 2.7; 2.2 | 98.1; 98.2 | 0.86; 0.86 |
| | normal | 6 | 98.5; 98.7 | 1.5; 1.3 | 97.1; 97.5 | 0.79; 0.79 |
| | normal | 12 | 99.3; 99.2 | 0.6; 0.8 | 96.3; 96.9 | 0.78; 0.78 |
| independent, symmetric | normal | 3 | 94.8; 95.5 | 5.0; 4.5 | 97.7; 97.7 | 1.01; 1.01 |
| | normal | 6 | 95.8; 96.7 | 3.8; 2.9 | 97.1; 97.2 | 1.00; 1.00 |
| | normal | 12 | 96.4; 96.7 | 2.6; 2.4 | 96.7; 97.0 | 1.01; 1.01 |
| | skewed | 3 | 93.4; 92.0 | 6.5; 7.8 | 96.9; 96.7 | 1.04; 1.04 |
| | skewed | 6 | 95.3; 95.0 | 4.1; 4.0 | 97.3; 97.2 | 1.03; 1.03 |

With the default options the normal interval covers at least 97.5 per cent in every cell, with skewed errors too; at means of 0.6 and 1.5 it covers 99.9 or more. The weak cells are
those of a mean of 3 with `independent` and `symmetric`, most of all with skewed errors, for which `twomatch(symmetric)` does not allow; the variance estimate is 1.28 times the truth there,
so the misses come from the skewness of the estimate. The q = 1 interval repairs these cells, and with `independent` and `bound` at means of 6 and 12 it covers 1.3 to 3.0 points less than
the normal one. The decision stands. A user of `independent` with `symmetric` who sees the warning finds the q = 1 interval of the sum in `e(inference_intervals)`, and the help file says so.

**Finding 6: the sample mean as the centre.** The bound on the mean of the variance estimate needs a kernel with zero blocks on the units, and centring at the sample mean leaves blocks of order 1/N in it:
C_gg = (1h' + h1')/2N, with h the leave-out corrections of the unit's records. The part of the estimate that this adds has a mean, Σ h_r σ_r²/N, and a variance that the
estimate leaves out. In the reviewer's constructed design the variance estimate is 0.047 of the truth. On simulated panels of 120 to 2,700 records the bias is at most
0.0004 of the estimate's standard deviation (0.007 on 197 records with errors common to a match) and the shortfall at most 0.06 per cent of the variance, with skewness 2 (development runs). `centering(none)` has zero blocks and is no
remedy: on six years it multiplies the sampling variance by 1.3 to 130, more the higher the wage level. Nothing was changed but the texts.

**Finding 15: the sensitivity estimates and the bias from dependence, beside controls.** The identities behind the estimates by record and by length hold for known coefficients. With fitted ones the products and squares are those of wages net of
Zδ, so the estimates have slightly other means: on simulated panels they move by at most 0.1 per cent of the worker variance with a trend, year dummies or age squared, and by 0.1 to 0.4 with 20 to 50
occupation-by-year dummies. And dependence among a stayer's records need not bias the reported worker variance upwards: with a control that varies within a job the bias can have either sign, from 0.07 to −0.92 in
the reviewer's example of three records as the control's part between workers grows. On the same panels, with a serial correlation of 0.6 within the stayers' jobs, it was upwards with every control tried and about as large as without:
4.8 to 5.1 per cent of the worker variance on six years and 9.3 on two, and at most 0.01 per cent for the firm variance and the covariance (exact means, development runs).

**Finding 17: components without a variance.** Where every worker is at the same firms, as with 100 workers who all move between two firms,
the covariance of the worker and firm effects is estimated without error: its kernel is zero. With exact ratios nothing but rounding was
left in the right-hand side of its kernel image. The solver looked for the solution of a vector without a direction and found none, and
the whole pass stopped. A right-hand side whose every entry is within the derived rounding of its construction is now taken as zero,
in the split pass. It is looked for only among targets whose image of the fitted coefficients is zero, so other panels
do no more work and keep their numbers. The solves for exact rows of the kernel beside projected ratios, which failed there, are found as well.

With projected ratios the kernel of such a covariance is not zero: it holds the noise of the projections. On 50 workers with `exact_limit(2)` the
variance estimate was 4.0e-6 (a standard error of 0.0020) with a numerical error of 4.5e-6, status 0 and a normal interval; with ten times the
projections it was 4.3e-7, a tenth, as noise of the projections falls. Neither the numerical error of the variance (0.4 to 1.1 of it in three runs) nor
the numerical MCSE of the estimate (0.35 to 0.45 of the standard error) tells this case from a small sample with few projections. The network does:
the search for the leading direction finds no image of the covariance but rounding and gives the eigenvalue zero, whatever the
ratios. A component with that eigenvalue is now withheld with projected ratios as with exact ones, and so is a combination of such components alone. The estimate
keeps its projections and is zero only up to its numerical MCSE. No number of another network moves.

A component whose variance estimate is at most 1e-24 of the largest of the four (a standard error of 1e-12 of the largest) has none, and
this is said: `e(component_inference)` and `e(inference_intervals)` hold missing values, `q1_status` is 1, its row of
`e(split_panel)` is zero, and a line under the table names it. The other components keep their standard errors. Before, one variance of
exactly zero stopped the pass, and one of 1e-34 was reported. Outcomes can do the same as a network: where the wages of all movers stay as
they are, no leave-out product of a mover is left, and the firm variance and the covariance have nothing to rest an estimate on.
Only when all four are zero does the pass stop, as for a constant outcome.

The second example ended with return code 498 and no estimates, for a reason that has nothing to do with split-sample standard errors:
`inference(none)` and the default failed too. The projections leave the firm variance and the covariance no noise there, so the matrix of
the numerical errors has eigenvalues that are zero up to rounding. The native code and the check of its results in Mata computed them with
different signs; one reported a matrix as it was and the other one with an eigenvalue set to zero, and the
check refused the results. It now takes the two as the same where the adjustment is within its tolerance of 1e-11. The check of the
leading directions in the plugin also refused a variance of zero for a score whose status says that it has none; it no longer does.

### The differences from KSS's replication code on the leave-two-out samples, traced (December 21 and 22, 2026)

On the two leave-two-out Veneto samples of KSS's Table IV the standard error of the firm variance from
`inference(split)` was 17 per cent (older workers) and 14 per cent (younger workers) below the one from KSS's
replication code. The differences were traced on the cluster, with KSS's stored workspaces, and then measured
on simulated wages. Development runs under a frozen task manifest each; only aggregates are recorded here.

**Same arithmetic.** With KSS's own prediction weights and pair rule the dense arithmetic of this branch
reproduces their numbers: 0.983 of their standard error on the older sample, where the remaining gap is the
noise of their 1,000-draw trace, and 1.000 on the younger one (variance 3.3547e-7 against 3.3533e-7; all
10,499,452 stored pair records are in our frame with the same sign). The differences therefore come from
the prediction sets and from the rule for pairs without an unbiased product, not from the formulas.

| Standard error of the firm variance, observed wages | Older sample | Younger sample |
|---|---:|---:|
| KSS's replication code | 0.001375 | 0.000579 |
| this branch's arithmetic on KSS's prediction weights | 0.001351 (0.983) | 0.000579 (1.000) |
| two short paths per mover, exact entries | | 0.000535 (0.924) |
| `inference(split)` | 0.001135 (0.826) | 0.000499 (0.862) |

KSS's predictions average 10 and 23 movers on the younger sample (14 and 61 on the older). The two short paths of the third row
average 2.6 and 3.3 (1.9 and 2.5), which is not what the command uses: it starts from two short paths and widens each set by further paths and by parallel moves
at every step, up to 40 matches. On two simulated two-period panels (822 movers and 70 firms, 761 movers and 188 firms; development runs) its sets average 12 and 8 donors, with 10th and 90th percentiles of 8 and 16, and 4 and 13:
close to KSS's. On the older sample the first terms agree within 0.4 per cent and the gap sits
in the pair term; on the younger sample 93 per cent of it sits in the first term, that is in which movers
predict which. Both choices of predictions give an unbiased first term, so a difference on one set of wages
does not say which estimate is nearer the truth.

**Simulated wages on the younger network** (200 draws; errors in the movers' second-year wages with variances
fitted to the sample, no error for stayers, the year effect held at its estimate; the true standard deviation
of the exact estimator is 0.000493). The replay evaluates KSS's stored weights on each draw; `inference(split)`
is the code of ce5e2171 with its defaults, 200 projections and 8 pseudo-noise draws. Every draw ran; no
variance was replaced.

| Firm variance | `inference(split)` | Replay of KSS's weights |
|---|---:|---:|
| mean standard error | 0.000519 | 0.000525 |
| 5th, 50th, 95th percentile | 0.000445, 0.000511, 0.000619 | 0.000447, 0.000521, 0.000617 |
| mean standard error over the true standard deviation | 1.053 | 1.064 |
| mean variance estimate over the true variance | 1.12 | 1.15 |
| normal interval covers, per cent | 94.5 | 96.0 |
| reported interval covers, per cent (163 q = 1, 37 normal) | 96.0 | |

By draw the ratio of the two standard errors has a mean of 0.993 (standard error 0.006) and a 5th to 95th
percentile range of 0.87 to 1.11; their correlation is 0.69. The first term of `inference(split)` averages
1.03 times the replay's and its pair term 1.22 times. The two methods thus agree on average on this network,
and both are about 5 per cent above the true standard deviation. The ratio on the observed wages, 0.86, lies
at the 4th percentile of the simulated ratios (8 of 200 draws are as low); KSS's observed value lies at the
88th to 90th percentile of either method's simulated distribution and ours at the 30th to 39th. The simulated
wages follow the model exactly, which the observed ones need not, so the simulation does not rule out a
feature of the data that separates the two choices of predictions further.

For the worker variance, the covariance and the sum the same draws give standard errors of 2.2, 1.4 and 6.1
times the standard deviation of the estimates. The design has no error for stayers, so the bounds for stayers
and for two-match workers guard there against errors that are absent; the numbers do not measure the
conservatism on data.

### Campaign 6: the candidate with the option and the leave-out rule (SCC, December 20 and 21, 2026)

Campaign 6 runs commit 38b955f9: `inference(split)` as an option, the repeat-measurement method as the
default, and the leave-out variance of the leading score in the q = 1 interval of split-sample standard
errors. It judges coverage on 2,000 draws that no version had been run on, a call without `inference()`
against `inference(model)`, and 4 against 28 threads, with campaign 5's limits. It adds one check: on the
real samples (79 calls that campaign 5 also ran) the candidate must store the same point estimates,
standard errors, normal intervals and split-sample quantities as campaign 5's build, in every digit. That
identity was the registered condition under which campaign 5's results on numerical noise, time and memory
would carry to the candidate; the two parts were not rerun. The task manifest (sha256 `c0b189b0...76d5`)
was frozen before the first job, and a smoke stage met 21 of 21 checks before the main run. In the main run
all 5,683 calls ran, all 5,952 expected files are present, and the scheduler reports exit status 0 for all
269 tasks. **The verdict is "criterion not met": 25 of 26 criteria hold and one identity cell is missed.**
The harness, the protocol, the manifest, the receipt and the tables are kept outside the repository, in the
worktree's `.local/bench-20261221/`; the simulated rows stay in the private SCC folder.

| Criterion | Limit | Result |
|---|---|---|
| Coverage of the reported interval with known truth: four designs, L1 and L2 also under observation deletion, 2,000 new draws | every component at least 0.92, mean at least 0.94, every draw completed, mean variance estimate not more than two simulation standard errors below the variance of the estimates | met in all six cells (0.954 to 1.000; means 0.971 to 0.994) |
| A call without `inference()` against `inference(model)` | bit for bit, method `repeat_measurement`, no reason stored | met (68 stored numbers) |
| `inference(split)` with `nativethreads(4)` against `nativethreads(28)` | relative difference at most 1e-8 | met (largest 4.3e-10 over 107 stored numbers) |
| Identity with campaign 5's records: the six Table IV samples, the two-year sample and the 1996-2001 panel; 17 cells of sample and method, 79 calls | every entry of `e(kss)` and `e(split_panel)` and the estimate, standard error and normal bounds of `e(inference_intervals)` stored with the same 17 digits | met in 16 cells; **missed** in one (repeat-measurement standard errors on the older leave-one-out sample, one of ten seeds) |

**Coverage with known truth** (nominal 0.95). The designs are campaign 5's; the draws are new: 3101 to
3900 for L1 and L2, 601 to 800 for `panel6`, 701 to 900 for `panel6t`. The repeat-measurement rows are for
comparison and carry no criterion. Each cell lists worker variance, firm variance, covariance, sum.

| Design | Draws | Standard errors | Coverage of the reported interval | Mean SE over the SD of the estimates |
|---|---:|---|---|---|
| L1 | 800 | split | 0.985, 0.990, 0.998, 1.000 | 1.25, 1.39, 1.15, 2.25 |
| | | split, observation deletion | 0.985, 0.993, 0.998, 1.000 | 1.25, 1.39, 1.15, 2.25 |
| | | repeat-measurement | 0.973, 0.961, 0.983, 0.990 | 1.00, 1.01, 0.99, 1.37 |
| L2 | 800 | split | 0.954, 0.969, 0.963, 1.000 | 0.96, 1.00, 0.93, 1.79 |
| | | split, observation deletion | 0.955, 0.979, 0.963, 0.999 | 0.96, 1.02, 0.93, 1.79 |
| | | repeat-measurement | 0.959, 0.981, 0.970, 0.989 | 0.83, 0.88, 0.81, 1.31 |
| `panel6` | 200 | split | 0.995, 0.975, 1.000, 1.000 | 1.40, 1.13, 1.57, 1.30 |
| | | repeat-measurement | 0.975, 0.940, 0.945, 0.955 | 1.06, 0.95, 1.06, 0.95 |
| `panel6t` | 200 | split | 0.985, 0.995, 0.995, 0.995 | 1.37, 1.20, 1.56, 1.41 |
| | | repeat-measurement | 0.935, 0.945, 0.960, 0.965 | 1.03, 0.99, 1.04, 1.08 |

Every split-sample call returned all four standard errors. One repeat-measurement call on L1 returned none
for the firm variance and the covariance (`FEVC_REPEAT_MEASUREMENT_SE_PARTIAL`) and two on L2 none for the
firm variance; they count as not covering.

On L1 and L2 the worker variance and the covariance have the q = 1 interval in at least 99.5 per cent of
split's draws and the firm variance in 31 and 95 per cent; on the panel designs every split-sample interval
is normal. The variance of the leading score was the leave-out estimate in every q = 1 interval on L1 and in
all but 1, 16 and 5 of the 800, 757 and 800 q = 1 intervals on L2 (worker variance, firm variance,
covariance); in 1, 15 and 5 of these the bound replaced the matrix, and the leave-out estimate was positive
in every q = 1 interval. On L2 split's normal intervals alone would cover 0.905, 0.909 and 0.887; the reported
intervals cover 0.954, 0.969 and 0.963 at a median length of 1.00, 1.40 and 1.03 times 3.92 SDs. With the
earlier rule, on campaign 5's draws, they covered 0.974, 0.979 and 0.979 at 1.05, 1.56 and 1.11. The offline
recomputation of the leave-out rule on campaign 5's draws had given 0.969, 0.978 and 0.973, so on new draws
the worker variance's coverage is 0.015 lower than the recomputation.

On L2 the repeat-measurement method's mean variance estimate again lies below the variance of the
estimates, by 5.4 simulation standard errors for the worker variance and for the covariance (5.6 and 4.6 in
campaign 5); split's lies 0.6 above and 0.0. Both methods report q = 1 intervals there, and draw by draw
split's reported interval is as long as the repeat-measurement one (median ratio 0.99, 1.02 and 1.00 for
worker variance, firm variance and covariance). On L1 the median ratio is 1.04, 1.27 and 1.24, on the panel
designs 1.20 to 1.50, and for the sum 1.30 to 1.62 on all four (descriptive; computed from the stored records
by `.local/c6-analysis-20261221/extra.py`).

**The default and the thread count.** A call without `inference()` stores the method
`repeat_measurement`, no reason, and the numbers of `inference(model)` bit for bit. Between 4 and 28 threads
the largest relative differences under `inference(split)` are 5.1e-14 in the point estimates, 1.9e-11 in the
intervals and 4.3e-10 in the split-sample quantities; the counts of exact rows, exact solves and sampled
pairs are equal.

**The identity with campaign 5's records, and the cell that missed.** All 41 calls with split-sample
standard errors (nine cells) and 37 of the 38 calls with repeat-measurement standard errors store the judged
entries with the same digits as campaign 5's records. The one call that differs is `inference(model)` on the
older leave-one-out sample with seed 27000009: the standard error of the sum is 0.00026878288110666573
against 0.00026878288110647973 in campaign 5, a relative difference of 6.9e-13, and its two normal bounds
differ in the last two digits. The split-sample call with the same seed on the same sample is equal in all
its judged entries.

The difference comes from the processor, not from the build. Campaign 5 ran this sample on a node of the
Sandy Bridge generation, which has no AVX2 or FMA instructions, and campaign 6 on a Cascade Lake node. Over
the eight samples of the check the pattern is exact: where campaign 5's node had AVX2 (four samples), every
stored entry of the repeat-measurement calls equals campaign 5's, the unjudged ones included; where it was
Sandy Bridge or Ivy Bridge (the other four), unjudged q = 1 quantities of those calls differ, and in this one
call a difference reaches a judged entry. A diagnostic job outside the campaign (SCC job 9347238, December
21) ran campaign 6's build with the ten repeat-measurement calls of this sample on a Sandy Bridge node: all
222 entries compared per call (everything stored except times, peak memory, the command line and the
identities of manifest and build) equal campaign 5's records for all ten seeds, seed 27000009 included,
and 108 to 120 per call differ from campaign 6's own records. The criterion compared digits without fixing
the processor generation; equality in every digit across processor generations is not a property the
package claims (the estimator contract asks for equivalent statistical results). The fault is in the
criterion's design, and the candidate's standard errors are campaign 5's on the same processor.

Under the protocol the miss stands, and with it campaign 5's results on numerical noise, time and memory
do not carry to the candidate through campaign 6. The compatibility review below carries them by the
repository's general rule; whether that suffices or the two parts are rerun on the candidate is the owner's
decision.

**Compatibility review for campaign 5's noise, time and memory results** (December 21, 2026; the
repository's rule for reusing evidence on a later source).
- *Sources.* From b1d0ac8f (campaign 5's build, plugin sha256 `6a4633e7...`) to 38b955f9 (campaign 6's
  build, plugin sha256 `e279aacf...`); both built on SCC from an archive of the commit.
- *Changed production paths.* `rust/crates/vckss-core/src/generic_jla/split_panel_attachment.rs` (the
  variance of the leading score in the q = 1 matrix: a choice among three scalars that the pass has already
  computed), `rust/stata_backend/cshim/stata_entry.c` (the check of that scalar at the boundary), and the
  ado files that route `inference()` (`fevc.ado`, `fevc__component_model_route.ado`, display, `estat` and
  the help). No solver, projection, sampling or accumulation code changed.
- *Affected surface.* Which interval a split-sample call reports where q = 1 applies, and what a call
  without `inference()` runs. The standard errors, what is solved and what is stored during the pass are
  not affected.
- *Checked.* Campaign 6's identity cells: on 41 split-sample calls (six Table IV samples, the two-year
  sample under both deletion rules, the 1996-2001 panel) every entry of `e(kss)` and `e(split_panel)` and
  every estimate, standard error and normal bound equals campaign 5's record; so do 37 of 38
  repeat-measurement calls, and the 38th differs by 6.9e-13 for the reason diagnosed above.
- *Claims reused.* Campaign 5's numerical noise of the split-sample standard errors (0.3 to 2.2 per cent
  under match deletion; 3.3 per cent for the covariance under observation deletion, a missed limit), its
  time against the repeat-measurement method (1.10 to 1.17) and its peak memory (1.09 to 1.14 on the Veneto
  inputs, 1.38 to 1.54 on the synthetic graphs, two missed limits), as results for the split-sample pass of
  the candidate.
- *Limitations.* Time and memory were not measured on the candidate's binary, and noise over ten seeds was
  not recomputed with it. The q = 1 interval's own dependence on the seed was not a criterion of campaign 5
  and is not measured under the new rule. A default call now runs the repeat-measurement pass, whose time
  and memory are campaign 5's repeat-measurement arm.

**KSS's Table IV samples** (descriptive, no criterion; the calls of campaign 5: match deletion,
`inferencedraws(256)`, three seeds on the four large samples and ten on the two older-worker ones). Split
relative to the repeat-measurement method, for worker variance, firm variance, covariance and sum.

| Sample | Standard error | Length of the reported interval | In campaign 5 |
|---|---|---|---|
| All workers, leave-one-out | 1.51, 1.19, 1.53, 1.20 | the same | the same |
| All workers, leave-two-out | 1.33, 1.11, 1.35, 1.10 | the same | the same |
| Younger, leave-one-out | 1.74, 1.15, 1.56, 1.32 | the same | the same |
| Younger, leave-two-out | 1.33, 0.85, 1.17, 1.17 | 1.33, 1.02, 1.11, 1.17 | 1.33, 1.28, 2.35, 1.17 |
| Older, leave-one-out | 1.31, 1.30, 1.24, 1.19 | 1.14, 1.11, 1.26, 1.19 | 1.20, 1.11, 1.32, 1.19 |
| Older, leave-two-out | 0.65, 1.19, 0.65, 1.08 | 0.88, 1.01, 0.87, 1.08 | 0.88, 1.01, 0.87, 1.08 |

The standard errors are campaign 5's. On the younger leave-two-out sample the earlier rule had replaced the
whole q = 1 matrix by its bound in every seed; with the leave-out variance (0.039) the matrix is definite,
the firm variance's reported interval is [0.02106, 0.02348] in place of [0.02074, 0.02378], beside KSS's
published [0.0209, 0.0234], and the covariance's lead share is 0.09, below the 0.10 at which the q = 1
interval is reported, so its interval is normal and 1.11 in place of 2.35 times the repeat-measurement one. On the older leave-one-out sample the intervals of
the worker variance and the covariance are 5 per cent shorter than in campaign 5. On the younger
leave-one-out sample the leave-out estimate is negative (-0.0020) and the matrix is, as in campaign 5, the
bound; every reported interval there is normal (lead share 0.00), so this does not show in what is
reported. The older leave-two-out sample is unchanged: the leave-out estimate was already the larger one.

**What campaign 6 does not show.** The repeat-measurement intervals cover in every design too (lowest
0.935, for the worker variance on `panel6t`), so no confirmation design has split covering where the
repeat-measurement method does not. Every design has independent errors across matches and across a
stayer's years; the development simulation with serial correlation is recorded in `PLAN.md`. Numerical
noise, time and memory were not measured on the candidate. Observation deletion is confirmed on two-year
designs only.

### Campaign 5: the benchmarks on the code of this branch (SCC, December 19 and 20, 2026)

Campaign 5 repeats the benchmarks of campaign 4 (next section) on commit b1d0ac8f and adds observation
deletion, the routing of the default and the thread count. Limits, designs, draws, seeds, calls and expected
files were frozen in a task manifest (sha256 `df8060a6...05febc8`) before the main run. A smoke stage and a
development stage on draws that earlier campaigns had used ran first and were read, not judged. In the main
run all 5,821 calls completed and all 6,199 expected files are present. **The verdict is "criterion not
met": 23 of 26 criteria hold and three are missed** (one limit on numerical noise, two on memory). The
harness, the protocol, the manifest, the receipt and the tables are kept outside the repository, in the
worktree's `.local/bench-20261219/`; the simulated rows stay in the private SCC folder.

| Criterion | Limit | Result |
|---|---|---|
| Coverage of the reported interval with known truth: four designs, L1 and L2 also under observation deletion, 2,000 new draws | every component at least 0.92, mean at least 0.94, every draw completed, mean variance estimate not more than two simulation standard errors below the variance of the estimates | met in all six cells (0.965 to 1.000; means 0.983 to 0.996) |
| Numerical noise: 10 seeds on the two-year sample (match and observation deletion) and the 1996-2001 panel | at most 3 per cent of the standard error, every component | met under match deletion on both samples (0.3 to 2.2 per cent); **missed** under observation deletion on the two-year sample for the covariance (3.3 per cent; the other three 0.4 to 0.9) |
| Time against the repeat-measurement standard errors, thirteen inputs | at most 1.2 | met (1.10 to 1.17) |
| Memory against the repeat-measurement standard errors, thirteen inputs | at most 1.5 | **missed** on two of the five largest synthetic graphs (1.53, 1.54); 1.38 to 1.48 on the other eight; 1.09 to 1.14 on the Veneto inputs |
| `inference(auto)` against `inference(split)`; with frequency weights, `inference(auto)` against `inference(model)` | bit for bit, with the method and the reason stored | met (100 and 68 stored numbers) |
| `nativethreads(4)` against `nativethreads(28)` | relative difference at most 1e-8 | met (largest 4.3e-10 over 107 stored numbers) |

One deviation is recorded in the protocol: the manifest was frozen twice. The first build job ran all
twenty test targets, which passed, and then refused on a miscount of their result lines in the build
script; no `fevc` call had run. The script's check was corrected and the manifest frozen again with
identical criteria.

**Coverage with known truth** (nominal 0.95). L1 and L2 are KSS's Section 9.5 design on the two older-worker
networks (leave-one-out and leave-two-out), draws 2101 to 2900; `panel6` is the 1996-2001 network with
fitted effects and unequal normal errors, draws 401 to 600, and `panel6t` the same with errors drawn from the
panel's standardized residuals, draws 501 to 700. No version had been run on any of these draws. The repeat-measurement rows are for
comparison and carry no criterion. Each cell lists worker variance, firm variance, covariance, sum.

| Design | Draws | Standard errors | Coverage of the reported interval | Mean SE over the SD of the estimates |
|---|---:|---|---|---|
| L1 | 800 | split | 0.989, 0.998, 0.999, 1.000 | 1.26, 1.36, 1.15, 2.22 |
| | | split, observation deletion | 0.986, 0.996, 0.998, 1.000 | 1.26, 1.36, 1.15, 2.21 |
| | | repeat-measurement | 0.971, 0.960, 0.973, 0.995 | 1.01, 1.01, 0.99, 1.37 |
| L2 | 800 | split | 0.974, 0.979, 0.979, 0.999 | 0.91, 1.05, 0.91, 1.73 |
| | | split, observation deletion | 0.971, 0.985, 0.976, 0.999 | 0.91, 1.06, 0.90, 1.73 |
| | | repeat-measurement | 0.969, 0.983, 0.976, 0.990 | 0.79, 0.92, 0.79, 1.27 |
| `panel6` | 200 | split | 1.000, 0.965, 0.995, 0.995 | 1.33, 1.15, 1.43, 1.45 |
| | | repeat-measurement | 0.950, 0.940, 0.930, 0.945 | 1.00, 0.96, 0.97, 1.06 |
| `panel6t` | 200 | split | 0.995, 0.990, 1.000, 0.995 | 1.48, 1.27, 1.55, 1.56 |
| | | repeat-measurement | 0.955, 0.960, 0.940, 0.980 | 1.11, 1.05, 1.04, 1.19 |

On L1 and L2 both methods report the worker variance and the covariance with the q = 1 interval (share of
draws 1.00), so the interval there is longer than the standard error alone suggests (split's median length
on L2 is 1.05 and 1.11 times 3.92 SDs). On L2 the repeat-measurement method's mean variance estimate lies
5.6 (worker variance) and 4.6 (covariance) simulation standard errors below the variance of the estimates,
and four of its 800 draws have no standard error of the firm variance; split's lies 0.8 and 0.4 below, within
the limit. Split under observation deletion differs from split under match deletion by at most 0.006 in
coverage and 0.01 in these ratios.

**Numerical noise** (SD of the standard error over 10 seeds, relative to its mean, in per cent; in
parentheses the mean standard error relative to the repeat-measurement one).

| Sample | Standard errors | Worker variance | Firm variance | Covariance | Sum |
|---|---|---:|---:|---:|---:|
| Two-year sample | split | 0.9 (1.52) | 0.3 (1.20) | 2.2 (1.54) | 0.3 (1.20) |
| | split, observation deletion | 0.9 | 0.5 | **3.3** | 0.4 |
| | repeat-measurement | 0.2 | 0.3 | 0.7 | 0.1 |
| 1996-2001 panel | split | 0.5 (1.50) | 0.4 (1.38) | 1.7 (1.64) | 0.5 (1.21) |
| | repeat-measurement | 0.2 | 0.2 | 0.5 | 0.1 |

The command's own report of the numerical error of the covariance's standard error is 2.4 per cent under
both deletion rules. Ten seeds estimate an SD to about a quarter of its size, so the two rules are not told
apart by this run; the limit is missed under observation deletion all the same.

**Time and memory** (the command in Stata, 28 threads; median time and largest peak memory over three
repetitions, two for the graphs of 6.4 million rows; the last input is the two-year sample under
observation deletion).

| Input | Point estimate (s) | Repeat-measurement / point | Split / point | Split / repeat-measurement | Peak GiB, split and repeat-measurement | Memory ratio |
|---|---:|---:|---:|---:|---|---:|
| degree5_well_mixed, 1.6 million rows | 204 | 2.06 | 2.27 | 1.10 | 11.5, 8.3 | 1.38 |
| degree5_segmented, 1.6 million | 211 | 1.66 | 1.90 | 1.14 | 11.8, 8.5 | 1.39 |
| degree4_bottleneck, 1.6 million | 80 | 1.58 | 1.76 | 1.11 | 10.5, 7.3 | 1.44 |
| mixed_well_mixed, 1.6 million | 184 | 1.89 | 2.14 | 1.14 | 11.3, 7.9 | 1.44 |
| mixed_segmented, 1.6 million | 172 | 1.54 | 1.76 | 1.14 | 11.4, 7.7 | 1.48 |
| Two-year sample | 135 | 1.30 | 1.51 | 1.17 | 10.8, 9.9 | 1.09 |
| 1996-2001 panel | 339 | 1.27 | 1.47 | 1.16 | 20.5, 17.9 | 1.14 |
| degree5_well_mixed, 6.4 million | 829 | 2.12 | 2.41 | 1.14 | 40.2, 28.7 | 1.40 |
| degree5_segmented, 6.4 million | 918 | 1.75 | 2.01 | 1.15 | 40.8, 28.6 | 1.43 |
| degree4_bottleneck, 6.4 million | 596 | 1.67 | 1.88 | 1.12 | 38.7, 26.6 | 1.46 |
| mixed_well_mixed, 6.4 million | 741 | 1.97 | 2.25 | 1.14 | 41.2, 26.7 | **1.54** |
| mixed_segmented, 6.4 million | 753 | 1.69 | 1.97 | 1.17 | 40.7, 26.7 | **1.53** |
| Two-year sample, observation deletion | 80 | 1.37 | 1.54 | 1.12 | 10.5, 9.6 | 1.10 |

Campaign 4 missed the memory limit on three of these graphs (1.51, 1.57, 1.58). Not storing the pair list
lowered the ratios, but not below the limit on the two largest graphs of the mixed kind, in which every
record belongs to a mover.

**Routing and thread count.** `inference(auto)` stores the method `split_sample`, no reason, and the same
numbers as `inference(split)` bit for bit. With frequency weights it stores `repeat_measurement`, a reason
that names the weights, and the same numbers as `inference(model)` bit for bit. Between 4 and 28 threads the
largest relative differences are 5.1e-14 in the point estimates (the leverage values' dependence on the
batch width on the direct solver, which 0.6.1 has too), 2.8e-11 in the intervals and 4.3e-10 in the
split-sample quantities; the counts of exact rows, exact solves and sampled pairs are equal.

**KSS's Table IV samples** (descriptive, no criterion; match deletion, `inferencedraws(256)`, means over
three seeds on the four large samples and over ten on the two older-worker ones). Split relative to the
repeat-measurement method, for worker variance, firm variance, covariance and sum; the length is that of the
reported interval and equals the ratio of standard errors where both intervals are normal.

| Sample | Standard error | Length of the reported interval |
|---|---|---|
| All workers, leave-one-out | 1.51, 1.19, 1.53, 1.20 | the same |
| All workers, leave-two-out | 1.33, 1.11, 1.35, 1.10 | the same |
| Younger, leave-one-out | 1.74, 1.15, 1.56, 1.32 | the same |
| Younger, leave-two-out | 1.33, 0.85, 1.17, 1.17 | 1.33, 1.28, 2.35, 1.17 |
| Older, leave-one-out | 1.31, 1.30, 1.24, 1.19 | 1.20, 1.11, 1.32, 1.19 |
| Older, leave-two-out | 0.65, 1.19, 0.65, 1.08 | 0.88, 1.01, 0.87, 1.08 |

The longest interval relative to the repeat-measurement one is the covariance's on the younger
leave-two-out sample (2.35 times). Both methods report the q = 1 interval there, with a lead share of 0.16.
Split's q = 1 interval is 2.1 times as long as its own normal interval would be (the repeat-measurement
one 1.05 times), and nearly all of that comes from the variance of the remainder in the q = 1 reference,
4.8e-7 against 7.0e-8 for the repeat-measurement method and four times the variance behind split's own
standard error. Why the remainder's variance is that large on this sample is not diagnosed. The variance of
the leading score matters little here (0.073, split's own estimate, against a leave-out estimate of 0.039
and the repeat-measurement method's 0.050), so the rule of December 19 for that variance does not change
this interval. On the older leave-two-out sample the leave-out variance of the
leading score is the larger one and is used, and split's intervals for the worker variance and the
covariance are shorter than the repeat-measurement ones. On the older leave-one-out sample split's standard
errors of the firm variance and the covariance still change with the seed by 4.3 and 5.6 per cent
(repeat-measurement: 2.0 and 1.6); on the older leave-two-out sample by 2.7 and 2.0 (5.1 and 1.1).

**What campaign 5 does not show.** As in campaign 4, the repeat-measurement intervals cover in every design
too (lowest 0.930, for the covariance on `panel6`), so no confirmation design has split covering where the
repeat-measurement method does not. Split is conservative: its standard errors are 1.15 to 1.55 true SDs
for the two variances and the covariance on L1 and the six-year designs, and 1.45 to 2.22 for the sum on
all four; on L2 its standard errors of the worker variance and the covariance are 0.91 true SDs and the
coverage comes from the q = 1 interval. Every design has independent errors across matches and across a
stayer's years. Observation deletion is confirmed on two-year designs only, where the command carries it.
Time and memory were measured at 28 threads only.

### The paper's benchmarks (SCC, 28 threads for times, 16 for draws)

Results of campaign 4 (December 18, 2026) for the version of commit 9d46a065. Its limits and criteria
were written before this version ran on any of its draws or samples. The protocol, the job scripts and the
aggregates by draw are kept outside the repository, in the worktree's `.local/bench-20261216/`; the simulated
rows stay in the private SCC folder.

| Criterion | Limit | Result |
|---|---|---|
| Coverage of the reported interval: four designs with known truth, 2,000 draws | every component at least 0.92, mean at least 0.94, every draw completed, mean variance estimate not more than two simulation standard errors below the variance of the estimates | met on all four designs (0.943 to 1.000) |
| Numerical noise: 10 seeds through the command on the two-year sample and the 1996-2001 panel | at most 3 per cent of the standard error, every component | met (0.3 to 2.2 per cent) |
| Time against the default, twelve inputs | at most 1.2 | met (1.09 to 1.14); split's pass costs 0.13 to 0.25 of the point estimate's time more than the default's |
| Memory against the default, twelve inputs | at most 1.5 | missed on three synthetic graphs (1.51, 1.57, 1.58); 1.12 and 1.15 on the two Veneto inputs |

Three campaigns came before. The first was stopped because the firm variance's standard error lay well
above KSS's own on KSS's design, which led to the pair term in wage changes. The second passed coverage
and missed the time limit on two and the memory limit on all five of the largest graphs. The third
(commit bbf98436, with the faster search for predictions) passed coverage and the time limit on all inputs
but the two-year sample (1.22), and its standard errors on real wages turned out to change with the seed
(by up to 14.5 per cent on the two-year sample and by more than the covariance's own standard error on the
1996-2001 panel; see "Numerical noise" above). The simulated normal errors of its coverage runs did not show
that. Its results on real samples are withdrawn; campaign 4 runs on draws that no version had been
run on, adds a design with the panel's own residuals as errors, and adds the criterion on the noise.

**Coverage with known truth** (nominal 0.95; draws 1001 to 1800 of KSS's design on the two older-worker
Veneto networks (425,200 and 301,926 records), draws 201 to 400 of the design on the 1996-2001 network, draws
1 to 200 of the same design with both error components drawn at random from the pool of the panel's own
standardized residuals, whose kurtosis is 12.6). In the two panel designs the errors are independent across matches, correlated (0.5) within a
mover's match and independent across a stayer's years, with a variance of its own for every match; network, effects
and error variances are the same in every draw, and the two designs differ only in the shape of the errors.
Length is the median length of the reported interval over 3.92 true SDs.

| Design | Component | Split: SE over true SD | Coverage | Length | Default: SE over true SD | Coverage | Length |
|---|---|---:|---:|---:|---:|---:|---:|
| Older workers, leave-one-out (800 draws) | Worker variance | 1.29 | 0.994 | 1.34 | 1.02 | 0.975 | 1.11 |
|  | Firm variance | 1.37 | 0.995 | 1.38 | 1.00 | 0.970 | 1.08 |
|  | Covariance | 1.19 | 0.998 | 1.59 | 1.01 | 0.979 | 1.14 |
|  | Sum | 2.23 | 1.000 | 2.21 | 1.37 | 0.996 | 1.37 |
| Older workers, leave-two-out (800 draws) | Worker variance | 0.98 | 0.943 | 1.03 | 0.85 | 0.968 | 1.04 |
|  | Firm variance | 1.10 | 0.979 | 1.46 | 0.95 | 0.984 | 1.44 |
|  | Covariance | 0.97 | 0.958 | 1.06 | 0.84 | 0.974 | 1.08 |
|  | Sum | 1.78 | 1.000 | 1.77 | 1.31 | 0.989 | 1.29 |
| 1996-2001 panel, normal errors (200 draws) | Worker variance | 1.30 | 0.995 | 1.30 | 0.98 | 0.935 | 0.98 |
|  | Firm variance | 1.16 | 0.980 | 1.15 | 0.97 | 0.945 | 0.96 |
|  | Covariance | 1.53 | 1.000 | 1.52 | 1.03 | 0.950 | 1.03 |
|  | Sum | 1.44 | 1.000 | 1.44 | 1.06 | 0.975 | 1.06 |
| 1996-2001 panel, its own residuals (200 draws) | Worker variance | 1.38 | 0.990 | 1.38 | 1.04 | 0.960 | 1.04 |
|  | Firm variance | 1.36 | 0.985 | 1.35 | 1.12 | 0.975 | 1.12 |
|  | Covariance | 1.52 | 1.000 | 1.51 | 1.01 | 0.965 | 1.01 |
|  | Sum | 1.54 | 1.000 | 1.54 | 1.18 | 0.980 | 1.18 |

All 2,000 draws gave split-sample standard errors of all four components. The mean coverage is 0.997, 0.970,
0.994 and 0.994 by design.

- **Older-worker networks.** The worker variance and the covariance are reported with the q = 1 interval in
  every draw by both methods (but one draw of the covariance by split), the firm variance in 34 and 89 per cent
  of the draws by split (54 and 100 by the default). On the leave-two-out network both methods cover through
  this rule: split's normal intervals alone would cover 0.919, 0.930 and 0.894, the default's 0.892, 0.908 and
  0.866, and split's reported intervals are as long as the default's there (0.98 to 1.01 times; 1.37 for the
  sum). By the same criteria the default passes on three designs and fails two on the leave-two-out network:
  its mean variance estimate is 0.73 and 0.74 of the true variance for the worker variance and the covariance,
  and one draw has no standard error of the firm variance. Split replaced a variance estimate that was not
  positive in 7.1 per cent of the draws there (firm variance) and in at most 1 per cent elsewhere on the two
  networks.
- **The sum** has the most conservative standard error on these two networks because KSS's design simulates
  no error for stayers, so that the sum's variance comes from movers alone. On the panel designs, with
  errors for stayers, it is 1.44 and 1.54 true SDs.
- **Errors with long tails.** With the resampled residuals split's standard errors are 1.36 to 1.54 true
  SDs, against 1.16 to 1.53 with normal errors; neither method's coverage changed. The design changes only the
  shape of independent errors and does not test extreme errors concentrated in a few matches. No variance
  estimate was replaced on the panel designs, and the normal interval was the reported one in 97.5 to 100 per
  cent of the draws.
- **The excess** is the price of the bound without a variance model: split's intervals are 1.15 to 1.54 times
  the ideal length on the 1996-2001 panel, the default's 0.96 to 1.18. Against the default's, split's are 1.20
  to 1.49 times as long there and 1.21 to 1.62 times on the leave-one-out network. In this campaign the
  default's intervals covered as well, so no design here shows the extra length buying coverage.
- **Not tested.** Both methods, with `stayers(both)`, treat a stayer's yearly errors as independent, and every
  design imposes that and independence across matches. All four networks are Veneto networks.

**Against KSS's split-sample standard error** (firm variance, the only component in the recorded KSS
results; the same simulated draws, 1 to 200 on the leave-two-out and 1 to 100 on the leave-one-out network).
These draws are development evidence: in campaign 1 the mismatch with KSS on them led to the pair term in wage
changes. They are not part of the criteria; with them split also passes (coverage 0.940 to 1.000). KSS's
recorded results exist for no other draws and no other component.

| Network | Method | SE over true SD | Median SE | Normal interval covers | q = 1 interval covers |
|---|---|---:|---:|---:|---:|
| Leave-two-out | KSS | 1.17 | 0.00151 | 0.955 | 0.975 |
| | fevc split | 1.19 | 0.00154 | 0.955 | 0.995 |
| | fevc default | 1.00 | 0.00134 | 0.950 | 1.000 |
| Leave-one-out | KSS | 1.52 | 0.00226 | 1.000 | 1.000 |
| | fevc split | 1.58 | 0.00233 | 1.000 | 1.000 |
| | fevc default | 1.14 | 0.00168 | 0.980 | 0.990 |

The excess on the leave-one-out network is a property of the method: matches without a second
prediction enter through a bound, in KSS's code as here.

**Numerical noise** (SD of the standard error over 10 seeds of the projections, the pseudo-noise and the
sample of pairs, in per cent of its mean; through the command, default settings).

| Sample | Method | Worker variance | Firm variance | Covariance | Sum |
|---|---|---:|---:|---:|---:|
| Two-year pooled sample (1,320,010 records) | Split | 0.9 | 0.3 | 2.2 | 0.3 |
| | Default | 0.2 | 0.3 | 0.7 | 0.1 |
| 1996-2001 panel (5,163,428 records) | Split | 0.5 | 0.4 | 1.7 | 0.5 |
| | Default | 0.2 | 0.2 | 0.5 | 0.1 |

The numerical error that the command reports agrees with these (0.3 to 2.4 per cent, by its median over
the seeds). The two older-worker samples are small and weakly connected, and there the noise is larger: over
the three seeds of the Table IV runs split's standard error varies by 3.8 and 7.8 per cent for the firm
variance and by 6.9 and 5.0 per cent for the covariance (the default's by 1.5 and 4.4 and by 1.3 and 1.3; the
point estimates of these two components themselves differ by up to 4.4 per cent between the seeds, at 200
projections),
and in the simulation on these networks the reported numerical error exceeds 5 per cent of the standard
error, so that the command prints its note, for the firm variance in 22 and 56 per cent of the draws and for
the covariance in 44 and 23 per cent. The solver certified no exact row of the kernel in 16 per cent of the
draws on the leave-one-out and in 74 per cent on the leave-two-out network. On the 1996-2001 designs it
certified rows in every draw, and the reported error never exceeded 2.5 per cent (medians 0.3 to 1.1). The
plan's target, a median numerical error of at most 3 per cent, is therefore met on the two-year sample, the
1996-2001 panel and the panel designs, narrowly missed for the covariance of the younger leave-one-out Table IV
sample (3.1 per cent), and missed on the two older-worker networks (medians of 6.5 per cent for the firm
variance on the leave-two-out network, over the draws with a positive variance estimate, or 5.9 counting the
replaced ones, and 4.6 for the covariance on the leave-one-out network).

**Time and memory** (the command in Stata, 28 threads, 200 projections, 8 draws; medians of three
repetitions, of two for the 6.4 million-row graphs; memory is the largest resident set of the Stata process).

| Input | Point estimate (s) | Default / point | Split / point | Split / default | Memory, split (GB) | Memory, split / default |
|---|---:|---:|---:|---:|---:|---:|
| degree4_bottleneck, 1.6 million rows | 51 | 1.62 | 1.79 | 1.10 | 10.7 | 1.46 |
| degree5_segmented, 1.6 million | 131 | 1.74 | 1.95 | 1.12 | 12.0 | 1.41 |
| degree5_well_mixed, 1.6 million | 122 | 2.15 | 2.34 | 1.09 | 11.6 | 1.34 |
| mixed_segmented, 1.6 million | 92 | 1.65 | 1.85 | 1.12 | 11.7 | 1.51 |
| mixed_well_mixed, 1.6 million | 102 | 1.97 | 2.19 | 1.11 | 11.7 | 1.45 |
| 1996-2001 panel | 220 | 1.24 | 1.36 | 1.10 | 20.8 | 1.15 |
| Two-year pooled sample | 74 | 1.35 | 1.50 | 1.11 | 11.1 | 1.12 |
| degree4_bottleneck, 6.4 million | 1219 | 1.67 | 1.87 | 1.12 | 39.3 | 1.48 |
| degree5_segmented, 6.4 million | 1717 | 1.79 | 1.96 | 1.10 | 41.5 | 1.45 |
| degree5_well_mixed, 6.4 million | 831 | 2.09 | 2.32 | 1.11 | 41.0 | 1.43 |
| mixed_segmented, 6.4 million | 571 | 1.66 | 1.88 | 1.14 | 41.6 | 1.57 |
| mixed_well_mixed, 6.4 million | 603 | 1.90 | 2.15 | 1.13 | 42.1 | 1.58 |

Split takes 9 to 14 per cent longer than the default on every input. The memory limit is missed on three of
the synthetic graphs, where every record belongs to a mover; on the two Veneto inputs, with their stayers,
split needs 12 and 15 per cent more than the default. The three arms of an input ran one after the other on
one node that the job had to itself. With three repetitions their order is balanced; in the two repetitions
of the 6.4 million-row graphs split always ran directly after the default and never first. On
mixed_segmented at 1.6 million rows the default's peak memory varied between repetitions (7.4 to 7.8 GB), so
that this miss depends on the reading (1.51 by the registered one, the largest of each method).

**KSS's Table IV samples** (match deletion, 200 projections, `inferencedraws(256)`; means over three seeds).
"(q = 1)" marks a component whose reported interval is the q = 1 interval; the last column compares the
lengths of the reported intervals.

| Sample | Component | Estimate | Default: SE | Split: SE | Split / default | Reported interval, split / default |
|---|---|---:|---:|---:|---:|---:|
| Pooled, leave-one-out | Worker variance | 0.1120 | 0.00051 | 0.00076 | 1.51 | 1.51 |
|  | Firm variance | 0.0240 | 0.00049 | 0.00058 | 1.19 | 1.19 |
|  | Covariance | 0.0146 | 0.00024 | 0.00037 | 1.53 | 1.53 |
|  | Sum | 0.1652 | 0.00014 | 0.00017 | 1.20 | 1.20 |
| Pooled, leave-two-out | Worker variance | 0.1180 | 0.00052 | 0.00070 | 1.33 | 1.33 |
|  | Firm variance | 0.0238 | 0.00052 | 0.00058 | 1.11 | 1.11 |
|  | Covariance | 0.0148 | 0.00023 | 0.00031 | 1.35 | 1.35 |
|  | Sum | 0.1714 | 0.00015 | 0.00017 | 1.10 | 1.10 |
| Younger, leave-one-out | Worker variance | 0.0599 | 0.00046 | 0.00081 | 1.74 | 1.74 |
|  | Firm variance | 0.0220 | 0.00052 | 0.00060 | 1.15 | 1.15 |
|  | Covariance | 0.0074 | 0.00031 | 0.00049 | 1.56 | 1.56 |
|  | Sum | 0.0966 | 0.00019 | 0.00024 | 1.32 | 1.32 |
| Younger, leave-two-out | Worker variance | 0.0634 | 0.00046 | 0.00061 | 1.33 | 1.33 |
|  | Firm variance | 0.0222 | 0.00059 (q = 1) | 0.00050 (q = 1) | 0.85 | 1.27 |
|  | Covariance | 0.0075 | 0.00029 (q = 1) | 0.00034 (q = 1) | 1.17 | 2.35 |
|  | Sum | 0.1006 | 0.00020 | 0.00024 | 1.17 | 1.17 |
| Older, leave-one-out | Worker variance | 0.1913 | 0.00631 (q = 1) | 0.00823 (q = 1) | 1.30 | 1.23 |
|  | Firm variance | 0.0207 | 0.00196 (q = 1) | 0.00271 | 1.38 | 1.19 |
|  | Covariance | 0.0169 | 0.00297 (q = 1) | 0.00357 (q = 1) | 1.20 | 1.35 |
|  | Sum | 0.2458 | 0.00027 | 0.00032 | 1.19 | 1.19 |
| Older, leave-two-out | Worker variance | 0.2221 | 0.00999 (q = 1) | 0.00652 (q = 1) | 0.65 | 0.60 |
|  | Firm variance | 0.0179 | 0.00097 (q = 1) | 0.00116 | 1.20 | 0.69 |
|  | Covariance | 0.0115 | 0.00500 (q = 1) | 0.00329 (q = 1) | 0.66 | 0.57 |
|  | Sum | 0.2631 | 0.00033 | 0.00035 | 1.08 | 1.08 |

KSS's published standard errors of the firm variance are 0.0006 for the four pooled and younger samples,
0.0025 for the older leave-one-out and 0.0013 for the older leave-two-out sample; split gives 0.00058, 0.00058,
0.00060, 0.00050, 0.00271 and 0.00116: within the published rounding on three samples, 17 per cent below, 8 per
cent above and 11 per cent below on the others. The pooled sample's mismatch with KSS in campaign 1 was one
reason for the change of the estimator, so this comparison is development evidence. No variance estimate was
replaced. On the pooled and younger
samples split's intervals are 1.10 to 1.74 times as long as the default's, 2.35 times for the covariance of the
younger leave-two-out sample. On the older leave-two-out sample they are shorter (0.57 to 0.69 for the three
components), with standard errors of the worker variance and the covariance at 0.65 and 0.66 of the default's. In the
simulation on this network split's standard errors were about 1.15 times the default's and both methods'
intervals rested on the q = 1 rule, so the simulation does not show how split behaves on this sample; the
difference is unexplained.

## The two-period prototype: what is implemented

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

**Scope.** This first table compares exact-leverage routes. `fevc`'s
production point estimate uses random projections, so the operational
comparison is the projection route below.

## Pair rules

`PairRule::Published` is the supplement's ordering. `PairRule::Mixed` applies
Kline's ordering to pairs of **fully split** movers: `s̃_i σ̂_{l,−i}` whenever
`l` is on neither path of `i`, else `σ̂_{i,−l} s̃_l` when `i` is on neither
path of `l`, else the two avoiding single predictions if their supports are
disjoint, else the published conservative branch. Pairs involving a one-path
mover keep the supplement's rule, as does that mover's first-term
contribution. The four product formulas are those of supplement cases 1–4;
only the case map changes. The separable default becomes `s̃_i a_l` on fully
split pairs and `a_i a_l` otherwise, evaluated as two (outer, inner) bilinear
forms of `C̃`; explicit entries of `C` are needed only for own-path inclusion
pairs of fully split movers (plus shared-support pairs that involve a one-path
mover).

Checks: exact enumeration under skewed two-point noise shows every case 1–3
product of the mixed rule is unbiased pair by pair, and `E[V̂]` equals the
published rule's expectation, for firm-variance and rank-two restriction
kernels and on graphs with repeated dyads; the sparse decomposition equals the
dense sum; the native plan, dense and signed-stratum routes match the
reference term by term on 13 fixtures (firm variance, equality restriction,
user restrictions). Realized estimates of the two rules differ for individual
outcomes (by 2.4% of `V̂` on the 19k-mover design).

## Projection route

Leverages use FEVC's paired treatment (`docs/JLA_FINITE_PROJECTION.md`):
`U = (Pq)_i²`, `V = (Mq)_i²` from the same probes, `M̄ = M̂/(P̂ + M̂)` and the
second-order finite-projection multiplier on the leave-out ratio. `M̄` cannot be
negative, which removes the failure of the first sketched run at 57k movers.
The entries of `C` on the supports and exceptional pairs come from two banks:
either two independent banks, or the two halves of the leverage bank (no extra
solves; views, no copies). Every product of two entries (H terms, `C_il²`, the
H part of `C̃`, `C_ii²`) takes one factor from each bank. Because projected
ratios leave a nonzero kernel diagonal, the trace estimate subtracts a
cross-bank estimate of `Σ C_ii² × (outer·inner)`. With exact `P` and `B` and a
projected `D̂`, a same-dyad entry equals `±(D̂ + C_ii)`, so reusing `±D̂` errs by
the realized diagonal error `|B_ii − (1−P_ii)D̂|` (tested); the projection route
therefore uses each bank's own estimate, which equals `±(D̂ + Ĉ_ii)` exactly.

## Path search

`split_paths` (reference): two residual BFS augmentations per mover.
`split_paths_dyads`: exact repeated-dyad shortcuts — cyclic peers +1/+2 for
three or more workers on a firm pair (no mutual inclusions and load 2 for five
or more), the peer plus one cached bypass avoiding both workers for two-worker
dyads unless the dyad is a bridge of the simple dyad graph (then one-path),
search for singletons. `split_paths_fast` (projection route): random 128-bit
cycle-space labels classify one-path movers (two edges form a 2-edge cut iff
their labels agree), so the exhaustive failing second search is skipped, and
both augmentations are bidirectional. All three agree with exhaustive cuts on
random multigraphs, `K₃,₃`, 3 vs 5 parallel workers, antiparallel signs,
two-worker bridges and the greedy trap; the classified search reproduced the
full search's paths exactly on the 19k, 57k and 144k designs.

| Movers | Repeated-dyad classes (≥3 / two with bypass / two on bridge / single) | Full search | Classified | Fast (classified + bidirectional) |
|---:|---|---:|---:|---:|
| 19,235 | 1,274 / 1,576 / 28 / 16,357 | 0.045 s | 0.024 s | 0.011–0.014 s |
| 57,337 | 3,171 / 3,748 / 42 / 50,376 | 0.26 s | 0.17 s | 0.074–0.083 s |
| 143,526 | — | 1.67 s | 1.05 s | 0.12–0.13 s |

The dyad shortcuts reproduce the independent class counts but did not save
time on these designs: the residual search already found the length-one peers
immediately. The measured cost was the exhaustive failed second search of the
one-path movers and large BFS balls at hub firms. On the 19k design, path
telemetry was unchanged by the dyad rule (mean length 2.57, maximum 10,
Σℓ₁ℓ₂ = 121,785, maximum slot load 24/25); mutual inclusions fell from 33,394
to 32,860 ordered pairs and the realized conservative add-back stayed at
−2.6e-6 of `V̂`.

## Whole-command pilot against FEVC's production point estimate

Same input panels in Stata, 16 threads, interleaved, medians of 4 (19k, 57k)
or 2 (144k) repetitions. *Public levels*: `fevc y yr2, worker() firm()
inference(none)` with its defaults (levels estimand on all person-years,
match deletion, JLA). *Matched differenced point*: `fevc_split, pointonly
projections(200)` (same retained rows, same 200-probe leverages, same
tolerance as the split run). *Split*: `fevc_split, projections(200)
rule(mixed)` with shared-half entry banks and 8 or 16 signed-stratum draws.

| Movers | Person-years | Public levels | Matched differenced point | Split, 8 draws | Split, 16 draws | Split/matched (8, 16) | Split/public (8) |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 19,235 | 193,318 | 4.52 s | 0.52 s | 0.65 s | 0.68 s | **1.23×, 1.29×** | 0.14× |
| 57,337 | 610,092 | 14.23 s | 1.63 s | 2.09 s | 2.15 s | **1.28×, 1.31×** | 0.15× |
| 143,526 | 1.52 M | 36.38 s | 4.29 s | 5.50 s | 5.61 s | **1.28×, 1.31×** | 0.15× |

The public command estimates a different (levels) target on all person-years,
so the last column is an operational comparison only. Before the mixed rule
and the projection route, the exact split command took 2.68× and 10.07× the
public point-only time (12.58 s vs 4.69 s; 141.52 s vs 14.06 s).

Native peak RSS (separate processes, 144k movers): point-only 354–376 MB,
split 504 MB after the zero-copy bank views (603 MB before); 57k: 142 MB and
239 MB. Generator baseline 27 MB.

Accuracy against the exact-leverage route on the **same** paths and rule
(driver-matched reference):

| Movers | Reference SE (exact leverages) | Split SE error, 8 draws | Split SE error, 16 draws | Point error / SE |
|---:|---:|---|---|---|
| 19,235 | 0.014809 | +2.0%, −3.8%, −1.4%, +0.5% | +2.1%, −1.8%, +0.2%, −0.5% | +0.015, −0.010, −0.003, −0.025 |
| 57,337 | 0.0075998 | −0.3%, −0.9%, −0.5%, +0.3% | −0.1%, −0.7%, −0.1%, +0.3% | −0.015, −0.009, −0.013, +0.034 |
| 143,526 | 0.0047269 | +0.1%, −0.3% | +0.2%, −0.2% | +0.023, +0.017 |

The point error is the projection error of the 200-probe point estimate itself
(identical in the matched point-only run); the SE error combines projection and
trace error. The exact references took 12 s, 135 s and 880 s.

Precision over six projection seeds at 57k movers (native, same design): SE
relative error mean +0.03%, SD 0.60% with 8 draws; mean +0.12%, SD 0.36% with
16; point error RMS 0.013 SE.

## Development Monte Carlo

Fixed synthetic designs, outcomes redrawn with known noise variances
(homoskedastic; heteroskedastic rising with leverage and higher for one-split
movers; heteroskedastic centered-exponential). `E[V̂]/V` is exact (computed by
`SplitPlan::expectation`); coverage and rejection rates come from replications.

**Firm variance: 95% interval coverage** (published / mixed rule; `E[V̂]/V` exact, the rest from 1,000 outcomes)

| Movers / firms | Noise | One-split rows | E[V̂]/V | SD(V̂)/V | V̂ ≤ 0 | Coverage | With 16 strata draws |
|---|---|---:|---:|---|---|---|---|
| 3,000 / 1,000 (sparse) | homosk. | 363 | 1.507 | 1.33 / 1.28 | 0.022 / 0.019 | 0.918 / 0.930 | 0.915 / 0.928 |
| 3,000 / 1,000 (sparse) | hetero. | 363 | 1.946 | 0.79 / 0.78 | 0.000 / 0.000 | 0.993 / 0.993 | 0.992 / 0.990 |
| 3,000 / 1,000 (sparse) | hetero., skewed | 363 | 1.946 | 1.39 / 1.38 | 0.002 / 0.001 | 0.992 / 0.994 | 0.991 / 0.990 |
| 4,000 / 500 | homosk. | 22 | 1.080 | 1.12 / 1.10 | 0.037 / 0.033 | 0.885 / 0.876 | 0.869 / 0.867 |
| 4,000 / 500 | hetero. | 22 | 1.234 | 0.72 / 0.70 | 0.000 / 0.001 | 0.940 / 0.943 | 0.943 / 0.949 |
| 4,000 / 500 | hetero., skewed | 22 | 1.234 | 1.25 / 1.24 | 0.002 / 0.000 | 0.951 / 0.957 | 0.956 / 0.959 |
| 8,000 / 500 (dense) | homosk. | 0 | 1.004 | 0.67 / 0.66 | 0.000 / 0.000 | 0.930 / 0.931 | 0.927 / 0.931 |
| 8,000 / 500 (dense) | hetero. | 0 | 1.002 | 0.44 / 0.43 | 0.000 / 0.000 | 0.935 / 0.942 | 0.939 / 0.943 |
| 8,000 / 500 (dense) | hetero., skewed | 0 | 1.002 | 0.52 / 0.51 | 0.000 / 0.000 | 0.941 / 0.941 | 0.941 / 0.942 |

**Equal schedules under the null: 5% one-sided rejection** (published / mixed rule; `E[V̂]/V` exact, the rest from 1,000 outcomes)

| Movers / firms | Noise | One-split rows | E[V̂]/V | SD(V̂)/V | V̂ ≤ 0 | Rejection | With 16 strata draws |
|---|---|---:|---:|---|---|---|---|
| 3,000 / 1,000 (sparse) | homosk. | 360 | 2.140 | 0.43 / 0.43 | 0.000 / 0.000 | 0.009 / 0.011 | 0.008 / 0.011 |
| 3,000 / 1,000 (sparse) | hetero. | 360 | 2.193 | 0.48 / 0.48 | 0.000 / 0.000 | 0.010 / 0.010 | 0.010 / 0.010 |
| 3,000 / 1,000 (sparse) | hetero., skewed | 360 | 2.193 | 1.23 / 1.23 | 0.000 / 0.000 | 0.005 / 0.004 | 0.005 / 0.005 |
| 4,000 / 500 | homosk. | 20 | 1.374 | 0.38 / 0.37 | 0.000 / 0.000 | 0.016 / 0.016 | 0.018 / 0.016 |
| 4,000 / 500 | hetero. | 20 | 1.848 | 0.97 / 0.97 | 0.000 / 0.000 | 0.008 / 0.008 | 0.009 / 0.008 |
| 4,000 / 500 | hetero., skewed | 20 | 1.848 | 2.44 / 2.44 | 0.000 / 0.000 | 0.015 / 0.015 | 0.015 / 0.014 |
| 8,000 / 500 (dense) | homosk. | 6 | 1.132 | 0.28 / 0.28 | 0.000 / 0.000 | 0.034 / 0.034 | 0.034 / 0.034 |
| 8,000 / 500 (dense) | hetero. | 6 | 1.509 | 1.05 / 1.05 | 0.000 / 0.000 | 0.024 / 0.028 | 0.024 / 0.027 |
| 8,000 / 500 (dense) | hetero., skewed | 6 | 1.509 | 2.04 / 2.04 | 0.004 / 0.004 | 0.026 / 0.026 | 0.025 / 0.025 |

Coverage and rejection have Monte Carlo SE of about 0.7 percentage points.
SD(θ̂) matched the true SD within 6% in every cell. Findings: the two rules
have identical expectations and near-identical coverage, with the mixed rule's
`V̂` up to 4% less dispersed. On the dense design the firm-variance SE is unbiased
and covers 93–94%; the restriction test under the null rejects 2.4–3.4% at a
nominal 5%. Where `V̂` is noisy relative to `V` (medium design, homoskedastic
cell: SD 1.1×V, 3–4% nonpositive) coverage falls to 88% despite an
expectation 8% above the truth. These are development designs of 3–8
thousand movers, not the plan's registered campaign.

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

## Known-DGP evaluation on the older Veneto networks (development)

Private-data development run on SCC (aggregates only; the campaign record and
job receipts are kept with the private campaign, not in this repository). The
two older-worker networks (leave-two-out: 21,066 movers, all with two disjoint
paths; leave-one-out: 35,465 movers, 7,751 with one) are fixed; outcomes are
the known KSS §9.5 DGP with t5 noise; the oracle variance uses the DGP's mean
changes and noise variances with exact leverages.

**Across draws (leave-two-out, the 105 draws of the prior KSS campaign; mixed rule).**
`V̂/V` has mean 1.11 and SD 1.39, with 7.6% of draws nonpositive and 86.7%
coverage. On the same draws KSS's split estimator (disjoint-subgraph
predictions) has mean 1.26, SD 1.17, no nonpositive draws and 97.1% coverage,
and FEVC's model-based SE has mean 0.92, SD 0.68 and 96.2% coverage. These are
the projection route's figures (fast paths, 200 projections, 16 strata draws).
The exact-leverage route (full search paths, 256 strata draws) does worse on the
same draws: mean 0.91, 13.3% nonpositive, 84.8% coverage. On the
leave-one-out network `V̂/V` is about 1.9 (one-path conservatism) and coverage is
100%.

**Path construction (exact `D`, exact entries, exact bulk; 100 paired native draws).**

| Paths | Mean support | `V̂/V` mean | SD | 5th pct. | Median | ≤ 0 | Coverage |
|---|---:|---:|---:|---:|---:|---:|---:|
| full search | 2.2 | 1.15 | 1.62 | 0.08 | 0.87 | 0.04 | 0.87 |
| fast search | 2.2 | 1.29 | 1.47 | −0.06 | 0.83 | 0.06 | 0.86 |
| up to 4 paths, averaged | 4.0 | 1.39 | 2.48 | 0.14 | 0.76 | 0.00 | 0.89 |
| up to 8 paths, averaged | 6.4 | 1.37 | 2.69 | 0.23 | 0.86 | 0.03 | 0.92 |

Draw-level correlation of `V̂` between the fast search and the alternatives is
0.49–0.63: two valid path sets give materially different estimates for the
same outcome. On the observed outcome the exact fast-path and full-path
estimates differ by a factor of 8 in `V̂`. Averaging over more disjoint paths
improves the lower tail but does not reach the KSS replication code's
behaviour; their predictors are least-squares fits on disjoint subgraphs.

**Fixed-outcome numerical accuracy (observed outcome, fixed paths, one ingredient varied).**
On the leave-one-out network every projected ingredient at the shipped setting
(200 projections, 16 strata draws) stays within about ±12% of the exact `V̂`.
On the leave-two-out network the observed-outcome `V̂` is about 6% of its first
term, so ingredient error that is small relative to the components is large
relative to `V̂`:
- 16 strata draws give `V̂` between −2.6 and 1.0 times the exact value across
  seeds;
- 200-probe leave-out ratios give 0.63–1.09;
- 1,000 probes give 0.95.

The shipped projection SE is therefore not precision-qualified on that
network. The bulk Monte Carlo SE is reported (`r(bulk_mcse)`), and a production
precision gate should compare it with `V̂`.

**Production precision ladder (observed outcome, `fevc_split`, 16 threads).** SE
across three seeds per setting, relative to the exact-leverage, exact-bulk route
of the same command. That route uses full-search paths, so it is a different
valid estimator from the projection route (fast-search paths). `2·mcse/V̂` is
the reported bulk Monte Carlo error relative to the estimate.

| Network | Projections / strata draws | SE / exact-route SE (3 seeds) | `2·mcse/V̂` | Wall / matched point-only | Wall / public levels point-only |
|---|---|---|---|---:|---:|
| leave-one-out | 200 / 16 (shipped) | 1.05, 1.07, 1.03 | 0.02–0.04 | 1.24 | 0.10 |
| leave-one-out | 200 / 256 | 1.01, 1.07, 1.03 | 0.01 | 2.08 | 0.18 |
| leave-one-out | 4,000 / 1,024 | 1.03, 1.04 | 0.00 | 10.96 | 0.93 |
| leave-one-out | exact leverages / 256 | 1.00 | 0.01 | 38.7 | 3.27 |
| leave-two-out | 200 / 16 (shipped) | 0.67, nonpositive, 0.33 | 0.26, −7.8, 1.98 | 1.21 | 0.10 |
| leave-two-out | 1,000 / 256 | 0.38, 0.44, 0.22 | 0.33–1.15 | 2.14 | 0.17 |
| leave-two-out | 4,000 / 1,024 | 0.36, 0.34 | 0.22–0.25 | 5.57 | 0.44 |
| leave-two-out | exact leverages / 256 | 0.99 | 0.06 | 12.0 | 0.95 |

On the leave-one-out network the shipped setting is precision-qualified at
about ±3% in SE and meets the 2× target (1.24× its matched point-only run). On
the leave-two-out network the projection route converges, as precision rises,
to its own exact fast-path value (about 0.35× the full-path exact SE). No
setting under 2× is precise; the shipped SE there is Monte Carlo noise. The 31%
gap between the shipped and exact-route SEs therefore combines projection noise
with path choice. Both are visible to a gate on `2·mcse/V̂` and on the sign of
`V̂`, but such a gate does not cover leave-out-ratio error.

**Common fixed offset.** Levels FEVC on the wage net of the fixed full-sample
year offset (no year regressor) returns the same model-based SE as the public
default with a jointly estimated d2001, to 4 digits on both networks. Under
`nuisance(fixedoffset)` FEVC withholds the SE and states the reason.

The 2× whole-command target is met with qualified precision on the
leave-one-out network only.

## Replay of KSS's archived prediction weights (development)

`split_inference_kss` evaluates the split estimator on the prediction weights
stored in KSS's own Table IV workspaces for the two older networks. It maps
them by worker id, uses exact ingredients, and follows KSS's conventions:
uncorrected `(Cy)²`, squares centred at the mean of all differenced rows, and
`y²` for movers without a second prediction. The estimate is reported raw and
after KSS's replacement (first piece, then `4Σ(Cy)²(y−ȳ)²`). Each prior draw is
regenerated from its stored seed and checksum-matched. Coverage counts every
attempted draw, and a withheld interval counts as a miss.

**Parity on observed wages.** KSS's weights are unbiased, disjoint and
complete (no stayer contributors). Our outcome, C entries (relative error
≤ 7e-6, KSS's pcg tolerance 1e-5) and pair frame match KSS's records exactly.
On leave-two-out every variance piece agrees, and the V gap is KSS's 1000-draw
Hutchinson trace (1.3 trace SD). On leave-one-out the H and first pieces agree.
The add-back differs on 5,129 ordered pairs of a fully split mover with a
one-path mover, where each is in the other's first prediction. There the
replication code uses `yᵢ(yᵢ−ŷ₂ᵢ)·yⱼ(yⱼ−ŷ₁ⱼ)` (its selection tests `i ∈ A_j2`
rather than `i ∈ A_j1`) and the supplement's rule takes the sign branch. The
gap is 2% of V.

**Older leave-two-out, the 105 prior draws** (exact ingredients; MCSE about 2 pp):

| Prediction weights / rule | Withheld | Coverage raw | Coverage with KSS fallback | Mean `V̂/V` | Median abs. SE gap to KSS's own |
|---|---:|---:|---:|---:|---:|
| fast short paths / published | 13.3% | 82.9% | 95.2% | 1.35 | 21% |
| full short paths / published | 12.4% | 81.9% | 94.3% | 1.24 | 19% |
| KSS archived / published | 6.7% | 90.5% | 97.1% | 1.20 | 3% |
| KSS archived / Pat's rule | 6.7% | 87.6% | 94.3% | 1.21 | 5% |
| KSS replication code (prior run) | — | — | 97.1% | 1.26 | — |
| FEVC model-based (prior run) | — | 96.2% | — | 0.92 | — |

Across all 200 prior draws, coverage with fallback is 93.0% (fast paths),
96.0% (KSS weights, published), 94.0% (KSS weights, Pat's rule), against 95.5%
for KSS's code. On older leave-one-out (100 draws) nothing is withheld, every
split treatment covers 99–100%, and `V̂/V` is about 1.9–2.0.

On observed leave-two-out wages, KSS's weights also make the projection route
usable. At 200 projections and 16 strata draws, three seeds give 0.84–1.07 of
the exact value on the same weights, in 1.4 s native (1,000/64: 0.93–1.01).
On the fast short paths the exact value is itself negative on this outcome.
The weights are reused from the archive; building them natively is not
implemented.

## How good can a split-sample SE be here? (development)

Two infeasible benchmarks on the same prior draws use the true mean changes, so
every prediction is perfect: `B1 = 4Σ(Cy)²e² − 2ΣC²eᵢ²eₗ²` keeps the split
estimator's structure, and `B0` also knows `Cμ`. `V̂/V` and normal-interval
coverage (a nonpositive estimate counts as a miss):

| | Leave-two-out: SD | ≤ 0 | Coverage | Leave-one-out: mean | SD | Coverage | Width / oracle |
|---|---:|---:|---:|---:|---:|---:|---:|
| `B0` | 0.43 | 0 | 95.0% | 0.99 | 0.29 | 97% | 0.99 |
| `B1` perfect predictions | 0.93 | 3.0% | 89.5% | 1.04 | 0.51 | 97% | 0.99 |
| KSS weights, published rule, raw | 1.43 | 7.5% | 88.5% | 1.99 | 0.91 | 100% | 1.38 |
| FEVC repeat-measurement model | 0.73 | 0 | 94.5% | 1.06 | 0.35 | 99% | 1.02 |

On leave-two-out the linear part is 39% of `V`, and even perfect predictions
leave the split estimate noisier than the fitted-variance model: 3% of draws
are nonpositive and the raw normal interval covers 89.5%. Better prediction
weights therefore cannot close the gap there. On leave-one-out the ceiling is
close to the model, and the feasible estimate is twice `V` for two reasons of
about equal size:
- the 22% of movers with one prediction carry 63% of the first-term mass, and
  their bound `(y−ȳ)²` adds 0.52 `V`. The squared single-prediction residual is
  far worse (10 `V`);
- the conservative pair products add about 0.47 `V`.

Replacing only the one-path first-term squares by the true variances gives
`V̂/V` 1.47 and width 1.19. Random K-fold partitions of movers give two
fold-wise predictions to 55–84% of movers, against 78–100% for adaptive paths.

## KSS predictions in `fevc_split` (default since November 21, 2026)

**Construction.** For each mover `i` the two predictions `x_i′β̂_{−i,s}` are
least-squares fits of the firm effects on two disjoint sets of other movers.
KSS's Lemma 5 requires only that the weights be unbiased, disjoint and of
bounded load. The sets follow KSS's replication code:

- The first path keeps one mover per firm pair; the second takes every unused
  mover on its firm pairs.
- Further shortest paths (fewest firm pairs) avoiding every mover used so far
  are added alternately to the two sets. Each brings every unused mover on its
  pairs. This stops when a search fails, after six paths, or when both sets
  hold 100 movers.
- A mover with one witness keeps its single path.
- On each set the fitted weight of mover `e` is the unit electrical current
  `u_head(e) − u_tail(e)` between the focal firms (`L_s u = x_i`). So
  `|w_e| ≤ 1`, the weights reproduce the focal contrast exactly, and they are
  the minimum-norm such weights on the set.

There are two deliberate departures, both choices the paper leaves open:

- The first two paths are the residual-flow witnesses, so a second prediction
  exists exactly under Menger's condition. KSS's greedy second search misses it
  for 4 of 35,465 movers on the older leave-one-out network.
- Ties are broken deterministically. KSS's first path keeps a randomly chosen
  mover per firm pair.

The variance estimator is Lemma 5 with the supplement's pair cases (`rule(published)`).
A nonpositive estimate is replaced as in KSS's replication code: first the
plug-in term, then `4Σ(Cy)²(y−ȳ)²`. The raw value is returned in `r(V_raw)` and
the replacement in `r(fallback)`; `nofallback` withholds instead, and
`predictions(paths)` keeps the witness paths. Native regressions check that the
predictions certify, that the weights are gradients of a potential on their
support, the parallel-mover rule, determinism, and `E[V̂] ≥ V` by exact
expectation. The Stata parity harness checks the point estimate, the
fallback bookkeeping and the projection route.

**Older Veneto networks, known-DGP draws** (prior campaign seeds, checksum
matched; coverage over every attempted draw; MCSE about 1.5 percentage points
on leave-two-out):

| Route | Leave-two-out coverage (raw) | Withheld raw | Width / oracle | Leave-one-out coverage | Width / oracle |
|---|---:|---:|---:|---:|---:|
| `fevc_split` default (1,000 projections, 64 draws) | 95.0% (90.0%) | 5.0% | 1.07 | 100% | 1.38 |
| `fevc_split`, 200 projections, 16 draws | 96.0% (90.0%) | 6.0% | 1.08 | 98% | 1.39 |
| `fevc_split`, exact leverages and trace | 95.5% (90.5%) | 5.0% | 1.07 | 100% | 1.37 |
| KSS replication code (prior run) | 95.5% | — | 1.08 | 100% | 1.38 |
| FEVC repeat-measurement model (prior run) | 94.5% | — | 0.93 | 99% | 1.02 |

Prediction sets on observed wages:
- Leave-two-out: 14.5 and 62.2 movers, against 13.6 and 61.2 for KSS's archived
  weights. Paths per mover: 3.87 for both.
- Leave-one-out: 12.4 and 52.3, against 11.1 and 41.4.

Projection-route SE error against the exact route on the same predictions
(median / 90th percentile):
- 1,000 projections and 64 draws: 1.6% / 9.0% (leave-two-out), 2.5% / 8.6% (leave-one-out).
- 200 projections and 16 draws: 3.3% / 14.8% and 6.5% / 36%. That is too noisy
  for a default.

Whole-command time on 16 slots:

| | Matched point-only | Default | Ratio | Public `fevc` levels point-only | Ratio | Exact route |
|---|---:|---:|---:|---:|---:|---:|
| Leave-two-out | 0.98–1.04 s | 4.9–5.0 s | 4.9× | 13.1 s | 0.38× | 25 s |
| Leave-one-out | 1.6 s | 8.2–8.4 s | 5.0× | 19.9 s | 0.41× | 111 s |

Building the predictions takes 0.44 s and 1.1 s. The intervals are as wide
as KSS's, while FEVC's model-based intervals are close to oracle width. A
correction to an earlier note: KSS's first path draws one mover per firm pair at
random, so the archived weights need not equal the ones each prior draw used.

## Levels designs and the other components: exact small-design checks (November 21, 2026)

Dense-reference expectations (no Monte Carlo) on a design of 62 workers and 6
firms with independent heteroskedastic units of mean `α_w + ψ_j`. The targets
are the unit-weighted variances of worker and firm effects and their
covariance; the estimator is Lemma 5 with the supplement's rule. Predictions
use a worker's other units, plus a parallel mover's contrast where the other
unit is at a different firm.

| Units per worker | Units with one prediction | `E[V̂]/V` firm variance | Worker variance | Covariance |
|---|---:|---:|---:|---:|
| 2 | 100% | 5.42 | 11.95 | 6.13 |
| 3 (movers 2 + 1) | 0 | 1.01 | 1.12 | 1.01 |
| 4 (movers 2 + 2) | 0 | 1.00 | 1.00 | 1.00 |

A unit's mean contains its worker effect, which only the worker's other units
carry. So a unit has two independent predictions only when its worker has at
least three units. With two units per worker the firm-variance estimate
depends on each worker only through the difference of its two units. A
worker-level shift changes it by 7e-18, also with unequal unit weights. It
equals the contrast (first-difference) estimate to 12 digits, and the split
estimate on contrasts has `E[V̂]/V = 1.00`. The worker-variance and covariance
estimates depend on the worker's level. With two units, products such as
`σ_a²σ_b²` and `σ_a²μ_b` within a worker are not unbiasedly estimable without
knowledge of higher moments, so only bounds are available. In the same design
the first-term mass over `V` for worker variance is 1.16 with the true
variances, 11.97 with `(y − ȳ)²`, and 3.07 with the cross-fit square of the
worker's own contrast (Monte Carlo, Gaussian errors; not a proven bound).
Scripts are kept with the development files (`levels_explore.py`,
`levels_bound.py`).

## Match-independent bounds (`fevc_match`, opt-in, November 21–22, 2026)

**Assumption (owner decision).** Errors are independent across full worker–firm
matches, return spells included, and arbitrarily dependent within a match. The
match is the independence unit even when the computational deletion unit is a
record, spell or custom id. The repeat-measurement model remains `fevc`'s
default; nothing here changes `fevc`.

**Admissible points.** `T = y′Cy` is admissible for `θ = β′Aβ` when `X′CX = A`
and `C_gg = 0` on every match, since `E[T] − μ′Cμ = Σ_g tr(C_gg Ω_g)`. With two
unit-weight records per worker and the exact uncentered record-deletion KSS
operator, the within-worker coefficient is `A_ww/2`. Hence:

- firm variance and worker–firm covariance are admissible on all records,
  stayers included;
- worker variance, firm variance, covariance and their sum (joint contrast
  `(1, 1, 2)`) are admissible on movers' records;
- the all-worker worker variance and sum are not. A single-match worker cannot
  supply an unbiased quadratic worker-variance contribution. `fevc_match`
  shows that point as a reference only and reports its within-match
  coefficient.

The dense reference (`match_bounds.py`) has the exact eligibility test
(`N_g′AN_g = 0`), the whole-match repair `C* = C − (DM + MD′)/2` of a
finer-deletion kernel, and the constructive whole-match kernel. It is tested on
repeated records, fine deletion, correlated stayer wages, a weak direction and
unsupported targets. The native route covers the two-period design, where no
repair is needed.

**Bound.** `U_kl = Σ_g s_gk s_gl`, `s_gk = 2 (C_k y)_g′(y_g − b_g)`, with `b_g`
free of match `g`. `E[U] − Cov(T) ⪰ 0` for one common predictor. `√U_kk` is
reported as an **estimated conservative scale**: conservative in expectation,
which by itself is not confidence-interval coverage. The dense tests include a
case with `E[U]/V = 2.7` and 71.7% coverage. The raw two-prediction product is
not a bound (two exact counterexamples in the tests) and is not shipped.
Predictors:

- mover record: the whole-match leave-out fit (its residual is the leave-out
  residual of the wage change), optionally blended with a center by a fixed
  weight `fitweight()`, or by the design-only weight
  `(1 − p)/((1 − p) + shrink·p)` with `p` the leave-out leverage;
- stayer match (deleting it loses the worker effect): the mean wage of other
  matches at the same firm, or the grand mean;
- the two-match refinement `eta()` for movers.

**Native route.** Every operator reduces to solves on the firm Laplacian: one
per distinct firm pair for the exact kernel diagonals, two per kernel for the
scores `C_k y`. It certifies match-hollowness and the signal identity on a
noise-free outcome (error below 3e-6 on both networks). Fixtures from the
dense reference pin points, joint bound, certificate and year offset under
five settings; the Stata harness `match_parity.do` checks `fevc_match` end to end.

**Audit of public settings** (`match_audit.py`, dense). Every setting keeps
the signal identity. Hollowness at the true match:

- exact uncentered, and a jointly estimated year control: exact in the
  two-period design;
- `centering(mean)`: leaves the two-period firm variance unchanged (the
  correction weight is constant within a worker) and leaves coefficients of
  order 1e-5 of the kernel for the covariance;
- a fixed year offset, random-projection leverages and frequency copies under
  record deletion: not hollow. Expected bias was at most 0.03 sampling SD in
  the audit designs; the whole-match repair restores hollowness for copies.

No equivalence with public `fevc` settings is claimed beyond this.

**Older Veneto networks, 200 draws each with persistent stayer match shocks**
(within-match correlation 0.6, skewed and heavy-tailed errors, no year effect).
Entries are scale relative to the sampling SD across draws, with coverage of
the normal interval in parentheses; no draw was unavailable. The FEVC column is
the model-based high-rank SE on the same draws: `stayers(both)` for all
records, `stayers(movers)` without the year control for movers.

| Leave-two-out | Leave-out fit | `shrink(1)` | FEVC model SE | FEVC reported interval |
|---|---:|---:|---:|---:|
| Firm variance, all | 2.38 (100%) | 2.05 (100%) | 0.97 (91.5%) | 99.5% |
| Covariance, all | 1.68 (99%) | 1.54 (97.5%) | 0.87 (89%) | 97% |
| Worker variance, movers | 1.98 (100%) | 1.72 (100%) | 0.98 (94.5%) | 96% |
| Firm variance, movers | 2.07 (100%) | 1.65 (100%) | 0.87 (86.5%) | 99% |
| Covariance, movers | 2.31 (100%) | 1.88 (100%) | 1.01 (94%) | 99% |
| Sum, movers | 2.01 (100%) | 1.80 (100%) | 1.04 (94%) | 94% |

| Leave-one-out | Leave-out fit | `shrink(1)` | FEVC model SE | FEVC reported interval |
|---|---:|---:|---:|---:|
| Firm variance, all | 3.64 (100%) | 1.94 (100%) | 0.88 (90%) | 93% |
| Covariance, all | 3.07 (100%) | 1.96 (100%) | 1.08 (95%) | 98% |
| Worker variance, movers | 2.97 (100%) | 2.11 (100%) | 1.12 (96.5%) | 96.5% |
| Firm variance, movers | 3.78 (100%) | 2.18 (100%) | 0.98 (94.5%) | 95% |
| Covariance, movers | 3.97 (100%) | 2.39 (100%) | 1.10 (97.5%) | 97.5% |
| Sum, movers | 3.40 (100%) | 2.17 (100%) | 1.12 (97%) | 97% |

Point bias of every admissible component is within 0.15 sampling SD (Monte
Carlo SE 0.07), and FEVC's points agree. Other predictors:

- `fitweight(0.75)`: 1.55–2.15 (leave-two-out) and 2.47–3.18 (leave-one-out);
- `shrink(0.25)`: 1.57–2.18 and 2.17–2.65;
- `eta(0.5)`: larger than the plain bound everywhere;
- the stayer center (coworker or grand mean) changes nothing to three digits.

The all-worker worker variance point is biased by the stayer match shock in
both commands: +1.0 and +1.9 SD, and FEVC's intervals for it cover 81–86% and
60–61%. FEVC's all-worker variance of the sum is off by 29 and 39 SD with no
coverage. The reference SD is empirical (about ±5%). With predictions equal to
the true means the firm-variance bound would be 1.61 and 1.44 times the
variance (one plus the quadratic share), a scale of about 1.27 and 1.20, so
most of the excess is prediction error. `shrink()` was chosen after seeing these draws
and needs validation on independent designs.

**Whole-command time (16 slots, paired within unit).** `fevc_match` took 3.9 s
on leave-two-out and 22.2 s on leave-one-out. That is 0.30× and 0.97× usual
`fevc` levels point-only (13.2 s and 22.9 s), 1.00× its own point-only run, and
0.21× and 0.71× `fevc` with model-based SEs. The exact kernel diagonals take
almost all of it.

**Not done.** General panels, repeated records, controls beyond the fixed
offset, weights and randomized leverages have no native route; the repair
exists in the dense reference only. Integration into `fevc`, weak-direction
intervals for the bound, and a validated coverage argument are also not done.

## The split SE for fevc's own two-period point (November 22–23, 2026)

**Point identity.** With two records per worker, fevc's default firm-variance point (`fevc y
d2001`, person-year weights, joint year regressor) is the differenced leave-out estimate with an
intercept estimated jointly over all retained workers, movers and stayers. The deletion unit and
`centering()` do not matter: each worker's two leave-out corrections share one weight and opposite
residuals, so the outcome centre cancels. `nuisance(fixedoffset)` is the differenced mover estimate
on `dy − δ̂` (δ̂ the full-sample year coefficient, held fixed), which is also KSS's residualized
outcome and what `fevc_split` reported before. `fevc_point_check.{py,do}` checks the identities
against fevc's exact route. Both deletion modes and both centerings agree with the dense
reference to 5e-14, and `fevc_split`'s exact points agree with fevc's exact points to 2e-15.

`fevc_split` now reports fevc's default point (`nuisance(joint)`) and keeps `nuisance(fixedoffset)`
and `nuisance(none)` (old `noyearoffset`). The joint point needs two more solves:
- `u = S⁺m`, with `m` the net mover inflow;
- `S⁺Au`.

The joint diagonals are then the mover diagonals plus rank-one terms: `P^J = P + a²/s_c`,
`B^J = B + 2ar/s_c + τa²/s_c²`, where `a_w = x_w'u − 1`, `s_c = W − m'u` and `τ = u'Au`. A stayer
has `P = 1/s_c`.

**Year change in the variance.** The variance is the split-sample variance of the fixed-offset
estimate. The estimated year change is added to first order, as fevc's model-based SEs treat
estimated controls:
- `g² Var(δ̂) + 2g Cov(θ̂, δ̂)`, with `g = −2·1'C(dy − δ̂)`;
- `Var(δ̂) = Σ h²σ²` and `Cov = 2Σ (Cy)_w h_w σ_w²`;
- movers use their split variance products, stayers their leave-one-out products.

On dense designs with sorting into mobility:
- the joint estimate's true variance is 1.3–2.5% above the fixed-offset one;
- adding the first-order term brings the ratio to 0.992–1.000;
- the remaining gap is the variance of the joint-minus-fixed point difference, which, as in
  fevc's model-based SE, is not in the standard error.

**KSS q = 1 intervals** (KSS 2020, Section 6; `interval(auto|q1|normal)`).
- **Leading direction.** It is the top eigenpair of `A v = λ S v`, found by Lanczos on the
  symmetric `Φ S⁺ Φ'` (`A = Φ'Φ`, one Laplacian solve per step, outcome-free start). KSS's rule
  statistic `λ₁²/Σλ²` uses the exact `λ₁²` and a 64-probe estimate of the deflated remainder
  `tr(M₁²)`.
- **Remainder.** The remainder estimate is `θ̂₁ = y'C₁y`, with `C₁` the leave-out kernel of the
  deflated target `A₁ = (I − Sv v')A(I − v v'S)`. This equals `A − λ(Sv)(Sv)'` for an exact
  eigenvector and is PSD for any `v`. Deflation is a target option, so every existing exact and
  projection route applies to `C₁`. The projection probes deflate without extra solves,
  `Φ₁'g = (I − Sv v')Φ'g`.
- **Covariance.** The covariance of `(b̂, θ̂₁)` is KSS eq. 55:
  - `V̂_b = Σ w²y(My)/M`;
  - `2Σ w (C₁y) σ̃²`, with the cross-fit product `σ̃²`;
  - Lemma 5 on `C₁` (with KSS's replacement when it is not positive).

  A one-prediction mover enters with the centred square `(y − ȳ)²`, as in the supplement's first
  term, and the year-change terms are added to all three entries.
- **Interval.** It is fevc's Andrews–Mikusheva routine (`q1_critical_value`, `q1_am_interval`)
  applied to these pieces.

Checks:
- dense reference `q1_reference.py` and `test_q1_reference.py`;
- the decomposition `θ̂ = λ₁(b̂² − V̂_b) + θ̂₁` is an identity;
- exact enumeration under skewed two-point errors gives `E[Σ̂₁₁] = Σ₁₁` and `E[Σ̂₁₂] = Σ₁₂` (for
  one-prediction rows, the inflated-variance value) and `E[Σ̂₂₂] ≥ Σ₂₂`;
- native fixtures (`tests/split_q1.rs`) match the dense reference to 1e-8 for the joint and fixed
  points, `δ̂`, the year term, `λ₁`, `w`, `b̂`, `V̂_b`, `θ̂₁` and all three covariance entries;
- the projection route on `C₁` converges to the exact values.

Monte Carlo on bottleneck designs (two firm blocks; heteroskedastic Gaussian errors; dense; 600 draws, 1,000 in the last row):

| Design (linking movers) | `λ₁²/Σλ²` | Normal split interval | q = 1, split `Σ̂` | q = 1, true `Σ` |
|---|---:|---:|---:|---:|
| 12 bridges, 272 movers | 0.80 | 68.2% (25% nonpositive) | 96.0% | 97.0% |
| 25 bridges, 285 movers | 0.57 | 84.3% (7% nonpositive) | 96.8% | 96.7% |
| 3 bridges, 93 movers (two effect gaps) | 0.95 | 61% (35% nonpositive) | 73–77% | 96–98% |

In the last design three movers carry the leading direction. KSS's Lindeberg condition
`max w² → 0` fails there: `V̂_b` rests on those few rows, and a split-sample `Σ̂` cannot
substitute for the true one.

**Opt-in fevc path: `estat split`.** After a two-period `fevc` fit, `estat split, time(year)
[exact]` reruns the split route on `e(sample)` with the fit's year treatment. It reports the split
SE with the normal and q = 1 intervals next to fevc's own point (and their difference in split-SE
units), and returns them in `r()`; `e()` and the model-based results are not changed.

The supported specification is:
- two periods, no weights, `targetweight()` or `deletionid()`;
- no control other than the second-period indicator;
- `stayers(both)`;
- either deletion mode and any `centering()`.

Anything else stops with the reason. fevc's exact route leaves `e(cmdline)` and
`e(controls_count)` empty; `estat split` then takes `worker()`, `firm()` and `controls()`
explicitly. With exact leverages the split point equals fevc's point to rounding (checked in
`fevc_point_check.do`).

**Older Veneto networks, fresh draws** (200 per network, levels with the observed year change
0.0182 or 0.0170, persistent stayer match shock with correlation 0.6, skewed heavy-tailed
errors; seed base 990000). Setup:
- **Target:** fevc's firm variance on all person-years (0.017916 on leave-two-out, 0.020486 on
  leave-one-out).
- **Oracle SD:** the exact variance of the fixed-offset estimate from the true moments, plus the
  first-order year term (`split_oracle`). The year term is 4e-6 and −1e-6 of the variance.
- **Coverage:** counts every attempted draw.
- **Routes:**
  - `fevc_split`: defaults (joint point, 1,000 projections, 64 draws, KSS's rule for the q = 1
    interval).
  - FEVC: `fevc y d2001, deletion(observation)` with its model-based SE and its own interval
    rule.

| Leave-two-out (`λ₁²/Σλ²` = 0.60) | Normal | q = 1 | Reported | Width / oracle (normal, reported) |
|---|---:|---:|---:|---|
| `fevc_split` | 94.0% | 97.0% | 97.5% | 1.10, 1.68 |
| `fevc_split`, exact leverages | 92.5% | 97.0% | 97.5% | 1.10, 1.69 |
| FEVC model-based | 90.5% | 99.0% | 99.0% | 0.96, 1.66 |

Notes for leave-two-out:
- Monte Carlo SE about 1.1–2 points.
- `fevc_split` reports the q = 1 interval on 199 draws. On the other it is unavailable
  (`|ρ̂| ≥ 1`) and the normal interval is shown.
- KSS's replacement of a nonpositive estimate fired on 13 draws. No interval was withheld.
- FEVC reports q = 1 on all 200.

| Leave-one-out (`λ₁²/Σλ²` = 0.31) | Normal | q = 1 | Reported | Width / oracle (normal, reported) |
|---|---:|---:|---:|---|
| `fevc_split` | 99.5% | 99.0% | 99.0% | 1.34, 1.45 |
| `fevc_split`, exact leverages | 100% | 99.5% | 99.5% | 1.35, 1.45 |
| FEVC model-based | 94.5% | 96.5% | 95.5% | 0.98, 1.10 |

Notes for leave-one-out:
- `fevc_split` reports q = 1 on every draw. FEVC's rule (lead variance share 0.15) picks it on
  128.
- The split interval stays conservative there for the reason recorded above: 22% of movers have
  one prediction.

Points and time:
- **Points:** `fevc_split`'s point differs from FEVC's 200-probe point by 0.08 and 0.10 oracle SD
  (RMS), about FEVC's own numerical MCSE. Point bias is within 0.1 SD for every route. The
  joint-minus-fixed point difference is 0.013–0.015 SD (RMS).
- **Time:** whole-command medians on 16 slots, paired within draw:

| Network | `fevc_split` | `fevc` point-only | Ratio | Matched point-only | FEVC with model SEs |
|---|---:|---:|---:|---|---|
| Leave-two-out | 9.4 s | 12.7 s | 0.74× | 1.6 s (split is 5.5× it) | 17.2 s |
| Leave-one-out | 14.7 s | 19.1 s | 0.81× | 3.1 s (4.5×) | 26.3 s |

The exact-leverage route takes 50 s and 217 s.

## Where the match bound's excess comes from (known-mean breakdown, November 23, 2026)

For a match-hollow kernel with independent matches, the sampling variance is `V = L + 2Q`:
- `L = 4Σ_g (Cμ)_g'Ω_g(Cμ)_g`;
- `Q = Σ_{g≠h} tr(C_ghΩ_hC_hgΩ_g)`;
- there are no third- or fourth-moment terms.

With the true match means as predictors, the bound has `E[U_known] = L + 4Q = V + 2Q`, which
counts the quadratic part twice. The feasible bound adds the cost of predicting match wages.
`match_known_mean` (native) and `match_diagnostic.py` (dense) compute the following per draw,
with the true means and within-match covariances:
- `T`, `L` and `Q̂ = Σ_g [(Ce)_g'e_g]²` (`E[Q̂] = Q`);
- the bound for each predictor, split into mover and stayer matches.

The predictors are:
- the true mean;
- the other record plus the true firm contrast (`contrast`);
- the whole-match leave-out fit (`fit`), and `shrink`;
- each of these in its worker-level max form.

The dense identities hold exactly under skewed two-point errors.

**Worker-level max bound.** A mover's two matches are independent. Where the kernel's
within-worker coefficient is zero, its two loads `l₁, l₂` do not depend on the worker's own wages.
Then `4 max(l₁², l₂²)(r₁² + r₂²)/(1 + w²)` has expectation at least `4(l₁²σ₁² + l₂²σ₂²)`. The match
level instead counts the other record's noise in each of the two terms.
- The within-worker coefficient is exactly zero in the two-period design for the firm variance
  and the covariance, on every worker (`2C_{w1w2} = A_ww`, checked to 1e-13).
- It is not zero for the worker variance or the sum on movers. There the max form is a
  diagnostic only.
- For the firm kernels a mover's loads are `l` and `−l`. The max form then equals the true-mean
  bound for that mover, and halves the leave-out fit's mover part.

`fevc_match, maxbound` reports it.

**Breakdown on the existing draws** (older Veneto networks, the 200 draws of the earlier
campaign regenerated from their seeds; within-match correlation 0.6; no year effect). Entries
are `E[U]/V`, with `V = L + 2Q̂` from the true moments; the variance ratio's Monte Carlo SE is
0.03–0.3 (0.8 for L2 `firm_movers` fit).

| L2 | `2Q/V` | True mean | + other record | Leave-out fit | `shrink(1)` | Fit, max | `shrink(1)`, max |
|---|---:|---:|---:|---:|---:|---:|---:|
| Firm variance, all | 0.64 | 1.64 | 3.25 | 5.68 | 4.28 | 2.84 | 2.98 |
| Covariance, all | 0.05 | 1.07 | 2.16 | 2.99 | 2.50 | 1.50 | 1.69 |
| Worker variance, movers | 0.07 | 1.07 | 2.15 | 3.62 | 2.66 | (1.92) | (2.03) |
| Firm variance, movers | 0.26 | 1.17 | 2.36 | 5.58 | 3.27 | 2.79 | 2.50 |
| Covariance, movers | 0.23 | 1.20 | 2.42 | 5.15 | 3.23 | 2.62 | 2.40 |

| L1 | `2Q/V` | True mean | + other record | Leave-out fit | `shrink(1)` | Fit, max | `shrink(1)`, max |
|---|---:|---:|---:|---:|---:|---:|---:|
| Firm variance, all | 0.44 | 1.44 | 2.89 | 19.8 | 4.83 | 9.9 | 4.20 |
| Covariance, all | 0.16 | 1.16 | 2.29 | 9.33 | 3.37 | 4.69 | 2.71 |
| Worker variance, movers | 0.12 | 1.11 | 2.22 | 7.61 | 3.71 | (4.26) | (3.48) |
| Firm variance, movers | 0.45 | 1.47 | 2.95 | 17.6 | 5.49 | 8.81 | 4.78 |
| Covariance, movers | 0.35 | 1.34 | 2.66 | 14.2 | 4.78 | 7.47 | 4.30 |

Values in parentheses are diagnostics: the max form is not justified for the worker variance.

How the excess splits:
- **Counting the quadratic part twice** costs `2Q/V`: 0.05–0.64.
- **Predicting a mover's match from the other record** (even with the true firm contrast)
  doubles the linear part: column 4 against column 3.
- **Estimating the firm contrast** adds the rest. It dominates on the leave-one-out network,
  where high-leverage one-path movers make the leave-out fit's residual very noisy.
- **Stayers** contribute less than 0.2% of any bound: their loads are negligible for these
  components without a year effect.
- **SE ratios (`E[√U]/√V`)** are below the square roots because the bound is right-skewed:
  2.28 against √5.68 = 2.38 (L2 fit), 4.02 against √19.8 = 4.45 (L1 fit).

Choice of the next improvement:
- The other record's noise is removed exactly by the worker-level max where it is justified
  (true-contrast max: firm variance 1.63 and 1.44, against the true-mean 1.64 and 1.44).
- The estimation part is cut by the shrinkage. Shrinkage with the max is the best feasible bound
  on L1 for every justified kernel. On L2 the max alone is best for the components on all
  records and shrinkage with the max for the mover ones.

**Independent validation on fresh draws** (seed base 880000; 200 draws per network; same DGP).
Entries are `E[U]/V` with the SE ratio and normal-interval coverage in parentheses.

| | L2 `shrink(1)` | L2 `shrink(1)`, max | L1 `shrink(1)` | L1 `shrink(1)`, max |
|---|---|---|---|---|
| Firm variance, all | 4.42 (2.04, 100%) | 3.12 (1.72, 100%) | 4.64 (2.13, 100%) | 4.02 (1.98, 100%) |
| Covariance, all | 2.43 (1.52, 99.5%) | 1.65 (1.25, 97.5%) | 3.25 (1.78, 100%) | 2.60 (1.60, 100%) |
| Worker variance, movers | 2.68 (1.62, 100%) | — | 3.68 (1.92, 100%) | — |
| Firm variance, movers | 3.73 (1.73, 100%) | 2.87 (1.51, 100%) | 5.37 (2.30, 100%) | 4.66 (2.15, 100%) |
| Covariance, movers | 3.40 (1.75, 100%) | 2.55 (1.51, 100%) | 4.68 (2.15, 100%) | 4.21 (2.04, 100%) |

On the fresh draws the shrinkage chosen on the earlier draws cuts the leave-out fit's bound as
before:
- L2: 6.18 to 4.42 (firm variance), 2.93 to 2.43 (covariance);
- L1: 15.6 to 4.64 and 7.61 to 3.25.

The max lowers it further. The best fresh-draw SE ratios are:
- **L2:** 1.71 (firm variance, fit with the max), 1.18 (covariance, fit with the max), 1.51
  (mover firm variance and covariance, shrinkage with the max);
- **L1:** 1.60–2.15 (shrinkage with the max; 1.60 for the covariance).

The command is `fevc_match ..., shrink(1) maxbound`, and `maxbound` alone for the L2 components
on all records.

## Six-year panel: where a multi-match hybrid could help (November 23, 2026)

**Data.** The private 1996–2001 Veneto panel (`20260917-panel-1996-2001`) has the following
structure:
- **Size:** 5,163,428 records, 1,106,419 workers, 86,647 firms; the leave-worker-out set of
  movers and eligible stayers.
- **Matches:** a match is a worker–firm pair, return spells included, which gives 1,700,466
  matches.
- **Workers by number of matches:**

| Matches per worker | Workers | Matches | Records | Matches with a return spell |
|---|---:|---:|---:|---:|
| 1 (stayers) | 666,090 | 666,090 | 3,029,356 | 0 |
| 2 | 318,508 | 637,016 | 1,496,054 | 6,664 |
| 3 | 94,888 | 284,664 | 489,592 | 3,036 |
| 4 or more | 26,933 | 112,696 | 148,426 | 951 |

- **Records per match:** one record in 474,141 matches, six in 332,157.
- **Return spells:** 10,651 matches (0.6%) have one, grouped into their match.

Graph checks (`multi_counts.py`; 600 sampled matches per row; bipartite match graph without the
focal worker; Menger test by bridges along one path):
- **Three or more matches:** 95.8% ± 0.8% have two match-disjoint level predictors, that is two
  edge-disjoint paths from the match's firm to two different other firms of the worker.
- **Two matches:** 93.0% ± 1.0% have two disjoint paths for the between-firm contrast.

So on the full panel about 22% of matches (381,000) can supply both level predictors. The
two-match workers (37% of matches) can supply only the contrast, and single-match stayers (39%)
can supply neither.

**What a hybrid can identify.** Under match independence,

    V = Σ_g 4 u_g'Ω_g u_g + Q₂,   u = Cμ,   Q₂ = 2 Σ_{g≠h} tr(C_gh Ω_h C_hg Ω_g).

Write each match's influence as its mean and its deviation, `u_g = ū_g 1 + ũ_g`. The linear term
then splits into three pieces:
- **Level–level, `LL_g = 4ū_g² 1'Ω_g 1`.** It needs two independent predictors of the match's
  wage level, that is two other matches of the same worker joined to the match's firm by
  match-disjoint paths.
- **Level–deviation, `LD_g = 8ū_g 1'Ω_g ũ_g`.** One level predictor suffices, and even a center:
  with a deviation predictor that is unbiased and independent, a biased level center leaves the
  product unbiased for known `u`. The feasible version needs KSS-type corrections for the
  dependence between `(Cy)_g` and the predictors.
- **Deviation–deviation, `DD_g = 4ũ_g'Ω_g ũ_g`.** Only predictors of the year effects are needed.

So the only piece that requires two match-disjoint predictors is `LL_g`. Workers with one match
can never supply it. Workers with two matches cannot supply it match by match, but they can
supply the variance of their between-match contrast when two disjoint firm paths exist.
The worker-level max bound then turns that contrast into a bound of their two `LL` pieces, tight
when the level loads are equal and opposite (the firm variance). The max bound needs a zero
within-worker coefficient. That is verified for the two-period firm variance and covariance only.

`Q₂` needs products `Ω_g ⊗ Ω_h`. The pairs that are not identified can be dropped, because
every term is nonnegative. Subtracting an unbiased estimate of `Q₂` restricted to identified pairs
from a bound that counts `Q₂` twice therefore keeps it conservative.

**Variance shares on connected subsamples** (`multi_shares.py`; snowball over the match graph
from a random firm of 8–40 workers, capped near 3,000 records; dense whole-match kernels).

Design and DGP:
- worker, firm and year effects;
- certificates `X'CX = A` and `C_gg = 0` to 1e-11 relative;
- true effects from the OLS fit of the adjusted wages;
- equicorrelated match blocks with `ρ = 0.6` and lognormal match variances;
- 300 Gaussian draws for the bound.

Eight subsamples, 6–45 firms, 339–1,801 records. The six with 18–45 firms (727–1,801 records)
give:
- **Quadratic part:** 0.2–10% of `V` (0.2–2.8% for the components on all records).
- **Linear part:** essentially all of it is level–level pieces of movers' matches.
  Deviation pieces are 0–0.4% of `V`. Single-match stayers' level pieces are below 0.05% of `V`
  for every admissible component.
- **Matches with two match-disjoint level predictors:** 3–60% of `V` (firm variance: 18, 25,
  60, 13, 12 and 7%).
  - Two-match movers carry 34–93%.
  - Movers with three or more matches but no two disjoint paths carry 1–43%.
  - Among two-match movers, 56–71% have two disjoint paths for their between-firm contrast.
- **Whole-match bound** (leave-out fit, coworker center): `E[U]/V` is 4.0–6.7, with coverage
  1.000.
  - With the true means it is 0.97–1.09, with coverage 0.93–0.97.
  - Almost all of the excess is therefore the cost of predicting match wages, not the double
    counting.
  - By class, for the firm variance: two-match movers 2.2–4.0 `V`; three-or-more without paths
    0.3–3.3; with two predictors 0.25–1.44.

Hybrid potential and decision:
- On the subsamples, the matches with two disjoint predictors carry 7–60% of the firm variance's
  `V` but only 0.25–1.44 `V` of the bound's excess.
- In the subsample graphs the class of three-or-more-match workers without two disjoint paths
  is large. On the full panel it is 4% of their matches.
- So the relevant upper bound treats all level terms of three-or-more-match workers as
  identifiable. Replacing their bound terms by unbiased estimates would cut `E[U]/V` by
  0.9–3.2 `V`, that is 18–49% (firm variance, six subsamples). Two-match movers still leave
  2.2–4.0 `V`.
- The feasible estimator is a block version of KSS's Lemma 5: cross-fit products from two
  match-disjoint predictors, with the H-type corrections for the dependence between `(Cy)_g` and
  the predictors, and the supplement's rules where predictions overlap. It was not prototyped in
  this pass. The gain is real but bounded, and the two-match movers, who carry most of the
  remaining excess, need a different tool.
- The leverage on these subsamples is far higher than on the full panel, so the absolute ratios
  are not the full panel's.

Two-match movers carry the excess, and the two-period remedy (the worker-level max bound) does
not carry over directly. On a small synthetic three-period panel with year effects the
within-worker coefficient of the firm and covariance kernels is 2.7–2.8% of the largest entry, not zero.

A worker-level repair of the kernel (the memo's correction with worker blocks) would make it zero
and is eligible for the firm variance and the covariance. But it changes the point estimator to
worker deletion. That and better match-wage predictors are the next candidates.

## General panels and all four components (December 12, 2026)

The two-period routes above are superseded as the main line by a general-panel method, so far a
dense reference only. Units are fevc's deletion units; KSS's Lemma 5 and the supplement's pair
rules apply to them as written; a two-match mover enters through the contrast of its two match
means. The note [split_panel/panel_split_note.tex](split_panel/panel_split_note.tex) has the
estimator, the expectation bound (firm variance and covariance for any error distribution;
worker variance and sum under zero third moments and kurtosis of at least three), the review
history and the simulations. Code: `fevc/tools/split_inference/panel_split.py` and
`panel_design.py`; tests `fevc/tests/python/test_panel_split.py`. The simulations are run by
`fevc/tools/split_inference/panel_split_sim.py` (`grid` runs the thirteen cases, `table` writes
the note's table from them); the records are in [split_panel/sim/](split_panel/sim/) and each is
reproduced exactly by its command. The review prompts and responses are kept with the
development files (`.local/ceiling-20261212/` and `.local/controls-20261212/`, untracked).

### Controls (December 12, 2026; Section 7 of the note)

With controls the estimator is applied to wages net of the fitted controls and of their mean, and
every record carries the load of fevc's own point estimate (controls in every leave-out fit,
centred correction outcome). These loads vary within a match, so a unit enters the first term
through its load-weighted residual `a_i r_i + w_i`: `a_i` is the scaled sum of the record loads,
`r_i` a prediction residual of the unit mean and `w_i` the load-weighted deviations of the records
from the unit mean, which need no prediction. For a two-match mover the covariance between the
match mean and `w` is identified by the contrast.

What is proved and what is not:
- Proposition 2 gives the expectation bound for known control coefficients, a fixed centre and
  loads shifted by fixed amounts. An independent numerical check (1e-15, skewed errors) and the
  third outside review confirmed it.
- With fitted controls no bound holds in general (third review). The control fit absorbs part of
  the errors: every residual product loses `v_1'(P Om + Om P - P Om P) v_2`, with `v` the contrast
  of a unit's records against its predictors and `P` the fit of the controls net of the two-way
  effects. A control concentrated on a few records can make the estimate too small in any sample
  size. The condition is small leverage `v_1'Pv_2` of the controls on the predictions, not a small
  number of controls. A leverage check and a fallback for units that fail it are not implemented.
- The Efron-Stein bound `sum_i F_i^2` (every unit replaced by its leave-unit-out fit) holds with
  fitted controls, the sample-mean centre and any errors. It is the fallback on every unit and is
  loose.

Ten panels (600 workers, 400 draws; five year dummies, two panels with tenure in the match as a
sixth control):
- coverage 0.94 to 1.00, mean of the estimate at least 1.12 V, SE over true SD 1.04 to 2.09;
- leverage of the controls on the predictions at most 0.073; the loss it implies for the first
  term is -1.4 to -0.3 per cent of V. For the sum with year dummies only it is -0.57 to -0.32 per
  cent, against a measured difference between the fitted and the known-coefficient estimator of
  -0.67 to -0.25 (standard errors 0.04 to 0.20); with tenure the measured difference (-0.26) is
  smaller in size than the implied loss (-0.75);
- the Efron-Stein bound gives SE over true SD 1.48 to 2.63;
- the loads matter when the control index is large. fevc's joint estimate keeps the index in the
  outcome of its correction, and its variance is 1.00 to 1.02 times the two-way variance for a
  year trend of 0.03, 1.00 to 1.32 for 0.10 and 1.08 to 1.99 for 0.30. The
  repeat-measurement standard errors describe the fixed-offset estimate (limit 1 in `INFERENCE.md`);
  the split-sample ones have the loads of the joint estimate. With the loads of the
  two-way kernel the mean of the estimate falls to 1.05 V and coverage to 0.925.

Code: `fevc_kernel`, `record_design`, `record_terms`, `efron_stein_bound` and the `shift` and
`within` arguments of `estimate` in `panel_split.py`; `run-controls`, `grid --controls` and
`table-controls` in `panel_split_sim.py`; records `split_panel/sim/y_*.json`.

## Open extensions and items not done

- `q = 1` intervals: implemented for the two-period firm variance only (above); the restriction
  tests and the match bounds have none.
- Replication pilot on the six KSS Table IV samples and Figure 1 (published
  `z = 3.95`): not run. The published disjoint-subgraph prediction weights of
  the replication code are not implemented; the short-path and averaged
  multi-path predictors here give a more dispersed SE on the same data (see the
  known-DGP evaluation above).
- The projection route covers the firm-variance target only; restriction
  tests use exact leverages. Its accuracy is development evidence on
  synthetic designs (seeds, sizes above), not a qualified error bound.
- Forest or three-forest certificates were not built (not indicated by the
  profile after the classified bidirectional search).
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

November 22–23 additions:

```bash
./.venv/bin/python -m pytest -q fevc/tests/python/test_q1_reference.py fevc/tests/python/test_match_bounds.py
./.venv/bin/python fevc/tools/split_inference/make_q1_fixtures.py rust/crates/vckss-core/tests/fixtures/split_q1
(cd rust && cargo test --release -p vckss-core --test split_q1 --test match_bounds --test split_inference)
./.venv/bin/python fevc/tools/split_inference/fevc_point_check.py DATADIR
stata-mp -b do fevc/tools/split_inference/fevc_point_check.do DATADIR fevc PLUGINDIR
(cd rust && cargo run --release -p vckss-core --example match_known_mean -- FILE --shrink 1)
(cd rust && cargo run --release -p vckss-core --example split_oracle -- FILE)
```

```stata
fevc_split wage, worker(id) firm(firmid) time(year)              // nuisance(joint) interval(auto)
fevc wage d2001, worker(id) firm(firmid)
estat split, time(year)
fevc_match wage, worker(id) firm(firmid) time(year) shrink(1) maxbound
```
