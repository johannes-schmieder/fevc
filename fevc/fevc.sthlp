{smcl}
{* *! version 0.7.0 21dec2026}{...}
{.-}
help for {cmd:fevc} {right:(Johannes F. Schmieder)}
{.-}

{title:Title}

{pstd}
{cmd:fevc} {hline 2} Leave-out bias-corrected variance decompositions
for two-way fixed-effect models

{pstd}
{cmd:fevc} estimates the variance of worker effects, the variance of firm
effects, their covariance, and the variance of their sum. It corrects the
bias that arises because individual fixed effects are estimated with error,
using the method of Kline, Saggio, and Sølvsten (2020). The two dimensions
can also represent other linked groups, such as patients and physicians.
For methodological details, see the {help fevc##reference:companion fevc paper}.

{pstd}
{help fevc##quickstart:Example} | {help fevc##syntax:Syntax} |
{help fevc##options:Main options} | {help fevc##sample:Leave-out sample} |
{help fevc##centering:Outcome centering} |
{help fevc##advanced:Advanced options} | {help fevc##examples:More examples}

{pstd}
Requires Stata 15 or newer (through Stata 19).
On Stata 15, large native projection matrices may require increasing
{cmd:set matsize} within the limits of your Stata edition.

{marker quickstart}
{title:Start with an example}

{pstd}
This example creates 60,000 observations on 10,000 workers and 3,001 firms,
with positive sorting between worker and firm effects. The helper prints
the true variance components before estimation. With the default seeds,
the correction brings the estimates closer to those true values. The output
shows the decomposition, a one-line numerical MCSE and a confidence interval
for each component; {help fevc##postestimation_example:Example 8} shows the
{cmd:estat} commands that give the details.

{cmd}{...}
        preserve
{* example_start - jla_controls}{...}
        fevc, simulate_data(ex1) clear
        fevc log_wage productivity i.period, ///
            worker(worker_id) firm(firm_id)
{* example_end}{...}
        restore
{txt}{...}
{pstd}
{stata fevc_run jla_controls using fevc.sthlp:Click to run this example}
(your data are restored afterward).
{stata viewsource fevc__simulate_data.ado:View the data-generation code}.

{pstd}
With your own data, the basic command is
{cmd:fevc log_wage, worker(worker_id) firm(firm_id)}.
Put additional controls after the outcome, as in the example; Stata
factor-variable notation such as {cmd:i.year} is supported. Controls enter
the regression, but the corrected components concern the worker and firm
effects. Computational settings are selected automatically.

{marker syntax}
{title:Syntax}

{p 8 16 2}
{cmd:fevc} {it:depvar} [{it:controls}]
[{help if}] [{help in}] [{it:weight}],
{cmd:worker(}{it:varname}{cmd:)} {cmd:firm(}{it:varname}{cmd:)}
[{it:options}]

{pstd}
Only frequency weights ({cmd:[fw=}{it:frequency}{cmd:]}) are supported.

  {it:Main options}{col 40}Description
  {hline 76}
    {cmd:worker(}{it:varname}{cmd:)}{col 40}worker identifier (required)
    {cmd:firm(}{it:varname}{cmd:)}{col 40}firm identifier (required)
    {cmd:deletion(match|observation)}{col 40}unit left out; default match
    {cmd:deletionid(}{it:varname}{cmd:)}{col 40}optional match identifier
    {cmd:stayers(both|movers)}{col 40}include eligible stayers or movers only
    {cmd:probes(}{it:#}{cmd:)}{col 40}approximation precision; default 200
    {cmd:centering(none|mean|corrected)}{col 40}outcome centering; default mean
    {cmd:mcse(all|off)}{col 40}numerical MCSE; default all
    {cmd:seed(}{it:#}{cmd:)}{col 40}estimation seed; default 8675309
    {cmd:nolog}{col 40}suppress progress messages
  {hline 76}

{marker options}
{title:Main options}

{phang}
{cmd:worker()} and {cmd:firm()} identify the two fixed-effect dimensions.
Repeated observations of a worker at a firm are allowed; a separate
identifier for each observation is not required.

{phang}
{cmd:deletion(match)}, the default, leaves out an entire worker-firm match
when correcting mover contributions. It allows errors to be correlated
within a match and assumes independence across matches, including different
matches of the same worker. It is not worker-level clustering.
{cmd:deletion(observation)} instead leaves out one observation at a time
and assumes independent errors across observations. Choose this option
according to the dependence in your data.

{phang}
{cmd:deletionid()} is needed only when the blocks of observations whose
errors may be correlated differ from the default worker-firm pairs, for
example when distinct employment spells at the same firm are treated as
independent. Each ID must belong to one worker-firm pair, and the option
applies to match deletion. Errors are assumed independent across IDs;
repeated spells with the same ID remain one block. With {cmd:deletionid()},
a worker counts as a mover when the worker has more than one ID, even if
the IDs share a firm in the model (for example, when small employers are pooled
into one firm group). Without the option, a mover is a worker observed at
more than one firm. Having two IDs does not by itself guarantee that each
deletion leaves the model identified.

{phang}
{cmd:stayers(both)}, the default, includes movers and eligible stayers.
Under match deletion, a stayer has a single match (one {cmd:deletionid()}
value, or one firm by default), so stayer contributions are corrected one
observation at a time. This correction assumes
independent errors across a stayer's observations and is {it:not} robust to
correlation within the stayer's match. Use {cmd:stayers(movers)} for a
decomposition restricted to movers; this changes the estimation sample and
the population described by the estimates. Under observation deletion, all
retained observations are corrected one at a time. In either case, every
deletion must leave the model, including the controls, identified.

{phang}
{cmd:probes()} controls the precision of the default randomized calculation
(the Johnson-Lindenstrauss approximation, JLA). More probes reduce numerical
approximation error but take longer. Start with the default 200; increase it
if the reported numerical MCSE is large relative to the components you wish
to interpret. The numerical MCSE falls with the square root of the number of
probes, so ten times as many probes cut it to about a third.

{phang}
{cmd:mcse(all)}, the default, reports a numerical Monte Carlo standard error
(MCSE) for each of the four main estimates. Holding the data fixed, it
approximates how much the estimates would change if the random directions
used by JLA were drawn again. The numerical MCSE is {bf:not a sampling standard error}:
it excludes the bias that remains with a finite number of probes,
solver and rounding error, and sampling uncertainty. Under
{cmd:centering(mean)} it treats the observed outcome mean as fixed; under
{cmd:centering(corrected)} it also treats the added centering adjustment as
fixed and so excludes the numerical uncertainty in that adjustment (see
{help fevc##centering:Outcome centering}). Exact calculation reports an MCSE
of zero. If the diagnostic cannot be computed reliably, the MCSE is withheld
(missing) while the point estimates remain valid; the raw numerical
covariance is kept when it was computed.

{phang}
{cmd:mcse(off)} skips this calculation; the MCSE results are then missing,
not zero. {cmd:numericalmcse()} is accepted as a synonym for {cmd:mcse()};
specifying both is an error. The developer option {cmd:mcse(conditional)}
reports a narrower diagnostic that holds the leverage directions fixed.

{phang}
The numerical MCSE is also reported alongside {cmd:project()} and the
standard errors of the components, but it describes only the four main
point estimates. It is not computed for projection coefficients, component
standard errors or confidence intervals, and it is never posted as
{cmd:e(V)}. The main display shows it in one line under the decomposition
table, for example

{p 8 10 2}{txt}Numerical MCSE (200 projections): worker .00043  firm .00020  cov .00027
sum .00025; at most 8% of a standard error.{p_end}

{phang}
where "projections" are the probes of {cmd:probes()} and the last clause
divides each MCSE by the standard error of its component (the normal-form
standard error for a component reported with the q = 1 interval); without
standard errors, as with {cmd:inference(none)}, the clause is left out, and
with exact calculation the line says that there is no numerical MCSE. When
the MCSE exceeds 10% of a standard error, the display names the components
and suggests rerunning with more probes, for example {cmd:probes(2000)} or
more: more probes reduce this error. {cmd:estat diagnostics} shows its
method, status and availability, the conditional values and what the MCSE
leaves out.

{phang}
{cmd:seed()} makes the randomized calculation reproducible within the
selected backend. The default is 8675309. The Mata and Rust backends use
different random-number generators, so the same seed need not give identical
estimates in both. Estimation restores the caller's random-number state.

{phang}
{cmd:nolog} hides progress messages while retaining the final results. By
default the command shows only its results; {cmd:verbose} adds live
progress (see {help fevc##advanced:Additional output}).

{marker sample}
{title:Which observations are used? The leave-out sample}

{pstd}
The correction requires enough connections between workers and firms for
the model to remain identified when a match or observation is removed.
{cmd:fevc} starts from complete cases satisfying your {cmd:if}/{cmd:in}
restrictions, selects a largest connected component, and removes observations
that do not meet its leave-out requirements. Merely restricting the data to
a connected component beforehand need not be sufficient.

{pstd}
Under default match deletion, the command first constructs the retained
mover sample and then adds eligible stayers: workers with a single match
in your data (one {cmd:deletionid()} value, or one firm by default),
employed at a retained firm, and with at least two observations (counting
frequency weights). Movers removed during sample
construction are not reclassified as stayers. All eligibility and
observation counts use the requested {cmd:if}/{cmd:in} sample; observations
outside it never enter {cmd:e(sample)}. Controls must also remain identified
under the requested deletions; if that cannot be established, the command
reports a failure.

{pstd}
The decomposition describes the {bf:retained sample}, which can differ from
your original data. The output reports sample counts. Use {cmd:estat sample}
to inspect exclusions and {cmd:e(sample)} to identify retained observations:

{phang2}{cmd:. estat sample}{p_end}
{phang2}{cmd:. generate byte fevc_sample = e(sample)}{p_end}

{marker output}
{title:Reading the results}

{pstd}
The main table shows the uncorrected (plug-in) estimate, estimated bias,
corrected estimate, and corrected share of outcome variance:

{p 8 12 2}
KSS corrected = plug-in - estimated bias

{pstd}
The sorting row is {bf:twice the worker-firm covariance}, so the worker
variance, firm variance, and sorting contribution add to the total
worker-firm variance. {cmd:estat decomposition, full} also shows the raw
covariance. Negative corrected variances can occur in finite samples;
covariance and sorting may be negative. Shares need not lie between 0 and
100 percent.

{pstd}
With controls, this total concerns the two fixed effects; it is not a
bias-corrected decomposition of the controls or the full model's R-squared.
By default the command also reports a
{help fevc##se:confidence interval for each of the four components}, with a
standard error where the estimate is close to normal, and posts their
covariance as {cmd:e(V)} when all four are. The standard errors are
repeat-measurement ones; {cmd:inference(split)} asks for split-sample ones
instead, which come without {cmd:e(V)}. They rest on assumptions that the point estimates do not need;
read {help fevc##se:what the two methods are} and
{help fevc##assumptions:what they assume} before reporting them.
{cmd:inference(none)} gives point estimates only.

{pstd}
The table of the components has the same columns whatever
{cmd:inference()} says: the estimate, the standard error (blank for a
component with the q = 1 interval, which has none), the interval at the
{cmd:level()} confidence level, which interval it is ({cmd:normal} or
{cmd:q = 1}, marked {cmd:*} when {cmd:inference(highrank)} or
{cmd:inference(q1)} requested it), and the lead share, the share of the
component's estimated sampling variance carried by its leading direction
({cmd:>100%} when this ratio of two estimates exceeds one; {cmd:.} for the
variance of the sum, to which the rule does not apply). The heading states
the rule or the request, and a few lines below the table say whether
{cmd:e(V)} is posted. The display shows no p-values; when {cmd:e(V)} is
posted, {cmd:test} and {cmd:lincom} give them ({cmd:inference(split)}
posts none; see {help fevc##split_V:below}). {cmd:estat inference} shows
both intervals of every component, why it received the one reported, the
leading direction and the method.

{marker centering}
{title:Outcome centering}

{pstd}
{cmd:centering()} controls how the outcome enters the bias correction. The
fitted coefficients, residuals, plug-in components, retained sample, weights
and deletion units are the same under all three settings. In point
estimation, only the estimated bias, and hence the corrected estimate,
changes; centering also changes the standard errors of {cmd:project()} and
of the components. The {cmd:corrected} row of {cmd:e(results)}
always holds the final leave-out estimate, whatever the setting. The
default is {cmd:mean} for both exact and JLA calculation.

{phang}
{cmd:centering(mean)}, the default, subtracts the mean outcome of the
retained sample before computing the bias correction. Centering can make
the correction considerably more precise, particularly when the outcome
mean is far from zero, although it is not better in every case. Because the
sample mean depends on the same errors as the correction, it can introduce
a bias when error variances differ across observations. The mean counts frequency
weights but {bf:not} {cmd:targetweight()} or {cmd:projectweight()}. With
{cmd:nuisance(fixedoffset)}, it is taken after subtracting the fitted
controls. Centering adds only the calculation of one mean.

{phang}
{cmd:centering(none)} uses the uncentered estimator of the published KSS
article. Because the KSS Matlab package centers the outcome, {cmd:none} does
not reproduce that package. With {cmd:nuisance(fixedoffset)} and controls
this estimate depends on the level of the controls: a calendar year and the
year counted from one give different estimates, and standard errors that can
differ many times over, whatever {cmd:inference()} is. With
{cmd:nuisance(joint)} neither depends on it.

{phang}
{cmd:centering(corrected)} keeps the centering and adds an adjustment for
the bias from estimating the mean. With exact calculation and jointly
estimated controls, this restores exact unbiasedness under the model's error
assumptions; the adjustment need not reduce mean squared error. It applies
to point estimates only. With exact calculation it
solves one additional linear system. With JLA it splits the existing probes
into two halves, so {cmd:probes()} must be even and at least 4; no extra
probes are drawn. For a small problem where the adjustment matters, use
{cmd:algorithm(exact) centering(corrected)}.

{pstd}
With {cmd:centering(corrected)} and JLA, the reported MCSE and numerical
covariance are those of {cmd:centering(mean)} for the same call and probes.
{bf:They exclude numerical uncertainty in the centering adjustment.}
The developer diagnostic {cmd:mcse(conditional)} follows the same convention.
With {cmd:mcse(off)}, the diagnostics are missing even in exact mode, but
the corrected point estimate is still computed.

{pstd}
Projections accept {cmd:mean} (the default) and {cmd:none}, but not
{cmd:corrected}; requesting {cmd:corrected} with {cmd:project()} stops the
command before estimation. For projections, centering changes the standard
errors but not the coefficients. The
{help fevc##se:standard errors of the components} accept all three
settings. Their simulated noise is centred as the outcome is, so the
estimated mean needs no separate approximation; under {cmd:corrected} they
are those of the mean-centred estimate and treat the small
corrected-centering increment as fixed. A failed centering calculation
returns an error and never switches to another setting.

{pstd}
{cmd:e(centering)} and {cmd:e(mcse_centering)} record the choice and the
MCSE convention. With component inference, {cmd:e(inference_centering)} and
{cmd:e(inference_mean_omitted)} also record the inference convention. The
{browse "https://github.com/johannes-schmieder/fevc/blob/main/fevc/docs/CENTERING.md":centering guide}
({cmd:fevc/docs/CENTERING.md} in the source repository) gives the formulas,
timing evidence and complete restrictions.

{marker postestimation}
{title:Postestimation display}

  {it:Command}{col 40}What it shows
  {hline 76}
    {cmd:fevc}{col 40}the results again, from {cmd:e()}
    {cmd:estat decomposition}{col 40}main decomposition table
    {cmd:estat decomposition, full}{col 40}raw covariance, shares, and model fit
    {cmd:estat sample}{col 40}retained sample and exclusions
    {cmd:estat computation}{col 40}selected computation settings
    {cmd:estat diagnostics}{col 40}numerical, MCSE and resource diagnostics
    {cmd:estat inference}{col 40}standard errors of the components in detail
  {hline 76}

{pstd}
{cmd:estat inference} shows, for each component, the estimate, the
normal-form standard error and normal interval, the q = 1 interval with
its curvature and critical value, the interval reported and why (the lead
share against the rule's 10%, or a variance estimate that is not positive),
the lead share, the two largest eigenvalues of the target, KSS's Lindeberg
statistic (the largest squared weight of one deletion unit in the leading
direction), the effective rank and whether the search for the direction
converged; then the method and its assumptions, and the warnings that
apply. It names the method and the request. After split-sample standard
errors it also shows the parts of every variance estimate. After a fit without
standard errors it says why there are none.
{help fevc##postestimation_example:Example 8} shows the three detailed
displays.

{marker advanced}
{title:Advanced options}

{pstd}
{bf:Most applications can leave these at their defaults.} The options below
support alternative estimands, inference, or specialized computation.
Change statistical options for a substantive reason; changing a numerical
setting does not resolve an identification or dependence problem.

{dlgtab:Alternative weighting and control treatment}

  {it:Option}{col 40}Description
  {hline 76}
    {cmd:targetweight(}{it:varname}{cmd:)}{col 40}weights for the variance components
    {cmd:nuisance(joint|fixedoffset)}{col 40}control treatment; default joint
  {hline 76}

{pstd}
Positive integer {cmd:fweight}s represent repeated observations and affect
the regression. {cmd:targetweight()} instead determines how retained rows
contribute to the variance components, and so the population the
decomposition describes. By default, target weights equal frequency weights
(or one without weights). Explicit target weights are the total weight of
each stored row and are {bf:not multiplied by frequency weights}.

{pstd}
{cmd:nuisance(joint)} re-estimates the control coefficients in each
leave-out calculation. {cmd:nuisance(fixedoffset)} estimates the controls
once, subtracts their fitted contribution, and then treats it as known.
This is a conditional convention for the point estimates, not joint
leave-out estimation. Split-sample standard errors can be too small under it
where a control rests on few matches ({help fevc##assumptions:condition 4}).
Controls must be identified; ordinary collinear
controls are not silently dropped. See the
{browse "https://github.com/johannes-schmieder/fevc/blob/main/fevc/docs/ESTIMATOR_CONTRACT.md":estimator reference}.

{marker inference}
{dlgtab:Component inference}

  {it:Option}{col 40}Description
  {hline 76}
    {cmd:inference(auto|none)}{col 40}standard errors; default auto
    {cmd:inference(split)}{col 40}split-sample standard errors
    {cmd:inference(model)}{col 40}repeat-measurement standard errors
    {cmd:inference(highrank|q1)}{col 40}repeat-measurement, interval fixed
    {cmd:inferencemodel(repeat_measurement)}{col 40}names the variance model; see below
    {cmd:stayernoise(bound|independent)}{col 40}stayers under split; default bound
    {cmd:twomatch(bound|symmetric)}{col 40}two-match workers under split; default bound
    {cmd:combinations(}{it:list}{cmd:)}{col 40}standard errors of combinations, the
{col 40}correlation and the shares, under split
    {cmd:sensitivity}{col 40}diagnostics for what split bounds
    {cmd:predictionsets(}{it:#}{cmd:)}{col 40}choices of the prediction sets averaged
{col 40}under split, 1 to 16; default by size
    {cmd:predictionseed(}{it:#}{cmd:)}{col 40}seed of these choices; default 1
    {cmd:inferencedraws(}{it:#}{cmd:)}{col 40}pseudo-noise draws; default 8
    {cmd:level(}{it:#}{cmd:)}{col 40}confidence level; default 95
    {cmd:inferenceseed(}{it:#}{cmd:)}{col 40}inference seed; default 8675309
  {hline 76}

{marker se}{...}
{pstd}
{bf:Standard errors and intervals (the default).} {cmd:fevc} reports a
confidence interval for each of the four components and, where an estimate
is close to normal, its standard error. The default, {cmd:inference(auto)},
computes {help fevc##model:repeat-measurement standard errors}, as in
release 0.6.1, and decides, component by component, between the normal
interval and the q = 1 interval described below. When every component
receives a normal interval, the covariance of the components is posted as
{cmd:e(V)}, so {cmd:lincom} and {cmd:test} work. The default does this
whenever the request can carry it and otherwise returns point estimates
with a one-line reason; it never changes the backend, algorithm or solver
route you selected, and if the calculation that carries the standard
errors stops, the command runs once more without them so that the point
estimates are always returned. {cmd:inference(none)} turns them off.
{cmd:inference(model)} names the same method and gives the same results.
{help fevc##split:Split-sample standard errors} are new and optional:
{cmd:inference(split)} asks for them. {cmd:estat inference}
names the method and the request, and {cmd:e(inference_model)} is
{cmd:repeat_measurement} or {cmd:split_sample}.

{pstd}
{it:The two methods.} Split-sample standard errors are those of Kline,
Saggio and S{c o/}lvsten (2020): the variance of each component is
estimated without a model of the error variances. The expectation of each
variance estimate is at least the sampling variance of its component
({browse "https://github.com/johannes-schmieder/fevc/blob/main/fevc/docs/split_panel/panel_split_note.pdf":method note})
for the estimate with exact leave-out ratios and wages centered at a fixed
number, with known coefficients of the controls and independent errors of any
distribution with finite fourth moments. The command centers at the sample
mean, estimates the coefficients and, on larger panels, projects the leave-out
ratios. These steps are approximations: small where no worker or firm carries a
large part of the estimate, and without a proof. Under
{help fevc##twomatch:twomatch(symmetric)} the worker variance and the sum
also need errors with zero third moments and a fourth moment of at least three
times the squared variance, as normal errors have. All this is about the expectation
of the variance estimate and is not a coverage guarantee. By default it needs
independent matches only: a worker's observations at one firm may depend on
each other ({help fevc##stayernoise:stayernoise()}). Units that the network
does not let the method split enter through a bound, so these standard
errors are usually larger than the repeat-measurement ones, most so on
sparse networks and for the worker variance and the covariance. Each of
the four variances is bounded on its own, and no {cmd:e(V)} is posted
({help fevc##split_V:below}). On large data the command takes 10
to 17 per cent longer with them than with repeat-measurement standard
errors, and it can need up to about one and a half times the memory on
networks where every record is a mover's.
Repeat-measurement standard errors fit a model of the error variances for
the units that have no repeat measurement. Their intervals are shorter and
as good as that model, their covariance matrix satisfies the adding-up
identity of the components, and they are available on every route listed
under {help fevc##availability:Where it is available}.

{pstd}
{it:When} {cmd:inference(split)} {it:carries them.} Split-sample standard
errors are available on the native backend with every {cmd:algorithm()}
({cmd:algorithm(exact)} and {cmd:algorithm(auto)} need
{cmd:preconditioner(auto)} and {cmd:batch(auto)}, the defaults), with
{cmd:stayers(both)} or {cmd:stayers(movers)}, and without weights,
{cmd:targetweight()}, {cmd:deletionid()} or {cmd:project()};
{cmd:rng(stata)} and {cmd:engine(compressed)} do not carry them either.
Under {cmd:deletion(match)}, the default, that is all. Under
{cmd:deletion(observation)} every observation is a unit, and they also
need {cmd:nuisance(joint)} and every mover match (a mover's observations
at one firm) to have one observation, as on a two-year panel with one
observation per worker and year. The command checks this on the
estimation sample before the network is pruned, before the native
calculation starts. On such data both deletion modes keep the same sample;
their split-sample standard errors agree to rounding where both list the
units alike (the stayers' identifiers above the movers', and no two equal
observations of one stayer), and otherwise only up to the noise of the
random projections, as with real two-year data in which a stayer's wage
repeats and no control varies over time. The draws are used in pairs and the numerical error is
measured across the pairs, so {cmd:inferencedraws()} must be even and at
least 4; another value stops the command with return code 198. Without
the native plugin, or with one built before them, there are none. For
any request that does not carry them, {cmd:inference(split)} returns the
point estimates with a one-line reason; it never reports another kind of
standard error in their place. Two further cases are found only when the
calculation starts, so the command first prints the error of the attempt
that stopped and then runs once more without standard errors. One is a
request that the native backend hands to the Mata backend:
{cmd:probeorder()} or {cmd:wallseconds()} with {cmd:stayers(both)} and
{cmd:preconditioner(diagonal)}, {cmd:preconditioner(cmg)} or a
{cmd:batch()} width. The other is a {cmd:memory_gib()} budget: the
split-sample calculation needs more memory than the repeat-measurement one
and can stop under a budget that the other runs under. When
{cmd:memorycheck(error)} refuses it by its forecast, a note replaces the
error and the reason says that the standard errors need more memory than
{cmd:memory_gib()} allows. The same happens on a network whose moves have
very long detours only, as on a ring of many hundred firms: planning the
predictions would take too much work, and the reason says that the standard
errors need more planning work than allowed. The limit does not depend on the
outcomes, and no prediction is shortened to stay within it.

{pstd}
{it:The other requests.} {cmd:inference(model)} reports
repeat-measurement standard errors in the same way as the default: these,
or point estimates with a reason. {cmd:inferencemodel(repeat_measurement)}
names the variance model of that method: with {cmd:inference(auto)},
{cmd:inference(model)}, {cmd:inference(highrank)} and {cmd:inference(q1)}
it may be omitted, and it cannot be combined with {cmd:inference(split)}:
the command stops with return code 198.
{cmd:inference(highrank)} and {cmd:inference(q1)} use the
repeat-measurement method but fix the interval instead of choosing it
component by component (see below), and they are strict: the command stops
if the standard errors cannot be computed.

{marker model}{...}
{pstd}
{it:Repeat-measurement standard errors: the variances.} Deletion units
that share a worker and a firm are
independent repeat measurements of one mean, so their error variance is
estimated by their own
sample variance, with no model linking them to other workers. Under
{cmd:deletion(match)} these are the observations of a stayer, and a mover's
collapsed match has no repeat measurement; under {cmd:deletion(observation)}
every match with two or more observations has them. The remaining units
receive a fitted model, a scale that depends on the ranks of leverage and
match size times a quadratic in the standardised estimated worker and firm
effects, both fitted to leave-out variance products. The covariance is the
KSS high-rank form with these variances: its part linear in the errors comes
from the influence of every unit, and its part quadratic in them from
simulated noise with these variances, passed through exactly the
calculation applied to the data. A closed-form term is added for the pairs
of units of one repeat-measurement set. The covariance is reported as
computed, without truncation.

{marker rule}{...}
{pstd}
{it:One interval per component.} With either method the command also
finds, for every component, the direction of the worker-firm network along
which the estimate is
most sensitive (the eigenvector of largest absolute eigenvalue), and what
the estimate looks like along it. When no direction matters much, the
estimate is close to normal and its interval is the estimate plus or minus
1.96 standard errors (at the default {cmd:level(95)}). When one direction
carries much of the sampling variance, as with a bottleneck between two
parts of the network, the estimate is not close to normal; the interval is
then the q = 1 interval of Kline, Saggio and S{c o/}lvsten (2020, Section
7.1), which need not be symmetric, and the component has no standard error.
Under {cmd:inference(auto)}, {cmd:inference(split)} and
{cmd:inference(model)} a component receives the q = 1 interval when its
leading
direction carries more than 10% of the estimated sampling variance or when
the variance estimate is not positive, and the normal interval otherwise;
the variance of the sum always keeps the normal interval. {cmd:e(V)} is
posted only when every component has a normal interval, and never by
{cmd:inference(split)}; the display shows
which interval each component received and its lead share,
{cmd:estat inference} says why, and {cmd:e(inference_intervals)} holds both
intervals of every component. The lead share is computed with the standard
errors of the method in use, so the two methods can give a component
different intervals on the same data.

{pstd}
The two overrides fix the interval for every component.
{cmd:inference(q1)} reports the q = 1 interval for every component that has
one, the variance of the sum included, and the normal interval for any
other, so it posts {cmd:e(V)} only if no component has a q = 1 interval.
{cmd:inference(highrank)} reports the normal interval and standard error of
every component and posts {cmd:e(V)} whenever the estimated covariance
allows it, so {cmd:test} and {cmd:lincom} work whatever the leading
directions. It still finds the leading directions, so that its display
shows the lead shares and how many components the lead-share rule would
report with the q = 1 interval; where one direction dominates, the normal
intervals can under-cover. Its intervals and {cmd:e(V)} do not depend on
the search: if the search stops, the command says so and runs once more
without it, with the same results and no lead shares, and a direction the
search did not resolve shows no share either. {cmd:estat inference} also shows the effective
ranks and warns when one is low. Examples
{help fevc##highrank_example:6} and {help fevc##q1_example:7} show both
overrides and how to read their results.

{marker split}{...}
{pstd}
{it:Split-sample standard errors in detail.} The variance of each
component is estimated without a model of the error variances, as in
Kline, Saggio and S{c o/}lvsten (2020). The table,
{cmd:e(inference_intervals)}, {cmd:e(inference_leading)} and the interval rule
are those of the repeat-measurement method. There is no {cmd:e(V)}; see
{help fevc##split_V:below}. A variance estimate that is not positive
is replaced by its first term or, if that is not positive either, by a
larger bound, and the line under the table names the component. Under
{cmd:stayernoise(bound)} this rule looks at the movers' part of the estimate
alone, and the stayers' part is added afterwards. A component whose estimate
is not positive under {cmd:stayernoise(independent)} and
{cmd:twomatch(symmetric)} receives the q = 1 interval when it exists,
whatever the two options are, and otherwise keeps the normal interval with
the reported variance.
{cmd:e(split_panel)} holds, for each component, the estimate, the three
parts of its first term, the pair sum, the bound, whether the estimate was
replaced, and its numerical error;
{cmd:e(split_panel_design)} describes the pairs of units and the time spent.
{cmd:estat inference} shows both. The pass uses six solves per draw where
the repeat-measurement one uses
four, four for each of 8 to 40 units whose part is computed exactly
because their noise would dominate, and 24 for the numerical error.

{pstd}
{it:Numerical error.} A split-sample standard error changes somewhat with
{cmd:seed()} and {cmd:inferenceseed()}. Its variance estimate rests on the
random projections of the point estimate, on pseudo-noise draws and on a
sample of pairs of units; the reported numerical error estimates the main
parts of this. It leaves out some interactions, such as a variance estimate
that another seed would have replaced, and can be too small where the outcomes
of a few workers are extreme. Repeating the command with another seed is the
direct check. For the correlation and the shares it takes the weights of the components as
given, although they are computed at projected point estimates and move with
the seed too. It is itself an estimate, from the spread over eight groups of the
projections and over the pairs of draws, and can be off by half on a small
panel. The command names the components whose standard error has a numerical
error above 5 percent, which changes the coverage of a 95 percent interval
by about one point; larger {cmd:probes()} and {cmd:inferencedraws()} reduce
it. It is separate from the numerical MCSE, which is that of the point
estimate. It does not contain the dependence on the numbering of workers
and firms, described next.

{marker split_numbering}{...}
{pstd}
{it:Numbering of workers and firms.} A split-sample standard error also depends
on the values of {cmd:worker()} and {cmd:firm()}. The outcome of a match is
predicted twice from other matches, along short paths through the network. Where
several paths are equally short, the order of the identifiers decides which are
taken, as in the estimator of Kline, Saggio and S{c o/}lvsten. Every numbering
gives a valid variance estimate, but not the same one: the difference is noise of
the estimator from an arbitrary choice.

{pstd}
On small and medium panels the command averages the variance estimates over
several such choices, the one of the identifiers and further ones after random
renumberings of workers and firms: 8 where the leave-out ratios are exact (see
{it:Small panels} below), 2 on other panels with at most 5,000 moves, and 1 on larger ones.
Every match of a worker with three matches or more is a move, and a worker with two
matches is one.
{opt predictionsets(#)} sets the number, from 1 to 16, and {opt predictionseed(#)}
the seed of the further choices, which no other seed and no outcome affects;
{cmd:predictionsets(1)} takes the choice of the identifiers alone. The part of the
dependence that comes from the choice falls like one over the square root of the
number and does not vanish. On simulated panels of 300 and 1,500 workers over six years
renumbering moved the standard error of the firm variance by 27 and 10 percent
with one choice (a standard deviation) and by 7 and 2 percent with eight; on two
panels of 2,400 and 5,000 workers with projections by 5 and 3 percent with one and 4 and 2
with two. More choices take more time: a call on these panels took
5 to 10 percent longer with two and 20 to 70 percent with eight. {cmd:estat inference} shows
the standard deviation of the standard errors over the choices, and what is left in the
average. It is not part of the numerical error. An average is less often
replaced by a larger bound than one estimate, so standard errors are on average
slightly smaller. {opt predictionsets()} and {opt predictionseed()} cannot be combined with
another {cmd:inference()}.

{pstd}
With one choice the dependence is largest for the firm variance and the
covariance. In simulations with workers and firms numbered at random the
standard error of the firm variance had a standard deviation over the numberings
of about 20 percent of its mean with 300 movers, 6 percent with 2,400 movers over two
years and 5 percent with 3,300 over six. These are medians over the simulated outcomes; for some
outcomes it was 60 to 90 percent on the small panels and 24 percent on the third. The
reported interval can change between normal and q = 1. Under the default options the
standard errors of the worker variance and of the sum moved by at most 3 percent, but by
10 to 13 percent on a small panel in which no worker had exactly two matches. In
these simulations the dependence was smaller on the larger panels; no rate is
established. To see it on your data, renumber the
workers and firms at random and estimate again. The order of the
observations in the data has no effect.

{pstd}
{it:Small panels.} With at most 2,000 coefficients (workers, firms less one,
and controls) and at most 10,000 deletion units the leave-out ratios behind
split-sample standard errors are exact, not from random projections. The
standard errors then do not change with {cmd:seed()}, {cmd:inferenceseed()}
or {cmd:probes()}, and their numerical error is zero, unless more than two
million pairs of units of one kind need a correction, of which a sample is then
drawn; the numerical error then holds the noise of the sample. They still depend on the
{help fevc##split_numbering:numbering of workers and firms}. Under
{cmd:algorithm(jla)}, the default, the point estimate keeps its projections
and its numerical MCSE, and a q = 1 interval keeps a
simulated critical value. A value given in {cmd:exact_limit()} replaces the
2,000 here; {cmd:exact_limit(2)} gives the projections on every panel.

{pstd}
With {cmd:algorithm(exact)}, and with {cmd:algorithm(auto)} on a panel within
{cmd:exact_limit()}, the point estimate is exact as well, the same as with
{cmd:inference(none)}, and the intervals are centred at it. Nothing then
depends on a seed except the simulated critical value of a q = 1 interval,
the start of the search behind that interval, and the sample of pairs of
matches on a panel with more than two million of a kind. The split-sample
standard errors come from the same calculation as under {cmd:algorithm(jla)},
which runs beside the exact one, and those of the components are the same
numbers for the same call and seed (the correlation and the shares take their
weights from the exact estimates); on a panel with more than 10,000 deletion
units its leave-out ratios are projected, while the point estimate stays
exact, and {cmd:estat inference} shows their numerical error. For example, on
the data of Example 2:

{p 8 12 2}{cmd:. fevc, simulate_data(ex2) clear}{p_end}
{p 8 12 2}{cmd:. fevc log_wage, worker(worker_id) firm(firm_id) algorithm(exact) inference(split)}{p_end}

{marker stayernoise}{...}
{pstd}
{it:Stayers.} {opt stayernoise(bound|independent)} says what split-sample
standard errors assume about the observations of a stayer, a worker with one
firm. The default, {cmd:stayernoise(bound)}, assumes nothing: the errors of one
job may depend on each other in any way, as they may within a mover's match
under {cmd:deletion(match)}. Each stayer then adds
the square of the change of the estimate when the stayer's outcomes are
replaced by a value that does not depend on them, the firm's effect plus
the average effect of the other workers, with controls plus their fitted
part, all fitted to the other observations. The mean of this sum is at least
what the stayers add to the sampling variance, with or without controls.
Fitted controls also
affect the movers' part, under either value of the option: where a few stayers
carry much of the variation of a control it is not a bound given the
stayers' outcomes. A line under the table warns when one stayer or one match holds
more than 10 percent of it ({cmd:control_share} in
{cmd:e(split_panel_design)}). The option widens
the standard errors of the worker variance and the sum, and to a smaller
extent that of the covariance. Without controls stayers add next to nothing to
the firm variance; with controls they add through the fitted
coefficients, usually little, but much where a control varies mostly among
stayers.
{cmd:stayernoise(independent)} takes every observation of a stayer as an
independent unit. Its standard errors are smaller, and too small for the
sum, and possibly for the worker variance, when the errors within a job
are positively correlated. The option does not change the estimates, and the
lead shares are formed as under {cmd:independent} with either value. The
option still changes the kind of interval now and then, because the matrix behind
the q = 1 interval depends on it: in 8,000 simulated draws in 29 cases for
the worker variance, 19 for the covariance and none for the firm variance
(128, 113 and none when {opt twomatch()} changes as well). It cannot be combined with
another {cmd:inference()}: the command stops with return code 198.

{pstd}
Neither value repairs the point estimates. {cmd:fevc} removes the bias of
the worker variance and the sum for stayers with products of different
observations of one worker, which needs independent errors within a job.
Without controls, if they are positively correlated, the estimates of the
worker variance and the sum are too large, and no standard error accounts for
that. With controls that vary within a job the error can have either sign and
can reach the firm variance and the covariance. In simulated panels with
year dummies, age squared or occupation dummies it was upward and about as
large as without controls, 5 to 9 percent of the worker variance with a
serial correlation of 0.6, and at most 0.01 percent for the firm variance and the
covariance. {cmd:stayers(movers)} leaves the stayers out.

{marker twomatch}{...}
{pstd}
{it:Workers with two matches.} {opt twomatch(bound|symmetric)} says how
split-sample standard errors treat a worker with exactly two matches in the
worker variance and the sum. Two predictions of one of these two matches
always share the other match, so its error variance has no product of two
residuals with independent prediction errors, as other matches have. The two
matches together have one: the data give a product of that kind for the sum of
the two error variances. (The product of a match's wage and its leave-out
residual is unbiased for one variance, but its noise grows with the wage level
of the worker; it is used for pairs of matches only.) The default,
{cmd:twomatch(bound)}, takes each match by itself: it adds the square of the
change of the estimate when the match's outcomes are replaced by their
prediction from the fit without that match. The mean of this square is at
least the match's part of the sampling variance whatever the distribution of
the errors. Where the estimate gives the two matches weights of the same sign
the larger of the two squares is enough, and the smaller one is left out;
both are kept where a control varies within either match. {cmd:twomatch(symmetric)} uses the unbiased estimate of the sum
and gives smaller standard errors. It has two conditions: the errors have
zero third moments, as symmetric errors have, and a fourth moment of at least
three times the squared variance, as normal errors have. If they fail, the standard errors of
the worker variance and the sum can be too small, most of all on two-period
panels when errors are skewed against the worker's wage level or take few
values. Under {cmd:stayernoise(independent)} the option applies to stayers
with two observations as well.

{pstd}
The standard errors of the firm variance and the covariance do not depend on
the option: their part of such a worker needs only the sum of the two
variances, or a bound that follows from it. The q = 1 interval of the
covariance can depend on it, because the part of the covariance that is left
when its leading direction is taken out does not have that property. The
estimates do not change with the option, and the lead
shares are formed as under {cmd:symmetric} with either value. It cannot be
combined with another {cmd:inference()}: the command stops with return code
198.

{marker combinations}{...}
{pstd}
{it:Combinations of the components.} {opt combinations(list)} asks for split-sample
standard errors of linear combinations of the components, of the correlation
of the worker and firm effects and of the shares. Each
combination is a row of three numbers, the weights on the worker variance,
the firm variance and the covariance, in the order of {cmd:e(b)}; a backslash
separates the rows, of which there can be four. The words {cmd:correlation}
and {cmd:shares} can stand in place of a row.
{cmd:combinations(1 -1 0 \ 0 1 -2)} asks for the worker variance less the firm
variance, and for the firm variance less twice the covariance. The covariance has
the weight 2 in the variance of the sum, which is the combination
{cmd:1 1 2}. For example, on the data of Example 4:

{p 8 12 2}{cmd:. fevc, simulate_data(ex4) clear}{p_end}
{p 8 12 2}{cmd:. fevc log_wage, worker(worker_id) firm(firm_id) inference(split) combinations(1 -1 0 \ 0 1 -2)}{p_end}
{p 8 12 2}{cmd:. matrix list e(combinations)}{p_end}
{p 8 12 2}{cmd:. fevc log_wage, worker(worker_id) firm(firm_id) inference(split) combinations(correlation \ shares)}{p_end}

{pstd}
The estimate of a combination is one quadratic form in the outcomes, like that of a
component, and its variance is estimated for that form itself, by the method
of the variance of the sum: the same treatment of stayers and of workers
with two matches, the same replacement of an estimate that is not positive, and
a numerical error of its own. Its standard error therefore has the same standing as the four
reported ones. A combination always gets a normal interval. A line
under the table names those that load on a component with a q = 1 interval: the
estimate may then be far from normal, and the interval is a guide only. The combinations are listed under
the table, in {cmd:estat inference} and in {cmd:e(combinations)}. The option
changes no other result, adds no linear solve, and costs a few percent of
the time of the command, the same for one combination as for four, and about
twice that when there are more than four rows, a share counting as one. It cannot be combined
with another {cmd:inference()}: the command stops with return code 198.

{pstd}
{cmd:correlation} is the covariance over the square root of the product of
the worker and the firm variance. {cmd:shares} are the shares of the
worker variance, of the firm variance and of twice the covariance in
their sum, the total worker-firm variance; they add up to one. Their standard errors use the
delta method: each is the standard error of the linear
combination whose weights are the derivatives at the reported estimates. Without
a positive estimate of both variances there is no correlation, and without
a positive estimate of the sum there are no shares; the row is then missing and
a line says why.

{pstd}
The standard errors of combinations err on the large side, as those
of the components do; in simulated panels those of the correlation and of the
shares were typically 1.3 to 2.5 times the true ones. The weights of the
correlation and the shares are estimated, so the bound on the expectation that holds for a
fixed combination does not hold for them. The delta method takes the
denominator as well measured. The correlation is unreliable where the worker
variance or the firm variance is not many times its standard error, and the
shares where their sum is not, which happens with a strongly negative
covariance even if both variances are well measured. The correlation can then lie
outside -1 and 1, the standard errors can be of any size, and neither should be
used. The interval is not cut off at -1 and 1 or, for a share, at 0 and 1.

{marker sensitivity}{...}
{pstd}
{it:Sensitivity diagnostics.} {cmd:sensitivity} adds a block of numbers that shows how
much of the results rests on matches whose error variance the data do not
identify: a mover's match that cannot be predicted from two disjoint sets of other
matches, and every stayer's match. The numbers put variances from the movers' matches that
can be predicted twice in their place, as if the two kinds were alike. That is an
assumption that the data cannot check. The numbers are not bounds, they can be off
in either direction, and they enter no interval. The option
changes no other result and adds no linear solve. For example, on the data of
Example 2 with the last 50 workers kept in their first firm:

{p 8 12 2}{cmd:. fevc, simulate_data(ex2) clear}{p_end}
{p 8 12 2}{cmd:. bysort worker_id (period): replace log_wage = log_wage-firm_fe+firm_fe[1] if worker_id>150}{p_end}
{p 8 12 2}{cmd:. bysort worker_id (period): replace firm_id = firm_id[1] if worker_id>150}{p_end}
{p 8 12 2}{cmd:. fevc log_wage, worker(worker_id) firm(firm_id) inference(split) sensitivity}{p_end}
{p 8 12 2}{cmd:. matrix list e(sensitivity)}{p_end}

{phang2}{it:Standard errors.} The reported standard errors bound what these matches
add. The diagnostic ones take it from averages: a mover's match with one
prediction has the average error variance of the others, and a stayer's match of n
observations that of the movers' matches of n observations. Workers
with two matches are treated as under {cmd:twomatch(symmetric)}. Read the row as the
standard error that would result if the matches were alike, not as a better one. It
can also be too small where they are: the variance of an estimate depends on third and
fourth moments of a stayer's errors, which the average variances do not hold. In
one simulated design with very skewed errors common to a stayer's
observations it had about half of the true variance.{p_end}
{phang2}{it:Estimates by length.} The estimates of the worker variance and of the total are
too large when the errors of a stayer's observations are positively correlated
({help fevc##stayernoise:above}). This version removes the noise of a stayer's mean wage
with the error variance of the mean of a mover's match of the same number of
observations.{p_end}
{phang2}{it:Estimates by record.} This version takes from the movers the error variance of
a single observation. With the variance of the stayer's own observations around their mean
that gives the noise of the mean, whatever the correlation. It needs no matches of the
same length, but it is wrong where the observations of stayers are more or less noisy than
those of movers.{p_end}

{pstd}
The version by length needs movers' matches as long as the stayers'. With fewer than 30
of a length it takes the nearest shorter length with 30, and the variance of one
observation if there is none; a line says for what share of the stayers. The
column {cmd:Range} then has two ends: the observations beyond that
length add nothing to the precision of the mean, which gives the lower estimate, or
as much as independent ones, which gives the higher one. Where no stayer has
movers' matches of its own length, as on a two-year panel, only the range is
given. Neither end is a bound.

{pstd}
Nothing is reported where it cannot be formed, and a line says why: with fewer
than 30 movers' matches with two predictions, where an average variance is not positive, or
without stayers. A diagnostic variance that is not positive is replaced by its first
term, with a line; if that is not positive either, there is none. No
numerical error is reported for the diagnostics. With controls the numbers are formed net of
them, with the part of the controls in the correction for the stayers. The fitted
coefficients hold some of the errors, so the estimates do not have exactly the means that they
would have with known ones: in simulated panels they moved by at most
0.1 percent of the worker variance with year dummies or age squared and by 0.1 to 0.4
percent with 20 to 50 occupation dummies. The firm
variance and the covariance have no diagnostic estimate: without controls their correction for
stayers is zero, and with controls it is usually small. The
numbers are in {cmd:e(sensitivity)}, {cmd:e(sensitivity_donors)} and
{cmd:e(sensitivity_totals)}, and {cmd:estat inference} repeats the block. It cannot be combined
with another {cmd:inference()}: the command stops with return code 198.

{marker split_V}{...}
{pstd}
{it:No covariance matrix with split-sample standard errors.} The method
estimates the variance of each of the four components on its own, the
variance of the sum included, and each estimate is a bound of its own, for
that component alone: the units that cannot be split enter each of them
differently. It gives no estimate of the covariance of two components, so
{cmd:inference(split)} posts no {cmd:e(V)}, and {cmd:test}, {cmd:lincom} and
{cmd:nlcom} stop with return code 321 after it.
Use {help fevc##combinations:combinations()}: it gives the standard error of a
contrast across components, of the correlation and of the shares, each
estimated for that quantity itself. For a test of one component, divide its
estimate by its standard error in {cmd:e(component_inference)}, or see whether its interval
holds the value; a component with the q = 1 interval has the interval alone.
{cmd:e(inference_joint_status)} is 4, and
{cmd:e(inference_joint_status_codes)} gives the reason.

{pstd}
{it:Cost.} On the native backend the repeat-measurement standard errors
add about 90 linear
solves to the roughly 600 to 800 of the point estimates, in each of the
modes {cmd:model}, {cmd:highrank} and {cmd:q1}:
three plus four per draw for the standard errors (35 with the default
{cmd:inferencedraws(8)}) and about 55 for the directions and the q = 1
pieces (the search, at most 40 solves per component, then four plus four
per draw). {cmd:inference(highrank)} runs the search as well, so that it
can report the lead shares. The split-sample pass uses six solves per draw
where these modes use four (three plus six per draw, 51 with the default,
and three more with controls under {cmd:nuisance(joint)}),
four more for each unit whose part it computes exactly, and up to seven
for the centering of the outcome in these parts (none under
{cmd:centering(none)}). With controls under the default
{cmd:nuisance(joint)} the standard errors of every mode add one further
pass of two solves per probe (400 by default), because they use a
fixed-offset version of the units; {cmd:nuisance(fixedoffset)} avoids that
pass. Where the {cmd:cmg} preconditioner is used the point estimate has made
these solves already, and the pass only evaluates them. On the
Mata backend with {cmd:algorithm(jla)} the repeat-measurement standard
errors are computed in a separate
stage that costs about as much as the point estimates.

{marker assumptions}{...}
{pstd}
{it:What they assume.} The intervals need more than the point estimates do.
Conditions 1 and 3 apply to both methods. Conditions 2 and 5 concern the
fitted model of the repeat-measurement method. Condition 4 concerns
controls and says what holds for either method:

{phang2}1. Deletion units are independent. Under match deletion each stayer
observation is its own unit, as in the point correction for stayers. The
sample variance of a repeat-measurement set needs nothing else, and the
split-sample variance estimates leave the variance of each unit
unrestricted. Under {cmd:stayernoise(bound)}, their default, they need
independent matches only, not independent observations of a stayer; the point
estimates of the worker variance and the sum still need those. Under
{cmd:twomatch(bound)}, their default, they need nothing of the distribution of
the errors but finite fourth moments; under {cmd:twomatch(symmetric)} the
worker variance and the sum need errors of the workers with two matches that
have zero third moments and a fourth moment of at least three times the squared
variance, as normal errors have. The sample mean at which the outcomes are
centered holds every error; what this leaves is of the order of one over the
number of observations and is not in the variance estimate. In simulated
panels it was at most 0.06 percent of the variance.{p_end}
{phang2}2. With repeat-measurement standard errors, for units without
repeat measurements (a mover's collapsed
match; under observation deletion a mover's match of one observation) the
error variance follows the fitted model. {bf:The intervals are as good as}
{bf:that model and, for those units, not robust to arbitrary}
{bf:heteroskedasticity.}{p_end}
{phang2}3. At most one direction of the network dominates a component, and
no single deletion unit dominates that direction. Two or more dominant
directions are not covered by either interval.{p_end}
{phang2}4. With controls, the repeat-measurement standard errors are those
of the estimate
formed after subtracting the fitted control index, and the estimation of
the control coefficients enters to first order. This needs coefficients
that the data identify well and error variances that do not move with a
control inside a worker-firm cell. Under the default {cmd:nuisance(joint)}
the point estimate re-estimates the coefficients in every leave-out fit; a
term that this adds is not covered. It matters when the control index is
as large as the worker and firm effects, or when a control moves with an
effect that differs strongly between parts of the network; there
{cmd:nuisance(fixedoffset)} is the request whose standard error is the one
computed (the inference guide gives the formulas and the simulations).
Split-sample standard errors do not leave that term out: the weights that they
give the errors are those of the jointly fitted estimate under
{cmd:nuisance(joint)}, and those of the fixed-offset one under
{cmd:nuisance(fixedoffset)}. But the residuals behind them take the estimated
coefficients as known, and each holds a part of its own unit's error through
them. So they need every unit to have little weight in the fit of
the controls. A unit that has more enters with the squared change of the
estimate when its outcomes are replaced by their leave-out prediction. Under
{cmd:nuisance(fixedoffset)} that square leaves out how the unit moves the
fitted coefficients, and it can be too small. One part of the variance
estimate, the products of the errors of two matches, follows the jointly
fitted estimate only where the leave-out ratios are exact (small panels,
see {opt exact_limit()}). On larger panels it is formed as if the
coefficients of the controls were known. In simulated panels of ordinary shape the standard
errors are then slightly too large, but they can be too small when most of
the noise is in a few matches in which a control moves in one direction, and
more observations do not cure that. When one match or one
stayer holds more than 10 percent of the variation behind a coefficient of the
controls, a line under the table says so.{p_end}
{phang2}5. The errors are not negligible next to the outcome's explained
variation. Where they are, the fitted model can lack a positive scale;
{cmd:inference(model)} then returns point estimates and says so.{p_end}

{pstd}
The choice between the two intervals is made from the data.
The rule and its threshold were fixed after development simulations with
repeat-measurement standard errors and
then confirmed, for that method, in registered simulations through the
command itself:
without controls at the second attempt (the first failed on the
bookkeeping of one fit that returned point estimates), and with controls in
every design at the first (the inference guide gives designs, tolerances
and results). That is simulation evidence for designs with at most one
bottleneck; it is not a coverage guarantee. The evidence for the intervals
with split-sample standard errors is the benchmark campaigns of December
2026: dense references, simulations with known truth and draws on real
networks, recorded in
{browse "https://github.com/johannes-schmieder/fevc/blob/main/fevc/docs/SPLIT_INFERENCE.md":docs/SPLIT_INFERENCE.md}.
There is no theoretical result for a data-dependent choice between the two
intervals. Under {cmd:centering(corrected)} the intervals describe the
mean-centred estimate and treat the small corrected-centering increment as
fixed. The numerical MCSE remains a separate, computational quantity.

{pstd}
{it:Diagnostics.} In every mode {cmd:e(inference_intervals)} holds, for
each component, the estimate, the high-rank standard error, both intervals
and the one reported, the share of the estimated sampling variance carried
by the leading direction, the curvature of the estimate along it, and the
largest squared weight of one deletion unit in the direction (KSS's
Lindeberg statistic). With split-sample standard errors that is the sum of
the squared weights over the observations of one independent unit: a mover's match,
and a whole stayer, or one of its observations under
{cmd:stayernoise(independent)}. {cmd:e(inference_leading)} holds the pieces of the
decomposition, {cmd:e(inference_effective_rank)} the effective ranks; in it,
{cmd:var_b1_fitted} is the method's own estimate of the variance of the
leading score, {cmd:var_b1_leaveout} the leave-out estimate and
{cmd:var_b1} the value used: the larger of the two with repeat-measurement
standard errors, and with split-sample standard errors the leave-out
estimate where it is usable (otherwise the larger of the two). Under
{cmd:stayernoise(bound)} the stayers' part of that value is the sum of the
squared changes of the score, one per stayer. With
split-sample standard errors and controls under {cmd:nuisance(joint)}, the
leave-out estimate is that of the joint fit without each unit, and
{cmd:var_b1_leaveout}, which recentres the leading square, is the same number.
Under {cmd:nuisance(fixedoffset)} the estimate has the score's
control-adjusted weights and the leave-out factors of the worker and firm
effects alone, which makes it too small by up to a few per cent with many
controls, and {cmd:var_b1_leaveout} has neither.
With split-sample standard errors a component whose search for its direction
stopped at the cap without converging has no q = 1 interval: its
{cmd:q1_status} in
{cmd:e(inference_intervals)} is 6, an uncertified mode, and it keeps the
normal interval. A second search from another start checks that no direction
has a larger eigenvalue; where it finds one, or does not settle, the status is
8 and the component keeps the normal interval as well. On small panels (see
{opt exact_limit()}) an exact check takes its place. On larger ones the
direction rests on two independent searches that agree, which is no proof that
none has a larger eigenvalue.

{pstd}
With split-sample standard errors and controls the leading directions are
those of the estimate with the coefficients of the controls fitted. The
variance of the sum, which has no leading direction without controls, then
has one where the worker and firm effects take up most of a control, as they
do of age squared on two periods. When it carries more than 10 percent of the
estimated sampling variance, a line under the table says that the sum depends
on a weakly identified coefficient of a control: its normal interval may be
too short or skewed. The sum keeps that interval, which with the default options covered
the truth in at least 97.5 percent of the samples in simulated panels of this kind. With
{cmd:stayernoise(independent)} and {cmd:twomatch(symmetric)} it fell to 94.8 percent in the least
favorable design with normal errors and to 92.0 with skewed ones, for which
{cmd:twomatch(symmetric)} does not allow; the q = 1 interval, which
{cmd:estat inference} shows beside it, covered 96.6 or more there and is the
alternative in such a case. It is in {cmd:e(inference_intervals)}, with the share in
the last row. A run without that control shows how much rests
on it.

{pstd}
{cmd:estat inference} shows the diagnostics and warns when that weight exceeds 0.1
for a component with the q = 1 interval, when a search for a direction did
not settle, when a component calls for an interval that could not be
formed, and when a component with a normal interval has an effective rank
below 10; the main display repeats the first and the third warning in one
line each. Split-sample standard errors come with no effective ranks, and
the warning about them does not arise with them.

{marker availability}{...}
{pstd}
{it:Where it is available.} Split-sample standard errors are available for
the requests named {help fevc##se:above}. Repeat-measurement standard errors
are available for both deletion modes, {cmd:deletionid()},
{cmd:stayers(both)} and {cmd:stayers(movers)}, controls under either nuisance
mode, {cmd:targetweight()}, every {cmd:centering()} mode, and the native and
Mata backends with {cmd:algorithm(jla)}, as well as {cmd:algorithm(exact)}
with {cmd:backend(mata)}. Exceptions, which carry neither method and for
which the default and {cmd:inference(model)} return point
estimates and say why:

{phang2}{cmd:project()} in the same call;{p_end}
{phang2}{cmd:deletion(observation)} with {cmd:nuisance(fixedoffset)}, or
with frequency weights on the native backend;{p_end}
{phang2}{cmd:algorithm(auto)}; {cmd:algorithm(exact)} or
{cmd:engine(compressed)} without {cmd:backend(mata)} (or
{cmd:rng(stata)});{p_end}
{phang2}a native plugin built before this feature.{p_end}

{pstd}
With {cmd:inference(highrank)} or {cmd:inference(q1)} these cases stop the
command instead; with {cmd:project()} it stops before estimation.

{pstd}
On the native backend the calculation that carries the standard errors uses
the automatic executor for attachments in place of the point-only one, and a
request without controls and without stayers runs on the generic engine
rather than the compressed one. These compute the same estimates; the generic
engine is the one every request with stayers or controls already uses. A
failure that can come from the standard errors is followed by one more run
without them. The command prints a note before that run, and
{cmd:e(inference_auto_reason)} records why. Option, variable and sample
errors that the command finds before the calculation starts are reported
once. An error raised inside the calculation counts as one that can come
from the standard errors, whatever its cause (a sample without movers, or
{cmd:maxiter()} reached), so both runs print it: twice under the default
and once under {cmd:inference(none)}.

{pstd}
{it:Settings.} {cmd:inferencedraws()} sets the number of pseudo-noise draws
(default 8); each draw costs four linear solves (six with split-sample
standard errors), and four more for the
leading directions. Split-sample standard errors need an even number of at
least 4; with another number {cmd:inference(split)} stops with return code
198.
{cmd:inferenceseed()} sets the seed of the draws. Both
are separate from the point-estimation probes set by {cmd:probes()}, and the
numerical MCSE does not cover them. The
{browse "https://github.com/johannes-schmieder/fevc/blob/main/fevc/docs/INFERENCE.md":inference guide}
gives the formulas, the simulations and their limits; the
{browse "https://github.com/johannes-schmieder/fevc/blob/main/docs/feasible-standard-errors.pdf":standard-error document}
({cmd:docs/feasible-standard-errors.pdf} in the
source repository) derives the method, reports the coverage of the
reported intervals in simulations of the command and compares the standard
errors with those of KSS.
{help fevc##component_example:Examples 5 to 8} show the syntax and how to
read the results.

{pstd}
{bf:Removed in 0.6.0.} The standard errors of the components come from the
two methods above. Version 0.6.0 removed the experimental variance
models of version 0.5.2, {cmd:inferencemodel(target_lowess)},
{cmd:inferencemodel(structured_common)} and
{cmd:inferencemodel(structured_leverage)}, and the options that served only
them, {cmd:inferencesimulations()}, {cmd:inferencebins()} and
{cmd:inferencegramprobes()}; {cmd:inferencemodel(leaveout_residual)}, added
during development, was removed before release. A request for one of them
stops before estimation with return code 198 and
{cmd:e(withholding_status)} {cmd:INFERENCE_MODEL_REMOVED} or
{cmd:INFERENCE_OPTION_REMOVED}; omit the option. {cmd:inference(highrank)}
and {cmd:inference(q1)}, which in 0.5.2 selected an exact
observation-deletion method, now choose the interval of this method.

{dlgtab:Fixed-effect projection inference}

  {it:Option}{col 40}Description
  {hline 76}
    {cmd:project(}{it:varlist}{cmd:)}{col 40}project fixed effects on covariates
    {cmd:projecteffect(worker|firm)}{col 40}dimension to project (required)
    {cmd:projectweight(frequency|target)}{col 40}projection weights; default frequency
  {hline 76}

{pstd}
These options estimate relationships between fixed effects and observed
characteristics, such as firm wage premiums and firm size, with leave-out
standard errors that account for the estimation error in the effects. An
intercept is included automatically. Slopes do not depend on the
normalization of the fixed effects; the intercept does. The default
calculation is exact and suited to small designs; see the
{help fevc##projection_example:example} and the
{browse "https://github.com/johannes-schmieder/fevc/blob/main/fevc/docs/INFERENCE.md":inference guide} for the large-sample
alternative. Projection results are stored separately; Stata's {cmd:lincom}
does not operate directly on them.

{pstd}
Projections use {cmd:centering(mean)} by default and accept
{cmd:centering(none)}; {cmd:centering(corrected)} is not supported. The mean
is the same retained-sample mean as for point estimates, equal to
{cmd:summarize u if e(sample) [fw=f]}, where {cmd:u} is the outcome (net of
the fitted controls under {cmd:nuisance(fixedoffset)}). Only the leave-out
covariance changes; the coefficients, residuals and the conventional
covariance based on full-sample residuals are unchanged. When a match contains
several observations, {cmd:fevc} centers the match's average outcome at the
overall mean. The KSS Matlab package centers the transformed match outcomes
instead; on the same mover-only sample, the two conventions agree when all
matches have the same number of observations and can differ otherwise. The
KSS Matlab package also treats eligible stayers separately. The {cmd:fevc} convention treats
frequency copies as separate observations and makes the standard errors
invariant to adding a constant to the outcome; neither convention is
uniformly better. Because the mean is estimated, the covariance can have a
finite-sample bias under heteroskedasticity; mean-centered projection does
not correct for it.
See {help fevc##centering:Outcome centering}.

{dlgtab:Computation and reproducibility}

  {it:Option}{col 40}Description
  {hline 76}
    {cmd:algorithm(jla|exact|auto)}{col 40}calculation method; default jla
    {cmd:backend(auto|mata|rust)}{col 40}implementation; default auto
    {cmd:rng(auto|stata|counter_v1)}{col 40}random-number method; default auto
    {cmd:engine(auto|compressed|generic)}{col 40}internal representation; default auto
    {cmd:preconditioner(auto|diagonal|cmg)}{col 40}solver method; default auto
    {cmd:nativethreads(}{it:#}{cmd:)}{col 40}native concurrency cap; default c(processors)
    {cmd:batch(auto|}{it:#}{cmd:)}{col 40}simultaneous calculations; default auto
    {cmd:probeorder(}{it:varname}{cmd:)}{col 40}stable ordering key for random draws
  {hline 76}

{pstd}
The default {cmd:algorithm(jla)} uses a randomized approximation.
{cmd:algorithm(exact)} uses deterministic linear algebra for small designs.
{cmd:algorithm(auto)} chooses exact when the number of identified parameters
is within {cmd:exact_limit()}, and JLA otherwise. {cmd:algorithm(exact)} and
{cmd:algorithm(auto)} carry standard errors with {cmd:inference(split)} only
(the first also {help fevc##availability:on the Mata backend}).

{pstd}
Automatic backend selection uses the Rust plugin when it supports the
request and otherwise uses Mata. {cmd:backend(mata)} selects the portable
implementation; {cmd:backend(rust)} and {cmd:rng(counter_v1)} require the
native one. The package includes native plugins for macOS, Linux (x86-64)
and Windows (x86-64); all three pass native Stata qualification (on Windows
with Stata 19 and one or two worker threads). A self-built or outdated
plugin may lack some features. In that case {cmd:backend(auto)} uses Mata
if it can decide before estimation starts, while {cmd:backend(rust)} or
{cmd:rng(counter_v1)} stop with an error; an omitted {cmd:mcse()} keeps the
native point estimates and reports the MCSE as unavailable, while an
explicit {cmd:mcse(all)} stops with an error. Run {cmd:fevc_rust probe} to
check the loaded plugin; the
{browse "https://github.com/johannes-schmieder/fevc/blob/main/INSTALLATION.md":installation notes} list the values to
expect.
Leave the remaining settings automatic unless investigating a specific
computational issue. The
{browse "https://github.com/johannes-schmieder/fevc/blob/main/fevc/docs/RUST_MATA_PARITY.md":backend reference}
lists which features each backend supports, and the
{browse "https://github.com/johannes-schmieder/fevc/blob/main/fevc/docs/RC_BINARY_PAYLOAD.md":native payload guide}
records the exact plugins and their testing.

{pstd}
{cmd:nativethreads()} limits how many threads the Rust backend uses. It is
independent of the Stata/MP license and does not change Stata's processor
setting; Mata does not use it. Specify an integer from 1 to 64, no greater
than the number of processors available. On a cluster using the SGE
scheduler, both the native threads and Stata's processors must fit within
the job's {cmd:NSLOTS}. For example, with a four-core Stata/MP license in a
28-slot job, use {cmd:set processors 4} and {cmd:nativethreads(28)}. A
request beyond the allocation stops before estimation. Some steps run with
fewer threads. {cmd:e(native_threads_requested)},
{cmd:e(native_threads_selected)} and {cmd:e(native_threads_capacity)} record
the request, the cap actually applied and the available capacity;
{cmd:e(native_threads_active)} records the concurrency actually measured,
where missing means unavailable, not zero.

{dlgtab:Memory and numerical settings}

  {it:Option}{col 40}Description
  {hline 76}
    {cmd:memory_gib(}{it:#}{cmd:)}{col 40}optional memory planning budget in GiB
    {cmd:memorycheck(warn|error|off)}{col 40}budget policy; default warn
    {cmd:wallseconds(}{it:#}{cmd:)}{col 40}optional advisory time budget
    {cmd:tolerance(}{it:#}{cmd:)}{col 40}override solver tolerances
    {cmd:maxiter(}{it:#}{cmd:)}{col 40}iteration limit; default 10,000
    {cmd:exact_limit(}{it:#}{cmd:)}{col 40}exact dimension limit; default 500
    {cmd:rank_tolerance(}{it:#}{cmd:)}{col 40}rank threshold; default 1e-10
    {cmd:block_tolerance(}{it:#}{cmd:)}{col 40}deletion threshold; default 1e-10
    {cmd:blocksize_limit(}{it:#}{cmd:)}{col 40}stored match-block limit; default 5,000
    {cmd:physical_limit(}{it:#}{cmd:)}{col 40}generic JLA copies; default 50 million
  {hline 76}

{pstd}
Without {cmd:memory_gib()}, the command assumes no memory budget. An
explicit budget guides automatic batching. {cmd:memorycheck(warn)}, the default,
warns and continues when the forecast exceeds that budget;
{cmd:memorycheck(error)} stops and {cmd:memorycheck(off)} suppresses the
warning. The forecast covers the command's own allocations, not total Stata
memory, and the budget is not an operating-system memory cap.
See the {browse "https://github.com/johannes-schmieder/fevc/blob/main/fevc/docs/MEMORY.md":memory guide}.

{pstd}
Numerical defaults normally need no adjustment. If estimation fails,
inspect the reported reason before changing a tolerance or limit.

{dlgtab:Additional output}

{pstd}
By default the command prints its results only. {cmd:verbose} adds live
progress while it runs (on the native backend, one line per phase, with the
elapsed time, the prepared sample, the pruning counts and the stayers
excluded) and computation details. {cmd:nolog} takes precedence over it.
{cmd:nodisplay} suppresses progress and successful final output;
{cmd:quietly} is also supported. These options do not change estimates or
stored results. Memory warnings and errors follow their own policies.
{cmd:estat sample} reports the retained sample and every exclusion after
any of them.

{marker examples}
{title:More runnable examples}

{pstd}
Each link runs the displayed commands and restores your data. The example
data retain the true {cmd:worker_fe}, {cmd:firm_fe}, and {cmd:error}.
{stata viewsource fevc__simulate_data.ado:View all data-generation code}.

{dlgtab:Example 2: Exact calculation on a small sample}

{pstd}
The same positive-sorting design as Example 1, with 200 workers and 61 firms.
With {cmd:algorithm(exact)} the leverages are computed exactly, so the
display reports no numerical MCSE.

{cmd}{...}
        preserve
{* example_start - exact_controls}{...}
        fevc, simulate_data(ex2) clear
        fevc log_wage productivity i.period, ///
            worker(worker_id) firm(firm_id) algorithm(exact)
{* example_end}{...}
        restore
{txt}{...}
{pstd}{stata fevc_run exact_controls using fevc.sthlp:Click to run}{p_end}

{dlgtab:Example 3: Frequency weights and target weights}

{pstd}
Frequency weights enter the regression; target weights determine how the
variance components are weighted. This example also holds the control
contribution fixed with {cmd:nuisance(fixedoffset)}.

{cmd}{...}
        preserve
{* example_start - weights_targets}{...}
        fevc, simulate_data(ex3) clear
        fevc log_wage productivity [fw=frequency], ///
            worker(worker_id) firm(firm_id) ///
            deletionid(match_id) nuisance(fixedoffset) ///
            targetweight(target_mass) algorithm(exact)
{* example_end}{...}
        restore
{txt}{...}
{pstd}{stata fevc_run weights_targets using fevc.sthlp:Click to run}{p_end}

{marker projection_example}
{dlgtab:Example 4: Project firm effects on firm size}

{pstd}
Firm size is average annual employment. The true firm effect is
{cmd:0.5*ln(firm_size)}, so the estimated projection slope should be near 0.5.
The projection weights firms by worker-year observations and uses the
default mean centering.

{cmd}{...}
        preserve
{* example_start - projection_inference}{...}
        fevc, simulate_data(ex4) clear
        fevc log_wage, worker(worker_id) firm(firm_id) algorithm(exact) ///
            backend(mata) project(log_firm_size) projecteffect(firm)
{* example_end}{...}
        restore
{txt}{...}
{pstd}{stata fevc_run projection_inference using fevc.sthlp:Click to run}{p_end}

{marker component_example}
{dlgtab:Example 5: Standard errors, intervals and lincom}

{pstd}
A small fixed dataset illustrates syntax; it is not evidence of interval
coverage. Both commands compute repeat-measurement standard errors, as
{cmd:inference(model)} does. {cmd:inference(q1)} reports the q = 1 interval for every
component that has one; {cmd:inference(highrank)} reports normal intervals
only and posts the joint component covariance {cmd:e(V)}, which {cmd:lincom}
requires. Examples 6 and 7 show how to read the results of each.

{cmd}{...}
        preserve
{* example_start - component_inference}{...}
        fevc, simulate_data(ex5) clear
        fevc log_wage productivity policy, ///
            worker(worker_id) firm(firm_id) inference(q1)
        fevc log_wage productivity policy, ///
            worker(worker_id) firm(firm_id) inference(highrank)
        lincom worker_variance+firm_variance+2*worker_firm_covariance
{* example_end}{...}
        restore
{txt}{...}
{pstd}{stata fevc_run component_inference using fevc.sthlp:Click to run}{p_end}

{marker highrank_example}
{dlgtab:Example 6: Normal intervals and e(V) with inference(highrank)}

{pstd}
{cmd:inference(highrank)} reports the high-rank standard error and the
normal interval of every component and posts their covariance as
{cmd:e(V)}; the column {cmd:Interval} marks each interval {cmd:normal*},
requested. The positive-sorting design of Example 2 has no bottleneck: the
lead shares show that no direction carries more than a few per cent of a
component's estimated sampling variance, and the display says that the
lead-share rule gives the same intervals, those of {cmd:inference(model)}. {cmd:e(component_inference)} holds
the estimate, standard error and interval limits of each component, and
{cmd:test} and {cmd:lincom} use {cmd:e(V)}. {cmd:estat inference} reports
the effective rank of every component and warns when a component with a
normal interval has one below 10, because normal intervals can then
under-cover.

{cmd}{...}
        preserve
{* example_start - highrank_inference}{...}
        fevc, simulate_data(ex2) clear
        * The rule: normal unless one direction carries >10%; none does here
        fevc log_wage productivity i.period, ///
            worker(worker_id) firm(firm_id) inference(highrank)
        matrix list e(component_inference)
        test worker_variance = firm_variance
{* example_end}{...}
        restore
{txt}{...}
{pstd}{stata fevc_run highrank_inference using fevc.sthlp:Click to run}{p_end}

{marker q1_example}
{dlgtab:Example 7: The q = 1 interval with inference(q1)}

{pstd}
In the data of Example 4 two workers move from firm 1 to firm 2 and four
from firm 2 to firm 3, so the small firms are linked to the rest of the
network by few movers: a bottleneck. One direction then carries most of
the estimated sampling variance of the firm variance and of the
covariance, and their estimates are not close to normal.
{cmd:inference(q1)} reports the q = 1 interval for every component that
has one, here all four. A q = 1 component has no standard error, so that
column of the display is blank, and {cmd:e(V)} is not posted
({cmd:e(inference_joint_posted)} is 0). {cmd:e(inference_intervals)} holds
both intervals of every component: the reported one in columns {cmd:lb} and
{cmd:ub} and the q = 1 one in {cmd:q1_lb} and {cmd:q1_ub}; column
{cmd:regime} is 1 for a q = 1 interval and 0 for a normal one. Its
{cmd:highrank_se} column keeps the standard error of the normal form for
comparison only.

{cmd}{...}
        preserve
{* example_start - q1_inference}{...}
        fevc, simulate_data(ex4) clear
        * The rule: q = 1 only where one direction carries >10% of the variance
        fevc log_wage, worker(worker_id) firm(firm_id) inference(q1)
        matrix intervals = e(inference_intervals)
        matlist intervals[., "q1_lb".."ub"]
        display "e(V) posted: " e(inference_joint_posted)
{* example_end}{...}
        restore
{txt}{...}
{pstd}{stata fevc_run q1_inference using fevc.sthlp:Click to run}{p_end}

{pstd}
With the same standard errors and the lead-share rule,
{cmd:inference(model)} reports the q = 1 interval on
these data only for the firm variance and the covariance, and the normal
interval with its standard error for the worker variance and the variance
of the sum; because two components are q = 1, it does not post {cmd:e(V)}
either. Example 8 shows why.

{marker postestimation_example}
{dlgtab:Example 8: The details behind the display}

{pstd}
Repeat-measurement standard errors with the lead-share rule
({cmd:inference(model)}) on the data of Example 4, followed by the three
detailed displays. {cmd:estat decomposition, full} gives the raw covariance beside
the sorting term, the shares of the outcome variance and of the
worker-firm total, and the descriptive fit of the full model.
{cmd:estat diagnostics} gives the leverages, solver residuals, timings and
the numerical MCSE in full: its method, status, the conditional values and
what it leaves out. {cmd:estat inference} gives, for each component, both
intervals and why the one reported was chosen: here the lead share of the
worker variance is below 10%, so it keeps the normal interval, while the
leading direction carries most of the estimated sampling variance of the
firm variance and of the covariance (the share, a ratio of two estimates,
exceeds 100% here), which receive the q = 1 interval. It also shows the
leading eigenvalues, KSS's Lindeberg statistic, the effective ranks and the
method with its assumptions. The plain command, without
{cmd:inference(model)}, gives the same results. {cmd:inference(split)}
reports split-sample standard errors on these data where the native plugin
is installed; they are larger, and their lead shares and intervals differ.
{cmd:estat inference} then also lists the parts of every variance
estimate.

{cmd}{...}
        preserve
{* example_start - postestimation}{...}
        fevc, simulate_data(ex4) clear
        fevc log_wage, worker(worker_id) firm(firm_id) inference(model)
        estat decomposition, full
        estat diagnostics
        estat inference
{* example_end}{...}
        restore
{txt}{...}
{pstd}{stata fevc_run postestimation using fevc.sthlp:Click to run}{p_end}

{marker simulation}
{title:Generate example data separately}

{phang2}{cmd:. fevc, simulate_data(ex1) clear}{p_end}
{phang2}{cmd:. fevc, simulate_data(ex2) clear seed(12345)}{p_end}

{pstd}
{cmd:simulate_data(ex1)} through {cmd:simulate_data(ex5)} create the datasets
above and leave them in memory. Specify {cmd:clear} to replace existing data.
Generation restores the caller's random-number state and restores the old
data if it fails. Each random example has a fixed default seed;
{cmd:seed()} here controls the data, separately from the estimation seed.
Example 5 is fixed and does not accept a seed.

{pstd}
The printed true components are population moments of the realized effects
in the generated sample, using the example's target weights (not sample
variances with an N-1 denominator). Examples 1 and 2 retain the full generated
sample under their displayed specifications. If you change the sample or
weights, recompute the truth for that population. The helper returns
{cmd:r(truth)}, {cmd:r(N)}, {cmd:r(workers)}, {cmd:r(firms)}, {cmd:r(seed)},
{cmd:r(example)}, and {cmd:r(weighting)}. It does not estimate a model.

{marker stored}
{title:Key stored results}

{pstd}
{bf:Estimates.} {cmd:e(b)} and {cmd:e(kss)} contain the corrected worker
variance, firm variance, worker-firm covariance, and variance of the sum, in
that order. {cmd:e(plugin)} and {cmd:e(correction)} hold the uncorrected
estimates and the bias corrections; {cmd:e(kss)} is their difference.
{cmd:e(decomposition)} adds the sorting row and shares; stored shares are
proportions, while the display reports percentages. Centering leaves
{cmd:e(plugin)} unchanged and changes {cmd:e(correction)}.

{pstd}
{bf:Numerical MCSE.} {cmd:e(mcse)} contains the four numerical MCSEs, and
{cmd:e(results)} has rows {cmd:plugin}, {cmd:bias_correction},
{cmd:corrected} and {cmd:mcse}; its last row matches {cmd:e(mcse)}.
{cmd:e(mcse_cov_raw)} and {cmd:e(mcse_cov)} are the raw and usable 4 by 4
numerical covariances in the same order; the total is the linear
combination worker variance + firm variance + 2 x covariance. When the raw
covariance has materially negative eigenvalues, it is kept but the usable
covariance and MCSEs are withheld. {cmd:e(mcse_mode)} records {cmd:all},
{cmd:off} or {cmd:conditional}; {cmd:e(mcse_method)} is
{cmd:crossfit_if_v1} for JLA, {cmd:exact} for exact calculation,
{cmd:conditional_target_v1} for the developer diagnostic, or {cmd:none} when
off. {cmd:e(mcse_status)} and {cmd:e(mcse_available)} record the status and
whether the MCSE is usable. With {cmd:mcse(off)}, {cmd:e(mcse)} and both
covariance matrices are missing, {cmd:e(mcse_available)} is zero and the
status is {cmd:off}. In conditional mode, or when the native plugin does
not provide the MCSE, the covariance matrices are missing; conditional mode
supplies only the conditional standard errors. Exact
calculation returns zero covariance and zero MCSE with availability one.
These diagnostics never create econometric {cmd:e(V)}. When exporting MCSEs,
also save the mode, method, status, availability, {cmd:e(mcse_cov_raw)},
{cmd:e(centering)} and {cmd:e(mcse_centering)}, so that a withheld MCSE is
not mistaken for zero.

{pstd}
{bf:Centering.} {cmd:e(centering)} records {cmd:none}, {cmd:mean} or
{cmd:corrected}, and {cmd:e(mcse_centering)} records the matching MCSE
convention: {cmd:uncentered}, {cmd:fixed observed mean}, or
{cmd:fixed observed mean and fixed centering increment}. Both are recorded
in exact mode and with MCSE off. With standard errors of the components,
{cmd:e(inference_centering)} describes how they treat centering
({cmd:uncentered} under {cmd:none}) and {cmd:e(inference_mean_omitted)} is
0, because their simulated noise is centred as the outcome is; these are
absent for point-only or projection-only requests and cleared on failure.
The inference convention is separate from the MCSE convention.

{pstd}
{bf:Additional numerical diagnostics.} {cmd:e(numerical_mcse)} and
{cmd:e(numerical_mcse_available)} repeat the selected diagnostic;
{cmd:e(numerical_mcse_all)} holds the all-probe vector when calculated; and
{cmd:e(numerical_mccov_cond)}, {cmd:e(numerical_mccov_leverage)},
{cmd:e(numerical_mccov_all_raw)} and {cmd:e(numerical_mccov_all)} hold 3 by 3
covariances for the worker variance, firm variance and covariance. The
conditional vector is {cmd:e(mcse_conditional)}, with
{cmd:e(mcse_conditional_available)}, when all or conditional mode is
selected. {cmd:e(mc_replay_rhs)},
{cmd:e(mc_replay_attempted_rhs)}, {cmd:e(mc_replay_executed_rhs)},
{cmd:e(mc_replay_generator_work)} and {cmd:e(mc_allocation_bound_bytes)}
record the extra work and memory used to compute the MCSE, which reuses the
original random directions and the prepared solver.
{cmd:e(numerical_replay_rhs)} holds the corresponding solver residuals. If
this calculation fails, the MCSE is withheld and
{cmd:e(mc_failed_replay_probe)} identifies the first direction that failed.

{pstd}
{bf:Sample and other results.} {cmd:e(sample)} identifies retained rows.
Sample counts include {cmd:e(N)}, {cmd:e(worker_levels)}, and
{cmd:e(firm_levels)}. The covariance of the components is posted in
{cmd:e(V)} only when every component has a normal interval, and never after
{cmd:inference(split)}; {cmd:e(inference_joint_posted)} is 1 when it is. With standard errors, in every
mode, {cmd:e(inference_intervals)} holds the interval reported for each
component and its lead share, {cmd:e(inference_q1_components)} counts the
q = 1 ones (always 0 after {cmd:inference(highrank)}), and
{cmd:e(inference_leading_request)} records the interval rule: {cmd:auto}
(the lead-share rule of {cmd:inference(auto)}, {cmd:inference(split)} and
{cmd:inference(model)}), {cmd:highrank} or {cmd:q1}.
{cmd:e(inference_model)} and {cmd:e(inference_variance_fit)} name the
method of the standard errors, {cmd:split_sample} or
{cmd:repeat_measurement}. After {cmd:inference(auto)},
{cmd:inference(split)} and {cmd:inference(model)},
{cmd:e(inference_request)} holds {cmd:auto}, {cmd:split} or {cmd:model}
and {cmd:e(inference_auto)} is 1;
{cmd:e(inference_auto_reason)} is empty when standard errors were computed
and otherwise says why they were not.
The next paragraph describes the results with split-sample standard
errors. With repeat-measurement standard errors
{cmd:e(status)} is {cmd:FEVC_REPEAT_MEASUREMENT_SE}
({cmd:FEVC_REPEAT_MEASUREMENT_SE_PARTIAL} when a component variance is
withheld), or {cmd:FEVC_REPEAT_MEASUREMENT_Q1} when a component has the
q = 1 interval, and {cmd:e(inference_repeat)} holds the numbers of
scale and profile terms, the scale floor and how often it bound, the numbers
of repeat-measurement sets and of their units (the eligible stayers and
their observations under match deletion; under observation deletion also
every match of a mover with two or more observations), the worker-variance
entry of the pair term and the six profile coefficients, and
{cmd:e(inference_repeat_sets)} and {cmd:e(inference_pair_term)} repeat two
of them as scalars. {cmd:e(component_inference)} holds the estimates,
high-rank standard errors and normal interval limits (whichever interval is
reported), {cmd:e(V)} and
{cmd:e(V_primitive)} the covariance when it is posted,
{cmd:e(inference_draws)} the draws, {cmd:e(inference_nuisance_omitted)} 0
when the estimation of the controls enters and 1 without controls, and
{cmd:e(inference_variance_warning)} the variance assumption. On the native
backend
{cmd:e(inference_offset_pass_solves)} counts the solves of the additional
pass under joint nuisance with controls, whether it makes them or takes those
of the point estimate, and columns 39 to 78 of
{cmd:e(component_inference_receipt)} carry the diagnostics of the
calculation as they crossed the plugin boundary.
{cmd:e(projection_b)}, {cmd:e(projection_V)}, and
{cmd:e(projection_results)} contain projection results. Timing diagnostics
use only Stata timers that are not already in use and leave the caller's
timers unchanged. Phases that did not run have zero timings; timings that
could not be measured are missing. Use
{cmd:ereturn list} and the
{browse "https://github.com/johannes-schmieder/fevc/blob/main/fevc/docs/FAILURES_AND_RETURNS.md":returned-results reference}
for the complete record.

{pstd}
{bf:Results with split-sample standard errors.} With
{help fevc##split:split-sample standard errors}, after
{cmd:inference(split)}, {cmd:e(inference)} is
{cmd:split}, {cmd:e(inference_variance_fit)} and {cmd:e(inference_model)}
are {cmd:split_sample}, and {cmd:e(status)} is {cmd:FEVC_SPLIT_SAMPLE_SE}
({cmd:FEVC_SPLIT_SAMPLE_SE_PARTIAL} when a component variance is withheld),
or {cmd:FEVC_SPLIT_SAMPLE_Q1} when a component has the q = 1 interval.
{cmd:e(component_inference)} and the column {cmd:highrank_se} of
{cmd:e(inference_intervals)} then hold the split-sample standard errors;
the column keeps its name. {cmd:e(inference_leading_request)} is
{cmd:auto}. {cmd:e(inference_repeat)}, {cmd:e(inference_repeat_sets)}
and {cmd:e(inference_pair_term)} are not posted, nor are
{cmd:e(inference_effective_rank)}, {cmd:e(inference_min_effective_rank)},
{cmd:e(inference_max_influence_share)} and
{cmd:e(inference_low_rank_warning)};
{cmd:e(component_inference_receipt)} has 38 columns.
{cmd:e(V)} and {cmd:e(V_primitive)} are not posted
({help fevc##split_V:above}): {cmd:e(inference_joint_posted)} is 0 and
{cmd:e(inference_joint_status)} is 4.
{cmd:e(inference_split_replaced)} counts the components whose variance
estimate was not positive and was replaced. {cmd:e(split_panel)} has one
row per component and the columns {cmd:variance} (the estimate before any
replacement: the first term less the pair sum), {cmd:first_split},
{cmd:first_single} and {cmd:first_contrast} (the three parts of the first
term), {cmd:pair} (the pair sum), {cmd:fallback} (the bound),
{cmd:replaced} (0 not replaced; 1 by the first term; 2 by the bound),
{cmd:numerical_error} (the numerical standard error of the reported
variance), {cmd:stayers} (the sum of the stayers' squares under
{cmd:stayernoise(bound)}, a fourth part of the first term and part of the
bound; zero under {cmd:stayernoise(independent)}), what the lead share is
formed from: {cmd:share_variance}, {cmd:share_replaced} and
{cmd:share_score}, the variance, whether it was replaced, and the variance of
the leading score with independent observations of the stayers and the rule of
{cmd:twomatch(symmetric)}, {cmd:pair_error}, the part of the numerical
error that comes from the pair sum, and {cmd:choice_spread}, the standard
deviation of the variance estimate over the
{help fevc##split_numbering:choices of the prediction sets}, which is not in
the numerical error and is zero for one choice. The variances and their terms are
means over these choices, and what replaces an estimate is decided on the means.
{cmd:e(prediction_sets)} and {cmd:e(prediction_seed)} are the number of the
choices and their seed.
{cmd:e(stayernoise)} is {cmd:bound} or {cmd:independent}, and
{cmd:e(twomatch)} is {cmd:bound} or {cmd:symmetric}. With {opt combinations()}
{cmd:e(combinations)} has one row per combination ({cmd:combination_1} and so on),
then {cmd:correlation}, and {cmd:share_worker}, {cmd:share_firm} and
{cmd:share_covariance}, and the columns
{cmd:w_worker}, {cmd:w_firm} and {cmd:w_covariance} (the weights, for the
correlation and the shares the derivatives),
{cmd:estimate}, {cmd:se}, {cmd:lb} and {cmd:ub} (the normal interval),
{cmd:replaced} and {cmd:numerical_error} (as in {cmd:e(split_panel)}, of
the variance of the combination). With {cmd:sensitivity}
{cmd:e(sensitivity)} has the rows {cmd:se_worker}, {cmd:se_firm},
{cmd:se_covariance} and {cmd:se_sum} (standard errors), {cmd:length_worker} and
{cmd:length_sum} (estimates by length), and {cmd:record_worker} and
{cmd:record_sum} (estimates by record), and the columns {cmd:reported},
{cmd:diagnostic}, {cmd:difference} (in percent of the reported number),
{cmd:range_low} and {cmd:range_high} (not bounds; for estimates),
{cmd:status} (0 given; 1 too few donors; 2 an average variance is not
positive; 3 neither the variance nor its first term is positive; 4 a range alone;
5 no stayers; 6 the stayers' part of the controls is not at hand) and
{cmd:replaced} (1 where the first term stands for the variance).
{cmd:e(sensitivity_donors)} has one row for each number of observations of a match
({cmd:records_1} and so on, and {cmd:over_40} for all longer ones) and the columns {cmd:records},
{cmd:donors} (the movers' matches or pairs of equally long matches of one worker that
the averages rest on), {cmd:stayers}, {cmd:source} (the length whose average the
stayers take; 0 for the variance of one observation) and {cmd:variance} (that
average, the error variance of a match mean).
{cmd:e(sensitivity_totals)} has one row: {cmd:donors},
{cmd:unit_variance} (their average variance per observation, as a match with one prediction
takes it), {cmd:record_variance} (of one observation), {cmd:singles} (the
movers' matches, or pairs of matches, with one prediction), {cmd:stayers} and
{cmd:extrapolated} (the stayers that take a shorter length). {cmd:e(split_panel_design)} has one row: the numbers
of pairs of units of the two kinds whose products are not independent
({cmd:direct}, {cmd:shared}) and how many of each were sampled, the listed
pairs, the mover units, the two-match workers, the units or two-match
contrasts with one prediction, the stayers, the seconds of five phases,
the solves for exact rows of the kernel ({cmd:exact_solves}), the units
with exact rows ({cmd:exact_units}), and the solves that the direct solver's
own residual check would have refused while the complete residual of the
model operator met the gate ({cmd:deferred_solves}), with the largest
residual of each check among them ({cmd:deferred_residual},
{cmd:accurate_residual}); then the solves for the bounds of units with a large
leverage of the controls ({cmd:flagged_solves}), the largest share of what
identifies a coefficient of the controls that one match or one stayer holds
({cmd:control_share}), the solves for the numerical error
({cmd:replicate_solves}), whether the leave-out ratios are exact, 1 on a
small panel and otherwise 0 ({cmd:exact_geometry}), the solves for what
the leading directions leave of the estimates beside controls under
{cmd:nuisance(joint)}, one for each component ({cmd:score_solves}), and the
number and the seed of the choices of the prediction sets
({cmd:prediction_sets}, {cmd:prediction_seed}). The numbers of pairs are totals
over the choices.
{cmd:e(inference_support_status)} and {cmd:e(inference_qualification)}
state what the method rests on.
{cmd:e(inference_request)} is {cmd:split} and {cmd:e(inference_auto)} is 1
after every successful
{cmd:inference(split)} call, also when it returned point estimates only;
{cmd:e(inference_auto_reason)} then holds the reason, {cmd:e(status)} and
{cmd:e(inference)} are what {cmd:inference(none)} gives for the same call
({cmd:e(inference)} is {cmd:not implemented}, or {cmd:none} with
{cmd:project()}), and the other results of this paragraph are not posted.
The same holds after {cmd:inference(auto)} and {cmd:inference(model)} when
they return point estimates only.

{marker troubleshooting}
{title:If estimation fails}

{pstd}
Read the reported reason and suggested next step. Common causes are too few
connections for leave-out estimation, collinear controls, unsupported option
combinations, or a numerical or memory limit. The command does not silently
substitute another estimator after a failed calculation.
For support, include your command, Stata version, and a small reproducible
example, together with {cmd:e(withholding_status)} and
{cmd:e(withholding_detail)} when available.

{marker reference}
{title:References and further reading}

{pstd}
Schmieder, Johannes. 2026. "fevc: Leave-out bias-corrected variance
decompositions in Stata." Working paper. The companion paper and its
technical supplement explain the estimator, sample construction, and
computational methods.

{pstd}
Kline, Patrick, Raffaele Saggio, and Mikkel Sølvsten. 2020.
"Leave-Out Estimation of Variance Components." {it:Econometrica}
88(5): 1859-1898.

{pstd}
Schmieder, Johannes. 2026. "Feasible Standard Errors for Leave-Out Variance
Components." Technical note, November 18, 2026.
{browse "https://github.com/johannes-schmieder/fevc/blob/main/docs/feasible-standard-errors.pdf":docs/feasible-standard-errors.pdf}
in the source repository. It derives the standard errors of the components,
reports their coverage in simulations, compares them with those of KSS and
states their limits; the
{browse "https://github.com/johannes-schmieder/fevc/blob/main/fevc/docs/INFERENCE.md":inference guide}
describes what the command computes.

{pstd}
{browse "https://github.com/johannes-schmieder/fevc/blob/main/fevc/docs/README.md":Technical documentation}
provides implementation details and capability restrictions.

{marker author}
{title:Author}

{pstd}
Johannes F. Schmieder, Boston University.
{browse "mailto:johannes@bu.edu":johannes@bu.edu}

{pstd}
Version 0.7.0. Code is MIT.

{title:Also see}

{pstd}
{help fevc_test} (test of many linear restrictions on the firm effects),
{help estat}, {help lincom}, {help fvvarlist}, {help weights}
