// SPDX-License-Identifier: MIT

//! The leading directions of the split pass against exact spectra.
//!
//! The estimate's plug-in part is a form in the outcomes, whose matrix follows here from one least-squares
//! fit with all regressors: the worker and firm effects as linear functions of the outcomes, and their
//! second moments. With controls this is the joint fit, so the matrix is `R'B_0 R`, not `B_0`.
use super::leading_direction::symmetric_eigen;
use super::*;
use crate::component_inference::{
    prepare_split_sample_with_interrupt, ComponentInferenceOptions, ComponentInferenceResult,
    ComponentQ1Status,
};
use crate::memory::MemoryBudget;
use crate::problem::CanonicalInput;
use crate::stayer_hybrid::{
    prepare_exact_stayer_hybrid, PreparedExactStayerHybrid, StayerAugmentationInput,
};
use crate::types::{Centering, InputColumns};

/// A fixed sequence with a spread of values.
fn noise(k: usize) -> f64 {
    ((k as f64 + 1.0) * 12.9898).sin() * 1.7 + ((k as f64) * 0.71).cos()
}

/// Two records for every pair of firms, one of `movers` and one after another of `stayers`, and the
/// controls `control(record)` of a panel of two periods.
fn panel(
    movers: &[[u64; 2]],
    stayers: &[u64],
    controls: &[&dyn Fn(usize) -> f64],
) -> PreparedExactStayerHybrid {
    let columns = |first: usize, firms: Vec<u64>| InputColumns {
        worker: (0..firms.len()).map(|r| r as u64 / 2 + 1).collect(),
        deletion: (1..=firms.len() as u64).collect(),
        outcome: (first..first + firms.len()).map(noise).collect(),
        frequency: vec![1; firms.len()],
        target_weight: vec![1.0; firms.len()],
        controls: controls
            .iter()
            .map(|x| (first..first + firms.len()).map(x).collect())
            .collect(),
        firm: firms,
    };
    let input = columns(0, movers.iter().flatten().copied().collect());
    let rows = input.firm.len();
    let problem = CanonicalInput::from_validated(input.validate().unwrap())
        .unwrap()
        .compress(&vec![true; rows])
        .unwrap();
    let own = columns(rows, stayers.iter().flat_map(|&j| [j, j]).collect());
    let stayers = StayerAugmentationInput {
        worker: own.worker,
        firm: own.firm,
        outcome: own.outcome,
        frequency: own.frequency,
        target_weight: own.target_weight,
        controls: own.controls,
    };
    prepare_exact_stayer_hybrid(&problem, stayers).unwrap()
}

fn run(hybrid: &PreparedExactStayerHybrid, nuisance: NuisanceMode) -> ComponentInferenceResult {
    let execution = GenericJlaExecutionOptions {
        estimator: GenericJlaOptions {
            centering: Centering::Mean,
            deletion: DeletionMode::Match,
            nuisance,
            probes: 40,
            seed: 8_675_309,
            memory_budget: MemoryBudget::Unspecified,
            ..GenericJlaOptions::default()
        },
        leverage_batch: BatchRequest::Auto,
        target_batch: BatchRequest::Auto,
        ..GenericJlaExecutionOptions::default()
    };
    let mut cmg = FullCmgPlanOptions::production(2, 1.0e-12, None);
    cmg.memory_budget = MemoryBudget::Unspecified;
    let options = ComponentInferenceOptions {
        seed: 7,
        probes: 32,
        spectrum_iterations: 40,
        reference_distribution: ComponentReferenceDistribution::Q1,
        ..ComponentInferenceOptions::default()
    };
    let never = &mut NeverInterrupt;
    let mut component =
        prepare_split_sample_with_interrupt(&hybrid.problem, options, never).unwrap();
    component.exact_limit = usize::MAX;
    run_generic_jla_with_resolved_execution_interrupt(
        &hybrid.problem,
        execution,
        None,
        Some(&component),
        Some(&hybrid.plan),
        2,
        cmg,
        never,
    )
    .unwrap()
    .component_inference
    .unwrap()
}

