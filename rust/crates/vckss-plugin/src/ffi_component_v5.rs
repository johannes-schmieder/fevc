// SPDX-License-Identifier: MIT

//! Additive individual-result transport. Legacy result ABIs remain strict.
use super::*;
use vckss_core::component_inference::{
    ComponentJointStatus, ComponentQ0Status, PredictionSets, SplitCombinations,
};
use vckss_core::split_panel::{Sensitivity, LEAST_DONORS};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct VckssComponentInferenceResultReceiptV5 {
    pub v4: VckssComponentInferenceResultReceiptV4,
    pub joint_status: u32,
    /// 1: legacy cross-fitted match/observation; 2: residual moments;
    /// 3: leave-out residual; 4: repeat measurement; 5: split sample.
    pub variance_fit: u32,
    pub q0_status: [u32; 4],
    pub gram_probes: u32,
    /// 0: legacy; 1: unique key; 2: canonical observation rows; 3: canonical matches.
    pub ordering: u32,
    pub gram_rcond: f64,
    pub gram_inverse_relres: f64,
    pub variance_fit_relres: f64,
    pub positivity_floor: f64,
    pub floored_predictions: u64,
    pub nonpositive_predictions: u64,
}

const _: [(); 288] = [(); size_of::<VckssComponentInferenceResultReceiptV5>()];

