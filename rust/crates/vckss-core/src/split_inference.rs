// SPDX-License-Identifier: MIT

//! Split-sample (KSS 2020, Section 5.2) inference for the first-differenced two-period
//! mover design: witness paths, leave-out kernels for component and restriction targets, and
//! the variance estimator of Lemma 5 with the supplement's missing-split adjustment.
//!
//! Development prototype: not reachable from the plugin ABI or the Stata command. The dense
//! reference and its oracles live in `fevc/tools/split_inference/`.

pub mod driver;
pub mod estimator;
pub mod graph;
pub mod inference;
pub mod kernel;
pub mod levels;
pub mod nuisance;
pub mod predictions;
pub mod q1;

pub use estimator::{
    exact_pair_forms, exact_ratios, point_estimate, point_estimate_sketched, projected_ratios,
    split_variance, true_variance, BulkMode, Expectation, OrderedProduct, PairRule, PlanOptions,
    PointResult, SketchOptions, SplitOptions, SplitPlan, SplitResult, TrueVariance,
};
pub use graph::{
    certify_paths, cut_pair_classes, mutual_inclusions, split_paths, split_paths_classified,
    split_paths_dyads, split_paths_fast, split_paths_multi, MoverGraph, SplitPaths, WitnessStatus,
};
pub use inference::{
    component_interval, restriction_test, ComponentInterval, RestrictionTest, Withheld,
};
pub use kernel::{KernelContext, LaplacianSolver, RestrictionRank, Target};
pub use levels::{match_bounds, Center, LevelRows, MatchBoundOptions, MatchBoundOutput};
pub use predictions::{kss_predictions, GroupOptions, GroupTelemetry};