/// The two eigenvalues of largest magnitude of the four targets, with the controls in the fit or
/// without them, for records of frequency one.
fn spectra(problem: &CompressedProblem, controls: &[Vec<f64>]) -> [[f64; 2]; 4] {
    let (workers, firms) = (problem.workers(), problem.firms());
    let (rows, size) = (problem.outcome.len(), workers + firms - 1 + controls.len());
    let regressors = |r: usize| -> Vec<f64> {
        let mut x = vec![0.0; size];
        x[problem.row_worker[r] as usize] = 1.0;
        let firm = workers + problem.row_firm[r] as usize;
        if firm + 1 < workers + firms {
            x[firm] = 1.0;
        }
        for (k, control) in controls.iter().enumerate() {
            x[workers + firms - 1 + k] = control[r];
        }
        x
    };
    // The coefficients as functions of the outcomes, by Gauss-Jordan elimination of [X'X, X'].
    let design: Vec<Vec<f64>> = (0..rows).map(regressors).collect();
    let mut a: Vec<Vec<f64>> = (0..size)
        .map(|i| {
            let gram = (0..size).map(|j| design.iter().map(|x| x[i] * x[j]).sum());
            gram.chain(design.iter().map(|x| x[i])).collect()
        })
        .collect();
    for k in 0..size {
        let largest = |&i: &usize, &j: &usize| a[i][k].abs().total_cmp(&a[j][k].abs());
        let pivot = (k..size).max_by(largest).unwrap();
        a.swap(k, pivot);
        let own: Vec<f64> = a[k].iter().map(|x| x / a[k][k]).collect();
        for (i, row) in a.iter_mut().enumerate() {
            let factor = if i == k { 0.0 } else { row[k] };
            for (x, y) in row.iter_mut().zip(&own) {
                *x -= factor * y;
            }
        }
        a[k] = own;
    }
    // Effects by record, net of their means, for every unit outcome.
    let effect = |place: &dyn Fn(usize) -> Option<usize>| -> Vec<Vec<f64>> {
        (0..rows)
            .map(|y| {
                let value = |r: usize| place(r).map_or(0.0, |i| a[i][size + y]);
                let x: Vec<f64> = (0..rows).map(value).collect();
                let mean = x.iter().sum::<f64>() / rows as f64;
                x.iter().map(|x| x - mean).collect()
            })
            .collect()
    };
    let worker = effect(&|r| Some(problem.row_worker[r] as usize));
    let firm = effect(&|r| {
        let j = problem.row_firm[r] as usize;
        (j + 1 < firms).then_some(workers + j)
    });
    let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
    core::array::from_fn(|t| {
        let entry = |x: usize, y: usize| {
            let (w, f) = (dot(&worker[x], &worker[y]), dot(&firm[x], &firm[y]));
            let c = 0.5 * (dot(&worker[x], &firm[y]) + dot(&firm[x], &worker[y]));
            [w, f, c, w + f + 2.0 * c][t] / rows as f64
        };
        let matrix: Vec<f64> = (0..rows * rows)
            .map(|k| entry(k / rows, k % rows))
            .collect();
        let mut values = symmetric_eigen(rows, &matrix).0;
        values.sort_by(|a, b| b.abs().total_cmp(&a.abs()));
        [values[0], values[1]]
    })
}

fn eigenvalues(found: &ComponentInferenceResult) -> [f64; 4] {
    let spectrum = &found.split_leading.as_ref().unwrap().spectrum;
    assert!(spectrum.iter().all(|x| x.certified));
    core::array::from_fn(|t| spectrum[t].leading_eigenvalue)
}

/// Twelve movers between six firms, the second six the mirror image of the first (the firms j and j + 3
/// change places). The search for the worker variance stops at an eigenvalue 0.81 of the largest, and
/// that for the firm variance, which starts there, too; their residuals are small. The covariance has
/// its own direction. The two components get no q = 1 interval, and the others keep theirs.
#[test]
fn a_direction_that_is_not_the_leading_one_is_not_confirmed() {
    let half = [[1, 3], [3, 1], [3, 2], [2, 1], [3, 4], [2, 5]];
    let mirror = |j: u64| (j + 2) % 6 + 1;
    let movers: Vec<[u64; 2]> = half.iter().flat_map(|x| [*x, x.map(mirror)]).collect();
    let hybrid = panel(&movers, &[], &[]);
    let found = run(&hybrid, NuisanceMode::Joint);
    let exact = spectra(&hybrid.problem, &[]);
    let leading = found.split_leading.as_ref().unwrap();
    for (t, (value, exact)) in eigenvalues(&found).into_iter().zip(exact).enumerate() {
        let ratio = value.abs() / exact[0].abs();
        eprintln!("target {t}: {value} of {}, {ratio}", exact[0]);
        let status = leading.q1[t].status;
        if t < 2 {
            assert!((ratio - 0.813).abs() < 0.001, "target {t}: {ratio}");
            assert_eq!(status, ComponentQ1Status::ModeNotLeading);
            assert!(leading.q1[t].confidence_lower.is_nan());
        } else {
            assert!((ratio - 1.0).abs() < 1e-4, "target {t}: {ratio}");
            assert_eq!(status, ComponentQ1Status::Computed);
        }
    }
    // Every solve is counted: the searches and those from the other start.
    let steps: u32 = leading.spectrum.iter().map(|x| x.iterations).sum();
    assert_eq!(leading.direction_solves, steps);
}

