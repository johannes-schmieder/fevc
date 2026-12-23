// SPDX-License-Identifier: MIT

//! Split-sample and repeat-measurement standard errors on inputs that stopped them or gave a
//! misleading answer.
//!
//! * An outcome in levels, and two firms joined by thousands of workers: the right-hand sides
//!   then carry more rounding along the worker--firm null direction than a solve accepts. The
//!   variance components do not depend on a constant added to every outcome, so neither may
//!   their standard errors. The direct solver of networks with 256 firms or more accepts such
//!   a right-hand side as built and has to give the same.
//! * One pair of draws, which measures no numerical error of the split-sample pair sum.
//! * A constant outcome, which leaves nothing to estimate a standard error from.
//! * A balanced network, or movers whose wages all change alike, which leave some of the components without
//!   a variance.

use vckss_core::batch_plan::BatchRequest;
use vckss_core::component_inference::{
    prepare_repeat_measurement_with_interrupt, prepare_split_sample_with_interrupt,
    ComponentInferenceOptions, ComponentInferenceResult, ComponentInferenceUnit, ComponentQ0Status,
    ComponentQ1Status, ComponentReferenceDistribution,
};
use vckss_core::error::{ErrorCode, Result};
use vckss_core::full_cmg::FullCmgPlanOptions;
use vckss_core::generic_jla::{
    run_generic_jla_with_resolved_execution_interrupt, GenericJlaExecutionOptions,
    GenericJlaOptions, GenericJlaResult,
};
use vckss_core::interrupt::NeverInterrupt;
use vckss_core::problem::CanonicalInput;
use vckss_core::stayer_hybrid::{prepare_exact_stayer_hybrid, StayerAugmentationInput};
use vckss_core::types::{Centering, DeletionMode, InputColumns, NuisanceMode};

const THREADS: usize = 4;

/// Values from integer arithmetic and exact floating-point steps only, so that every platform
/// sees the same outcomes.
struct Rng(u64);

impl Rng {
    fn uniform(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn below(&mut self, n: usize) -> usize {
        (self.uniform() * n as f64) as usize % n
    }

    /// Mean zero, standard deviation `scale / 2`.
    fn noise(&mut self, scale: f64) -> f64 {
        scale * (self.uniform() + self.uniform() + self.uniform() - 1.5)
    }
}

/// One match: worker, firm and the outcomes of its records.
type Match = (usize, usize, Vec<f64>);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    Split,
    /// Split-sample standard errors with every stayer as one block, as the command asks for.
    Blocks,
    /// The same with exact leave-out ratios and kernel entries, as the command has them on a small
    /// panel.
    Exact,
    Repeat,
}

fn run(
    movers: &[Match],
    stayers: &[Match],
    shift: f64,
    source: Source,
    reference: ComponentReferenceDistribution,
) -> Result<ComponentInferenceResult> {
    run_with_draws(movers, stayers, shift, source, reference, 16)
}

fn run_with_draws(
    movers: &[Match],
    stayers: &[Match],
    shift: f64,
    source: Source,
    reference: ComponentReferenceDistribution,
    draws: u32,
) -> Result<ComponentInferenceResult> {
    let result = estimate(movers, stayers, shift, source, reference, draws)?;
    Ok(result
        .component_inference
        .expect("the run carries the requested standard errors"))
}

