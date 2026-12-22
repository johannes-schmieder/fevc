// SPDX-License-Identifier: MIT

//! The loads of the split pass against the engine's own point estimate.
//!
//! With the controls fitted jointly the reported estimate is a quadratic form in the outcomes, for
//! given projections, so its symmetric difference along a direction is exact at any step. The
//! pass uses a unit's record loads through three products: with the unit sum, with the deviations
//! of the outcomes net of the controls, and with the unit's leave-out residuals. Each is compared with
//! the change of the estimate when the unit's outcomes move that way and the engine runs again.
use super::split_panel_attachment::{Taken, TAKEN};
use super::*;
use crate::component_inference::{prepare_split_sample_with_interrupt, ComponentInferenceOptions};
use crate::memory::MemoryBudget;
use crate::problem::CanonicalInput;
use crate::stayer_hybrid::{
    prepare_exact_stayer_hybrid, PreparedExactStayerHybrid, StayerAugmentationInput,
};
use crate::types::{Centering, InputColumns};

struct Uniform(u64);

impl Uniform {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64 - 0.5
    }
}

/// Twelve movers with two or three matches at four firms, one to six rows per match and some rows of
/// frequency two, and three stayers. Two controls drawn per record vary within the matches, and
/// with `constant` do not. The matches have fewer rows than the controls and one, and more.
fn panel(constant: bool) -> PreparedExactStayerHybrid {
    let mut rng = Uniform(20_261_222);
    let empty = || InputColumns {
        worker: Vec::new(),
        firm: Vec::new(),
        deletion: Vec::new(),
        outcome: Vec::new(),
        frequency: Vec::new(),
        target_weight: Vec::new(),
        controls: vec![Vec::new(), Vec::new()],
    };
    let (mut movers, mut stayers) = (empty(), empty());
    let mut matches = 0;
    for worker in 0..15_usize {
        let mover = worker < 12;
        let input = if mover { &mut movers } else { &mut stayers };
        let own = if mover { worker } else { worker - 12 };
        for m in 0..1 + usize::from(mover) + usize::from(mover && worker % 3 == 0) {
            matches += 1;
            let mut control = [0.0; 2];
            let records = if mover {
                1 + (worker + 2 * m) % 6
            } else {
                2 + worker % 3
            };
            for record in 0..records {
                if record == 0 || !constant || !mover {
                    control = [rng.next(), rng.next() + 0.3 * (worker % 2) as f64];
                }
                let frequency = 1 + u64::from(mover && record == 2);
                input.worker.push(own as u64 + 1);
                input.firm.push(((worker + m) % 4) as u64 + 1);
                input.deletion.push(matches);
                input.outcome.push(
                    2.0 + control[0] - 2.0 * control[1] + 0.2 * (worker % 5) as f64 + rng.next(),
                );
                input.frequency.push(frequency);
                input.target_weight.push(frequency as f64);
                for (column, x) in input.controls.iter_mut().zip(control) {
                    column.push(x);
                }
            }
        }
    }
    let rows = movers.worker.len();
    let problem = CanonicalInput::from_validated(movers.validate().unwrap())
        .unwrap()
        .compress(&vec![true; rows])
        .unwrap();
    let stayers = StayerAugmentationInput {
        worker: stayers.worker,
        firm: stayers.firm,
        outcome: stayers.outcome,
        frequency: stayers.frequency,
        target_weight: stayers.target_weight,
        controls: stayers.controls,
    };
    prepare_exact_stayer_hybrid(&problem, stayers).unwrap()
}

