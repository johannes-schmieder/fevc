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
M = I − P_U. With D_gg = (Q_gg / r) M_gg⁻¹ on the deletion units g (a mover's match with all its records, or a
record of a stayer)

    θ = |Qy|² / r − Σ_g y_g' D_gg (My)_g = y'Ky,   K = Q/r − (DM + MD')/2.

K has zero blocks on the units. Under the hypothesis Qμ = 0 for the mean μ of y, so θ has mean zero for any
error variances and any dependence within a match; under an alternative its mean is |Qμ|² / r.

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

**Centring.** The mean of the sample is taken from the outcome first. For workers with two matches it drops out of
K. For workers with more, K does not vanish on the worker effect, and the level of the outcome would add noise to
the correction.

## The variance

The estimate is KSS's split-sample variance for the kernel K, with the predictions of `inference(split)`
([SPLIT_INFERENCE.md](SPLIT_INFERENCE.md)): two predictions of every unit from disjoint sets of other units, where
the network has them. A worker with two matches is one unit, the contrast of the two, on which alone K depends. A
match of a worker with more is a unit of its own. The estimate is

    4 Σ_e (g_e e_1e + w_e)(g_e e_2e + w_e) − 2 Σ_{e≠l} C̃_el π_el,

with e_1 and e_2 the residuals of the two predictions, g = Ky the loads and w the products of the loads with the
deviations within a match, which only controls bring. C̃ is the squared kernel with KSS's corrections, and π_el has
the product of the two error variances as its mean.

- A unit with one prediction enters with one squared residual, whose mean is at least its variance.
- Some pairs of units use each other in their predictions and have no such product. `pairrule(made)`, the default,
  looks for other predictions for the pair. `pairrule(kss)` follows KSS's supplement: such a pair gives nothing
  where C̃ is positive and a product with centred squares where it is negative, so that the estimate is too large
  on average.
- With controls the predictions work on the outcomes net of the fitted controls, whose coefficients count as known.
  A prediction that is unbiased with fitted controls uses every unit, and no pair would have a product.
- An estimate that is not positive is replaced by its first term, as in KSS's replication code, and that by a bound
  with one square per unit if it is not positive either. `r(replaced)` and a note say so.

The p-value is the upper tail of the standard normal distribution at θ/se. With a variance of zero there is no
test, and `r(withheld)` says why.

## What it assumes, and what is not offered

Errors are independent across matches; within a match they may depend on each other in any way. The normal
distribution is an approximation for many restrictions, none of which rests on a few matches. The output has the
largest entry Q_gg of a unit and the largest part of one unit in the quadratic part of the variance, and notes
above 0.6 and 10 per cent, and below 10 restrictions. The limits are not derived; they are the edge of what was
simulated.

The first term of the variance grows with |Qy|² and so with θ itself. The test therefore rejects a true hypothesis
less often than its nominal level in the simulations. **This is not a guarantee.** The outside review and its check
found rejection rates of 5 to 38 per cent at a nominal 5 where a handful of rare shocks, all of one sign at a firm
and of different signs across firms, carry almost all of the error variance. Neither r nor the largest Q_gg shows
such a case. With a fifth of the error variance from ordinary noise the rates were again below 5 per cent.

Not offered:

- a variance estimated under the hypothesis, and a p-value from the chi-square distribution with r degrees of
  freedom. They have more power in some simulations, but the review gave a design in which the first rejects 34 per
  cent of true hypotheses and one in which the second has no power at all;
- controls partialled out first;
- weights, and general restrictions.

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

**Numerical error.** `r(theta_error)` is the standard error of θ from the projected ratios, by a jackknife over eight
groups of vectors. `r(variance_error)` joins the error of the draws, of the sampling of pairs, of the projected
entries and of the ratios in the first term (`r(variance_errors)`). In the tests both are within 0.7 to 1.8 times the
spread over 160 seeds. The error of the ratios in the pair term is not in it.

**Limits.** The limit on the planning work of `inference(split)` applies, and a network beyond it is refused. The
result does not depend on the number of threads or on the order of the data. It does depend on the order of the
worker and firm identifiers, which decides between predictions of equal length. The native call does not react to
Break, and `memory_gib()` of `fevc` has no counterpart here.
