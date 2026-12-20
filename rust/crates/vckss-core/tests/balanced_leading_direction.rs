// SPDX-License-Identifier: MIT

//! Leading directions of the `q = 1` reference on a balanced panel.
//!
//! When every worker is at every firm once, the centred worker and firm designs are orthogonal:
//! the covariance target is zero and the worker and firm targets have one eigenvalue each,
//! `1 / n` under the normal matrix. The direction of one target then lies in the null space of
//! the next, whose image of it is only rounding along the worker--firm null direction. Such a
//! right-hand side has no solution, and the standard errors used to stop with
//! `FULL_RESIDUAL_FAILED` on every solver route.

use vckss_core::batch_plan::BatchRequest;
use vckss_core::component_inference::{
    prepare_repeat_measurement_with_interrupt, prepare_split_sample_for_unit_with_interrupt,
    ComponentInferenceOptions, ComponentInferenceUnit, ComponentReferenceDistribution,
};
use vckss_core::full_cmg::FullCmgPlanOptions;
use vckss_core::generic_jla::{
    run_generic_jla_with_direct_attachments_interrupt,
    run_generic_jla_with_resolved_execution_interrupt, GenericJlaExecutionOptions,
    GenericJlaOptions,
};
use vckss_core::interrupt::NeverInterrupt;
use vckss_core::model_solver::ModelSolverRoute;
use vckss_core::problem::{CanonicalInput, CompressedProblem};
use vckss_core::structured_variance::StructuredVarianceOptions;
use vckss_core::types::{DeletionMode, InputColumns};

const WORKERS: usize = 12;
const FIRMS: usize = 4;

fn balanced() -> CompressedProblem {
    let n = WORKERS * FIRMS;
    let worker: Vec<u64> = (0..n).map(|i| (i / FIRMS) as u64 + 1).collect();
    let firm: Vec<u64> = (0..n).map(|i| (i % FIRMS) as u64 + 1).collect();
    let outcome = (0..n)
        .map(|i| 0.03 * worker[i] as f64 - 0.2 * firm[i] as f64 + ((i + 1) as f64 * 1.7).sin())
        .collect();
    let input = InputColumns {
        worker,
        firm,
        deletion: (1..=n as u64).collect(),
        outcome,
        frequency: vec![1; n],
        target_weight: vec![1.0; n],
        controls: Vec::new(),
    };
    CanonicalInput::from_validated(input.validate().unwrap())
        .unwrap()
        .compress(&vec![true; n])
        .unwrap()
}

fn leading_eigenvalues(split: bool, route: ModelSolverRoute) -> [f64; 4] {
    let problem = balanced();
    let never = &mut NeverInterrupt;
    let options = ComponentInferenceOptions {
        reference_distribution: ComponentReferenceDistribution::Q1,
        ..ComponentInferenceOptions::default()
    };
    let unit = ComponentInferenceUnit::Observation;
    let component = if split {
        prepare_split_sample_for_unit_with_interrupt(&problem, unit, options, never)
    } else {
        prepare_repeat_measurement_with_interrupt(
            &problem,
            unit,
            options,
            StructuredVarianceOptions::default(),
            never,
        )
    }
    .unwrap();
    let mut execution = GenericJlaExecutionOptions {
        estimator: GenericJlaOptions {
            deletion: DeletionMode::Observation,
            probes: 33,
            memory_budget: vckss_core::memory::MemoryBudget::Unspecified,
            ..GenericJlaOptions::default()
        },
        leverage_batch: BatchRequest::Auto,
        target_batch: BatchRequest::Auto,
        ..GenericJlaExecutionOptions::default()
    };
    let mut cmg = FullCmgPlanOptions::production(1, 1.0e-10, None);
    cmg.memory_budget = vckss_core::memory::MemoryBudget::Unspecified;
    let result = if route == ModelSolverRoute::Cmg {
        execution.routing.route = route;
        run_generic_jla_with_direct_attachments_interrupt(
            &problem,
            execution,
            None,
            Some(&component),
            None,
            cmg,
            never,
        )
    } else {
        run_generic_jla_with_resolved_execution_interrupt(
            &problem,
            execution,
            None,
            Some(&component),
            None,
            1,
            cmg,
            never,
        )
    }
    .unwrap_or_else(|error| panic!("split={split} {route:?}: {error:?}"));
    let inference = result.component_inference.unwrap();
    let leading = if split {
        inference.split_leading.unwrap()
    } else {
        inference
            .residual_noise
            .unwrap()
            .repeat
            .unwrap()
            .leading
            .unwrap()
    };
    core::array::from_fn(|t| leading.spectrum[t].leading_eigenvalue)
}

#[test]
fn orthogonal_targets_keep_their_leading_directions() {
    let n = (WORKERS * FIRMS) as f64;
    for split in [false, true] {
        for route in [ModelSolverRoute::Auto, ModelSolverRoute::Cmg] {
            let found = leading_eigenvalues(split, route);
            for target in [0, 1, 3] {
                assert!(
                    (found[target] * n - 1.0).abs() <= 1.0e-8,
                    "split={split} {route:?}: target {target} eigenvalue {}",
                    found[target]
                );
            }
            assert!(
                found[2].abs() <= 1.0e-12,
                "split={split} {route:?}: covariance eigenvalue {}",
                found[2]
            );
        }
    }
}