#[no_mangle]
pub extern "C" fn vckss_rust_component_inference_interface_version() -> u32 {
    4
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn vckss_rust_engine_component_inference_result_v5(
    generation: u64,
    primitive: *mut f64,
    primitive_capacity: u64,
    covariance: *mut f64,
    covariance_capacity: u64,
    mcse: *mut f64,
    mcse_capacity: u64,
    spectrum: *mut f64,
    spectrum_capacity: u64,
    q1: *mut f64,
    q1_capacity: u64,
    summaries: *mut f64,
    summaries_capacity: u64,
    folds: *mut f64,
    folds_capacity: u64,
    cv: *mut f64,
    cv_capacity: u64,
    targets: *mut f64,
    targets_capacity: u64,
    output: *mut VckssComponentInferenceResultReceiptV5,
    output_capacity_bytes: u32,
) -> i32 {
    ffi_status(|| {
        require_output_capacity::<VckssComponentInferenceResultReceiptV5>(
            output.cast::<u8>(),
            output_capacity_bytes,
            "component V5 receipt",
        )?;
        // Validate the complete caller inventory before writing any matrix.
        for (buffer, capacity, count, label) in [
            (primitive, primitive_capacity, 9, "component primitive"),
            (covariance, covariance_capacity, 16, "component covariance"),
            (mcse, mcse_capacity, 9, "component MCSE"),
            (spectrum, spectrum_capacity, 60, "component spectrum"),
            (summaries, summaries_capacity, 24, "component summaries"),
            (folds, folds_capacity, 150, "component folds"),
            (cv, cv_capacity, 490, "component CV"),
            (targets, targets_capacity, 8, "component target status"),
        ] {
            require_component_output(buffer, capacity, count, label)?;
        }
        let handle = ContextHandle::from_generation(generation)?;
        let state = lock_engine("engine_component_inference_result_v5")?;
        let solved = state.registry.result(handle)?;
        let Some(generic) = solved.component_run() else {
            return Err(BackendError::invalid(
                "component_result_v5",
                "generic JLA required",
            ));
        };
        let result = generic.component_inference.as_ref().ok_or_else(|| {
            BackendError::invalid("component_result_v5", "no component attachment")
        })?;
        if result.q1.is_some() {
            require_component_output(q1, q1_capacity, 80, "component q1")?;
        } else if q1_capacity != 0 {
            return Err(BackendError::invalid(
                "component_result_v5",
                "q0 requires zero q1 capacity",
            ));
        }
        let receipt = receipt_v5(generation, result)?;
        let joint = result.joint_status == ComponentJointStatus::Computed;
        copy_component_output(
            primitive,
            primitive_capacity,
            if joint {
                &result.primitive_covariance
            } else {
                &[f64::NAN; 9]
            },
            "component primitive",
        )?;
        copy_component_output(
            covariance,
            covariance_capacity,
            if joint {
                &result.covariance
            } else {
                &[f64::NAN; 16]
            },
            "component covariance",
        )?;
        let target_values: [f64; 8] = core::array::from_fn(|index| {
            let target = index / 2;
            if index % 2 == 0 {
                result.covariance[target * 4 + target]
            } else {
                f64::from(result.q0_status[target] as u32)
            }
        });
        copy_component_output(
            targets,
            targets_capacity,
            &target_values,
            "component target status",
        )?;
        copy_component_output(mcse, mcse_capacity, &result.trace_mcse, "component MCSE")?;
        copy_component_output(
            spectrum,
            spectrum_capacity,
            &component_spectrum_values(&result.spectrum, &result.influence_concentration),
            "component spectrum",
        )?;
        if let Some(values) = &result.q1 {
            copy_component_output(
                q1,
                q1_capacity,
                &component_q1_values_v4(values),
                "component q1",
            )?;
        }
        if let Some(fit) = &result.structured_variance {
            copy_component_output(
                summaries,
                summaries_capacity,
                &component_variance_summary_values(&fit.summary),
                "component summaries",
            )?;
            copy_component_output(
                folds,
                folds_capacity,
                &component_fold_values(&fit.folds),
                "component folds",
            )?;
            copy_component_output(
                cv,
                cv_capacity,
                &component_cv_values(&fit.cv),
                "component CV",
            )?;
        } else {
            // Explicitly inapplicable, never fictitious successful CV results.
            copy_component_output(
                summaries,
                summaries_capacity,
                &[f64::NAN; 24],
                "component summaries",
            )?;
            copy_component_output(folds, folds_capacity, &[f64::NAN; 150], "component folds")?;
            copy_component_output(cv, cv_capacity, &[f64::NAN; 490], "component CV")?;
        }
        write_output(output, receipt);
        Ok(())
    })
}

fn receipt_v5(
    generation: u64,
    result: &ComponentInferenceResult,
) -> Result<VckssComponentInferenceResultReceiptV5> {
    let mut base = component_inference_result_receipt(
        generation,
        result,
        result.structured_variance.as_ref(),
    )?;
    base.schema_version = 5;
    let q1_present = result.q1.is_some();
    let computed_targets = result.q1.as_ref().map_or_else(
        || {
            result
                .q0_status
                .iter()
                .filter(|&&status| status == ComponentQ0Status::Computed)
                .count()
        },
        |targets| {
            targets
                .iter()
                .filter(|target| target.status == ComponentQ1Status::Computed)
                .count()
        },
    );
    let mut receipt = VckssComponentInferenceResultReceiptV5 {
        v4: VckssComponentInferenceResultReceiptV4 {
            v3: VckssComponentInferenceResultReceiptV3 {
                v2: base,
                q1_columns: if q1_present { 20 } else { 0 },
                critical_simulations: result.critical_simulations,
                maximum_remainder_identity_error: result.q1.as_ref().map_or(0.0, |targets| {
                    targets
                        .iter()
                        .map(|target| target.remainder_identity_error)
                        .fold(0.0, f64::max)
                }),
                reserved: 0,
            },
            computed_targets: to_u32(computed_targets, "computed targets")?,
            solver_columns: to_u32(
                result.used_solves()
                    + result
                        .residual_moments
                        .as_ref()
                        .map_or(0, |fit| fit.projections.len()),
                "inference solver columns",
            )?,
            critical_draws: result.q1.as_ref().map_or(0, |targets| {
                targets
                    .iter()
                    .map(|target| u64::from(target.critical_draws))
                    .sum()
            }),
        },
        joint_status: result.joint_status as u32,
        variance_fit: 1,
        q0_status: result.q0_status.map(|status| status as u32),
        gram_rcond: f64::NAN,
        gram_inverse_relres: f64::NAN,
        variance_fit_relres: f64::NAN,
        positivity_floor: f64::NAN,
        ..VckssComponentInferenceResultReceiptV5::default()
    };
    if let Some(fit) = &result.residual_moments {
        receipt.variance_fit = 2;
        receipt.gram_probes = to_u32(fit.preparation.probes, "Gram probes")?;
        receipt.ordering = if fit.ordering_contract
            == vckss_core::residual_moment_inference::DESIGN_ORDERING_CONTRACT
        {
            2
        } else if fit.ordering_contract
            == vckss_core::residual_moment_inference::MATCH_ORDERING_CONTRACT
        {
            3
        } else if fit.ordering_contract == "FEVC-MIXED-DESIGN-ORDER-V1" {
            4
        } else {
            1
        };
        receipt.gram_rcond = fit.preparation.gram_rcond;
        receipt.gram_inverse_relres = fit.preparation.gram_inverse_relres;
        receipt.variance_fit_relres = fit.fit.moment_relative_residual;
        receipt.positivity_floor = fit.fit.positivity_floor;
        receipt.floored_predictions = to_u64(fit.fit.floored_predictions, "floored predictions")?;
        receipt.nonpositive_predictions =
            to_u64(fit.fit.nonpositive_predictions, "nonpositive predictions")?;
    } else if result.split_panel.is_some() {
        // Split-sample standard errors fit no variances: no Gram matrix, no
        // working variance and so no positivity floor.
        if result.residual_noise.is_none() {
            return Err(BackendError::invalid(
                "component_result_v5",
                "split-sample standard errors need the shared pass diagnostic",
            ));
        }
        receipt.variance_fit = 5;
    } else if let Some(noise) = &result.residual_noise {
        // No Gram matrix and no ordering contract: the working variance is an
        // ordinary least-squares fit of the leave-out products.
        // Repeat-measurement variances report their own fit code.
        receipt.variance_fit = if noise.repeat.is_some() { 4 } else { 3 };
        receipt.positivity_floor = noise.working_floor;
        receipt.floored_predictions = noise.working_floored;
    } else if result.structured_variance.is_none() {
        return Err(BackendError::invalid(
            "component_result_v5",
            "public inference requires fitted structured variances",
        ));
    }
    Ok(receipt)
}

/// Diagnostics that only leave-out residual standard errors produce.
///
/// `model_covariance` is the four-target covariance with the squared-residual
/// two-way signal replaced by its working-variance counterpart, row-major.
/// `residual_noise` is the pseudo-noise calibration of the signal term on the
/// three primitive targets, with its Monte Carlo error beside it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct VckssLeaveoutResidualDiagnosticV1 {
    pub struct_size: u32,
    pub schema_version: u32,
    pub generation: u64,
    pub draws: u32,
    pub controls: u32,
    pub mover_terms: u32,
    pub stayer_terms: u32,
    pub offset_pass_solves: u64,
    pub working_floored: u64,
    pub working_floor: f64,
    pub signal_truncation: f64,
    pub effective_rank: [f64; 4],
    pub model_covariance: [f64; 16],
    pub residual_noise: [f64; 9],
    pub residual_noise_mcse: [f64; 9],
}

const _: [(); 368] = [(); size_of::<VckssLeaveoutResidualDiagnosticV1>()];

