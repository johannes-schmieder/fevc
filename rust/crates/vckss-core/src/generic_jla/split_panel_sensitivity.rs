// SPDX-License-Identifier: MIT

//! Inputs of the sensitivity diagnostics (`crate::split_panel::Sensitivity`) from the pass.
//!
//! The point estimate is off by tr(C_gg W) for a stayer g with error covariance matrix W, C the kernel of
//! the estimate. With one variance m on the diagonal of W that is m 1'C_gg 1 less the mean of
//! q = sum_r (C_gg 1)_r e_r^2 - e'C_gg e, with e the deviations of the outcomes from their mean.
//! 1'C_gg 1 is (n/N)(1 - n/N) for the worker variance and the sum, beside controls as well: the
//! stayer's rows of the residualized controls sum to zero, and its residuals for a constant are zero.
//! Beside controls C_gg has parts of theirs, and q follows from quadratic forms d'C_gg d, which the pass has in closed form for any d
//! (`Stayers`). No solve is added.

use rayon::prelude::*;

use super::split_panel_attachment::LeftOut;
use super::split_panel_stayers::{Coefficients, Inputs, Stayers};
use super::*;
use crate::split_panel::{
    PanelOutcome, PanelReport, Sensitivity, SensitivityInput, StayerBlocks, StayerForms, CORRECTED,
    REPORTED, TARGETS,
};

/// What the forms beside controls take.
pub(super) struct Controls<'a> {
    pub(super) inputs: Inputs<'a>,
    /// The controls' two-way coefficients, where the pass has them.
    pub(super) coefficients: Option<&'a Coefficients>,
    pub(super) left_out: &'a LeftOut,
    /// The two-way ratios of the targets.
    pub(super) ratios: &'a [Vec<f64>; TARGETS],
}

/// The diagnostics for the inputs and the report of the pass. `net` holds the outcomes net of the fitted
/// controls by stored row, and an average is taken over at least `least` donors.
pub(super) fn diagnostics(
    problem: &CompressedProblem,
    panel: &SplitPanel,
    (plan, movers): (&MatchPlan, usize),
    (input, report): (PanelOutcome<'_>, &PanelReport),
    (net, point): (&[f64], [f64; PRIMITIVE_TARGETS]),
    controls: Option<Controls<'_>>,
    least: usize,
) -> Result<Sensitivity> {
    let square = |rows: &Vec<usize>| -> f64 {
        let weight = |r: usize| problem.frequency[r] as f64;
        let mass: f64 = rows.iter().map(|&r| weight(r)).sum();
        let mean = rows.iter().map(|&r| weight(r) * net[r]).sum::<f64>() / mass;
        rows.iter()
            .map(|&r| weight(r) * (net[r] - mean).powi(2))
            .sum()
    };
    let within: Vec<f64> = panel.install(|| plan.rows[..movers].par_iter().map(square).collect());
    let found = match &controls {
        Some(controls) => forms(problem, panel, &input, controls)?,
        None => None,
    };
    #[cfg(test)]
    super::split_panel_attachment::TAKEN.with_borrow_mut(|x| {
        x.net = net.to_vec();
        x.forms = found.iter().flatten().cloned().collect();
    });
    let [w, f, c] = point;
    panel.sensitivity(
        input,
        report,
        SensitivityInput {
            point: [w, w + f + 2.0 * c],
            within: &within,
            forms: match (&controls, &found) {
                (None, _) => StayerForms::TwoWay,
                (Some(_), Some([a, b])) => StayerForms::Given([a, b]),
                (Some(_), None) => StayerForms::Missing,
            },
            least,
        },
    )
}

/// q by stayer for the worker variance and the sum: with x = e^2 and a constant s of its size,
/// 1'C_gg x is ((x + s)'C_gg (x + s) - x'C_gg x - s^2 1'C_gg 1) / 2s.
fn forms(
    problem: &CompressedProblem,
    panel: &SplitPanel,
    input: &PanelOutcome<'_>,
    controls: &Controls<'_>,
) -> Result<Option<[Vec<f64>; 2]>> {
    let Some(coefficients) = controls.coefficients else {
        return Ok(None);
    };
    let units = input.outcome.len();
    let stayers = panel.stayer_count();
    let mut deviation = vec![0.0; units];
    let mut square = vec![0.0; units];
    let mut total = StableAccumulator::default();
    for g in 0..stayers {
        let group = panel.stayer(g);
        let sum: f64 = group.iter().map(|&u| input.outcome[u as usize]).sum();
        let mean = sum / group.len() as f64;
        for &u in group {
            let e = input.outcome[u as usize] - mean;
            deviation[u as usize] = e;
            square[u as usize] = e * e;
            total.add(e * e);
        }
    }
    let size = total.finish() / units as f64;
    if size == 0.0 {
        return Ok(Some([vec![0.0; stayers], vec![0.0; stayers]]));
    }
    let joint = controls.left_out.joint_ratios(&REPORTED);
    let joint = joint.as_ref().map(|(ratio, level)| (ratio, level.as_ref()));
    let quadratic = |vector: Vec<f64>| -> Result<Vec<[f64; TARGETS]>> {
        let inputs = &controls.inputs;
        let of = Stayers::of_vector(inputs, coefficients, vector);
        let own = of.estimate(problem, inputs, &REPORTED, controls.ratios, joint)?;
        let blocks = StayerBlocks {
            deviation: &of.deviation,
            pairs: [0.0; TARGETS],
            centered: inputs.centered,
            controls: Some(own.each_ref().map(Vec::as_slice)),
        };
        Ok(panel.stayer_quadratics(input, &blocks))
    };
    let raised = square.iter().map(|x| x / size + 1.0).collect();
    let raised = quadratic(raised)?;
    let plain = quadratic(square.iter().map(|x| x / size).collect())?;
    let own = quadratic(deviation)?;
    let of = |t: usize| -> Vec<f64> {
        (0..stayers)
            .map(|g| {
                let share = panel.stayer(g).len() as f64 / input.records;
                let one = share * (1.0 - share);
                0.5 * size * (raised[g][t] - plain[g][t] - one) - own[g][t]
            })
            .collect()
    };
    Ok(Some(CORRECTED.map(of)))
}
