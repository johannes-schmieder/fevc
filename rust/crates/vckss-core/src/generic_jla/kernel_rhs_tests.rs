// SPDX-License-Identifier: MIT

//! The worker--firm null direction in right-hand sides built from fitted coefficients: what
//! rounding leaves there is removed, a passing right-hand side is not touched, a component
//! that rounding does not explain still stops the solve, and the direct solver, which rejects
//! no right-hand side for it, receives every one as built.
use super::*;
use crate::memory::MemoryBudget;
use crate::model_operator::{CanonicalModelData, ModelRhs};
use crate::problem::CanonicalInput;
use crate::types::InputColumns;

/// Deterministic values in (-1/2, 1/2) from integer arithmetic only.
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

/// Two firms joined by `workers` two-match workers, two or three records at the first firm and
/// one at the second.
fn two_firms(workers: usize) -> CompressedProblem {
    let mut input = InputColumns {
        worker: Vec::new(),
        firm: Vec::new(),
        deletion: Vec::new(),
        outcome: Vec::new(),
        frequency: Vec::new(),
        target_weight: Vec::new(),
        controls: Vec::new(),
    };
    for worker in 0..workers as u64 {
        for (firm, records) in [(1, 2 + u64::from(worker % 3 == 0)), (2, 1)] {
            for _ in 0..records {
                input.worker.push(worker + 1);
                input.firm.push(firm);
                input.deletion.push(2 * worker + firm);
                input.outcome.push(0.0);
                input.frequency.push(1);
                input.target_weight.push(1.0);
            }
        }
    }
    let rows = input.worker.len();
    CanonicalInput::from_validated(input.validate().unwrap())
        .unwrap()
        .compress(&vec![true; rows])
        .unwrap()
}

/// A chain of `firms` firms: worker `k` has one record at firm `k` and two at the next firm.
fn chain(firms: usize) -> CompressedProblem {
    let mut input = InputColumns {
        worker: Vec::new(),
        firm: Vec::new(),
        deletion: Vec::new(),
        outcome: Vec::new(),
        frequency: Vec::new(),
        target_weight: Vec::new(),
        controls: Vec::new(),
    };
    for worker in 0..firms as u64 - 1 {
        for (firm, records) in [(worker + 1, 1), (worker + 2, 2)] {
            for _ in 0..records {
                input.worker.push(worker + 1);
                input.firm.push(firm);
                input.deletion.push(2 * worker + firm);
                input.outcome.push(0.0);
                input.frequency.push(1);
                input.target_weight.push(1.0);
            }
        }
    }
    let rows = input.worker.len();
    CanonicalInput::from_validated(input.validate().unwrap())
        .unwrap()
        .compress(&vec![true; rows])
        .unwrap()
}

/// One deletion unit for every worker-firm cell.
fn cell_units(problem: &CompressedProblem) -> MatchPlan {
    let mut rows = vec![Vec::new(); problem.cells()];
    for (row, &cell) in problem.row_cell.iter().enumerate() {
        rows[cell as usize].push(row);
    }
    let count = |rows: &Vec<usize>| rows.iter().map(|&row| problem.frequency[row]).sum();
    MatchPlan {
        physical_count: rows.iter().map(count).collect(),
        cell: (0..problem.cells() as u32).collect(),
        entity: (0..problem.cells() as u64).collect(),
        rows,
    }
}

/// The largest number of records of one worker or firm, counted from the rows.
fn most_records(problem: &CompressedProblem) -> u64 {
    let mut worker = vec![0_u64; problem.workers()];
    let mut firm = vec![0_u64; problem.firms()];
    for row in 0..problem.outcome.len() {
        worker[problem.row_worker[row] as usize] += problem.frequency[row];
        firm[problem.row_firm[row] as usize] += problem.frequency[row];
    }
    worker.into_iter().chain(firm).max().unwrap()
}