#[no_mangle]
pub extern "C" fn vckss_rust_engine_leaveout_residual_diagnostic_v1(
    generation: u64,
    output: *mut VckssLeaveoutResidualDiagnosticV1,
    output_capacity_bytes: u32,
) -> i32 {
    ffi_status(|| {
        require_output_capacity::<VckssLeaveoutResidualDiagnosticV1>(
            output.cast::<u8>(),
            output_capacity_bytes,
            "leave-out residual diagnostic",
        )?;
        let handle = ContextHandle::from_generation(generation)?;
        let state = lock_engine("engine_leaveout_residual_diagnostic")?;
        let solved = state.registry.result(handle)?;
        let Some(generic) = solved.component_run() else {
            return Err(BackendError::new(
                ErrorCode::UnsupportedFeature,
                "engine_leaveout_residual_diagnostic",
                "leave-out residual diagnostics require generic JLA",
            ));
        };
        let diagnostic = generic
            .component_inference
            .as_ref()
            .and_then(|result| result.residual_noise.as_ref())
            .ok_or_else(|| {
                BackendError::new(
                    ErrorCode::UnsupportedFeature,
                    "engine_leaveout_residual_diagnostic",
                    "the generation has no leave-out residual standard errors",
                )
            })?;
        write_output(
            output,
            VckssLeaveoutResidualDiagnosticV1 {
                struct_size: struct_size_u32::<VckssLeaveoutResidualDiagnosticV1>()?,
                schema_version: 1,
                generation,
                draws: diagnostic.draws,
                controls: to_u32(diagnostic.controls, "control count")?,
                mover_terms: to_u32(diagnostic.working_terms[0], "mover working terms")?,
                stayer_terms: to_u32(diagnostic.working_terms[1], "stayer working terms")?,
                offset_pass_solves: to_u64(diagnostic.offset_pass_solves, "offset-pass solves")?,
                working_floored: diagnostic.working_floored,
                working_floor: diagnostic.working_floor,
                signal_truncation: diagnostic.signal_truncation,
                effective_rank: diagnostic.effective_rank,
                model_covariance: diagnostic.model_covariance,
                residual_noise: diagnostic.residual_noise,
                residual_noise_mcse: diagnostic.residual_noise_mcse,
            },
        );
        Ok(())
    })
}

/// Shape of the repeat-measurement variances: the movers' two-step model and
/// the stayers who received their own sample variance.
///
/// `profile` holds the coefficients of the intercept, the standardised worker
/// effect and its square, the standardised firm effect and its square, and
/// their product, zero where a term is inactive. `stayer_pair_term` is the
/// closed-form term for the pairs of rows of one stayer in the worker-variance
/// entry of the covariance.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct VckssRepeatMeasurementDiagnosticV1 {
    pub struct_size: u32,
    pub schema_version: u32,
    pub generation: u64,
    pub scale_terms: u32,
    pub profile_terms: u32,
    pub scale_floored: u64,
    pub stayers: u64,
    pub stayer_units: u64,
    pub stayer_floored: u64,
    pub scale_floor: f64,
    pub stayer_pair_term: f64,
    pub profile: [f64; 6],
}

const _: [(); 120] = [(); size_of::<VckssRepeatMeasurementDiagnosticV1>()];

#[no_mangle]
pub extern "C" fn vckss_rust_engine_repeat_measurement_diagnostic_v1(
    generation: u64,
    output: *mut VckssRepeatMeasurementDiagnosticV1,
    output_capacity_bytes: u32,
) -> i32 {
    ffi_status(|| {
        require_output_capacity::<VckssRepeatMeasurementDiagnosticV1>(
            output.cast::<u8>(),
            output_capacity_bytes,
            "repeat-measurement diagnostic",
        )?;
        let handle = ContextHandle::from_generation(generation)?;
        let state = lock_engine("engine_repeat_measurement_diagnostic")?;
        let solved = state.registry.result(handle)?;
        let Some(generic) = solved.component_run() else {
            return Err(BackendError::new(
                ErrorCode::UnsupportedFeature,
                "engine_repeat_measurement_diagnostic",
                "repeat-measurement diagnostics require generic JLA",
            ));
        };
        let shape = generic
            .component_inference
            .as_ref()
            .and_then(|result| result.residual_noise.as_ref())
            .and_then(|diagnostic| diagnostic.repeat.as_ref())
            .ok_or_else(|| {
                BackendError::new(
                    ErrorCode::UnsupportedFeature,
                    "engine_repeat_measurement_diagnostic",
                    "the generation has no repeat-measurement standard errors",
                )
            })?;
        write_output(
            output,
            VckssRepeatMeasurementDiagnosticV1 {
                struct_size: struct_size_u32::<VckssRepeatMeasurementDiagnosticV1>()?,
                schema_version: 1,
                generation,
                scale_terms: to_u32(shape.scale_terms, "scale terms")?,
                profile_terms: to_u32(shape.profile_terms, "profile terms")?,
                scale_floored: shape.scale_floored,
                stayers: shape.stayers,
                stayer_units: shape.stayer_units,
                stayer_floored: shape.stayer_floored,
                scale_floor: shape.scale_floor,
                stayer_pair_term: shape.stayer_pair_term,
                profile: shape.profile,
            },
        );
        Ok(())
    })
}

