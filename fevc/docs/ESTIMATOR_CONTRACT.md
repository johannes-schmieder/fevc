# Point-estimator contract

The ordinary formulas below describe explicit `centering(none)`. The
default for exact and JLA is `centering(mean)`, as specified in the
[outcome-centering section](#outcome-centering).
The active outcome-centering modes change the bias-correction outcome factor
and its estimated-mean adjustment; Mean also changes the requested projection
covariance proxy. They retain the model, plug-in targets, retained sample,
weighting and deletion contract.

## Model, quotient, and target

On the retained sample, write the linear model as

\[
y=X\beta+\varepsilon,
\qquad X=[D\;F\;Z].
\]

`D` and `F` are worker and firm indicators and `Z` contains optional
controls. The implementation keeps all worker coordinates and drops one firm
coordinate in the returned coefficient representation. The matrix-free solve
itself operates on the full firm Laplacian's zero-sum quotient and grounds the
displayed coordinates only after convergence. Every reported quadratic target
is invariant to the omitted firm and to relabeling the identifiers, up to the
registered numerical solve and roundoff tolerances.

Let `W` contain positive integer frequency weights. With
\(\widetilde X=W^{1/2}X\), \(\widetilde y=W^{1/2}y\), and
\(H=\widetilde X'\widetilde X\), the full-sample estimate is

\[
\widehat\beta=H^{-1}\widetilde X'\widetilde y.
\]

The exact nonnegative integer total of the frequency weights may not exceed
\(2^{53}\). The caller accumulates the total by testing the remaining exact
capacity before every addition. A larger total returns
`PHYSICAL_TOTAL_LIMIT` before component ranking. Thus every accepted component
mass, physical observation count, and `e(N_physical)` value is an exactly
represented integer; rounded component ties cannot select an ID-dependent
sample.

For target masses \(a_r\), normalized to \(s_r=a_r/\sum_t a_t\), let
\(C_a=\operatorname{diag}(s)-ss'\). The worker, firm, and covariance target
matrices are

\[
Q_\alpha=D'C_aD,\qquad
Q_\psi=F'C_aF,\qquad
Q_{\alpha\psi}=\tfrac12(D'C_aF+F'C_aD).
\]

Controls have zero rows and columns in these matrices. The total target is
\(Q_T=Q_\alpha+Q_\psi+2Q_{\alpha\psi}\). The plug-in value for target `q`
is \(\widehat\beta'Q_q\widehat\beta\).

An explicit `targetweight()` is the complete mass of a stored row. Without
that option, a stored row receives mass equal to its frequency. Target mass
never enters the least-squares information matrix.

## General deletion block

For deletion unit \(g\), define

\[
P_g=\widetilde X_gH^{-1}\widetilde X_g',\qquad
M_g=I-P_g,
\]

and let \(\widehat e_g\) be the corresponding full-sample transformed
residual. If \(M_g\) is nonsingular, the residual at the deleted rows from
the regression fitted without `g` is

\[
\widehat e_{g,-g}=M_g^{-1}\widehat e_g.
\]

For a symmetric target matrix \(Q\), set

\[
B_{Q,g}=\widetilde X_gH^{-1}QH^{-1}\widetilde X_g'.
\]

The exact point correction implemented here is

\[
\widehat b_Q=\sum_g
\widetilde y_g'B_{Q,g}\widehat e_{g,-g},
\qquad
\widehat\theta_Q^{KSS}=
\widehat\beta'Q\widehat\beta-\widehat b_Q.
\]

Observation deletion treats each physical copy as its own unit. Match
deletion removes every physical copy carrying the declared `deletionid()`.
Different deletion IDs remain different units even when they share the same
worker--firm coefficient coordinate.

The dense backend forms `H`, factors it once, and evaluates each block with
inverse actions. Near its numerical rank boundary it directly factors the
small deleted information matrix as an additional rank gate; it does not
refit outcomes once per block. The
independent Python oracle physically expands frequencies and compares the
Woodbury residual identity with direct deleted regressions.

## Nuisance modes

Under `nuisance(joint)`, `Z` is part of `X`, and every deleted inverse allows
the nuisance coefficients to move. Under `nuisance(fixedoffset)`, the command
first estimates the full joint model, forms
\(y^*=y-Z\widehat\gamma\), and applies the two-way calculation to `y*` while
holding the fitted nuisance index fixed. The latter is a conditional
point-estimate convention. It is not joint leave-out estimation.
In either convention, `Z` is the requested full control design after removing
only factor-variable terms that Stata explicitly labels omitted. An ordinary
zero or collinear numeric regressor is not silently dropped; it makes the full
model unidentified and the command withholds.
Before inverse actions, the implementation replaces `Z` by an ID-free
canonical basis for the same weighted column span. Controlled exact and JLA
paths first use the same order by outcome and per-copy target mass, without
raw controls or encoded IDs. An explicit complete and unique `probeorder()`
physical-observation key may refine exact ties. The command never infers this
key, and adding it does not reorder non-tied rows. A tied resulting semantic
key is accepted only when its
rows have identical controls and the same model coordinate and match block;
otherwise the affected backend withholds. The canonicalizer admits at most 32
controls, whitens the span, selects anchor rows using invariant row inner
products in that common order, and maps those rows to the identity.

The numerical certificate uses \(\gamma_m=m\epsilon/(1-m\epsilon)\), with
binary64 machine epsilon \(\epsilon\). A maximum-column inverse residual
\(r\) in dimension \(k\) becomes the subordinate-norm bound
\(\rho=\sqrt{k}r\), and the inverse contribution is withheld unless its
denominator is positive:

\[
E_{\mathrm{inv}}=\frac{\rho}{\operatorname{rcond}-\rho}.
\]

The initial envelope adds the measured whitening residual, the dimensioned
certified compensated Gram term (including weighted products and underflow), a Cholesky term
\(k\gamma_{2k+1}/\operatorname{rcond}\), control-product rounding, and
\(E_{\mathrm{inv}}\). Every later pivot adds the anchor-inverse bound,
matrix-product rounding, the measured projector symmetry/idempotence error,
and the selected-anchor residual. Score and cutoff comparisons use four times
the resulting score-error envelope, with a `1e-12` floor. The completed basis
also checks its anchor identity and weighted-span reconstruction. The complete
[accumulation and propagation derivation](CONTROL_BASIS_CERTIFICATION.md) defines
the outward-rounded bounds. All rows determine the maximum; only the chosen
anchor and preceding rows require eligibility-comparison certification.

Finally, the basis envelope is propagated through the reciprocal-conditioning
margin \(r_*\) of the full fit and every relevant deletion certificate as

\[
E_* = \frac{E}{r_*-E}.
\]

An accepted controlled calculation requires each denominator to be positive
and each propagated value to be at most `1e-8`. A pivot near its eligibility
cutoff, more than 32 controls, an unresolved semantic tie, or an insufficient
full/deletion margin causes `AMBIGUOUS_CONTROL_BASIS`. On accepted inputs, an
invertible change `Z -> ZT` therefore generates the same canonical
right-hand sides within the registered control-forward, solve, and roundoff
gates.

## Outcome centering

`centering(mean)`, the exact/JLA default, replaces the working outcome in
bias-correction terms by `z = u - ubar`. The observed mean is weighted by retained frequency mass,
independent of `targetweight()` and `projectweight()`. It is
`ubar = sum(f_i*u_i)/sum(f_i)`, calculated before match collapse or scaling,
as in Stata's frequency-weighted observation mean. Here `u=y` for joint nuisance estimation;
fixedoffset first forms `u=y-Z gammahat`. The original fit and residuals,
plug-in targets, sample and deletion units are retained.

`centering(corrected)` adds an estimated-mean bias adjustment. Exact uses
one shared coefficient-space system with the existing inverse and deletion
work. JLA uses the existing full leverage pool and its two equal halves;
only Corrected JLA requires an even probe budget of at least four.
The [centering contract](CENTERING.md) specifies the signed increment and
block-local correction-system right-hand side.

Mean's numerical MCSE treats the observed mean as fixed. Corrected uses
exactly Mean's numerical MCSE/covariance, also treating its added increment
as fixed. Enabled exact MCSE is zero; off is unavailable. Projection accepts
Mean and None, using the same mean in its symmetrized block covariance proxy;
projection coefficients and naive covariance are unchanged. Corrected
projection remains unsupported. The standard errors of the components
accept None, Mean and Corrected: their pseudo-noise is centred as the
outcome is, so Mean needs no fixed-mean approximation, and under Corrected
they are those of the mean-centred estimate with the increment treated as
fixed. They are not combined with `project()` in one call. See
[INFERENCE.md](INFERENCE.md) for the tuple, variance-model and
identification restrictions.

## Sample and dependence contract

Match mode freezes mover eligibility on the complete-case input: a worker
must have more than one distinct original deletion unit. These are supplied
`deletionid()` values, or worker--firm pairs when the option is omitted.
Distinct blocks at the same coefficient cell count separately; repeated
observations or spells carrying the same ID count once. IDs manufactured later
for eligible-stayer observation deletion never determine this classification.
`e(N_stayers)` and `e(N_stayer_rows)` describe original one-unit histories in
match mode and original one-firm histories in observation mode.

Match mode then constructs the certified mover graph. The command selects a
largest connected worker--firm
component, then iteratively removes histories with fewer than two retained deletion units and worker
articulation vertices and retains the largest resulting component. Each
distinct deletion ID is then represented as one edge in a deletion-unit
multigraph. Distinct IDs at the same worker--firm coordinate are parallel
edges, so neither is classified as a bridge merely because their common
coordinate is a cut edge. All deletion-unit bridges found in one pass are
removed simultaneously. Component, mover, insufficient-history,
articulation, and bridge pruning repeat to a fixed point. A final Tarjan
certificate requires zero retained deletion-unit bridges. Observation
deletion keeps the prior complete-case and leave-one-worker graph selector.
If components tie on firm count and physical mass, the command withholds
rather than select by an encoded ID; this keeps sample selection invariant to
identifier relabeling. The global \(2^{53}\) frequency-total gate makes those
physical-mass comparisons exact on every accepted input.
It is stronger than the graph condition needed for some individual
deletion units. The exact and JLA backends still test every requested block
for estimability, including failures introduced by controls.

More than one block is necessary, not sufficient: the existing conservative
worker-articulation rule and every post-deletion full/nuisance-rank gate still
apply. Pooling actual employers into one model firm changes coefficient cells;
it does not merge their declared deletion blocks or establish independence.

Match deletion permits unrestricted dependence within a declared match and
treats distinct declared matches as independent. It does not permit arbitrary
dependence across all matches belonging to one worker.

Both deletion modes default to `stayers(both)`. With match deletion the target
population follows the KSS Matlab package when deletion units are ordinary
worker--firm matches. Let M denote the final mover rows. Eligible stayers are
workers with exactly one original deletion unit in the
frozen complete-case sample, are attached to a retained mover firm, and have
at least two literal physical observations. The command fits M and those
stayers jointly and normalizes every target over their pooled target mass.
Graph-dropped movers are never reclassified as original stayers.
The requested `if`/`in` boundary is frozen before graph selection. Original
stayer, eligible stayer, retained-firm and combined-sample indicators are zero
or one on every row, with excluded rows zero. Both backends enforce that the
combined sample is contained in this boundary. Missing values outside it do
not affect eligibility; missing required inputs inside a requested match
remain a `MATCH_INPUT_MISSING` failure. A filtered fit and a fit to the identical
selected dataset must retain the same row identities, population and target
mass, and give equivalent estimates under the same supported RNG options.
Mata JLA uses a worker-level ordering label for stayer rows, followed by the
ordinary row-content key; the mixed kernel still deletes their individual
physical observations. Rust receives stayer rows in the same content-based order and preserves
that attachment map for projections. Incidental Stata sorting cannot assign
stayer draws.
Mover matches are deleted as declared blocks; each eligible stayer is
corrected by deleting one literal physical observation. The latter component
is explicitly not match-robust. `stayers(movers)` opts out and restores a
mover-only fit, target, correction, and `e(sample)`. If no stayer is eligible,
the default reduces exactly to that mover result. Observation deletion with
`stayers(both)` keeps the retained-observation population, including eligible
one-firm workers, and applies physical-observation deletion throughout.
Observation `stayers(movers)` excludes original one-firm workers from the frozen
complete-case input before the existing observation graph selector. It does not
switch to match-deletion graph pruning or match corrections.

This September 12 option contract intentionally changes explicit observation
`stayers(movers)` requests from the earlier prerelease's misleading full-sample
interpretation. Omitted stayers options preserve the former default observation
sample and estimator. `e(N_complete)` describes original complete cases;
`e(N_graph_input)` and `e(N_stayer_option_dropped)` separately record population
selection before graph pruning. Native ABI receipts remain source-compatible:
their legacy stayer flag denotes mixed-deletion augmentation; public population
selection is explicit in `e(stayers)` and `e(stayer_option_schema)`.

## Scope of the result

These formulas define the ordinary point estimates; the Mean default modifies
the correction as specified above. The standard errors of the components
come from two methods on the same deletion units and population as the
point estimate. The default (`inference(auto)`, as in 0.6.1;
`inference(model)` names it) reports those of the repeat-measurement model
of [`INFERENCE.md`](INFERENCE.md): sample variances for units that repeat a
worker--firm
cell and a fitted model for the others, with the estimation of the controls
entering to first order. The option `inference(split)` reports instead,
where the request carries them (the native backend, no weights,
`targetweight()`, `deletionid()` or `project()`, and under observation
deletion joint nuisance and one observation in every mover match), the
split-sample standard errors of KSS (2020), which use no variance model
([`SPLIT_INFERENCE.md`](SPLIT_INFERENCE.md)), and otherwise point
estimates with a reason. With controls both are the standard errors of the
fixed-offset estimate; INFERENCE.md states what this leaves out under joint
nuisance and gives the conditions in full. The standard errors never change the
point estimator, its
backend, algorithm or solver route. The exact and structured variance
models of 0.5.2 were removed from the command in 0.6.0.
Fixed-effect `project()` instead inherits the point estimator's effective
deletion and population contract: omitted `deletion()` means declared mover
matches plus eligible-stayer observation units. Its block cross-fit covariance
permits unrestricted covariance within each mover match and independence
across deletion units. Mean projection subtracts the retained frequency-weighted
working-outcome mean in that proxy. Unlike None, this estimated-mean proxy
need not be exactly unbiased under heteroskedasticity. Point-only calls still
post no `e(V)`, and JLA probe
dispersion remains numerical error rather than a sampling standard error. See
[`INFERENCE.md`](INFERENCE.md) for the derivation and normalization contract.

The plug-in row, correction row, and their final difference must each be
finite. A finite plug-in and finite correction do not by themselves authorize
posting: overflow in `plugin-correction` is withheld as
`NONFINITE_CORRECTED_TARGET`.

## Parallel-block backend boundary

Mata and Rust count original deletion units for match mover eligibility,
active support during fixed-point pruning, and final certification. The existing
worker-articulation restriction remains stronger than minimal individual-block
identification; full-model and deleted-model rank checks remain mandatory.

Native readiness bit 15 (`VCKSS_CORE_DELETION_UNIT_MOVERS_V1_READY`) advertises
these semantics through the unchanged capability receipt. The public wrapper
requires it for every complete-case partition containing parallel supplied
blocks, including multi-firm workers whose support may change during pruning.
Old plugins fall back to Mata only for eligible automatic requests, before
preparation and estimator RNG. Strict Rust/Counter requests instead return
`RUST_PARALLEL_DELETION_UNSUPPORTED`. Updated private preparation APIs use the
same native graph selector. Existing ABI layouts and ordinary/default match
and observation capabilities are unchanged.