/// Worker coefficients spread around `level`, and the two firm coefficients.
fn fit(problem: &CompressedProblem, level: f64, firm: f64, seed: u64) -> ModelCoefficients {
    let mut uniform = Uniform(seed);
    ModelCoefficients {
        worker: (0..problem.workers())
            .map(|_| level + 0.6 * uniform.next())
            .collect(),
        firm: vec![firm, -firm],
        control: Vec::new(),
    }
}

struct Gate<'a> {
    problem: &'a CompressedProblem,
    weight: Vec<f64>,
    order: Vec<usize>,
}

impl<'a> Gate<'a> {
    fn new(problem: &'a CompressedProblem) -> Self {
        Self {
            problem,
            weight: problem.frequency.iter().map(|&x| x as f64).collect(),
            order: (0..problem.outcome.len()).collect(),
        }
    }

    fn rows(&self) -> ComponentInferenceRows<'_> {
        ComponentInferenceRows::Observation {
            controls: &[],
            row_order: &self.order,
        }
    }

    fn data(&self) -> CanonicalModelData<'_> {
        CanonicalModelData {
            workers: self.problem.workers(),
            firms: self.problem.firms(),
            row_worker: &self.problem.row_worker,
            row_firm: &self.problem.row_firm,
            weight: &self.weight,
            controls: &[],
        }
    }

    /// The solver that reduces a right-hand side to the firm system.
    fn reducing(&self) -> PreparedModelSolver<'_> {
        PreparedModelSolver::prepare(self.data(), ModelSolverOptions::default()).unwrap()
    }

    /// The direct solver of networks with many firms, on the same problem.
    fn direct(&self) -> PreparedModelSolver<'_> {
        let never = &mut NeverInterrupt;
        let mut plan = FullCmgPlanOptions::production(2, 1.0e-10, Some(1.0e-10));
        plan.memory_budget = MemoryBudget::Unspecified;
        let routing = ModelRoutingOptions {
            route: ModelSolverRoute::Cmg,
            ..Default::default()
        };
        let mut solver = PreparedModelSolver::prepare_generic_jla_direct_fe(
            self.problem,
            self.data(),
            routing,
            plan,
            0,
            never,
        )
        .unwrap();
        solver.configure_full_cmg_capacity(1).unwrap();
        solver.allocate_full_cmg_pools().unwrap();
        solver
    }

    /// The verdict of a solver that reduces on an original right-hand side.
    fn verdict(&self, worker: &[f64], firm: &[f64]) -> Result<()> {
        let rhs = ModelRhs {
            worker,
            firm,
            control: &[],
        };
        self.reducing().operator().reduce_rhs(rhs).map(|_| ())
    }

    fn settle_for(
        &self,
        solver: &PreparedModelSolver<'_>,
        fit: &ModelCoefficients,
        worker: &mut [f64],
        firm: &mut [f64],
    ) {
        let (never, rows) = (&mut NeverInterrupt, self.rows());
        settle_kernel_rhs(
            self.problem,
            solver,
            rows,
            Some(fit),
            |_| 0.0,
            worker,
            firm,
            never,
        )
        .unwrap();
    }

    fn settle(&self, fit: &ModelCoefficients, worker: &mut [f64], firm: &mut [f64]) {
        self.settle_for(&self.reducing(), fit, worker, firm);
    }
}

fn rejected(verdict: Result<()>) -> bool {
    verdict.is_err_and(|error| {
        error.code == ErrorCode::InvalidInput && error.to_string().contains("null direction")
    })
}

fn moved(before: &(Vec<f64>, Vec<f64>), after: &(Vec<f64>, Vec<f64>)) -> f64 {
    let pairs = before.0.iter().zip(&after.0);
    pairs
        .chain(before.1.iter().zip(&after.1))
        .map(|(x, y)| (x - y).abs())
        .sum()
}

