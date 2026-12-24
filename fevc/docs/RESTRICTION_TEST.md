# Test of many linear restrictions on the firm effects

`fevc_test` runs the test of Kline, Saggio and Sølvsten (2020, Remark 6; KSS below) on a general
panel, with any number of matches per worker and with controls. It is a command of its own: it has its
own sample and its own unrestricted model, and it changes nothing that `fevc` reports. Usage and
stored results are in `help fevc_test`; return codes are in
[FAILURES_AND_RETURNS.md](FAILURES_AND_RETURNS.md#fevc_test).

| Part | Where |
|---|---|
| Command and help | `fevc/fevc_test.ado`, `fevc/fevc_test.sthlp` |
| Native calculation | `rust/crates/vckss-core/src/split_panel/restriction.rs` and `restriction/` |
| Dense reference and fixtures | `fevc/tools/split_inference/restriction_panel.py`, `make_restriction_fixtures.py` |
| Tests | `split_panel/restriction/tests.rs`, `fevc/tests/stata/test_restriction_test.do`, `fevc/tests/python/test_restriction_panel.py` |

The two-period prototype `fevc_split` has an older form of the test, for first differences only.

## The statistic

Let P_U and P_R be the projections of the unrestricted and the restricted model, Q = P_U − P_R of rank r and
M = I − P_U. With D_gg = (Q_gg / r) M_gg⁻¹ on the deletion units g (a mover's match with all its records, or,
with controls, a whole stayer)

    θ = |Qy|² / r − Σ_g y_g' D_gg (My)_g = y'Ky,   K = Q/r − (DM + MD')/2.

K has zero blocks on the units. Under the hypothesis Qμ = 0 for the mean μ of y, so θ has mean zero for any
error variances and any dependence within a mover's match and within a stayer; under an alternative its mean is
|Qμ|² / r.

Two hypotheses have a restricted model that is again a two-way model with fewer firm effects, and the first
version has these two:

- `equalgroups(g)`: the firm effects of the groups of workers differ by constants only. The unrestricted model
  has one effect for every firm and group, the restricted one an effect for every firm.
- `equalwithin(c)`: firm effects are equal within the classes of firms. The restricted model has one effect for
  every class.

General restrictions Rβ = 0 are in the dense reference only.

**Sample.** The leave-out set of the point estimate (`graph.rs`), formed for every group by itself: one call on
the levels of all groups together would keep only the largest of the parts, which do not touch. Two parts with as
many firms and records are an error. A firm in one group's set only keeps an effect of its own in both models.
Without controls stayers have rows of zeros in Q and are left out.

**Rank.** Without controls r = J_U − J_R − c_U + c_R, with J the firm effects and c the connected parts of either
model. For two groups this is the number of common firms less one, but not for more. With controls r adds the
directions of the controls that the unrestricted effects leave and subtracts those that the restricted ones
leave. A direction of which the effects leave between 1e-12 and 1e-7 of the variation has no determined rank, and
the command stops. The trace of Q, from projections or exact, checks the rank.

**Controls** are in both models, and M_gg and Q_gg are those of the two joint fits. This centres the statistic for
any coefficients of the controls. If the controls are partialled out of the outcome first, with coefficients from
the same data, it does not have mean zero: the outside review found a shift of 0.12 standard deviations for
year-by-group dummies on two periods. That route is not offered.

**Stayers** help to estimate the controls and enter with controls only. All records of a stayer are one unit. No
other record says anything about the worker's level, which therefore drops out: M_gg⁻¹ is the inverse on the
deviations from the worker's mean. An earlier version had a unit for every record. K then has entries between the
records of a stayer with three or more, and their dependence moves the mean of θ, in a design of the outside review
to a rejection rate of 60 per cent. With year, year-by-group or continuous controls on simulated panels the shift
was at most 0.002 standard deviations, with a trend for every firm 0.044. Where no stayer has three records the
statistic is the same either way.

**Deletions that the controls make impossible.** A control can rest on one match, or a combination of the controls
on one stayer. The rest of the sample does not identify it then, and the command stops with a message. On larger
panels the shares that decide this come from random projections, whose error can hide that a block is singular.
Where the controls take more than half of what the two-way effects leave to a match, its share is solved for exactly.
With fewer than 200 projections the limit is lower. `r(exact_ratios)` counts these units, usually none.

**Centring.** The mean of the sample is taken from the outcome first. For workers with two matches it drops out of
K. For workers with more, K does not vanish on the worker effect, and the level of the outcome would add noise to
the correction. The sample mean holds the errors of all units, which leaves a term of order 1/N in the mean of θ: at
most 0.0002 of its standard deviations under the hypothesis on the panels tried.

## The variance

The estimate is KSS's split-sample variance for the kernel K, with the predictions of `inference(split)`
([SPLIT_INFERENCE.md](SPLIT_INFERENCE.md)): two predictions of every unit from disjoint sets of other units, where
the network has them. A worker with two matches is one unit, the contrast of the two, on which alone K depends. A
match of a worker with more is a unit of its own. The estimate is

    4 Σ_e (g_e e_1e + w_e)(g_e e_2e + w_e) − 2 Σ_{e≠l} C̃_el π_el,

with e_1 and e_2 the residuals of the two predictions, g = Ky the loads and w the products of the loads with the
deviations within a match, which only controls bring. C̃ is the squared kernel with KSS's corrections, and π_el has
the product of the two error variances as its mean.

- A unit with one prediction enters with one square whose mean is at least its variance: that of its leave-out
  residual, or that of its outcome without the worker effect, by the rule of KSS's code for which is expected to be
  smaller. See "One prediction" below.
- With controls a stayer enters with one square, of the sum over the records of the loads times the leave-out
  residuals.
- Some pairs of units use each other in their predictions and have no such product. `pairrule(made)`, the default,
  looks for other predictions for the pair. `pairrule(kss)` follows KSS's supplement: such a pair gives nothing
  where C̃ is positive and a product with centred squares where it is negative, so that the estimate is too large
  on average.
- With controls the predictions work on the outcomes net of the fitted controls, whose coefficients count as known.
  A prediction that is unbiased with fitted controls uses every unit, and no pair would have a product.
- An estimate that is not positive is replaced by its first term, as in KSS's replication code, and that by a bound
  with one square per unit if it is not positive either. `r(replaced)` and a note say so.

The p-value is the upper tail of the standard normal distribution at θ/se. There is a statistic but no test, and
`r(withheld)` says why, where no estimate of the variance is positive, where the standard error is within rounding
("Numerical work") and where the variance cannot be corrected for the fitted controls (next).

**Fitted controls.** With known coefficients the estimate has at least the right mean. With fitted ones the loads and
both residuals of a unit share the errors of the coefficients, and it can be too small, also with independent
normal errors. In the outside review's design, one control for each firm that rests on four movers, its mean is 0.65
times the variance and the test rejects 9.9 per cent. An estimate without this error would need predictions that
leave out three units at a time. That takes a time cubic in the number of units, and in designs like this one there
are too few movers for it.

The command reports the largest share of one direction of the controls that the records of one worker hold,
`r(control_share)`. The failing designs have 0.25 and 0.42. Above 0.1 the command simulates outcomes that are
independent standard normal. Their coefficients are known to be zero, and the *design ratio* is the mean of the
estimate with fitted coefficients over its mean with known ones. Where it is below one the variance is divided by
it, and `r(se_unadjusted)` keeps the standard error without this. The design above then rejects 4.7 per cent (6,000
draws), and one with twelve movers and five controls for each firm 3.5 per cent, where it was 4.8. In the second one
the variance is still too small under alternatives, 0.7 to 0.8 of the truth. **The ratio is exact only for normal errors with
one variance under the hypothesis.** With other errors it is a correction for the design, not a guarantee. A large
share alone is no sign of a failure: on seven simulated panels with a trend for every firm, or with controls that
rest on four or sixteen movers each, the ratio was between 1.00 and 1.33, and nothing is changed there.

The simulation has a seed of its own. It starts with 16 outcomes and doubles their number until the ratio has a
standard error of 0.02, up to 1,024 on small and 256 on large panels; `r(design_error)` and `r(design_draws)` hold
what was reached. A ratio that is not above three of its standard errors leaves no test.

**One prediction.** Let e be a unit with one prediction, z_e its scaled outcome with mean m_e and variance s_e, and
g_e its load. K has zero blocks, so g_e does not depend on the error of e. For any centre c_e that does not depend on
it either

    E[g_e² (z_e − c_e)²] = E[g_e²] s_e + E[g_e² (m_e − c_e)²] ≥ E[g_e²] s_e,

which is the unit's part of the variance, up to the term of order 1/N that the sample mean leaves in g_e. The
hypothesis is not used, and with controls and dependence within the match the same holds for the sum over its records.
Centres differ in what they add:

- the prediction of e from the others, which gives the leave-out residual. It adds the error of the prediction. The
  units that predict e are in g_e too, so this brings the fourth moments of their errors;
- the mean of the worker's other matches. It takes the worker effect out, as the contrast of a worker with two matches
  does, and adds the difference between the firm effect of the match and those of the others, times the records of the
  match, and the error of their mean;
- the sample mean. It adds the worker effect, times the records of the match. With worker effects of the size of those
  in wage data the variance is up to about 28 times the truth and the test has no power, so the command does not take
  it.

The command takes one of the first two, by the rule that KSS's code has for contrasts. From the matches with two
predictions, less those whose predictions or deviations use e, it estimates the error variance and what the deviation adds
for each record, and takes the deviation where this is expected to be less than the error of the prediction. The choice
does not depend on the error of e, so the inequality holds for the square that is chosen. Neither centre would do alone:
the leave-out residual makes the variance about 5 to 125 times the truth with skewed errors on thin networks, and the
deviation is the larger one where the firm effects differ by much more than the errors.

For matches the worker effects do not enter the choice or the square. They do enter θ itself and the loads of
workers with three matches or more (see "Centring").

The argument is about the mean of the estimate. It does not say how often θ exceeds a multiple of its square root: a
smaller estimate rejects more, under the alternative and under the hypothesis. The size below is from simulations.

## What it assumes, and what is not offered

Errors are independent across workers and across the matches of a worker. Within a match of a mover, and within a
stayer, they may depend on each other in any way. With controls the variance takes the fitted coefficients as known,
an approximation that can fail where a control rests on few movers; the share, the ratio and the correction above are
for this case. The normal
distribution is an approximation for many restrictions, none of which rests on a few matches. The output has the
largest entry Q_gg of a unit and the largest part of one unit in the quadratic part of the variance, and notes
above 0.6 and 10 per cent, and below 10 restrictions. The limits are not derived; they are the edge of what was
simulated.

The first term of the variance grows with |Qy|² and so with θ itself. The test therefore rejects a true hypothesis
less often than its nominal level in the simulations. **This is not a guarantee.** The outside review and its check
found rejection rates of 5 to 38 per cent at a nominal 5 where a handful of rare shocks, all of one sign at a firm
and of different signs across firms, carry almost all of the error variance. Neither r nor the largest Q_gg shows
such a case. With a fifth of the error variance from ordinary noise the rates were again below 5 per cent. In a
design of the third outside review, three movers to each of twelve firms of whom one has a far higher wage and larger
errors, the test rejects 8.0 per cent (60,000 draws) although the variance estimate is 1.5 times the truth on average. There and
on the panels below the normal tail itself is part of the reason: with the true variance in place of the estimate it
rejects 5 to 7 per cent, so no estimate of the variance can guarantee 5.

Not offered:

- a variance estimated under the hypothesis, and a p-value from the chi-square distribution with r degrees of
  freedom. They have more power in some simulations, but the review gave a design in which the first rejects 34 per
  cent of true hypotheses and one in which the second has no power at all;
- controls partialled out first;
- weights, and general restrictions.

## Development runs (December 24, 2026)

Rejection rates in per cent at a nominal 5, with the native calculation. These are development runs without a frozen
manifest, and the rule for the units with one prediction was chosen after runs on panels of this kind, so they do not
confirm it independently. The eight panels are those of the check of the second outside review: two groups or classes
of firms, two to six years, firm sizes from a Pareto distribution. Each has 5,000 draws for each of
seven laws of the matches' errors: normal, t with 5 degrees of freedom, lognormal(0.5) and (1), 2 per cent of the
matches with seven times the standard deviation, and one-sided shocks to 2 and 0.5 per cent of the matches that hold
80 per cent of the variance. The simulation error of a rate is at most 0.3 points. Every draw gave a test. The
entries are the lowest and the highest rate over the seven laws; power is for normal errors, at a mean of θ of 1, 2 and
4 of its standard deviations under the hypothesis.

*With the variance averaged over eight choices of the prediction sets* (`predictionsets(8)`):

| Panel | Units | r | `made` | `kss` | First term in place of the estimate, `made` | Power, `made` | Power, `kss` |
|---|---|---|---|---|---|---|---|
| groups, 6 years | 493 | 11 | 0.8 to 1.4 | 0.5 to 1.0 | 14 to 18 | 10, 28, 70 | 8, 25, 67 |
| groups, 6 years, equal variances | 639 | 31 | 1.6 to 2.8 | 1.0 to 1.8 | 9 to 24 | 16, 37, 81 | 11, 30, 76 |
| groups, 6 years, one small | 1,028 | 31 | 0.8 to 2.6 | 0.7 to 1.9 | 19 to 31 | 14, 32, 73 | 11, 28, 68 |
| groups, 6 years | 1,035 | 74 | 0.9 to 2.2 | 0.8 to 1.3 | 2 to 20 | 13, 34, 82 | 9, 29, 79 |
| groups, 3 years | 998 | 41 | 1.6 to 2.5 | 1.0 to 1.6 | 2 to 13 | 14, 40, 83 | 10, 33, 79 |
| groups, 2 years | 1,033 | 41 | 1.4 to 2.1 | 0.6 to 1.1 | 1 to 9 | 12, 33, 77 | 8, 26, 72 |
| classes, 6 years | 503 | 14 | 0.9 to 2.2 | 0.7 to 1.6 | 14 to 22 | 12, 29, 68 | 10, 26, 65 |
| classes, 6 years | 755 | 59 | 0.8 to 2.6 | 0.6 to 1.7 | 14 to 29 | 14, 38, 83 | 11, 31, 79 |

The column with the first term is the share of the choices whose estimate it replaced. The draws are those of the runs with one choice
below, so the two can be compared cell by cell. Over all 320 cells under the hypothesis for which both exist (these panels with exact and,
two of them, with projected entries, and the thin networks) the mean rate is 0.95 per cent, where it is 2.43 with one choice; it is lower in 318 cells
and higher in one, and the highest is 2.9, where it is 5.0. With ten controls on the panel of 2,254 matches the rates are 2.2, 2.2 and 1.8 for the three laws, where they
are 2.7, 3.1 and 4.1. In the outside review's design with a control that rests on four movers at each firm the test rejects 3.7 per cent of true
hypotheses with eight choices and 4.6 with one (6,000 draws), and with the four movers in the other order 3.0 and 2.2.

**The average is not the default, because it costs power where many estimates are not positive.** In the table the power at 1 and 2 standard
deviations is up to 4 points lower than with one choice, on the panels where the first term replaces the estimate most often; at 4 it is the same. On the thin networks the
rates under the hypothesis are only 0.0 to 1.6 per cent, and the power at 2 standard deviations, averaged over nine networks, is

| Standard deviation of the worker effects, errors | 1 choice | 8 choices |
|---|---|---|
| 0.05, one for the match | 26 | 22 |
| 0.3, one for the match | 27 | 22 |
| 1.0, one for the match | 26 | 20 |
| 0.3, independent by record | 22 | 17 |

with a loss of up to 9 points on one of the networks. What the average gains is a smaller dependence on the numbering of workers and firms
("Numerical work") and a lower rejection rate where that is above the nominal level.

**Very small panels.** Three movers go to each of twelve firms after two common ones, 36 workers in all (r = 11), and the errors are normal. The
rates are in per cent for the same 60,000 draws, with a simulation error of 0.1. Below them are the share of the choices with a replaced estimate, in per cent, and the
mean of the reported variance over the variance of the statistic:

| Design | | 1 choice | 2 | 4 | 8 |
|---|---|---|---|---|---|
| one mover of each firm with a far higher wage and larger errors | rate | 8.0 | 6.7 | 5.6 | 5.0 |
| | replaced | 2.5 | 5.6 | 9.4 | 10.5 |
| | variance | 1.52 | 1.58 | 1.68 | 1.71 |
| equal errors, worker effects of eight times their size | rate | 6.9 | 5.0 | 4.0 | 3.4 |
| | replaced | 31 | 32 | 32 | 32 |
| | variance | 2.81 | 2.88 | 2.86 | 2.86 |

With the default the test thus rejects 8.0 and 6.9 per cent of true hypotheses in these designs, although the variance is far too large on average. This is
a limit of the test on very small panels: what is wrong there is not the mean of the variance but how the statistic and its standard error move together.

*With one choice*, the default:

| Panel | Units | r | `made` | `kss` | First term in place of the estimate, `made` | Power, `made` | Power, `kss` |
|---|---|---|---|---|---|---|---|
| groups, 6 years | 493 | 11 | 1.5 to 2.6 | 1.1 to 1.7 | 14 to 18 | 10, 29, 69 | 9, 26, 66 |
| groups, 6 years, equal variances | 639 | 31 | 3.3 to 3.9 | 2.1 to 3.1 | 9 to 24 | 17, 38, 81 | 12, 31, 76 |
| groups, 6 years, one small | 1,028 | 31 | 3.1 to 5.0 | 2.6 to 3.3 | 19 to 31 | 17, 35, 73 | 14, 30, 68 |
| groups, 6 years | 1,035 | 74 | 2.6 to 3.1 | 1.5 to 2.6 | 2 to 21 | 14, 36, 82 | 10, 31, 79 |
| groups, 3 years | 998 | 41 | 2.1 to 3.3 | 1.4 to 2.3 | 2 to 12 | 14, 40, 83 | 10, 34, 79 |
| groups, 2 years | 1,033 | 41 | 1.9 to 2.6 | 0.8 to 1.3 | 1 to 9 | 12, 33, 77 | 8, 26, 72 |
| classes, 6 years | 503 | 14 | 2.4 to 3.0 | 1.9 to 2.3 | 15 to 22 | 13, 30, 69 | 11, 27, 66 |
| classes, 6 years | 755 | 59 | 3.2 to 4.5 | 2.4 to 3.1 | 14 to 28 | 18, 41, 83 | 12, 33, 79 |

- Over the 56 cells the rates are 1.5 to 5.0 with `pairrule(made)`, 3.0 on average, and 0.8 to 3.3 with
  `pairrule(kss)`, 2.0 on average. In the cell with 5.0, normal errors on the third panel, 40,000 other draws give 4.1
  (simulation error 0.1). The mean of θ is within 0.04 standard deviations of zero in every cell.
- Thin random networks: two groups with 102 to 857 units, of which 4 to 20 per cent have one prediction. There are nine
  networks for each line, with 5,000 draws for each of five of the laws. The errors have a standard deviation near 0.2.
  The rates hardly change with the size of the worker effects:

  | Standard deviation of the worker effects | Errors | Rates | Power at 2, normal errors |
  |---|---|---|---|
  | 0.05 | one for the match | 1.3 to 4.0 | 23 to 29 |
  | 0.3 | one for the match | 1.4 to 4.1 | 23 to 30 |
  | 1.0 | one for the match | 1.3 to 4.1 | 21 to 31 |
  | 0.3 | independent by record | 1.0 to 3.3 | 19 to 26 |

  The variance estimate is 1.8 to 3.7 times the variance of the statistic with normal errors and up to 32 times with the
  most skewed ones, so the test gives up power on such networks.
- On a panel of 10,028 matches, r = 538, and 200 projections, for normal, lognormal(1) and one-sided errors to 0.5 per
  cent of the matches (or records), with 2,000 draws for a rate (simulation error 0.3 to 0.4) and 600 for the power at 1,
  2 and 4 standard deviations:

  | Worker effects, errors | Rates | Power, normal | Power, lognormal(1) | Power, one-sided | Variance estimate over the variance |
  |---|---|---|---|---|---|
  | 0.3, one for the match | 2.7, 3.4, 4.1 | 18, 47, 94 | 16, 43, 87 | 20, 45, 84 | 1.4, 1.6, 1.7 |
  | 0.8, independent by record | 1.7, 2.6, 3.0 | 11, 41, 92 | 17, 43, 88 | 13, 37, 85 | 1.6, 1.9, 2.1 |

- With random projections in place of exact entries the rates are 2.5 to 4.2 and 1.5 to 3.1 (2,000 draws for each law on
  the panels with 639 and 1,035 units, 25 draws for each set of projections).
- With year dummies and their products with the group as controls, both with effects on the outcome, on a panel of 2,254
  matches with r = 59: 2.7 for normal errors, 3.1 for lognormal(1) and 4.1 for one-sided shocks to 0.5 per cent of the
  matches (3,000 draws each), with the mean of θ at −0.03, −0.01 and 0.01 standard deviations (simulation error 0.02).
- On a panel of 102,911 matches of 42,604 workers at 5,936 firms, r = 5,277 and 200 projections: 1.7, 3.0 and 3.0 for
  normal, lognormal(1) and one-sided errors to 0.5 per cent of the matches (300 draws each, one set of projections,
  simulation error 0.7 to 1.0). The power at 2 standard deviations is 52 for normal and 50 for lognormal(1) errors (100
  draws, simulation error 5). The variance estimate is 1.4, 1.4 and 1.7 times the variance of the statistic over the
  draws.
- On the panel with 1,035 units 20 units have one prediction, and the variance estimate is 1.6, 3.8 and 6.1 times the
  variance for the three laws.
- One test on the panel of 102,911 matches takes 2.3 seconds on 24 threads, 3.9 on 8 and 25 on one, and 0.7 GB; with ten
  controls 3.0 seconds and 2.7 GB. With ten times the workers and firms (r = 52,680) it takes 29 seconds and 5.5 GB. These
  are the measurements of December 22; with ten controls it took 3.1 seconds again. The design ratio adds 1.5 seconds
  on 24 threads and 3 on 8. On panels of 500 to 1,000 units it takes less than a second with a few controls and 4 to 40
  with 70 to 120 controls that rest on four movers each, on a machine under heavy load.

## Numerical work

The two-way fits run on the edges of the mobility network: a contrast is an edge between two firms with weight
f_a f_b/(f_a + f_b), and a match of a worker with more matches an edge between its firm and a node of the worker.
Both models are weighted graph Laplacians on the same edges; an edge within a class is a loop of the restricted
one. A Laplacian with at most 1,000 nodes is factored and every solution checked on the edges, a larger one solved
by conjugate gradients with the CMG preconditioner. With controls the projections gain one low-rank part per model,
from one solve per control, and no block of a match is formed as a matrix.

**Small panels.** With at most 2,000 nodes and 10,000 units every entry of P_U and Q is exact, the sums run over all
pairs, and nothing depends on a seed. The one exception is a very dense panel with more than two million pairs in one
of the classes of pairs that need a correction: these are sampled, as in `inference(split)`, and the error of the
sampling is reported.

**Larger panels.** `probes()` vectors of random signs go through both fits. For a unit let a, b and q be the sums over
the vectors of the squares of P_U z, Mz and Qz. The ratio Q_ee/(r M_ee) is estimated by q/Σq · (1 + a/b): the scale
is that of the known rank, and the difference of two leverages, each with an error of its own, never enters. The
jackknife over the vectors takes out the bias of order one over their number. A worker with two matches has one
ratio, from the contrast, so the worker effect cannot enter the statistic. The two halves of the vectors give the
kernel entries of the pairs of units that need one, and a product of two entries takes one from each half. The sum
over all pairs comes from `inferencedraws()` draws of signs, at six solves each. For the 16 units with the largest
products the rows of both projections are solved for.

**Rounding.** Where the outcome is nearly a sum of worker and firm effects, the statistic and its standard error can
both be rounding errors. The numerical error of the correction is at most the size of D'y times that of the error of
the residuals, for which the command takes what a second fit still finds in them, or the tolerance of the solver
where the network is solved iteratively, plus the last digit of the outcome (`r(rounding)`). A test needs a standard
error of 1,000 times this, so that rounding moves z by a thousandth at most. In a design of the outside review with 220
movers and firm effects of 0.1 to 1.1 the ratio is 9e5 and more with noise of 0.001, and no draw is withheld. Without
noise every draw is, and the statistic itself is at most a third of `r(rounding)`. The limit costs tests where the
noise is below about a millionth of the firm effects: half of the draws with noise of 1e-7 are withheld with factored
fits, although the statistic would still be right there, and most of them with the iterative solver, whose errors are
far smaller than its tolerance. The second fit is one more solve.

**Numerical error.** `r(theta_error)` is the standard error of θ from the projected ratios, by a jackknife over eight
groups of vectors. `r(variance_error)` joins the error of the draws, of the sampling of pairs, of the projected
entries and of the ratios in the first term (`r(variance_errors)`). In the tests both are within 0.7 to 1.8 times the
spread over 160 seeds. The error of the ratios in the pair term is not in it, nor is that of the design ratio.

**Limits.** The limit on the planning work of `inference(split)` applies, and a network beyond it is refused. The
result does not depend on the number of threads or on the order of the rows. The native call does not react to
Break, and `memory_gib()` of `fevc` has no counterpart here.

**The numbering of workers and firms.** The variance of the statistic does depend on the identifiers, whose order
decides between predictions of equal length, also on a small panel, where nothing depends on a seed. The statistic
depends on them only through the projections, and with exact entries not at all. Every numbering gives a valid estimate; the
difference is noise of the estimator from one arbitrary choice of the prediction sets, as in KSS's, and
`r(variance_error)` does not contain it.

`predictionsets(#)` averages the variance over several choices, those of `inference(split)`
([SPLIT_INFERENCE.md](SPLIT_INFERENCE.md), "Averages over choices of the prediction sets"), with the seed `predictionseed()`. Two things differ from
there. The default is one choice on every panel, for the reason given in the record above. And each choice replaces its own estimate
where that is not positive: with V_k the estimate of choice k, F_k its first term and B_k its bound, choice k reports R_k = V_k if
this is positive, otherwise F_k, and B_k if F_k is not positive either, and the variance is the mean of the R_k. With exact entries the mean of the
reported variance is therefore the mean over the choices of what the command reports with each alone, for any errors, and not below the variance of
the statistic where theirs is not. A mean of the V_k, some of them negative, can be small and positive, so that nothing replaces it and the test rejects.

Each choice has its own products, pairs and squares of the units with one prediction. The statistic, the stayers' squares, the
exact ratios and which units have one prediction are the same for every choice. The comparison with the rounding error and
whether there is a test are decided once, on the mean of the R_k. `r(replaced_sets)` is the number of choices with a replaced
estimate, `r(replaced)` the largest code of one, and `r(choice_spread)` the standard deviation of the R_k. The terms in
`r(variance_terms)`, with the estimate and the bound, are means over the choices before any replacement. The numerical error of
the pair term counts for the choices that keep their estimate. One choice is that of the identifiers.

The design ratio for controls is that of the mean of the V_k, simulated as a whole, and not of the mean of the R_k. It measures what the errors of the
coefficients take from the estimate, and with one choice too it is taken before any replacement. The mean of the R_k is divided by it, replaced
choices included. The ratio differs between the choices (45/68 and 16/17 for two orders of the movers in the outside review's design), so that of one would not serve.

With projected entries the draws of signs are shared by the choices, as many in all as for one. V_k takes its separable sum from all draws and not from its own share, which
would be noisier. This leaves out of S(a_k, a_k) the square of the difference between a_k and the mean of
the products in the draws, so one V_k is off by this square less its mean over the choices. The V_k are shifted together so that their mean is the unbiased
one, and R_k is never below V_k: the draws do not bias the mean of the reported variance below that of the mean of the V_k. The noise of the draws can move
an estimate across zero in either direction, as with one choice. In the test panel with 4 choices and 32 draws 1.91 of the choices were replaced on average over 400 seeds, against 2 with exact entries, and
the mean variance was 2 per cent below that with exact entries.

Development runs of December 24, 2026, with exact entries, one draw of normal errors on each simulated panel, two groups of
workers, and workers and firms renumbered at random 40 times. The last columns are the standard deviation of the standard error over the
numberings in per cent of its mean, the smallest and the largest z, and the median seconds of the native call on 8 threads.

| Panel | Units | r | Choices | Standard error | z | Seconds |
|---|---|---|---|---|---|---|
| two years, 60 firms | 302 | 54 | 1 | 13 | 0.29 to 0.60 | 0.01 |
| | | | 8 | 3.8 | 0.33 to 0.38 | 0.05 |
| six years, 50 firms | 474 | 45 | 1 | 10 | 0.04 to 0.06 | 0.02 |
| | | | 8 | 4.6 | 0.05 to 0.06 | 0.07 |
| two years, 300 firms | 2,488 | 291 | 1 | 6.4 | −0.90 to −0.71 | 0.14 |
| | | | 8 | 2.4 | −0.83 to −0.77 | 0.57 |
| six years, 300 firms | 5,079 | 299 | 1 | 9.9 | −0.55 to −0.33 | 0.56 |
| | | | 8 | 3.7 | −0.43 to −0.37 | 1.08 |

No estimate of any choice was replaced in these runs. On two larger panels, with projected entries and the seed of the projections
fixed, the spread contains the change of the projections with the numbering. The first has 16 numberings, the second 8:

| Panel | r | Choices | Standard error | Seconds | Memory, GB |
|---|---|---|---|---|---|
| 10,028 matches | 538 | 1 | 11 | 0.43 | 0.07 |
| | | 2 | 6.8 | 0.48 | 0.09 |
| | | 4 | 4.6 | 0.59 | 0.12 |
| | | 8 | 2.9 | 0.79 | 0.20 |
| the same, ten controls | 538 | 1 | 11 | 0.51 | 0.19 |
| | | 2 | 6.7 | 0.56 | 0.20 |
| | | 4 | 4.9 | 0.67 | 0.24 |
| | | 8 | 3.4 | 0.87 | 0.30 |
| 102,911 matches | 5,277 | 1 | 2.4 | 4.3 | 0.65 |
| | | 2 | 2.6 | 4.9 | 0.85 |
| | | 4 | 1.6 | 6.0 | 1.13 |
| | | 8 | 1.0 | 8.3 | 1.73 |

Here the time is for the test without Stata, on 8 threads of a machine with other work, and the memory the peak of the process.

Earlier runs with one choice on four other panels of these shapes, again with exact entries, one draw of normal errors
on each simulated panel, two groups of workers (odd and even), workers and firms renumbered at random. The last two columns are
standard deviations over the numberings, of the standard error in per cent of its mean and of z.

| Panel | Movers | Units | r | Numberings | Standard error | z |
|---|---|---|---|---|---|---|
| two years, 60 firms | 330 | 325 | 53 | 40 | 8 | 0.09 |
| six years, 50 firms | 278 | 543 | 48 | 40 | 23 | 0.22 |
| two years, 300 firms | 2,394 | 2,392 | 297 | 24 | 8 | 0.15 |
| six years, 300 firms | 3,334 | 5,512 | 299 | 24 | 24 | 0.83 |

On the last panel the standard error was between 0.0026 and 0.0072 in 16 of the numberings and z between −3.3 and
−1.2. The number of restrictions grows with the panels here, and the dependence did not fall with their size.