/// Leading direction and `q = 1` decomposition of one reported target under
/// repeat-measurement standard errors. `status` is the target's code of the
/// decomposition (0 computed, 1 nonpositive variance, 2 singular pair, 3 no
/// interval). `leading_variance` is the larger of the leave-out and the
/// fitted value; the leave-out value recentres the leading square.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct VckssRepeatMeasurementLeadingTargetV1 {
    pub status: u32,
    pub converged: u32,
    pub steps: u32,
    pub critical_draws: u32,
    pub eigenvalue: f64,
    pub second_eigenvalue: f64,
    pub residual: f64,
    pub leading_share: f64,
    pub maximum_weight_squared: f64,
    pub point_estimate: f64,
    pub leading_score: f64,
    pub leading_variance_leave_out: f64,
    pub leading_variance_fitted: f64,
    pub leading_variance: f64,
    pub remainder_estimate: f64,
    pub remainder_identity_error: f64,
    pub leading_remainder_covariance: f64,
    pub remainder_variance: f64,
    pub remainder_influence_variance: f64,
    pub remainder_trace_variance: f64,
    pub remainder_trace_mcse: f64,
    pub remainder_pair_term: f64,
    pub standardized_determinant: f64,
    pub curvature: f64,
    pub critical_value: f64,
    pub confidence_lower: f64,
    pub confidence_upper: f64,
    pub leading_f_statistic: f64,
}

/// Leading directions of the four reported targets (worker variance, firm
/// variance, covariance, variance of the sum) and the linear solves they
/// added. `present` is zero, and everything after it is zero, when the
/// request did not ask for them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct VckssRepeatMeasurementLeadingV1 {
    pub struct_size: u32,
    pub schema_version: u32,
    pub generation: u64,
    pub present: u32,
    pub direction_solves: u32,
    pub influence_solves: u32,
    pub kernel_solves: u32,
    pub critical_simulations: u32,
    pub reserved: u32,
    pub target: [VckssRepeatMeasurementLeadingTargetV1; 4],
}

const _: [(); 208] = [(); size_of::<VckssRepeatMeasurementLeadingTargetV1>()];
const _: [(); 872] = [(); size_of::<VckssRepeatMeasurementLeadingV1>()];

#[no_mangle]
pub extern "C" fn vckss_rust_engine_repeat_measurement_leading_v1(
    generation: u64,
    output: *mut VckssRepeatMeasurementLeadingV1,
    output_capacity_bytes: u32,
) -> i32 {
    ffi_status(|| {
        require_output_capacity::<VckssRepeatMeasurementLeadingV1>(
            output.cast::<u8>(),
            output_capacity_bytes,
            "repeat-measurement leading directions",
        )?;
        let handle = ContextHandle::from_generation(generation)?;
        let state = lock_engine("engine_repeat_measurement_leading")?;
        let solved = state.registry.result(handle)?;
        let Some(generic) = solved.component_run() else {
            return Err(BackendError::new(
                ErrorCode::UnsupportedFeature,
                "engine_repeat_measurement_leading",
                "repeat-measurement diagnostics require generic JLA",
            ));
        };
        // Split-sample standard errors keep the same record beside their
        // report; the repeat-measurement source keeps it in its shape.
        let result = generic.component_inference.as_ref();
        let leading = match result.and_then(|result| result.split_panel.as_ref()) {
            Some(_) => result.and_then(|result| result.split_leading.as_ref()),
            None => result
                .and_then(|result| result.residual_noise.as_ref())
                .and_then(|diagnostic| diagnostic.repeat.as_ref())
                .ok_or_else(|| {
                    BackendError::new(
                        ErrorCode::UnsupportedFeature,
                        "engine_repeat_measurement_leading",
                        "the generation has no repeat-measurement standard errors",
                    )
                })?
                .leading
                .as_ref(),
        };
        let mut value = VckssRepeatMeasurementLeadingV1 {
            struct_size: struct_size_u32::<VckssRepeatMeasurementLeadingV1>()?,
            schema_version: 1,
            generation,
            ..VckssRepeatMeasurementLeadingV1::default()
        };
        if let Some(leading) = leading {
            value.present = 1;
            value.direction_solves = leading.direction_solves;
            value.influence_solves = leading.influence_solves;
            value.kernel_solves = leading.kernel_solves;
            value.critical_simulations = leading.critical_simulations;
            for target in 0..4 {
                let spectrum = &leading.spectrum[target];
                let q1 = &leading.q1[target];
                value.target[target] = VckssRepeatMeasurementLeadingTargetV1 {
                    status: q1.status as u32,
                    converged: u32::from(spectrum.certified),
                    steps: spectrum.iterations,
                    critical_draws: q1.critical_draws,
                    eigenvalue: spectrum.leading_eigenvalue,
                    second_eigenvalue: spectrum.second_eigenvalue,
                    residual: spectrum.leading_residual,
                    leading_share: spectrum.leading_share,
                    maximum_weight_squared: spectrum.maximum_mode_weight_squared,
                    point_estimate: q1.point_estimate,
                    leading_score: q1.leading_score,
                    leading_variance_leave_out: q1.leading_variance_correction,
                    leading_variance_fitted: leading.leading_variance_fitted[target],
                    leading_variance: q1.leading_variance,
                    remainder_estimate: q1.remainder_estimate,
                    remainder_identity_error: q1.remainder_identity_error,
                    leading_remainder_covariance: q1.leading_remainder_covariance,
                    remainder_variance: q1.remainder_variance,
                    remainder_influence_variance: q1.remainder_influence_variance,
                    remainder_trace_variance: q1.remainder_trace_variance,
                    remainder_trace_mcse: q1.remainder_trace_mcse,
                    remainder_pair_term: leading.remainder_pair_term[target],
                    standardized_determinant: q1.standardized_determinant,
                    curvature: q1.curvature,
                    critical_value: q1.critical_value,
                    confidence_lower: q1.confidence_lower,
                    confidence_upper: q1.confidence_upper,
                    leading_f_statistic: q1.leading_f_statistic,
                };
            }
        }
        write_output(output, value);
        Ok(())
    })
}