fn estimate(
    movers: &[Match],
    stayers: &[Match],
    shift: f64,
    source: Source,
    reference: ComponentReferenceDistribution,
    draws: u32,
) -> Result<GenericJlaResult> {
    let mut mover = InputColumns {
        worker: Vec::new(),
        firm: Vec::new(),
        deletion: Vec::new(),
        outcome: Vec::new(),
        frequency: Vec::new(),
        target_weight: Vec::new(),
        controls: Vec::new(),
    };
    for (k, m) in movers.iter().enumerate() {
        for &y in &m.2 {
            mover.worker.push(m.0 as u64 + 1);
            mover.firm.push(m.1 as u64 + 1);
            mover.deletion.push(k as u64 + 1);
            mover.outcome.push(y + shift);
        }
    }
    let mut stayer = StayerAugmentationInput {
        firm: Vec::new(),
        worker: Vec::new(),
        outcome: Vec::new(),
        frequency: Vec::new(),
        target_weight: Vec::new(),
        controls: Vec::new(),
    };
    for m in stayers {
        for &y in &m.2 {
            stayer.worker.push(m.0 as u64 + 1);
            stayer.firm.push(m.1 as u64 + 1);
            stayer.outcome.push(y + shift);
        }
    }
    let rows = mover.worker.len();
    mover.frequency = vec![1; rows];
    mover.target_weight = vec![1.0; rows];
    stayer.frequency = vec![1; stayer.worker.len()];
    stayer.target_weight = vec![1.0; stayer.worker.len()];
    let problem = CanonicalInput::from_validated(mover.validate()?)?.compress(&vec![true; rows])?;
    let hybrid = prepare_exact_stayer_hybrid(&problem, stayer)?;
    let execution = GenericJlaExecutionOptions {
        estimator: GenericJlaOptions {
            centering: Centering::Mean,
            deletion: DeletionMode::Match,
            nuisance: NuisanceMode::Joint,
            probes: 200,
            seed: 8_675_309,
            memory_budget: vckss_core::memory::MemoryBudget::Unspecified,
            ..GenericJlaOptions::default()
        },
        leverage_batch: BatchRequest::Auto,
        target_batch: BatchRequest::Auto,
        ..GenericJlaExecutionOptions::default()
    };
    let mut cmg = FullCmgPlanOptions::production(THREADS, 1.0e-12, None);
    cmg.memory_budget = vckss_core::memory::MemoryBudget::Unspecified;
    let options = ComponentInferenceOptions {
        seed: 77,
        probes: 4 * draws,
        spectrum_iterations: 40,
        reference_distribution: reference,
        ..ComponentInferenceOptions::default()
    };
    let never = &mut NeverInterrupt;
    let component = match source {
        Source::Split => prepare_split_sample_with_interrupt(&hybrid.problem, options, never),
        Source::Blocks | Source::Exact => {
            prepare_split_sample_with_interrupt(&hybrid.problem, options, never).map(|mut x| {
                x.stayer_blocks = true;
                x.two_match_squares = true;
                if source == Source::Exact {
                    x.exact_limit = 2_000;
                }
                x
            })
        }
        Source::Repeat => prepare_repeat_measurement_with_interrupt(
            &hybrid.problem,
            ComponentInferenceUnit::Match,
            options,
            Default::default(),
            never,
        ),
    }?;
    run_generic_jla_with_resolved_execution_interrupt(
        &hybrid.problem,
        execution,
        None,
        Some(&component),
        Some(&hybrid.plan),
        THREADS,
        cmg,
        never,
    )
}

/// Variances of the worker variance, the firm variance, the covariance and their sum.
fn variances(result: &ComponentInferenceResult) -> [f64; 4] {
    core::array::from_fn(|t| result.covariance[5 * t])
}

/// A ring of 20 firms with two-match and three-match movers of one to three records a match,
/// and stayers of two to five records.
fn ring() -> (Vec<Match>, Vec<Match>) {
    let firms = 20;
    let mut rng = Rng(20_261_218);
    let mut movers: Vec<Match> = Vec::new();
    let mut worker = 0;
    for firm in 0..firms {
        for _ in 0..3 {
            movers.push((worker, firm, vec![0.0; 1 + rng.below(3)]));
            movers.push((worker, (firm + 1) % firms, vec![0.0; 1 + rng.below(3)]));
            worker += 1;
        }
    }
    for _ in 0..30 {
        let mut used: Vec<usize> = Vec::new();
        while used.len() < 3 {
            let firm = rng.below(firms);
            if !used.contains(&firm) {
                used.push(firm);
            }
        }
        for firm in used {
            movers.push((worker, firm, vec![0.0; 1 + rng.below(3)]));
        }
        worker += 1;
    }
    let mut stayers: Vec<Match> = (0..80)
        .map(|k| (k, rng.below(firms), vec![0.0; 2 + rng.below(4)]))
        .collect();
    fill_outcomes(&mut movers, &mut stayers, firms, &mut rng);
    (movers, stayers)
}

/// Outcomes of a worker effect, a firm effect and noise.
fn fill_outcomes(movers: &mut [Match], stayers: &mut [Match], firms: usize, rng: &mut Rng) {
    let firm_effect: Vec<f64> = (0..firms).map(|_| rng.noise(0.4)).collect();
    for list in [movers, stayers] {
        let mut worker_effect: Vec<f64> = Vec::new();
        for m in list.iter_mut() {
            while worker_effect.len() <= m.0 {
                worker_effect.push(rng.noise(0.6));
            }
            for y in &mut m.2 {
                *y = worker_effect[m.0] + firm_effect[m.1] + rng.noise(0.2);
            }
        }
    }
}

