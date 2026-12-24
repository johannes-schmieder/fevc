{smcl}
{* *! version 0.7.0 22dec2026}{...}
{.-}
help for {cmd:fevc_test} {right:(Johannes F. Schmieder)}
{.-}

{title:Title}

{pstd}
{cmd:fevc_test} {hline 2} Test of many linear restrictions on the firm effects
of a two-way fixed-effect model

{title:Syntax}

{p 8 18 2}
{cmd:fevc_test} {depvar} {ifin}{cmd:,}
{cmdab:w:orker(}{varname}{cmd:)} {cmdab:f:irm(}{varname}{cmd:)}
{c -(}{cmdab:equalg:roups(}{varname}{cmd:)} | {cmdab:equalw:ithin(}{varname}{cmd:)}{c )-}
[{it:options}]

    {it:options}{col 34}description
    {hline 70}
    {cmdab:equalg:roups(}{it:varname}{cmd:)}{col 34}H0: the firm effects of these groups of workers
{col 36}differ by constants only
    {cmdab:equalw:ithin(}{it:varname}{cmd:)}{col 34}H0: firm effects are equal within these
{col 36}classes of firms
    {cmdab:control:s(}{it:varlist}{cmd:)}{col 34}controls in both models, also factor variables
    {cmdab:pair:rule(made}|{cmd:kss)}{col 34}products of pairs of units; default {cmd:made}
    {cmd:probes(}{it:#}{cmd:)}{col 34}random projections; default 200
    {cmdab:inferenced:raws(}{it:#}{cmd:)}{col 34}draws for the variance; default 64
    {cmd:seed(}{it:#}{cmd:)}{col 34}seed of both; default 8675309
    {cmdab:nativet:hreads(}{it:#}{cmd:)}{col 34}native concurrency cap; default c(processors)
    {cmdab:gen:erate(}{it:newvar}{cmd:)}{col 34}marks the observations of the test
    {cmd:predictionsets(}{it:#}{cmd:)}{col 34}choices of the prediction sets averaged,
{col 36}1 to 16; default 1
    {cmd:predictionseed(}{it:#}{cmd:)}{col 34}seed of these choices; default 1
    {hline 70}

{pstd}
Exactly one of {cmd:equalgroups()} and {cmd:equalwithin()} is required. Weights
are not allowed. The command needs the native plugin of {helpb fevc}.

{title:Description}

{pstd}
{cmd:fevc_test} runs the test of many linear restrictions of Kline, Saggio and
S{c o/}lvsten (2020, Remark 6; KSS) on the firm effects of the model of
{helpb fevc}. It allows errors with a different variance for every match and
any dependence within a match, and as many restrictions as there are firms,
where a conventional F test is not valid.

{phang}
{cmd:equalgroups(}{it:g}{cmd:)}: do two or more groups of workers, for example
women and men, share one schedule of firm effects? {it:g} is constant within
worker. Under the hypothesis the firm effects of the groups differ by a
constant for each group. The constants are not identified, since the firm
effects of each group are measured from a reference of their own.

{phang}
{cmd:equalwithin(}{it:c}{cmd:)}: do the firms of a class, for example an
industry, have the same firm effect? {it:c} is constant within firm.

{title:The test}

{pstd}
Let Q be the difference between the projections on the unrestricted and on
the restricted model, r its rank, which is the number of restrictions, and M
the residual maker of the unrestricted model. The statistic is the average
gain in fit, net of what estimation error contributes to it:

{p 8 8 2}
theta = [ |Qy|^2 - sum_g y_g' Q_gg M_gg^-1 (My)_g ] / r,

{pstd}
where g runs over the matches of the movers and, with controls, over the
stayers, each with all of their observations. Its mean is zero under the
hypothesis and positive otherwise. The standard error comes from KSS's split
samples: the variance of a match is estimated by a product of residuals whose
predictions use different other matches. The p-value is the upper tail of the standard
normal distribution at z = theta / se.

{phang}
{it:Sample.} The leave-out connected set of {cmd:fevc}, formed for every group
by itself under {cmd:equalgroups()}. A firm in the sets of two groups or more
carries restrictions; a firm in one set only keeps an effect of its own. Two
connected parts of equal size are an error. Without controls, only workers
with two matches or more enter; the others say nothing about the restrictions.
With controls, workers with one match and two observations or more enter too
(stayers), since they help to estimate the controls.

{phang}
{it:Number of restrictions.} It is counted from the firms and the connected parts of
the two models, and with controls from the two fits. For two groups it is the number of
common firms less one.

{phang}
{it:Controls} enter both models, and the correction above leaves out whole
matches and whole stayers, controls included. The statistic then has mean zero under the hypothesis for any
coefficients, also with controls that differ between the groups, as year effects by
group. Removing the controls from the outcome first, with coefficients estimated on
the same data, does not have this property. A control that the firm effects absorb in one model only takes the place of a restriction; where
that cannot be decided, the command stops. It also stops where a control rests on
one match, or a combination of the controls on one stayer: the other
observations do not identify it.

{phang}
{it:Estimated coefficients in the variance.} The variance takes the estimated
coefficients of the controls as known. This is an approximation, and where a
control rests on few movers the standard error can be too small. The output
has the largest share of one direction of the controls in one worker. Year
effects, year effects by group, age and occupations had shares below 0.1 in
simulated panels. Above 0.1 the command simulates standard normal outcomes and
compares the variance estimate with estimated and with known coefficients. Where
the ratio is below one it divides the variance by it and says so. The ratio is
exact only for normal errors of equal variance under the hypothesis; otherwise
it is a rough correction, and a control that rests on a handful of movers is
better left out or combined with others.

{phang}
{it:Pairs of units.} Some pairs of matches use each other in their
predictions and have no product with the right mean. {cmd:pairrule(made)}, the
default, makes other predictions for such a pair. {cmd:pairrule(kss)} follows
KSS's supplement, for comparison with published statistics; its variance is
larger on average.

{phang}
{it:Units with one prediction.} Some matches can be predicted only once from
other matches. They enter with one square, which is too large on average: that
of the residual from this prediction, or, where it is expected to be smaller,
that of the difference between the match and the worker's other matches. The
expectation comes from units that do not depend on the match, so the choice
does not bias the variance downwards.

{phang}
{it:A variance estimate that is not positive} is replaced by its first term,
which leaves out the products of pairs, as in KSS's replication code. Where
that is not positive either, a bound with one square for every unit replaces
both. The output says so, and {cmd:r(replaced)} is 1 or 2.

{phang}
{it:No test.} The command reports the statistic but no z and p-value, with the
reason in the output and in {cmd:r(withheld)}, where no estimate of the variance
is positive; where the outcome is so nearly a sum of worker and firm effects
that the statistic is rounding error; and where the variance cannot be corrected
for the estimated controls.

{title:What the test assumes}

{pstd}
Errors are independent across workers and across the matches of a worker.
Within a match of a mover they may depend on each other in any way, and so may
all errors of a stayer. There are many restrictions, of
which no match carries a large part. The normal distribution is an approximation for large
r, and the command says so for fewer than 10 restrictions. With controls the
variance is an approximation as well (see {it:Estimated coefficients in the variance}).

{pstd}
In simulations on eight panels with 11 to 74 restrictions and seven error
distributions the test at 5 percent rejected a true hypothesis in 1.5 to 5.0
percent of the draws, 3 percent on average. This is not a general property.
The size of the test is not guaranteed. The normal distribution itself is an approximation: in designs
of three movers per firm, one of them with a far higher wage and larger errors, a true
hypothesis was rejected in 8 percent of the draws, although the variance was
too large on average; on the simulated panels the rate with the true variance in
place of the estimate is 5 to 7 percent. When a handful of rare shocks of one sign
carry almost all of the error variance, and their sign differs from firm to
firm, a true hypothesis can be rejected far too often, and neither r nor the
diagnostics of the output show it.

{pstd}
The outcome is taken net of the sample mean, which holds the errors of all
units. This leaves a term of order 1/N in the mean of theta, at most 0.0002 of
its standard deviations on simulated panels.

{pstd}
Not offered: a p-value from the chi-square distribution or with a variance
estimated under the hypothesis, which can reject a third of true hypotheses
or have no power; general restrictions; and weights.

{title:Numerical error}

{pstd}
On a panel with at most 2,000 firm levels and workers with three matches or more, and at most
10,000 units, nothing is random (unless more than two million pairs of units need a correction, of
which a sample is then drawn; the simulations for estimated controls have a fixed seed of their own, and the output
states their numerical standard error). On a larger one the leave-out corrections and parts of
the variance come from {cmd:probes()} random projections and
{cmd:inferencedraws()} draws. Units of which the controls take much are solved for
exactly, so that a deletion that a control makes impossible is refused with every seed. The output states the numerical standard error of the statistic and of its
standard error. Repeating a test with another {cmd:seed()} moves the result by about as much. The
result does not depend on the number of threads or on the order of the observations.

{pstd}
The standard error, and with it z and p, does depend on the values of {cmd:worker()} and {cmd:firm()}, also
where nothing is random. Each unit is predicted twice from other units along short paths, and the order of
the identifiers decides between paths of equal length. Every numbering gives a valid variance estimate, but not
the same one, and the numerical standard error does not contain the difference. On eight
simulated panels with 300 to 5,500 units and workers and firms numbered at random, the standard error had a
standard deviation over the numberings of 6 to 24 percent of its mean, on the larger panels as on the small ones;
the statistic itself did not change. When p is close to the level of the test, renumber the workers and firms at
random and repeat it, and report all of the results.

{pstd}
{opt predictionsets(#)} averages the variance over {it:#} choices of these paths, from 1 (the default) to 16: that of
the identifiers and further ones after random renumberings of workers and firms with the seed
{opt predictionseed(#)}. An estimate that is not positive is replaced for each choice by itself, before the average, and
{cmd:r(replaced_sets)} counts these choices. With eight choices the standard deviation above was 2 to 5 percent on four
panels where it is 6 to 13 with one, and the output states how much one choice alone moves the standard error. The test then
rejects fewer true hypotheses, 5.0 percent instead of 8.0 in the design named above, but it also finds fewer false ones
where many estimates are not positive: on sparse networks the power fell from 25 to 20 percent on average. The
average is therefore not the default. Choose the number before looking at the results.

{title:Examples}

{phang2}{cmd:. fevc, simulate_data(ex1) clear}{p_end}
{phang2}{cmd:. generate byte group = mod(worker_id, 2)}{p_end}
{phang2}{cmd:. fevc_test log_wage, worker(worker_id) firm(firm_id) equalgroups(group)}{p_end}
{phang2}{cmd:. fevc_test log_wage, worker(worker_id) firm(firm_id) equalgroups(group) controls(productivity i.period)}{p_end}
{phang2}{cmd:. generate int class = mod(firm_id, 50)}{p_end}
{phang2}{cmd:. fevc_test log_wage, worker(worker_id) firm(firm_id) equalwithin(class)}{p_end}

{title:Stored results}

{pstd}{cmd:fevc_test} stores in {cmd:r()} and leaves {cmd:e()} as it is.

{synoptset 24 tabbed}{...}
{p2col 5 24 28 2: Scalars}{p_end}
{synopt:{cmd:r(theta)}}statistic{p_end}
{synopt:{cmd:r(r)}}number of restrictions{p_end}
{synopt:{cmd:r(se)}}standard error of the statistic{p_end}
{synopt:{cmd:r(z)}, {cmd:r(p)}}z and its upper-tail p-value{p_end}
{synopt:{cmd:r(variance)}}variance of the statistic{p_end}
{synopt:{cmd:r(control_share)}}with controls: largest share of one direction of the controls in one worker{p_end}
{synopt:{cmd:r(design_ratio)}}with a share above 0.1: mean variance estimate with fitted over that with known coefficients, from simulations; missing otherwise{p_end}
{synopt:{cmd:r(design_error)}, {cmd:r(design_draws)}}its numerical standard error, and the number of outcomes simulated{p_end}
{synopt:{cmd:r(se_unadjusted)}}with controls: standard error before the variance is divided by a design ratio below one{p_end}
{synopt:{cmd:r(replaced)}}0: the estimate; 1: its first term; 2: a bound; with several choices of the prediction sets the largest of theirs{p_end}
{synopt:{cmd:r(replaced_sets)}}number of these choices with a replaced estimate{p_end}
{synopt:{cmd:r(gain)}, {cmd:r(correction)}}theta = gain / r - correction{p_end}
{synopt:{cmd:r(theta_error)}}numerical standard error of the statistic{p_end}
{synopt:{cmd:r(variance_error)}}numerical standard error of the variance{p_end}
{synopt:{cmd:r(rounding)}}size of the rounding error of the statistic; no test where {cmd:r(se)} is below 1,000 times this{p_end}
{synopt:{cmd:r(one_prediction)}}share of units with one prediction, whose variance is bounded{p_end}
{synopt:{cmd:r(largest_gain)}}largest diagonal entry of Q{p_end}
{synopt:{cmd:r(largest_share)}}largest part of one unit in the quadratic part of the variance{p_end}
{synopt:{cmd:r(trace_error)}}trace of Q without controls less its rank{p_end}
{synopt:{cmd:r(N)}}observations in the test{p_end}
{synopt:{cmd:r(N_units)}}units: contrasts of workers with two matches, and matches of workers with more{p_end}
{synopt:{cmd:r(N_matches)}, {cmd:r(N_workers)}}matches and workers{p_end}
{synopt:{cmd:r(N_stayers)}}workers with one match, with controls only{p_end}
{synopt:{cmd:r(N_firms)}}firms{p_end}
{synopt:{cmd:r(N_groups)}, {cmd:r(N_classes)}}groups or classes{p_end}
{synopt:{cmd:r(firms_common)}}firms in the sets of two groups or more{p_end}
{synopt:{cmd:r(firms_only)}}firms in the set of one group only{p_end}
{synopt:{cmd:r(exact)}}1 without random projections{p_end}
{synopt:{cmd:r(exact_ratios)}}with projections: units whose leave-out correction is exact, because the controls take much of it{p_end}
{synopt:{cmd:r(prediction_sets)}, {cmd:r(prediction_seed)}}choices of the prediction sets over which the variance is averaged, and their seed{p_end}
{synopt:{cmd:r(choice_spread)}}standard deviation of the variance over these choices, each with its own replacement; not in {cmd:r(variance_error)}{p_end}
{synopt:{cmd:r(probes)}, {cmd:r(draws)}, {cmd:r(seed)}}settings{p_end}
{synopt:{cmd:r(native_threads)}, {cmd:r(pairs)}, {cmd:r(solves)}, {cmd:r(seconds)}}work of the native backend{p_end}

{p2col 5 24 28 2: Macros}{p_end}
{synopt:{cmd:r(cmd)}, {cmd:r(cmdline)}}{cmd:fevc_test} and the command as typed{p_end}
{synopt:{cmd:r(hypothesis)}, {cmd:r(code)}}{cmd:equalgroups} or {cmd:equalwithin}, and its variable{p_end}
{synopt:{cmd:r(depvar)}, {cmd:r(worker)}, {cmd:r(firm)}, {cmd:r(controls)}}variables{p_end}
{synopt:{cmd:r(pairrule)}}{cmd:made} or {cmd:kss}{p_end}
{synopt:{cmd:r(withheld)}}why no z and p-value are reported, or empty{p_end}

{p2col 5 24 28 2: Matrices}{p_end}
{synopt:{cmd:r(variance_terms)}}terms of the variance estimate{p_end}
{synopt:{cmd:r(variance_errors)}}parts of its numerical standard error{p_end}

{title:Reference}

{phang}
Kline, P., R. Saggio, and M. S{c o/}lvsten. 2020. Leave-out estimation of
variance components. {it:Econometrica} 88(5): 1859{c -}1898.

{title:Also see}

{psee}
{helpb fevc}
{p_end}