/// The four components, those less their recentred leading squares, and what the pass left.
fn engine(
    hybrid: &PreparedExactStayerHybrid,
    outcome: &[f64],
    centering: Centering,
) -> ([[f64; 4]; 2], Taken) {
    let mut problem = hybrid.problem.clone();
    problem.outcome = outcome.to_vec();
    problem.cell_outcome_sum.fill(0.0);
    for (row, &cell) in problem.row_cell.iter().enumerate() {
        problem.cell_outcome_sum[cell as usize] += problem.frequency[row] as f64 * outcome[row];
    }
    let execution = GenericJlaExecutionOptions {
        estimator: GenericJlaOptions {
            centering,
            deletion: DeletionMode::Match,
            nuisance: NuisanceMode::Joint,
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
    let component =
        prepare_split_sample_with_interrupt(&problem, options, &mut NeverInterrupt).unwrap();
    let result = run_generic_jla_with_resolved_execution_interrupt(
        &problem,
        execution,
        None,
        Some(&component),
        Some(&hybrid.plan),
        2,
        cmg,
        &mut NeverInterrupt,
    )
    .unwrap();
    let x = &result.corrected;
    let estimate = [x.worker, x.firm, x.covariance, x.total];
    let inference = result.component_inference.unwrap();
    let q1 = &inference.split_leading.as_ref().unwrap().q1;
    let remainder = core::array::from_fn(|t| estimate[t] - q1[t].leading_recentered_component);
    ([estimate, remainder], TAKEN.take())
}

#[test]
fn the_loads_are_the_derivative_of_the_reported_joint_estimate() {
    for (constant, centering) in [
        (false, Centering::Mean),
        (false, Centering::None),
        (true, Centering::Mean),
    ] {
        let hybrid = panel(constant);
        let (y, frequency) = (hybrid.problem.outcome.clone(), &hybrid.problem.frequency);
        let taken = engine(&hybrid, &y, centering).1;
        assert_eq!(taken.loads.len(), 2);
        let (mut largest, mut tested) = ([[0.0_f64; 4]; 2], [0; 2]);
        let mut gaps = Vec::new();
        for (unit, rows) in taken.rows.iter().enumerate() {
            let weight = |r: usize| frequency[r] as f64;
            let mass: f64 = rows.iter().map(|&r| weight(r)).sum();
            let net: f64 = rows.iter().map(|&r| weight(r) * taken.net[r]).sum();
            for kind in 0..3 {
                let mut moved = [y.clone(), y.clone()];
                for &r in rows {
                    let step = match kind {
                        0 => 1.0 / mass.sqrt(),
                        1 => taken.net[r] - net / mass,
                        _ => taken.left_out[r] / weight(r).sqrt(),
                    };
                    moved[0][r] += 0.025 * step;
                    moved[1][r] -= 0.025 * step;
                }
                if kind == 1 && rows.len() == 1 {
                    continue;
                }
                // The order of a stayer's records, which addresses their projections, follows their
                // outcomes: a step that changes it changes the projected ratios.
                let worker = &hybrid.problem.row_worker;
                let order = |y: &[f64]| {
                    let mut order: Vec<usize> = (0..y.len())
                        .filter(|&r| rows.len() == 1 && worker[r] == worker[rows[0]])
                        .collect();
                    order.sort_by(|&a, &b| y[a].total_cmp(&y[b]));
                    order
                };
                if moved.iter().any(|x| order(x) != order(&y)) {
                    continue;
                }
                let [up, down] = moved.map(|y| engine(&hybrid, &y, centering).0);
                for form in 0..2 {
                    let loads = &taken.loads[form];
                    for t in 0..4 {
                        let of = [&loads.unit, &loads.within, &loads.bound][kind];
                        // y'Cy moves by 4 h d'Cy between the two.
                        let literal = (up[form][t] - down[form][t]) / 0.1;
                        largest[form][t] = largest[form][t].max(literal.abs());
                        gaps.push((form, t, unit, kind, (literal - of[t][unit]).abs()));
                    }
                }
                tested[usize::from(rows.len() > 2)] += 1;
            }
        }
        assert!(tested[0] > 30 && tested[1] > 20, "{tested:?}");
        // The remainder rests on a direction found to 1e-3 or better.
        let mut worst = [0.0_f64; 2];
        for (form, t, unit, kind, gap) in gaps {
            let relative = gap / largest[form][t];
            worst[form] = worst[form].max(relative);
            assert!(
                relative < [1e-8, 1e-5][form],
                "constant {constant} {centering:?} form {form} target {t} unit {unit} \
                 direction {kind}: {relative:e}"
            );
        }
        eprintln!("constant {constant} {centering:?}: {worst:?}, {tested:?}");
    }
}