/// `firms` firms that a chain of two-match workers joins, further workers of two or three
/// matches at any firms, one to three records a match, and stayers of two to five records.
fn network(firms: usize, workers: usize) -> (Vec<Match>, Vec<Match>) {
    let mut rng = Rng(20_261_219);
    let mut movers: Vec<Match> = Vec::new();
    for worker in 0..workers {
        let (mut used, matches) = if worker + 1 < firms {
            (vec![worker, worker + 1], 2)
        } else {
            (Vec::new(), 2 + rng.below(2))
        };
        while used.len() < matches {
            let firm = rng.below(firms);
            if !used.contains(&firm) {
                used.push(firm);
            }
        }
        for firm in used {
            movers.push((worker, firm, vec![0.0; 1 + rng.below(3)]));
        }
    }
    let mut stayers: Vec<Match> = (0..workers / 10)
        .map(|k| (k, rng.below(firms), vec![0.0; 2 + rng.below(4)]))
        .collect();
    fill_outcomes(&mut movers, &mut stayers, firms, &mut rng);
    (movers, stayers)
}

/// Two firms joined by `workers` two-match workers, two records at the first firm and one at
/// the second, and 20 stayers of three records.
fn two_firms(workers: usize, contrast: f64, seed: u64) -> (Vec<Match>, Vec<Match>) {
    let mut rng = Rng(seed);
    let mut movers: Vec<Match> = Vec::new();
    for worker in 0..workers {
        let effect = rng.noise(0.6);
        let first = effect + contrast;
        movers.push((
            worker,
            0,
            vec![first + rng.noise(0.2), first + rng.noise(0.2)],
        ));
        movers.push((worker, 1, vec![effect - contrast + rng.noise(0.2)]));
    }
    let mut stayers: Vec<Match> = Vec::new();
    for worker in 0..20 {
        let firm = worker % 2;
        let level = rng.noise(0.6) + if firm == 0 { contrast } else { -contrast };
        let outcomes = (0..3).map(|_| level + rng.noise(0.2)).collect();
        stayers.push((worker, firm, outcomes));
    }
    (movers, stayers)
}

#[test]
fn standard_errors_do_not_depend_on_the_level_of_the_outcome() {
    let (movers, stayers) = ring();
    for source in [Source::Split, Source::Repeat] {
        for reference in [
            ComponentReferenceDistribution::Q0,
            ComponentReferenceDistribution::Q1,
        ] {
            let base = variances(&run(&movers, &stayers, 0.0, source, reference).unwrap());
            assert!(base.iter().all(|x| x.is_finite() && *x > 0.0), "{base:?}");
            for shift in [1.0e3, 1.0e4, 1.0e5, 1.0e6] {
                let shifted = run(&movers, &stayers, shift, source, reference)
                    .unwrap_or_else(|error| panic!("{source:?} {reference:?} {shift:e}: {error}"));
                let shifted = variances(&shifted);
                for t in 0..4 {
                    let error = (shifted[t].sqrt() / base[t].sqrt() - 1.0).abs();
                    assert!(
                        error <= 1.0e-6,
                        "{source:?} {reference:?} shift {shift:e} component {t}: standard error \
                         off by {error:e}"
                    );
                }
            }
        }
    }
}

#[test]
fn standard_errors_do_not_depend_on_the_level_with_the_direct_solver() {
    // With 256 firms or more the solver is the direct one. It does not test a right-hand side
    // for the null direction but certifies each solution by its complete residual, of which
    // the rounding along that direction is a part. At these levels that part stays far below
    // the residual tolerance, so the right-hand sides are solved as built.
    let (movers, stayers) = network(300, 3_000);
    let reference = ComponentReferenceDistribution::Q0;
    for source in [Source::Split, Source::Repeat] {
        let variances_at = |shift: f64| {
            let result = estimate(&movers, &stayers, shift, source, reference, 16)
                .unwrap_or_else(|error| panic!("{source:?} {shift:e}: {error}"));
            assert!(
                result.receipt.execution.full_cmg.is_some(),
                "{source:?} {shift:e}: this network must take the direct solver"
            );
            variances(&result.component_inference.expect("the standard errors"))
        };
        let base = variances_at(0.0);
        assert!(base.iter().all(|x| x.is_finite() && *x > 0.0), "{base:?}");
        for shift in [1.0e3, 1.0e4] {
            let shifted = variances_at(shift);
            for t in 0..4 {
                let error = (shifted[t].sqrt() / base[t].sqrt() - 1.0).abs();
                assert!(
                    error <= 1.0e-6,
                    "{source:?} shift {shift:e} component {t}: standard error off by {error:e}"
                );
            }
        }
    }
}

