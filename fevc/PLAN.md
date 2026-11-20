# Branch checkpoint: split-sample inference prototype — November 20, 2026

Branch `claude/fevc-split-inference` (from `89ff518a`) implements the
split-sample inference plan for the two-period differenced design: a dense
reference with exact oracles; a native module with witness paths (reference,
repeated-dyad, and classified bidirectional searches), the KSS Lemma 5
estimator with the supplement's missing-split rule and Kline's mixed pair
ordering for fully split movers; firm-variance, group-equality and
user-restriction targets; an exact-leverage route and a projection route
with FEVC's paired P/M leverages; a `splitinferencev2` plugin command and
the separate prototype command `fevc_split`. In the whole-command pilot the
projection route with the mixed rule took 1.23–1.31× a matched differenced
JLA point-only run and 0.14–0.15× public `fevc` levels point-only on
synthetic panels of 19k–144k movers, with SEs within 4% (19k) and 1%
(57k, 144k) of exact references. Status, evidence and open items are in
[the split-inference record](docs/SPLIT_INFERENCE.md). Nothing here changes
`fevc`, the package manifest or the distributed plugins; merging and any
default are owner decisions.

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