/// One reported target of split-sample standard errors. `variance` is the
/// estimate; `first_split`, `first_single` and `first_contrast` the parts of
/// its first term, `pair` the separable pair sum and `fallback` the bound
/// 4 sum (load times one leave-out residual)^2. `numerical_error` is the numerical
/// standard error of the reported variance from every random projection and draw, and
/// `pair_error` that of the pair sum alone, which is part of it where the estimate was not
/// replaced. `replaced` is 0 for the
/// estimate, 1 when a nonpositive estimate was replaced by its first term,
/// 2 when it was replaced by the fallback. `stayers` is the sum of the
/// stayers' squares when every stayer is one block, a fourth part of the first
/// term and part of the fallback. `share_variance`, `share_replaced` and
/// `share_score` are the reported variance, what replaced it and the variance
/// of the leading score with independent records of the stayers and the contrast
/// rule for two-match workers: the lead share is formed from them, so it does
/// not depend on either choice. `choice_spread` is the standard deviation of the
/// variance estimates over the choices of the prediction sets, 0 for one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct VckssSplitPanelTargetV1 {
    pub variance: f64,
    pub first_split: f64,
    pub first_single: f64,
    pub first_contrast: f64,
    pub pair: f64,
    pub fallback: f64,
    pub numerical_error: f64,
    pub replaced: u32,
    pub share_replaced: u32,
    pub stayers: f64,
    pub share_variance: f64,
    pub share_score: f64,
    pub pair_error: f64,
    pub choice_spread: f64,
}

/// Report of split-sample standard errors (KSS 2020) for the four reported
/// targets (worker variance, firm variance, covariance, variance of the
/// sum). `covariance` is row-major; its diagonal holds the reported
/// variances. Its other entries are zero, since no covariance of two components
/// is estimated, and the joint status of the receipt is never zero.
/// `counts` are mover units, two-match workers, edges with one
/// prediction, stayers, and the solves for exact rows of the kernel; `seconds`
/// the wall time of plan, leverage, target, solves and evaluation.
/// `stayer_blocks` is 1 when every stayer is one block, whose records may
/// depend on each other, and 0 when they are independent units;
/// `stayer_solves` counts the solves for the blocks and for the leading directions beside controls, one
/// per control for both.
/// `two_match_squares` is 1 when each match of a two-match worker, and each of
/// two independent records of a stayer, enters with its own square where the
/// kernel joins the two, and 0 when the two share the product of two residuals
/// of their contrast. `flagged_solves` counts the solves for the bounds of
/// units on which the fitted controls have a large leverage, 0 or 3.
/// `control_share` is the largest share of the variation of a direction of
/// the controls, net of the worker and firm effects, that one mover's match or
/// one stayer holds; 0 without controls. `replicate_solves` counts the solves for the
/// numerical error of the first term, three for each group of projections left out.
/// `exact_geometry` is 1 when the leave-out ratios and kernel entries are exact, on a small
/// panel, and 0 when they come from the projections. `score_solves` counts the solves for the
/// remainders' loads beside controls that are fitted jointly, one for each leading direction, 0 or 4.
/// `prediction_sets` is the number of choices of the prediction sets, 1 to 16, and `prediction_seed` the seed
/// of those after the first. The estimates are the means over the choices, the numbers of pairs totals.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct VckssSplitPanelReportV1 {
    pub struct_size: u32,
    pub schema_version: u32,
    pub generation: u64,
    pub listed_pairs: u64,
    pub frame_direct: u64,
    pub frame_shared: u64,
    pub frame_sampled_direct: u64,
    pub frame_sampled_shared: u64,
    pub counts: [u64; 5],
    pub covariance: [f64; 16],
    pub seconds: [f64; 5],
    pub target: [VckssSplitPanelTargetV1; 4],
    pub stayer_blocks: u32,
    pub stayer_solves: u32,
    pub two_match_squares: u32,
    pub flagged_solves: u32,
    pub control_share: f64,
    pub replicate_solves: u32,
    pub exact_geometry: u32,
    pub score_solves: u32,
    pub prediction_sets: u32,
    pub prediction_seed: u64,
}

const _: [(); 104] = [(); size_of::<VckssSplitPanelTargetV1>()];
const _: [(); 728] = [(); size_of::<VckssSplitPanelReportV1>()];