#[test]
fn standard_errors_run_on_two_firms_joined_by_many_workers() {
    // On each of these graphs a firm entry of the firm variance's right-hand side sums
    // thousands of equal cell terms, and the solve of both passes was refused before.
    for (workers, contrast, seed) in [(2_000, 3.0, 2), (4_000, 1.0, 1), (8_000, 0.25, 1)] {
        let (movers, stayers) = two_firms(workers, contrast, seed);
        for source in [Source::Split, Source::Repeat] {
            let reference = ComponentReferenceDistribution::Q0;
            let result = run(&movers, &stayers, 0.0, source, reference)
                .unwrap_or_else(|error| panic!("{source:?} {workers} workers: {error}"));
            let variance = variances(&result);
            assert!(
                variance.iter().all(|x| x.is_finite() && *x > 0.0),
                "{source:?} {workers} workers: {variance:?}"
            );
        }
    }
}

/// 70 movers with two matches of two records at 12 firms, and `stayers` stayers of `records` records.
fn long_stayers(stayers: usize, records: usize, seed: u64) -> (Vec<Match>, Vec<Match>) {
    let (firms, mut rng) = (12, Rng(seed));
    let mut movers: Vec<Match> = (0..70)
        .flat_map(|k| [(k, k % firms), (k, (k + 1 + k / firms % 5) % firms)])
        .map(|(worker, firm)| (worker, firm, vec![0.0; 2]))
        .collect();
    let mut stayers: Vec<Match> = (0..stayers)
        .map(|k| (k, k % firms, vec![0.0; records]))
        .collect();
    fill_outcomes(&mut movers, &mut stayers, firms, &mut rng);
    (movers, stayers)
}

#[test]
fn standard_errors_run_beside_stayers_with_very_many_records() {
    // With stayers as blocks their records have no part in the pseudo-noise but its mean, so that
    // a worker entry of the right-hand side of its fit sums 320 equal small terms and a firm
    // entry a thousand. The solver refused what the additions round.
    for (stayers, records, seed) in [(40, 320, 1), (40, 320, 2), (20, 1_000, 3)] {
        let (movers, stayers) = long_stayers(stayers, records, seed);
        for source in [Source::Blocks, Source::Split] {
            for reference in [
                ComponentReferenceDistribution::Q0,
                ComponentReferenceDistribution::Q1,
            ] {
                let result = run(&movers, &stayers, 0.0, source, reference)
                    .unwrap_or_else(|error| panic!("{source:?} {records} records: {error}"));
                let variance = variances(&result);
                assert!(
                    variance.iter().all(|x| x.is_finite() && *x > 0.0),
                    "{source:?} {records} records: {variance:?}"
                );
            }
        }
    }
}

#[test]
fn split_sample_standard_errors_need_two_pairs_of_draws() {
    let (movers, stayers) = ring();
    let reference = ComponentReferenceDistribution::Q0;
    for draws in [2, 3, 5] {
        let error = run_with_draws(&movers, &stayers, 0.0, Source::Split, reference, draws)
            .expect_err("one pair or an odd number of draws");
        assert_eq!(
            error.code,
            ErrorCode::InvalidInput,
            "{draws} draws: {error}"
        );
        assert!(
            error
                .message
                .contains("an even number of draws, at least 4"),
            "{draws} draws: {error}"
        );
    }
    // With two pairs the reported numerical error holds the spread over the pairs.
    let result = run_with_draws(&movers, &stayers, 0.0, Source::Split, reference, 4).unwrap();
    let report = result.split_panel.expect("the split-sample report");
    for t in 0..4 {
        let other = report.terms[t]
            .sampling_error
            .hypot(report.terms[t].entry_error);
        assert!(
            report.pair_error[t] > other,
            "component {t}: {} against {other}",
            report.pair_error[t]
        );
    }
}

