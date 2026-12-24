// SPDX-License-Identifier: MIT

//! Split-sample (KSS 2020, Lemma 5) variance of the four components on a general panel.
//!
//! The method and its dense reference are in `fevc/docs/split_panel/panel_split_note.tex` and
//! `fevc/tools/split_inference/panel_split.py`.

pub mod choices;
mod entries;
pub mod estimator;
pub mod network;
mod pairs;
pub mod predictions;
mod replicates;
pub mod restriction;

pub use estimator::sensitivity::{
    ImputedPoint, ImputedVariance, LengthDonors, Sensitivity, SensitivityInput, SensitivityStatus,
    StayerForms, CORRECTED, LEAST_DONORS,
};
pub use estimator::{
    combine, Combined, ControlOutcome, Leading, LeadingCovariance, OwnControls, PanelBytes,
    PanelOptions, PanelOutcome, PanelReport, Seconds, SplitPanel, StayerBlocks, StayerRecord,
    TargetVariance, Weights, FIRM, REPORTED, TARGETS,
};
pub use network::{Network, PanelUnits, NONE};
pub use pairs::FrameSize;
pub use predictions::{predictions, PredictionOptions};
pub use replicates::Without;