#[no_mangle]
pub extern "C" fn vckss_rust_engine_split_panel_report_v1(
    generation: u64,
    output: *mut VckssSplitPanelReportV1,
    output_capacity_bytes: u32,
) -> i32 {
    ffi_status(|| {
        require_output_capacity::<VckssSplitPanelReportV1>(
            output.cast::<u8>(),
            output_capacity_bytes,
            "split-sample report",
        )?;
        let handle = ContextHandle::from_generation(generation)?;
        let state = lock_engine("engine_split_panel_report")?;
        let solved = state.registry.result(handle)?;
        let Some(generic) = solved.component_run() else {
            return Err(BackendError::new(
                ErrorCode::UnsupportedFeature,
                "engine_split_panel_report",
                "split-sample standard errors require generic JLA",
            ));
        };
        let report = generic
            .component_inference
            .as_ref()
            .and_then(|result| result.split_panel.as_ref())
            .ok_or_else(|| {
                BackendError::new(
                    ErrorCode::UnsupportedFeature,
                    "engine_split_panel_report",
                    "the generation has no split-sample standard errors",
                )
            })?;
        let seconds = &report.seconds;
        write_output(
            output,
            VckssSplitPanelReportV1 {
                struct_size: struct_size_u32::<VckssSplitPanelReportV1>()?,
                schema_version: 8,
                generation,
                listed_pairs: report.listed_pairs,
                frame_direct: report.frame.direct,
                frame_shared: report.frame.shared,
                frame_sampled_direct: report.frame.sampled_direct,
                frame_sampled_shared: report.frame.sampled_shared,
                counts: report.counts,
                covariance: report.covariance,
                seconds: [
                    seconds.plan,
                    seconds.leverage,
                    seconds.target,
                    seconds.solves,
                    seconds.evaluate,
                ],
                target: core::array::from_fn(|index| {
                    let terms = &report.terms[index];
                    VckssSplitPanelTargetV1 {
                        variance: terms.variance,
                        first_split: terms.first_split,
                        first_single: terms.first_single,
                        first_contrast: terms.first_contrast,
                        pair: terms.pair,
                        fallback: terms.fallback,
                        numerical_error: report.numerical_error[index],
                        replaced: u32::from(report.replaced[index]),
                        share_replaced: u32::from(report.share_replaced[index]),
                        stayers: terms.stayers,
                        share_variance: report.share_variance[index],
                        share_score: report.share_score[index],
                        pair_error: report.pair_error[index],
                        choice_spread: report.choice_spread[index],
                    }
                }),
                stayer_blocks: u32::from(report.stayer_blocks),
                stayer_solves: report.stayer_solves,
                two_match_squares: u32::from(report.two_match_squares),
                flagged_solves: report.flagged_solves,
                control_share: report.control_share,
                replicate_solves: report.replicate_solves,
                exact_geometry: u32::from(report.exact),
                score_solves: report.score_solves,
                prediction_sets: report.choices,
                prediction_seed: report.choice_seed,
            },
        );
        Ok(())
    })
}

/// Linear combinations of the components for which a generation with split-sample standard errors
/// reports a standard error of its own: `count` rows of weights on the worker variance, the firm
/// variance and the covariance, at most four, none of them all zero. `quantities` adds 1 for the
/// correlation of the worker and firm effects and 2 for the shares of the worker variance, the firm
/// variance and twice the covariance in their sum, 4 for the sensitivity diagnostics, and 8 where
/// the user named the limit of the exact point estimate: the default of 500 in the solve request then
/// holds for the exact leave-out ratios behind the standard errors too, which are otherwise taken up to
/// 2,000 coefficients (any other limit holds for both); and 16 where `prediction_sets` and
/// `prediction_seed` hold the number of choices of the prediction sets, 1 to 16 or 0 for the package's
/// rule, and their seed, which are zero otherwise. A request names at least one of all these. It
/// comes between the attachment of the standard errors and the solve, and replaces an earlier one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct VckssSplitCombinationsRequestV1 {
    pub struct_size: u32,
    pub schema_version: u32,
    pub count: u32,
    pub quantities: u32,
    pub weights: [[f64; 3]; 4],
    pub prediction_sets: u32,
    pub reserved: u32,
    pub prediction_seed: u64,
}

/// One of them. `kind` is 0 for a combination, 1 for the correlation and 2, 3 and 4 for the shares of
/// the worker variance, the firm variance and twice the covariance. `estimate` is the combination of
/// the point estimates, or the correlation or the share at them, `variance` its split-sample variance,
/// estimated for the combination with these `weights`, which for the kinds 1 to 4 are the gradient at
/// the point estimates, and `numerical_error` the numerical standard error of that variance.
/// `replaced` says what replaced a variance that was not positive, as in `VckssSplitPanelTargetV1`,
/// and is 3 where a denominator of the correlation or the share is not positive: the estimate is then not a
/// number and the other values are zero.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct VckssSplitCombinationV1 {
    pub weights: [f64; 3],
    pub estimate: f64,
    pub variance: f64,
    pub numerical_error: f64,
    pub replaced: u32,
    pub kind: u32,
}

/// One sensitivity diagnostic: a variance, or a point estimate with its two ends. `status` is 0 where
/// it is given; 1 with too few donors; 2 where an average of the donors is not positive; 3 where a variance
/// and its first term are not; 4 for a point estimate with a range alone; 5 without stayers; 6 where the
/// stayers' part of the kernel is not at hand. A number that is not there is zero. `replaced` is 1 for a
/// variance that was not positive, whose first term stands for it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct VckssSplitSensitivityRowV1 {
    pub value: f64,
    pub low: f64,
    pub high: f64,
    pub status: u32,
    pub replaced: u32,
}

/// The matches with one number of records: donors, stayers, the length of the donors that stand for these (0
/// for the variance of one record from all donors) and the error variance of the match mean they are
/// given.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct VckssSplitLengthV1 {
    pub records: u64,
    pub donors: u64,
    pub stayers: u64,
    pub source: u64,
    pub variance: f64,
}

/// The sensitivity diagnostics of a solved generation; all zero without a request (`present` is 0).
/// `row` holds the variances of the four components, then the worker variance and the sum with the
/// variance of a match mean by length, then these two with the variance of one record. `singles` are the
/// movers' units and contrasts with one prediction, `extrapolated` the stayers without donors of their
/// own length. The last place of `length` holds all matches of more than 40 records together, without a
/// source and a variance.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct VckssSplitSensitivityV1 {
    pub present: u32,
    pub lengths: u32,
    pub donors: u64,
    pub singles: u64,
    pub stayers: u64,
    pub extrapolated: u64,
    pub unit_variance: f64,
    pub record_variance: f64,
    pub row: [VckssSplitSensitivityRowV1; 8],
    pub length: [VckssSplitLengthV1; 41],
}