#[test]
fn a_constant_outcome_stops_both_passes_with_a_reason() {
    let (mut movers, mut stayers) = ring();
    for m in movers.iter_mut().chain(stayers.iter_mut()) {
        m.2.fill(3.0);
    }
    for reference in [
        ComponentReferenceDistribution::Q0,
        ComponentReferenceDistribution::Q1,
    ] {
        // No zero standard error is reported, and the class is not a refusal of the input.
        let error = run(&movers, &stayers, 0.0, Source::Split, reference)
            .expect_err("a constant outcome has no standard errors");
        assert_eq!(error.code, ErrorCode::JlaConstraintFailed, "{error}");
        assert_eq!(error.phase, "split_sample_variance", "{error}");
        assert!(
            error
                .message
                .contains("the outcome has no variation left after the worker and firm effects"),
            "{error}"
        );
        let error = run(&movers, &stayers, 0.0, Source::Repeat, reference)
            .expect_err("a constant outcome has no standard errors");
        assert_eq!(error.code, ErrorCode::JlaConstraintFailed, "{error}");
    }
}

/// Which components have a variance estimate; the others have a zero and a status that says so,
/// and no interval.
fn reported(result: &ComponentInferenceResult, label: &str) -> [bool; 4] {
    let variance = variances(result);
    let report = result.split_panel.as_ref().unwrap();
    let leading = result.split_leading.as_ref().unwrap();
    core::array::from_fn(|t| {
        let given = variance[t] > 0.0;
        assert!(given || variance[t] == 0.0, "{label}: {variance:?}");
        let status = if given {
            ComponentQ0Status::Computed
        } else {
            ComponentQ0Status::NonpositiveVariance
        };
        assert_eq!(result.q0_status[t], status, "{label} {t}");
        if !given {
            let q1 = &leading.q1[t];
            assert_eq!(q1.status, ComponentQ1Status::NonpositiveVariance, "{label}");
            assert!(q1.confidence_lower.is_nan());
            assert_eq!(report.terms[t].variance, 0.0);
            assert_eq!(report.numerical_error[t], 0.0);
        }
        given
    })
}

/// Where every worker is at the same two firms the covariance of the worker and firm effects is zero
/// by design. The solver found no solution for the rounding that its right-hand side consists of, and
/// the standard errors of the other components were lost with it.
#[test]
fn a_balanced_network_keeps_the_standard_errors_that_exist() {
    let reference = ComponentReferenceDistribution::Q1;
    for firms in [2, 3] {
        for seed in 0..10 {
            let mut rng = Rng(seed);
            let mut movers: Vec<Match> = (0..100 * firms)
                .map(|k| (k / firms, k % firms, vec![0.0; 1]))
                .collect();
            fill_outcomes(&mut movers, &mut [], firms, &mut rng);
            for source in [Source::Split, Source::Blocks, Source::Exact] {
                let label = format!("{firms} firms, seed {seed}, {source:?}");
                let result = run(&movers, &[], 0.0, source, reference)
                    .unwrap_or_else(|error| panic!("{label}: {error}"));
                // The projected ratios leave noise in the covariance's kernel, and it a variance.
                let want = [true, true, source != Source::Exact, true];
                assert_eq!(reported(&result, &label), want, "{label}");
                let report = result.split_panel.as_ref().unwrap();
                assert_eq!(report.exact, source == Source::Exact);
                // The rows by solves are there too, in place of failures of the third target.
                assert_eq!(report.solves.exact_units > 0, source != Source::Exact);
            }
        }
    }
}

/// Thirty movers between two firms whose wages all stay the same, and two stayers: no leave-out product
/// of a mover is left, so the firm variance and the covariance have nothing to rest a variance
/// estimate on. The worker variance and the sum have the stayers' part.
#[test]
fn components_without_a_variance_estimate_do_not_stop_the_others() {
    let movers: Vec<Match> = (0..60)
        .map(|k| (k / 2, k % 2, vec![(k / 2 % 2) as f64 - 0.5]))
        .collect();
    let stayers: Vec<Match> = (0..2)
        .map(|k| {
            let level = 2.0 * k as f64 - 1.0;
            let outcomes = (0..20).map(|r| level + (r % 2) as f64 - 0.5);
            (k, k, outcomes.collect())
        })
        .collect();
    let reference = ComponentReferenceDistribution::Q1;
    for source in [Source::Split, Source::Blocks, Source::Exact] {
        let result = run(&movers, &stayers, 0.0, source, reference)
            .unwrap_or_else(|error| panic!("{source:?}: {error}"));
        let label = format!("{source:?}");
        assert_eq!(reported(&result, &label), [true, false, false, true]);
    }
}