/// Sixteen movers between six firms, the second eight the mirror image of the first: both searches for the
/// direction of the covariance stop at an eigenvalue 0.989 of the largest and agree. Only the certificate
/// of a small panel tells, and the covariance gets no q = 1 interval.
#[test]
fn a_direction_that_passes_both_searches_does_not_pass_the_certificate() {
    let half = [
        [5, 6],
        [5, 4],
        [6, 5],
        [1, 4],
        [2, 1],
        [2, 5],
        [2, 1],
        [5, 3],
    ];
    let mirror = |j: u64| (j + 2) % 6 + 1;
    let movers: Vec<[u64; 2]> = half.iter().flat_map(|x| [*x, x.map(mirror)]).collect();
    let hybrid = panel(&movers, &[], &[]);
    let found = run(&hybrid, NuisanceMode::Joint);
    let exact = spectra(&hybrid.problem, &[]);
    let leading = found.split_leading.as_ref().unwrap();
    let ratio = eigenvalues(&found)[2].abs() / exact[2][0].abs();
    assert!((ratio - 0.9888).abs() < 0.0005, "{ratio}");
    assert_eq!(leading.q1[2].status, ComponentQ1Status::ModeNotLeading);
    assert!(leading.q1[2].confidence_lower.is_nan());
}

/// The certificate against exact spectra, with controls and without: for every primitive target it accepts a value
/// 1e-7 above the leading eigenvalue and refuses one 1e-7 below it, and the second eigenvalue.
#[test]
fn the_certificate_accepts_the_leading_eigenvalue_and_no_smaller_one() {
    use super::split_panel_certificate::Certificate;
    for case in 0..6_u64 {
        let movers: Vec<[u64; 2]> = (0..14 + case)
            .map(|i| {
                let from = (i * (5 + case)) % 6;
                [from + 1, (from + 1 + (i * i + case) % 5) % 6 + 1]
            })
            .collect();
        let stayers: Vec<u64> = (0..4).map(|i| i % 6 + 1).collect();
        let period = |r: usize| (r % 2) as f64;
        let other = |r: usize| 2010.0 + ((r as f64 + 1.0) * 1.37 + case as f64).sin();
        for controls in [&[][..], &[&period as &dyn Fn(usize) -> f64, &other][..]] {
            let hybrid = panel(&movers, &stayers, controls);
            let (problem, columns) = (&hybrid.problem, &hybrid.problem.controls);
            let q = columns.len();
            let identity: Vec<f64> = (0..q * q)
                .map(|k| f64::from(u8::from(k % (q + 1) == 0)))
                .collect();
            let certificate = Certificate::new(problem, columns, &identity);
            for (t, exact) in spectra(problem, columns)[..3].iter().enumerate() {
                let [first, second] = exact.map(f64::abs);
                let accepts = |value: f64| certificate.bounds(t, value);
                assert!(accepts(first * (1.0 + 1e-7)), "{case} {q} {t}");
                assert!(!accepts(first * (1.0 - 1e-7)), "{case} {q} {t}");
                assert!(!accepts(second * 0.999), "{case} {q} {t}");
                assert!(!accepts(0.0) && !accepts(f64::NAN));
            }
        }
    }
}

/// With controls the directions are those of the matrix of the joint fit. The second control is a worker
/// and a firm effect but for a small rest, as age squared on two periods is but for the change of age: the
/// largest eigenvalue of the sum is then many times 1/N, and the direction of the worker variance is
/// along the control. Without the controls the eigenvalues are smaller, and all those of the sum are equal.
#[test]
fn the_directions_beside_controls_are_those_of_the_joint_fit() {
    let movers: Vec<[u64; 2]> = (0..24_u64)
        .map(|i| {
            let from = i * 5 % 6;
            [from + 1, (from + 1 + i % 4) % 6 + 1]
        })
        .collect();
    let stayers: Vec<u64> = (0..8).map(|i| i % 6 + 1).collect();
    let period = |r: usize| (r % 2) as f64;
    let age = |r: usize| {
        let first = 2.5 + 3.0 * (((r / 2) as f64 + 1.0) * 1.37).sin().abs();
        (first + 0.1 * (r % 2) as f64).powi(2)
    };
    let hybrid = panel(&movers, &stayers, &[&period, &age]);
    let controls = &hybrid.problem.controls;
    let (exact, without) = (
        spectra(&hybrid.problem, controls),
        spectra(&hybrid.problem, &[]),
    );
    let records = hybrid.problem.outcome.len() as f64;
    assert!((without[3][0] * records - 1.0).abs() < 1e-9);
    assert!(exact[3][0] * records > 50.0 && exact[0][0] > 1.3 * without[0][0]);
    for nuisance in [NuisanceMode::Joint, NuisanceMode::FixedOffset] {
        let found = run(&hybrid, nuisance);
        for (t, (value, exact)) in eigenvalues(&found).into_iter().zip(exact).enumerate() {
            eprintln!("{nuisance:?} target {t}: {value} exact {exact:?}");
            assert!((value - exact[0]).abs() < 1e-5 * exact[0].abs());
            let leading = found.split_leading.as_ref().unwrap();
            assert_eq!(leading.q1[t].status, ComponentQ1Status::Computed);
        }
    }
}