impl Default for VckssSplitSensitivityV1 {
    fn default() -> Self {
        Self {
            present: 0,
            lengths: 0,
            donors: 0,
            singles: 0,
            stayers: 0,
            extrapolated: 0,
            unit_variance: 0.0,
            record_variance: 0.0,
            row: [VckssSplitSensitivityRowV1::default(); 8],
            length: [VckssSplitLengthV1::default(); 41],
        }
    }
}

impl VckssSplitSensitivityV1 {
    fn of(found: &Sensitivity) -> Self {
        let mut out = Self {
            present: 1,
            donors: found.donors,
            singles: found.singles,
            stayers: found.stayers,
            extrapolated: found.extrapolated,
            unit_variance: found.unit_variance,
            record_variance: found.record_variance,
            ..Self::default()
        };
        let variances = found.variance.iter().map(|x| VckssSplitSensitivityRowV1 {
            value: x.variance,
            low: x.variance,
            high: x.variance,
            status: x.status as u32,
            replaced: u32::from(x.replaced),
        });
        let points = found.by_length.iter().chain(&found.by_record);
        let points = points.map(|x| VckssSplitSensitivityRowV1 {
            value: x.estimate,
            low: x.range[0],
            high: x.range[1],
            status: x.status as u32,
            replaced: 0,
        });
        for (out, row) in out.row.iter_mut().zip(variances.chain(points)) {
            *out = row;
        }
        let longest = out.length.len() as u64;
        for x in &found.lengths {
            let pooled = x.records >= longest;
            let same = out.lengths > 0 && out.length[out.lengths as usize - 1].records == longest;
            out.lengths += u32::from(!(pooled && same));
            let one = &mut out.length[out.lengths as usize - 1];
            one.records = x.records.min(longest);
            one.donors += x.donors;
            one.stayers += x.stayers;
            if !pooled {
                (one.source, one.variance) = (x.source, x.variance);
            }
        }
        out
    }
}

/// The combinations of a solved generation in the order of the request, then the correlation and the
/// three shares; the places beyond `count` are zero, and `count` is zero without a request. Then the
/// sensitivity diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct VckssSplitCombinationsV1 {
    pub struct_size: u32,
    pub schema_version: u32,
    pub generation: u64,
    pub count: u32,
    pub reserved: u32,
    pub combination: [VckssSplitCombinationV1; 8],
    pub sensitivity: VckssSplitSensitivityV1,
}

const _: [(); 128] = [(); size_of::<VckssSplitCombinationsRequestV1>()];
const _: [(); 56] = [(); size_of::<VckssSplitCombinationV1>()];
const _: [(); 32] = [(); size_of::<VckssSplitSensitivityRowV1>()];
const _: [(); 40] = [(); size_of::<VckssSplitLengthV1>()];
const _: [(); 1952] = [(); size_of::<VckssSplitSensitivityV1>()];
const _: [(); 2424] = [(); size_of::<VckssSplitCombinationsV1>()];

#[no_mangle]
pub extern "C" fn vckss_rust_engine_split_combinations_request_v1(
    generation: u64,
    request: *const VckssSplitCombinationsRequestV1,
) -> i32 {
    ffi_status(|| {
        const PHASE: &str = "engine_split_combinations_request";
        let request = copy_sized_struct(request, "split-sample combinations request")?;
        let choices = request.quantities & 16 != 0;
        if request.schema_version != 5
            || request.count > 4
            || request.quantities > 31
            || request.count + request.quantities == 0
            || request.prediction_sets > 16
            || request.reserved != 0
            || (!choices && (request.prediction_sets != 0 || request.prediction_seed != 0))
        {
            return Err(BackendError::invalid(
                PHASE,
                "the split-sample combinations request is malformed",
            ));
        }
        let combinations = SplitCombinations {
            weights: request.weights[..request.count as usize].to_vec(),
            correlation: request.quantities & 1 != 0,
            shares: request.quantities & 2 != 0,
            sensitivity: if request.quantities & 4 != 0 {
                LEAST_DONORS
            } else {
                0
            },
            prediction_sets: if choices {
                PredictionSets {
                    count: request.prediction_sets as usize,
                    seed: request.prediction_seed,
                }
            } else {
                PredictionSets::AUTOMATIC
            },
        };
        combinations.validate()?;
        let handle = ContextHandle::from_generation(generation)?;
        let mut state = lock_engine(PHASE)?;
        state.registry.augment_prepared(handle, |prepared| {
            let component = prepared
                .component_inference
                .as_mut()
                .filter(|x| x.core.split_sample)
                .ok_or_else(|| {
                    BackendError::new(
                        ErrorCode::UnsupportedFeature,
                        PHASE,
                        "combinations of the components need split-sample standard errors",
                    )
                })?;
            component.core.combinations = combinations;
            component.exact_limit_named = request.quantities & 8 != 0;
            Ok(())
        })
    })
}