/// A target image whose own rounding the solver rejects is accepted after the repair, and the
/// repair moves it by no more than the derived bound.
fn repaired(problem: &CompressedProblem, fit: &ModelCoefficients, target: usize) {
    let never = &mut NeverInterrupt;
    let gate = Gate::new(problem);
    let image = reported_target_rhs(problem, fit, target, never).unwrap();
    let before = (image.0, image.1);
    assert!(
        rejected(gate.verdict(&before.0, &before.1)),
        "target {target}: this image must be one the solver rejects as built"
    );
    let mut after = before.clone();
    gate.settle(fit, &mut after.0, &mut after.1);
    gate.verdict(&after.0, &after.1).unwrap();
    let (component, tolerance) =
        crate::model_operator::null_component(&before.0, &before.1, never).unwrap();
    let rounding = target_rhs_rounding(problem, fit, never).unwrap();
    assert!(component.abs() <= tolerance + rounding);
    // The projection spreads the component evenly; a little rounding of its own comes on top.
    let distance = moved(&before, &after);
    assert!(
        distance <= 1.001 * component.abs() && distance >= 0.999 * component.abs(),
        "target {target}: moved by {distance:e}, component {component:e}"
    );
}

#[test]
fn rounding_of_a_large_coefficient_level_is_removed() {
    let problem = two_firms(300);
    for level in [1.0e4, 1.0e5, 1.0e6, -3.0e7] {
        let fit = fit(&problem, level, 0.25, 11);
        // The worker variance and the covariance carry the worker mean.
        repaired(&problem, &fit, 0);
        repaired(&problem, &fit, 2);
    }
}

#[test]
fn rounding_of_many_terms_in_one_firm_entry_is_removed() {
    // Both firms sum one cell term for every worker; the coefficients have no level. The
    // image as built has seven times the component the solver accepts.
    let problem = two_firms(40_000);
    let fit = fit(&problem, 0.0, 1.0, 12);
    repaired(&problem, &fit, 1);
}

#[test]
fn a_right_hand_side_the_solver_accepts_is_not_touched() {
    let never = &mut NeverInterrupt;
    let problem = two_firms(300);
    let gate = Gate::new(&problem);
    let fit = fit(&problem, 0.0, 0.25, 13);
    for target in 0..REPORTED_TARGETS {
        let image = reported_target_rhs(&problem, &fit, target, never).unwrap();
        gate.verdict(&image.0, &image.1).unwrap();
        let mut after = (image.0.clone(), image.1.clone());
        gate.settle(&fit, &mut after.0, &mut after.1);
        let same = |x: &[f64], y: &[f64]| x.iter().zip(y).all(|(x, y)| x.to_bits() == y.to_bits());
        assert!(same(&image.0, &after.0) && same(&image.1, &after.1));
    }
}

#[test]
fn a_component_beyond_rounding_still_stops_the_solve() {
    let never = &mut NeverInterrupt;
    let problem = two_firms(300);
    let gate = Gate::new(&problem);
    for level in [0.0, 1.0e6] {
        let fit = fit(&problem, level, 0.25, 14);
        let rounding = target_rhs_rounding(&problem, &fit, never).unwrap();
        for target in 0..REPORTED_TARGETS {
            let image = reported_target_rhs(&problem, &fit, target, never).unwrap();
            let mut settled = (image.0, image.1);
            gate.settle(&fit, &mut settled.0, &mut settled.1);
            gate.verdict(&settled.0, &settled.1).unwrap();
            let (_, tolerance) =
                crate::model_operator::null_component(&settled.0, &settled.1, never).unwrap();
            // Ten times what the solver and the rounding of the construction allow, in one
            // worker entry: an error of the right-hand side, not rounding.
            let mut wrong = settled.clone();
            wrong.0[7] += 10.0 * (tolerance + rounding);
            let kept = wrong.clone();
            gate.settle(&fit, &mut wrong.0, &mut wrong.1);
            assert_eq!(moved(&kept, &wrong), 0.0, "level {level} target {target}");
            assert!(
                rejected(gate.verdict(&wrong.0, &wrong.1)),
                "level {level} target {target}"
            );
        }
    }
}

