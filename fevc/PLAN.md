# Branch plan: native split-sample SEs in `fevc` — December 16, 2026

Owner's goal (December 16): the split-sample SEs become the default of `fevc`, at a speed close to
the model-based SEs, for any two-way panel and all four components. The default changes only on the
owner's decision after the paper's benchmarks.

Status (December 17, evening):
- **Native estimator and command.** `inference(split)` (development) reports all four components on
  any panel length, with controls, with the normal or the q = 1 interval by the default's rule. The
  record with files, checks, timings and coverage is the first section of
  [docs/SPLIT_INFERENCE.md](docs/SPLIT_INFERENCE.md); the method is Section 8 of the note.
- **Campaigns 1 to 3 on SCC** (version bbf98436 and its predecessors). Coverage passed on the two
  older-worker networks and the 1996-2001 design; time within 1.2 times the default except the two-year
  sample (1.22); memory above 1.5 times on three of ten synthetic designs.
- **Numerical noise found and removed.** On real wages the standard errors of that version changed with the
  seed (the covariance's by 14 per cent on the two-year sample and by more than its size on the 1996-2001
  panel), which simulated normal errors had hidden. Cause and the five rules against it are under
  "Numerical noise" in the record. Now 0.3 to 2.5 per cent on the two-year sample; time 1.10 to 1.12 times
  the default on two real and two synthetic inputs.
- **Review.** Four independent reviewers with a verifier each, and a dense test written by a fifth, found a
  downward bias in a first form of the new first-term rule, a selection that used its own noise, solves wider
  than the memory forecast, a one-sided centering in the exact rows, and false advice in the display. All
  are fixed and tested.
- **Next.** Campaign 4 (protocol written before its first run): coverage on new draws, including a design
  with the 1996-2001 panel's own residuals as errors; numerical noise through the command; time and memory;
  Table IV. Then the report with a recommendation on the default. Windows and release plugins wait for that
  decision.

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