#[no_mangle]
pub extern "C" fn vckss_rust_engine_split_combinations_v1(
    generation: u64,
    output: *mut VckssSplitCombinationsV1,
    output_capacity_bytes: u32,
) -> i32 {
    ffi_status(|| {
        const PHASE: &str = "engine_split_combinations";
        require_output_capacity::<VckssSplitCombinationsV1>(
            output.cast::<u8>(),
            output_capacity_bytes,
            "split-sample combinations",
        )?;
        let handle = ContextHandle::from_generation(generation)?;
        let state = lock_engine(PHASE)?;
        let solved = state.registry.result(handle)?;
        let result = solved
            .component_run()
            .and_then(|generic| generic.component_inference.as_ref());
        let result = result.filter(|x| x.split_panel.is_some()).ok_or_else(|| {
            BackendError::new(
                ErrorCode::UnsupportedFeature,
                PHASE,
                "the generation has no split-sample standard errors",
            )
        })?;
        let found = result.split_combinations.as_slice();
        let sensitivity = result.split_sensitivity.as_ref();
        let mut out = VckssSplitCombinationsV1 {
            struct_size: struct_size_u32::<VckssSplitCombinationsV1>()?,
            schema_version: 3,
            generation,
            count: found.len() as u32,
            sensitivity: sensitivity
                .map(VckssSplitSensitivityV1::of)
                .unwrap_or_default(),
            ..VckssSplitCombinationsV1::default()
        };
        if found.len() > out.combination.len() {
            return Err(BackendError::invariant(
                PHASE,
                "the generation has more combinations than its request holds",
            ));
        }
        for (out, x) in out.combination.iter_mut().zip(found) {
            *out = VckssSplitCombinationV1 {
                weights: x.weights,
                estimate: x.estimate,
                variance: x.variance,
                numerical_error: x.numerical_error,
                replaced: if x.formed { u32::from(x.replaced) } else { 3 },
                kind: x.kind as u32,
            };
        }
        write_output(output, out);
        Ok(())
    })
}

/// Solves of the split-sample pass. `exact_units` are the units whose rows of
/// the kernel are solved for. `deferred_columns` are the solver columns of
/// the whole pass that the complete residual of the model operator certified
/// while the direct solver's own check of the same residual stood above the
/// gate; `deferred_residual` is the largest residual of that check among
/// them and `accurate_residual` the largest residual of the model operator,
/// which is within the solver's tolerance. Without such columns the three are
/// zero.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct VckssSplitPanelSolvesV1 {
    pub struct_size: u32,
    pub schema_version: u32,
    pub generation: u64,
    pub exact_units: u64,
    pub deferred_columns: u64,
    pub deferred_residual: f64,
    pub accurate_residual: f64,
}

const _: [(); 48] = [(); size_of::<VckssSplitPanelSolvesV1>()];

#[no_mangle]
pub extern "C" fn vckss_rust_engine_split_panel_solves_v1(
    generation: u64,
    output: *mut VckssSplitPanelSolvesV1,
    output_capacity_bytes: u32,
) -> i32 {
    ffi_status(|| {
        require_output_capacity::<VckssSplitPanelSolvesV1>(
            output.cast::<u8>(),
            output_capacity_bytes,
            "split-sample solves",
        )?;
        let handle = ContextHandle::from_generation(generation)?;
        let state = lock_engine("engine_split_panel_solves")?;
        let solved = state.registry.result(handle)?;
        let Some(generic) = solved.component_run() else {
            return Err(BackendError::new(
                ErrorCode::UnsupportedFeature,
                "engine_split_panel_solves",
                "split-sample standard errors require generic JLA",
            ));
        };
        let solves = generic
            .component_inference
            .as_ref()
            .and_then(|result| result.split_panel.as_ref())
            .ok_or_else(|| {
                BackendError::new(
                    ErrorCode::UnsupportedFeature,
                    "engine_split_panel_solves",
                    "the generation has no split-sample standard errors",
                )
            })?
            .solves;
        write_output(
            output,
            VckssSplitPanelSolvesV1 {
                struct_size: struct_size_u32::<VckssSplitPanelSolvesV1>()?,
                schema_version: 1,
                generation,
                exact_units: solves.exact_units,
                deferred_columns: solves.deferred_columns,
                deferred_residual: solves.deferred_residual,
                accurate_residual: solves.accurate_residual,
            },
        );
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use vckss_core::split_panel::{ImputedPoint, ImputedVariance, LengthDonors, SensitivityStatus};

    /// The rows in their order, and the matches of more than 40 records in one place without a source.
    #[test]
    fn long_matches_share_the_last_place() {
        let length = |records: u64| LengthDonors {
            records,
            donors: 1,
            stayers: 2,
            source: 1,
            variance: 0.5,
        };
        let mut found = Sensitivity {
            stayers: 12,
            lengths: [2, 39, 40, 41, 60, 300].map(length).to_vec(),
            ..Sensitivity::default()
        };
        found.variance[3] = ImputedVariance {
            variance: 4.0,
            replaced: true,
            status: SensitivityStatus::Given,
        };
        found.by_record[1] = ImputedPoint {
            estimate: 0.0,
            range: [1.0, 2.0],
            status: SensitivityStatus::RangeOnly,
        };
        let out = VckssSplitSensitivityV1::of(&found);
        assert_eq!((out.present, out.lengths, out.stayers), (1, 4, 12));
        let records: Vec<u64> = out.length[..5].iter().map(|x| x.records).collect();
        assert_eq!(records, [2, 39, 40, 41, 0]);
        assert_eq!((out.length[2].source, out.length[2].variance), (1, 0.5));
        let last = VckssSplitLengthV1 {
            records: 41,
            donors: 3,
            stayers: 6,
            source: 0,
            variance: 0.0,
        };
        assert_eq!(out.length[3], last);
        let row = |k: usize| {
            let x = out.row[k];
            (x.value, x.low, x.high, x.status, x.replaced)
        };
        assert_eq!(row(3), (4.0, 4.0, 4.0, 0, 1));
        assert_eq!(row(7), (0.0, 1.0, 2.0, 4, 0));
        assert_eq!(row(6), (0.0, 0.0, 0.0, 0, 0));
    }
}
