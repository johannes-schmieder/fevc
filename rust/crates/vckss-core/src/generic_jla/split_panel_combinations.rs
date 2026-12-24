// SPDX-License-Identifier: MIT

//! Standard errors of further linear combinations of the components.
//!
//! The estimate of a_W worker variance + a_F firm variance + a_C covariance is one quadratic form in
//! the outcomes. Its kernel, its loads and its leave-out ratios are the same combination of those of
//! the three primitive components, so its split-sample variance is estimated as that of the sum is,
//! the combination (1, 1, 2). No solve is added: the solves of the pass give the primitive loads, the
//! kernel images of its pseudo-noise and its rows of the kernel, and a combination of these is formed
//! by unit. The combinations are taken as many at a time as there are targets, in an evaluation of
//! their own beside that of the four components, whose numbers they leave as they are.
//!
//! The correlation and the shares of the components are treated as the combination whose weights are
//! their gradient at the point estimates (the delta method).

use super::split_panel_attachment::{
    control_loads, slices, with_weights, ControlLoads, JointShift, LeftOut,
};
use super::*;
use crate::component_inference::SplitCombination;
use crate::residual_noise::ControlAdjustment;
use crate::split_panel::{
    combine, Combined, ControlOutcome, PanelOutcome, PanelReport, StayerBlocks, Weights, FIRM,
    TARGETS,
};

/// Up to four combinations that are evaluated together; weights of zero fill the places left.
pub(super) struct Batch {
    pub(super) weights: [Weights; TARGETS],
    pub(super) ratio: [Vec<f64>; TARGETS],
    /// As `JointShift`, `flagged_blocks` and `StayerBlocks::controls` for the combinations.
    pub(super) joint: Option<JointShift>,
    pub(super) own: Option<[Vec<f64>; TARGETS]>,
    pub(super) blocks: Option<[Vec<f64>; TARGETS]>,
    /// Their separable pair sums by pair of draws.
    pub(super) separable: Vec<[f64; TARGETS]>,
    /// With several choices of the prediction sets, the sums that show the noise of the draws.
    pub(super) steady: Vec<[f64; TARGETS]>,
    pub(super) found: Option<Combined>,
}

/// A combination of the firm variance alone is a multiple of it.
fn multiple_of_firm(weights: &Weights) -> bool {
    weights[0] == 0.0 && weights[2] == 0.0
}

/// The quantities of a request that need an evaluation, in batches.
pub(super) fn batches(
    quantities: &[SplitCombination],
    ratios: &[Vec<f64>; PRIMITIVE_TARGETS],
    pairs_of_draws: usize,
) -> Vec<Batch> {
    let wanted: Vec<Weights> = quantities
        .iter()
        .filter(|x| x.formed && !multiple_of_firm(&x.weights))
        .map(|x| x.weights)
        .collect();
    wanted
        .chunks(TARGETS)
        .map(|some| {
            let mut weights = [[0.0; PRIMITIVE_TARGETS]; TARGETS];
            weights[..some.len()].copy_from_slice(some);
            Batch {
                weights,
                ratio: with_weights(ratios, &weights),
                joint: None,
                own: None,
                blocks: None,
                separable: vec![[0.0; TARGETS]; pairs_of_draws],
                steady: Vec::new(),
                found: None,
            }
        })
        .collect()
}

impl Batch {
    /// sum_u a_u (C v)_u^2 for each combination, with the kernel images C v of the primitive
    /// components at a pseudo-noise vector and the leave-out products a.
    pub(super) fn squares(&self, image: [&[f64]; PRIMITIVE_TARGETS], a: &[f64]) -> [f64; TARGETS] {
        let mut sum = [StableAccumulator::default(); TARGETS];
        for (u, a) in a.iter().enumerate() {
            let x = image.map(|image| image[u]);
            for (sum, weights) in sum.iter_mut().zip(&self.weights) {
                let total = combine(weights, x);
                sum.add(a * total * total);
            }
        }
        sum.map(|x| x.finish())
    }