#[test]
fn the_direct_solver_receives_the_right_hand_side_as_built() {
    let never = &mut NeverInterrupt;
    let problem = two_firms(300);
    let gate = Gate::new(&problem);
    let (reducing, direct) = (gate.reducing(), gate.direct());
    assert!(reducing.requires_compatible_rhs() && !direct.requires_compatible_rhs());
    let same = |x: &[f64], y: &[f64]| x.iter().zip(y).all(|(x, y)| x.to_bits() == y.to_bits());
    let fit = fit(&problem, 1.0e4, 0.25, 15);
    for target in [0, 2] {
        // An image that the reduction rejects as built.
        let image = reported_target_rhs(&problem, &fit, target, never).unwrap();
        assert!(rejected(gate.verdict(&image.0, &image.1)));
        let mut after = (image.0.clone(), image.1.clone());
        gate.settle_for(&direct, &fit, &mut after.0, &mut after.1);
        assert!(
            same(&image.0, &after.0) && same(&image.1, &after.1),
            "target {target}"
        );
        // The direct solver certifies its solution of the image as built.
        direct.solve_batch(&image.0, &image.1, &[], 1, 1).unwrap();
        gate.settle_for(&reducing, &fit, &mut after.0, &mut after.1);
        assert!(!same(&image.0, &after.0), "target {target}");
    }
}

#[test]
fn rounding_of_many_equal_units_in_one_firm_entry_is_removed() {
    // Equal values round the same way in every addition, as the records of long stayers do.
    let never = &mut NeverInterrupt;
    let problem = two_firms(40_000);
    let gate = Gate::new(&problem);
    let plan = cell_units(&problem);
    let rows = ComponentInferenceRows::Match {
        plan: &plan,
        mover_units: None,
    };
    let value = |unit: usize| 0.1 / (plan.physical_count[unit] as f64).sqrt();
    let built = component_transpose_rhs_by(&problem, rows, value, never).unwrap();
    assert!(rejected(gate.verdict(&built.0, &built.1)));
    let settled = settled_transpose_rhs(&problem, &gate.reducing(), rows, value, never).unwrap();
    gate.verdict(&settled.0, &settled.1).unwrap();
    let (component, _) = crate::model_operator::null_component(&built.0, &built.1, never).unwrap();
    let distance = moved(&(built.0.clone(), built.1.clone()), &settled);
    assert!(distance <= 1.001 * component.abs(), "moved by {distance:e}");
    // The direct solver receives it as built.
    let direct = settled_transpose_rhs(&problem, &gate.direct(), rows, value, never).unwrap();
    assert_eq!(moved(&(built.0, built.1), &direct), 0.0);
}

#[test]
fn the_transpose_bound_counts_the_records_of_one_worker_or_firm() {
    let never = &mut NeverInterrupt;
    // Each firm entry of the two-firm graph sums 40,000 unit values with plain additions:
    // the rounding that the bound has to cover.
    for (problem, most) in [(two_firms(40_000), 93_334), (chain(400), 3)] {
        assert_eq!(most_records(&problem), most);
        let plan = cell_units(&problem);
        let rows = ComponentInferenceRows::Match {
            plan: &plan,
            mover_units: None,
        };
        let mut uniform = Uniform(16);
        let value: Vec<f64> = (0..plan.rows.len()).map(|_| uniform.next()).collect();
        let bound = transpose_rounding(&problem, rows, |unit| value[unit], never).unwrap();
        let gross: f64 = (0..plan.rows.len())
            .map(|unit| ((plan.physical_count[unit] as f64).sqrt() * value[unit]).abs())
            .sum();
        // The count is that of one worker or firm, not of all units.
        let expected = f64::EPSILON * 2.0 * most as f64 * gross;
        assert!(
            (bound / expected - 1.0).abs() <= 1.0e-12,
            "{bound:e} {expected:e}"
        );
        let (worker, firm, _) =
            component_transpose_rhs_by(&problem, rows, |unit| value[unit], never).unwrap();
        let (component, _) = crate::model_operator::null_component(&worker, &firm, never).unwrap();
        assert!(component.abs() <= bound, "{component:e} above {bound:e}");
    }
}