    /// The loads and control terms of the combinations, from the two-way loads of the primitive
    /// components.
    pub(super) fn loads(
        &self,
        influence: &[Vec<f64>; PRIMITIVE_TARGETS],
        control: Option<(&ControlAdjustment, &LeftOut, &[f64])>,
        joint: Option<&JointShift>,
    ) -> Result<Loads> {
        let two_way = with_weights(influence, &self.weights);
        let Some((adjustment, left_out, sum)) = control else {
            return Ok(Loads {
                two_way,
                controls: None,
            });
        };
        let outcomes = (sum, left_out.residuals().1);
        let mut controls = control_loads(adjustment, outcomes, slices(&two_way), joint)?;
        if let Some(own) = &self.own {
            controls.subtract_half(own);
        }
        Ok(Loads {
            two_way: core::array::from_fn(|_| Vec::new()),
            controls: Some(controls),
        })
    }
}

pub(super) struct Loads {
    two_way: [Vec<f64>; TARGETS],
    controls: Option<ControlLoads>,
}

impl Loads {
    /// The inputs of the evaluation of `batch`, given those of the four components.
    pub(super) fn input<'a>(
        &'a self,
        batch: &'a Batch,
        ratio: &'a [Vec<f64>; TARGETS],
        targets: PanelOutcome<'a>,
    ) -> PanelOutcome<'a> {
        PanelOutcome {
            load: slices(self.controls.as_ref().map_or(&self.two_way, |x| &x.unit)),
            ratio: slices(ratio),
            controls: self
                .controls
                .as_ref()
                .zip(targets.controls)
                .map(|(x, of_targets)| ControlOutcome {
                    within: slices(&x.within),
                    bound: slices(&x.bound),
                    ..of_targets
                }),
            blocks: targets.blocks.map(|blocks| StayerBlocks {
                pairs: [0.0; TARGETS],
                controls: batch.blocks.as_ref().map(slices),
                ..blocks
            }),
            leading: None,
            ..targets
        }
    }
}

/// The quantities of a request with their variances. `null` marks the components that the network makes
/// zero: a combination of these alone has no variance.
pub(super) fn results(
    quantities: &[SplitCombination],
    batches: &[Batch],
    report: &PanelReport,
    null: [bool; PRIMITIVE_TARGETS],
) -> Result<Vec<SplitCombination>> {
    let mut evaluated = batches.iter().flat_map(|batch| {
        (0..TARGETS).map(move |t| {
            batch
                .found
                .as_ref()
                .map(|x| (x.variance[t], x.replaced[t], x.numerical_error[t]))
        })
    });
    quantities
        .iter()
        .map(|quantity| {
            if !quantity.formed {
                return Ok(*quantity);
            }
            let weights = &quantity.weights;
            let (variance, replaced, numerical_error) = if multiple_of_firm(weights) {
                let square = weights[FIRM] * weights[FIRM];
                (
                    square * report.covariance[FIRM * (TARGETS + 1)],
                    report.replaced[FIRM],
                    square * report.numerical_error[FIRM],
                )
            } else {
                evaluated.next().flatten().ok_or_else(|| {
                    BackendError::invariant(
                        "split_combinations",
                        "the split pass lost a combination of the components",
                    )
                })?
            };
            // As for the components: a sum of squares that is negative is a failure of the pass.
            if !variance.is_finite() || variance < 0.0 {
                return Err(BackendError::invariant(
                    "split_combinations",
                    "the variance of a combination of the components is negative or nonfinite",
                ));
            }
            // A variance of zero says that there is no standard error.
            let size = weights.iter().map(|x| x.abs()).sum();
            let of_null = weights.iter().zip(null).all(|(&x, null)| null || x == 0.0);
            let none = of_null || report.no_variance(variance, size);
            let (variance, replaced, numerical_error) = if none {
                (0.0, 0, 0.0)
            } else {
                (variance, replaced, numerical_error)
            };
            Ok(SplitCombination {
                variance,
                replaced,
                numerical_error,
                ..*quantity
            })
        })
        .collect()
}
