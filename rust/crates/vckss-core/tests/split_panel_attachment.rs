// SPDX-License-Identifier: MIT

//! The separable pair sum of the split-sample pass, sum over all ordered pairs of units of
//! C_uv^2 a_u a_v, against a dense computation of the kernels C from the design alone.

use vckss_core::batch_plan::BatchRequest;
use vckss_core::component_inference::{
    prepare_split_sample_with_interrupt, ComponentInferenceOptions, ComponentInferenceResult,
    ComponentReferenceDistribution, PreparedComponentInference, SplitCombinations, SplitQuantity,
};
use vckss_core::error::{BackendError, ErrorCode};
use vckss_core::exact_estimator::{
    run_exact_stayer_hybrid, ExactEstimatorOptions, ExactStayerHybridPlan,
};
use vckss_core::full_cmg::FullCmgPlanOptions;
use vckss_core::generic_jla::{
    run_generic_jla_with_direct_attachments_interrupt,
    run_generic_jla_with_resolved_execution_interrupt, GenericJlaExecutionOptions,
    GenericJlaOptions, GenericJlaResult,
};
use vckss_core::interrupt::{InterruptCheck, NeverInterrupt};
use vckss_core::model_solver::ModelSolverRoute;
use vckss_core::problem::{CanonicalInput, CompressedProblem};
use vckss_core::split_inference::driver::bridges;
use vckss_core::split_panel::choices::ChoiceOptions;
use vckss_core::split_panel::{
    PanelOptions, PanelOutcome, PanelReport, PanelUnits, SensitivityStatus, SplitPanel,
    TargetVariance,
};
use vckss_core::stayer_hybrid::{
    prepare_exact_stayer_hybrid, PreparedExactStayerHybrid, StayerAugmentationInput,
};
use vckss_core::types::{Centering, DeletionMode, InputColumns, NuisanceMode};

const THREADS: usize = 4;
const DRAWS: u32 = 4096;
const SEEDS: u64 = 8;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn uniform(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }
    fn below(&mut self, n: usize) -> usize {
        (self.uniform() * n as f64) as usize % n
    }
    fn normal(&mut self) -> f64 {
        let (u, v) = (self.uniform().max(1e-300), self.uniform());
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }
}

/// One match: worker, firm and its records' outcomes.
struct Match {
    worker: usize,
    firm: usize,
    outcomes: Vec<f64>,
}

/// Movers' matches, then stayers' matches; workers numbered from zero in each group.
struct Panel {
    movers: Vec<Match>,
    stayers: Vec<Match>,
}

/// Movers' matches with every bridge of the worker-firm graph removed and every mover keeping
/// two matches, to a fixed point: each match then has a leave-out prediction.
fn prune(mut matches: Vec<(usize, usize)>, workers: usize, firms: usize) -> Vec<(usize, usize)> {
    loop {
        let tail: Vec<u32> = matches.iter().map(|x| x.1 as u32).collect();
        let head: Vec<u32> = matches.iter().map(|x| (firms + x.0) as u32).collect();
        let bridge = bridges(firms + workers, &tail, &head);
        let mut count = vec![0_usize; workers];
        for (k, x) in matches.iter().enumerate() {
            count[x.0] += usize::from(!bridge[k]);
        }
        let before = matches.len();
        let mut k = 0;
        matches.retain(|x| {
            k += 1;
            !bridge[k - 1] && count[x.0] >= 2
        });
        if matches.len() == before {
            return matches;
        }
    }
}

fn panel(seed: u64) -> Panel {
    let (workers, firms) = (96, 12);
    let mut rng = Rng(seed);
    let mut moves = Vec::new();
    let mut stays = Vec::new();
    for w in 0..workers {
        if rng.uniform() < 0.45 {
            let u = rng.uniform();
            let count = if u < 0.55 {
                2
            } else if u < 0.82 {
                3
            } else {
                4
            };
            let mut used = Vec::new();
            while used.len() < count {
                let f = rng.below(firms);
                if !used.contains(&f) {
                    used.push(f);
                    moves.push((w, f));
                }
            }
        } else {
            stays.push((rng.below(firms), 2 + rng.below(4)));
        }
    }
    let moves = prune(moves, workers, firms);
    let mut kept = vec![false; firms];
    for x in &moves {
        kept[x.1] = true;
    }
    let mut firm_id = vec![usize::MAX; firms];
    let mut next = 0;
    for (f, id) in firm_id.iter_mut().enumerate() {
        if kept[f] {
            *id = next;
            next += 1;
        }
    }
    let firms = next;
    let alpha_firm: Vec<f64> = (0..firms).map(|_| 0.15 * rng.normal()).collect();
    let mut out = Panel {
        movers: Vec::new(),
        stayers: Vec::new(),
    };
    let mut worker_id = vec![usize::MAX; workers];
    for &(w, f) in &moves {
        let next = out.movers.last().map_or(0, |x: &Match| x.worker + 1);
        if worker_id[w] == usize::MAX {
            worker_id[w] = next;
        }
        out.movers.push(Match {
            worker: worker_id[w],
            firm: firm_id[f],
            outcomes: vec![0.0; 1 + rng.below(4)],
        });
    }
    for &(f, records) in &stays {
        if kept[f] {
            out.stayers.push(Match {
                worker: out.stayers.len(),
                firm: firm_id[f],
                outcomes: vec![0.0; records],
            });
        }
    }
    let effects = |list: &mut Vec<Match>, rng: &mut Rng| {
        let mut alpha = Vec::new();
        for m in list.iter_mut() {
            while alpha.len() <= m.worker {
                alpha.push(0.3 * rng.normal());
            }
            let mean = alpha[m.worker] + 0.6 * alpha_firm[m.firm] + alpha_firm[m.firm];
            let common = rng.normal();
            for y in &mut m.outcomes {
                *y = mean + 0.08 * common + 0.1 * rng.normal();
            }
        }
    };
    effects(&mut out.movers, &mut rng);
    effects(&mut out.stayers, &mut rng);
    // Extreme outcomes: whole mover matches and single stayer records far in the tails, so that
    // the units the pass solves for exactly carry a large part of the sum.
    for (k, shift) in [(3, 1.25), (17, -1.5), (40, 1.0), (61, -1.1)] {
        let size = out.movers.len();
        let m = &mut out.movers[k % size];
        for y in &mut m.outcomes {
            *y += shift;
        }
    }
    for (k, shift) in [(2, 1.5), (11, -1.25), (25, 1.0)] {
        let size = out.stayers.len();
        let m = &mut out.stayers[k % size];
        m.outcomes[0] += shift;
    }
    out
}

fn prepare(p: &Panel) -> PreparedExactStayerHybrid {
    prepare_with(p, false)
}

/// With `control`, one control that varies from record to record.
fn prepare_with(p: &Panel, control: bool) -> PreparedExactStayerHybrid {
    let mut rng = Rng(20_261_219);
    let columns = usize::from(control);
    let mut mover = InputColumns {
        worker: Vec::new(),
        firm: Vec::new(),
        deletion: Vec::new(),
        outcome: Vec::new(),
        frequency: Vec::new(),
        target_weight: Vec::new(),
        controls: vec![Vec::new(); columns],
    };
    for (k, m) in p.movers.iter().enumerate() {
        for &y in &m.outcomes {
            mover.worker.push(m.worker as u64 + 1);
            mover.firm.push(m.firm as u64 + 1);
            mover.deletion.push(k as u64 + 1);
            mover.outcome.push(y);
            for x in &mut mover.controls {
                x.push(rng.normal());
            }
        }
    }
    let mut stayer = StayerAugmentationInput {
        firm: Vec::new(),
        worker: Vec::new(),
        outcome: Vec::new(),
        frequency: Vec::new(),
        target_weight: Vec::new(),
        controls: vec![Vec::new(); columns],
    };
    for m in &p.stayers {
        for &y in &m.outcomes {
            stayer.worker.push(m.worker as u64 + 1);
            stayer.firm.push(m.firm as u64 + 1);
            stayer.outcome.push(y);
            for x in &mut stayer.controls {
                x.push(rng.normal());
            }
        }
    }
    let rows = mover.worker.len();
    mover.frequency = vec![1; rows];
    mover.target_weight = vec![1.0; rows];
    stayer.frequency = vec![1; stayer.worker.len()];
    stayer.target_weight = vec![1.0; stayer.worker.len()];
    let problem = CanonicalInput::from_validated(mover.validate().unwrap())
        .unwrap()
        .compress(&vec![true; rows])
        .unwrap();
    prepare_exact_stayer_hybrid(&problem, stayer).unwrap()
}

/// Inverse of a symmetric positive definite matrix by Gauss-Jordan elimination with pivoting.
fn inverse(mut a: Vec<Vec<f64>>) -> Vec<Vec<f64>> {
    let n = a.len();
    let mut out: Vec<Vec<f64>> = (0..n)
        .map(|i| (0..n).map(|j| f64::from(u8::from(i == j))).collect())
        .collect();
    for col in 0..n {
        let pivot = (col..n)
            .max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))
            .unwrap();
        a.swap(col, pivot);
        out.swap(col, pivot);
        let d = a[col][col];
        assert!(d.abs() > 1e-12, "singular design");
        for j in 0..n {
            a[col][j] /= d;
            out[col][j] /= d;
        }
        for i in 0..n {
            if i != col {
                let factor = a[i][col];
                if factor != 0.0 {
                    for j in 0..n {
                        a[i][j] -= factor * a[col][j];
                        out[i][j] -= factor * out[col][j];
                    }
                }
            }
        }
    }
    out
}

/// The units of the run and everything the dense kernels need, from the compressed problem.
struct Dense {
    worker: Vec<u32>,
    firm: Vec<u32>,
    mass: Vec<f64>,
    /// Scaled outcomes, centered at the record-weighted grand mean.
    y: Vec<f64>,
    movers: usize,
    workers: usize,
    firms: usize,
    /// P, then B of the worker variance, firm variance and covariance.
    p: Vec<Vec<f64>>,
    b: [Vec<Vec<f64>>; 3],
    /// Fitted worker and firm effects of the centered outcomes, the last firm's zero.
    effect: Vec<f64>,
}

fn dense(hybrid: &PreparedExactStayerHybrid) -> Dense {
    let problem = &hybrid.problem;
    let index = &problem.deletion_index;
    let n = index.ptr.len() - 1;
    let (mut worker, mut firm, mut mass, mut sum) = (vec![], vec![], vec![], vec![]);
    for g in 0..n {
        let rows = &index.items[index.ptr[g] as usize..index.ptr[g + 1] as usize];
        let r0 = rows[0] as usize;
        let (mut m, mut s) = (0.0, 0.0);
        for &r in rows {
            let r = r as usize;
            assert_eq!(problem.row_worker[r], problem.row_worker[r0]);
            assert_eq!(problem.row_firm[r], problem.row_firm[r0]);
            m += problem.frequency[r] as f64;
            s += problem.frequency[r] as f64 * problem.outcome[r];
        }
        worker.push(problem.row_worker[r0]);
        firm.push(problem.row_firm[r0]);
        mass.push(m);
        sum.push(s);
    }
    let records: f64 = mass.iter().sum();
    assert_eq!(records, problem.physical_total as f64);
    let grand = sum.iter().sum::<f64>() / records;
    let y: Vec<f64> = (0..n)
        .map(|u| sum[u] / mass[u].sqrt() - mass[u].sqrt() * grand)
        .collect();
    let (workers, firms) = (problem.workers(), problem.firms());
    // The last firm effect is normalized to zero: P and B do not depend on the generalized
    // inverse because the targets are blind to the one shift that X does not identify.
    let k = workers + firms - 1;
    let column = |u: usize| [worker[u] as usize, workers + firm[u] as usize];
    let mut xx = vec![vec![0.0; k]; k];
    for u in 0..n {
        for &i in &column(u) {
            for &j in &column(u) {
                if i < k && j < k {
                    xx[i][j] += mass[u];
                }
            }
        }
    }
    let g = inverse(xx);
    // H = X G, n by k.
    let h: Vec<Vec<f64>> = (0..n)
        .map(|u| {
            (0..k)
                .map(|j| {
                    column(u)
                        .iter()
                        .filter(|&&i| i < k)
                        .map(|&i| mass[u].sqrt() * g[i][j])
                        .sum()
                })
                .collect()
        })
        .collect();
    let p: Vec<Vec<f64>> = (0..n)
        .map(|u| {
            (0..n)
                .map(|v| {
                    column(v)
                        .iter()
                        .filter(|&&i| i < k)
                        .map(|&i| h[u][i] * mass[v].sqrt())
                        .sum()
                })
                .collect()
        })
        .collect();
    // Record-weighted moments of the effects, over the full coefficient vector.
    let full = workers + firms;
    let mut count = vec![0.0; full];
    let mut joint = vec![vec![0.0; full]; full];
    for u in 0..n {
        let [i, j] = column(u);
        count[i] += mass[u];
        count[j] += mass[u];
        joint[i][j] += mass[u];
        joint[j][i] += mass[u];
    }
    let target = |t: usize| -> Vec<Vec<f64>> {
        let block = |i: usize| usize::from(i >= workers);
        let mut a = vec![vec![0.0; k]; k];
        for i in 0..k {
            for j in 0..k {
                let (bi, bj) = (block(i), block(j));
                a[i][j] = match t {
                    0 | 1 if bi == t && bj == t => {
                        (if i == j { count[i] } else { 0.0 }) / records
                            - count[i] * count[j] / (records * records)
                    }
                    2 if bi != bj => {
                        0.5 * (joint[i][j] / records - count[i] * count[j] / (records * records))
                    }
                    _ => 0.0,
                };
            }
        }
        a
    };
    let b = [0, 1, 2].map(|t| {
        let a = target(t);
        let ha: Vec<Vec<f64>> = h
            .iter()
            .map(|row| {
                (0..k)
                    .map(|j| (0..k).map(|i| row[i] * a[i][j]).sum())
                    .collect()
            })
            .collect();
        (0..n)
            .map(|u| {
                (0..n)
                    .map(|v| (0..k).map(|j| ha[u][j] * h[v][j]).sum())
                    .collect()
            })
            .collect()
    });
    let effect = (0..full)
        .map(|j| {
            if j < k {
                (0..n).map(|u| h[u][j] * y[u]).sum()
            } else {
                0.0
            }
        })
        .collect();
    Dense {
        effect,
        worker,
        firm,
        mass,
        y,
        movers: hybrid.receipt.mover_deletion_units as usize,
        workers,
        firms,
        p,
        b,
    }
}

impl Dense {
    /// J C J of target t (the sum is t = 3) with the run's leave-out ratios, J the projection off
    /// the root of the masses.
    fn kernel(&self, t: usize, ratio: &[f64]) -> Vec<Vec<f64>> {
        let n = self.y.len();
        let b = |u: usize, v: usize| match t {
            3 => self.b[0][u][v] + self.b[1][u][v] + 2.0 * self.b[2][u][v],
            _ => self.b[t][u][v],
        };
        let c: Vec<Vec<f64>> = (0..n)
            .map(|u| {
                (0..n)
                    .map(|v| {
                        let p = self.p[u][v];
                        b(u, v) + 0.5 * p * (ratio[u] + ratio[v])
                            - if u == v { ratio[u] } else { 0.0 }
                    })
                    .collect()
            })
            .collect();
        let s: Vec<f64> = self.mass.iter().map(|m| m.sqrt()).collect();
        let total: f64 = self.mass.iter().sum();
        let cs: Vec<f64> = c
            .iter()
            .map(|row| row.iter().zip(&s).map(|(a, b)| a * b).sum())
            .collect();
        let scs: f64 = cs.iter().zip(&s).map(|(a, b)| a * b).sum();
        (0..n)
            .map(|u| {
                (0..n)
                    .map(|v| {
                        c[u][v] - (cs[u] * s[v] + s[u] * cs[v]) / total
                            + s[u] * s[v] * scs / (total * total)
                    })
                    .collect()
            })
            .collect()
    }
}

fn run(
    hybrid: &PreparedExactStayerHybrid,
    seed: u64,
) -> vckss_core::component_inference::ComponentInferenceResult {
    engine(hybrid, seed, (DRAWS, WIDTH), false, &mut NeverInterrupt)
        .unwrap()
        .component_inference
        .unwrap()
}

/// Width of the solver calls of the pass; the default of the options.
const WIDTH: usize = 8;

/// The command's engine entry with the route it resolves itself (the diagonal queue for the 12
/// firms of the test panel), or with the direct solver named.
fn engine(
    hybrid: &PreparedExactStayerHybrid,
    seed: u64,
    (draws, width): (u32, usize),
    direct: bool,
    interrupt: &mut dyn InterruptCheck,
) -> vckss_core::error::Result<GenericJlaResult> {
    let mut execution = GenericJlaExecutionOptions {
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
        seed,
        probes: 4 * draws,
        batch_width: width,
        spectrum_iterations: 40,
        reference_distribution: ComponentReferenceDistribution::Q0,
        ..ComponentInferenceOptions::default()
    };
    let component =
        prepare_split_sample_with_interrupt(&hybrid.problem, options, &mut NeverInterrupt).unwrap();
    if direct {
        execution.routing.route = ModelSolverRoute::Cmg;
        return run_generic_jla_with_direct_attachments_interrupt(
            &hybrid.problem,
            execution,
            None,
            Some(&component),
            Some(&hybrid.plan),
            cmg,
            interrupt,
        );
    }
    run_generic_jla_with_resolved_execution_interrupt(
        &hybrid.problem,
        execution,
        None,
        Some(&component),
        Some(&hybrid.plan),
        THREADS,
        cmg,
        interrupt,
    )
}

/// Fails once in each of the chosen solver calls for exact rows, at a chosen point. The
/// checkpoints named `split_panel_exact` are counted: the first comes before the right-hand sides
/// of the centering, every other one directly before a solver call. `inside` names a checkpoint
/// within the call so counted, and the failure comes at its first occurrence after the call
/// began; without it the failure comes at the counted checkpoint itself. The calls are those of
/// `at`, and with `onward` every call from the first of them on.
struct FailAt {
    code: ErrorCode,
    at: Vec<usize>,
    onward: bool,
    inside: Option<&'static str>,
    calls: usize,
    failed: usize,
    fired: bool,
}

impl FailAt {
    fn new(code: ErrorCode, call: usize, inside: Option<&'static str>) -> Self {
        Self::at(code, &[call], inside)
    }

    fn at(code: ErrorCode, at: &[usize], inside: Option<&'static str>) -> Self {
        Self {
            code,
            at: at.to_vec(),
            onward: false,
            inside,
            calls: 0,
            failed: 0,
            fired: false,
        }
    }
}

impl InterruptCheck for FailAt {
    fn checkpoint(&mut self, phase: &'static str) -> vckss_core::error::Result<()> {
        if phase == "split_panel_exact" {
            self.calls += 1;
        }
        let here = match self.inside {
            None => phase == "split_panel_exact",
            Some(label) => phase == label,
        };
        let chosen = self.at.contains(&self.calls) || (self.onward && self.calls >= self.at[0]);
        if here && chosen && self.failed < self.calls {
            self.failed = self.calls;
            self.fired = true;
            return Err(BackendError::new(self.code, phase, "injected failure"));
        }
        Ok(())
    }
}

/// A solve for exact rows that fails as an uncertified or unconverged solve does not end the
/// pass: when a column of the failed call fails again alone, its unit and all later
/// ones keep their projected entries, and the engine still reconciles the solver's count of
/// its work with the receipts of the pass.
#[test]
fn failed_solves_for_exact_rows_leave_projected_entries() {
    const FEW: u32 = 8;
    let hybrid = prepare(&panel(20_261_217));
    // Eleven units: two checkpoints for the centering, call 3 for the unit vectors and call 4 for
    // the images. When call 3 fails, the unit vectors come eight and three at a time, and
    // alone where that fails too. When call 4 fails, the images come unit by unit, and then alone.
    const CALLS: usize = 4;
    // The calls that fail, with every later one or alone, and the number of units with rows.
    let mut failures: Vec<(Vec<usize>, bool, usize)> =
        (1..=CALLS).map(|call| (vec![call], true, 0)).collect();
    failures.extend((0..8).map(|unit| (vec![3, 4, 5 + unit], false, unit)));
    failures.extend((0..3).map(|unit| (vec![3, 5, 6 + unit], false, 8 + unit)));
    failures.extend((0..11).map(|unit| (vec![4, 5 + unit, 6 + unit], false, unit)));
    // Calls whose columns all pass in narrower ones.
    failures.extend([vec![3], vec![3, 5], vec![4], vec![4, 9]].map(|calls| (calls, false, 11)));
    for direct in [false, true] {
        // A point before the solver has done anything, and one after it has solved the columns:
        // on the direct route after that solver has counted its batch, on the queue before the
        // queue counts.
        let inside: &[Option<&'static str>] = if direct {
            &[
                None,
                Some("cmg_full_v2_solve"),
                Some("generic_full_cmg_certification"),
            ]
        } else {
            &[None, Some("model_diagonal_queue_collect")]
        };
        let summary = |x: &GenericJlaResult| {
            let inference = x.component_inference.as_ref().unwrap();
            let report = inference.split_panel.as_ref().unwrap();
            assert_eq!(
                inference.solve_receipts.len() as u64,
                6 * u64::from(FEW) + 3 + report.counts[4] + u64::from(report.replicate_solves)
            );
            assert_eq!(report.solves.deferred_columns, 0);
            assert_eq!(
                (
                    report.solves.deferred_residual,
                    report.solves.accurate_residual
                ),
                (0.0, 0.0)
            );
            assert!(inference.maximum_complete_residual <= inference.full_residual_tolerance);
            (
                report.solves.exact_units,
                report.counts[4],
                // Debug prints every float so that it reads back to the same bits.
                format!(
                    "{:?}",
                    (
                        report.covariance,
                        report.terms,
                        report.separable,
                        report.numerical_error
                    )
                ),
            )
        };
        let mut never = FailAt::new(ErrorCode::UserBreak, 0, None);
        let complete = summary(&engine(&hybrid, 1_000, (FEW, WIDTH), direct, &mut never).unwrap());
        assert_eq!(never.calls, CALLS, "direct {direct}");
        assert_eq!(complete.0, 11);
        assert_eq!(complete.1, 3 + 4 * 11);

        let caught = [
            ErrorCode::FullResidualFailed,
            ErrorCode::PcgMaxIterations,
            ErrorCode::PcgStagnation,
            ErrorCode::PcgCurvatureBreakdown,
            ErrorCode::PcgPreconditionerBreakdown,
        ];
        let mut by_units: Vec<Option<String>> = vec![None; 12];
        by_units[11] = Some(complete.2.clone());
        for (k, (calls, onward, units)) in failures.iter().enumerate() {
            let label = format!("direct {direct} calls {calls:?}");
            let mut found = Vec::new();
            // One code at every point of the calls; where all later calls fail too, every code
            // before the call.
            let cases = inside
                .iter()
                .map(|&point| (caught[k % 5], point))
                .chain(caught.iter().filter(|_| *onward).map(|&code| (code, None)));
            for (code, point) in cases {
                // The first checkpoint is not within a solver call.
                if calls[0] == 1 && point.is_some() {
                    continue;
                }
                let mut fail = FailAt::at(code, calls, point);
                fail.onward = *onward;
                let x = engine(&hybrid, 1_000, (FEW, WIDTH), direct, &mut fail)
                    .unwrap_or_else(|e| panic!("{label} {point:?}: {e:?}"));
                assert!(fail.failed >= *calls.last().unwrap(), "{label} {point:?}");
                found.push(summary(&x));
            }
            for x in &found {
                assert_eq!(x, &found[0], "{label}");
            }
            assert_eq!(found[0].0, *units as u64, "{label}");
            // Calls that leave the same units with rows give the same estimates, whatever
            // was solved for the units that did not get theirs.
            match &by_units[*units] {
                Some(expected) => assert_eq!(&found[0].2, expected, "{label}"),
                None => by_units[*units] = Some(found[0].2.clone()),
            }
        }
        // The rows change the estimates: every unit taken out of the draws moves them.
        for units in 1..12 {
            assert!(by_units[units].is_some());
            assert_ne!(by_units[units], by_units[units - 1]);
        }

        // Any other failure of the same calls ends the pass.
        for code in [ErrorCode::AllocationFailed, ErrorCode::UserBreak] {
            for call in [2, 3, 4] {
                for &point in inside {
                    let mut fail = FailAt::new(code, call, point);
                    let error =
                        engine(&hybrid, 1_000, (FEW, WIDTH), direct, &mut fail).unwrap_err();
                    assert_eq!(error.code, code, "direct {direct} call {call} {point:?}");
                }
            }
        }
    }
}

/// A planned width below three splits the three images of a unit over several groups of columns. A
/// unit has its rows when all three are solved. A call holds the groups of a chunk of two widths of
/// units, and one that fails is made again in calls of the planned width, then column by column.
#[test]
fn exact_rows_with_calls_narrower_than_a_unit() {
    const FEW: u32 = 8;
    let hybrid = prepare(&panel(20_261_217));
    // By width: the calls of a complete run, then calls whose failure leaves no unit with
    // rows and calls whose failure leaves the first unit with them. The centering takes
    // checkpoints 1 and 2, the unit vectors of the first chunk call 3, and its images call 4.
    //  2: when call 4 fails, the images come two by two from call 5 on. The first unit's last image
    //     is in call 6, whose two columns are solved again alone in calls 7 and 8.
    //  1: when call 4 fails, the images come alone, the first unit's in calls 5 to 7.
    let widths: [(usize, usize, &[usize], &[usize]); 2] = [
        (2, 2 + 3 * 2, &[4, 6, 7], &[4, 6, 8]),
        (1, 2 + 6 * 2, &[4, 7], &[4, 8]),
    ];
    for (width, calls, none, one) in widths {
        for direct in [false, true] {
            let units = |call: &[usize]| {
                let mut fail = FailAt::at(ErrorCode::PcgMaxIterations, call, None);
                let x =
                    engine(&hybrid, 1_000, (FEW, width), direct, &mut fail).unwrap_or_else(|e| {
                        panic!("width {width} direct {direct} call {call:?}: {e:?}")
                    });
                let inference = x.component_inference.unwrap();
                let report = inference.split_panel.unwrap();
                assert_eq!(
                    inference.solve_receipts.len() as u64,
                    6 * u64::from(FEW) + 3 + report.counts[4] + u64::from(report.replicate_solves)
                );
                (fail.calls, report.solves.exact_units, report.counts[4])
            };
            assert_eq!(units(&[0]), (calls, 11, 3 + 4 * 11), "width {width}");
            // A call that fails once loses nothing: its columns pass in narrower ones.
            for call in 1..none.len() {
                let calls = &none[..call];
                assert_eq!(units(calls).1, 11, "width {width} direct {direct}");
            }
            assert_eq!(units(none).1, 0, "width {width} direct {direct}");
            assert_eq!(units(one).1, 1, "width {width} direct {direct}");
        }
    }
}

/// The units with exact rows do not depend on the width of the solver calls. The unit vector of
/// the sixth unit fails wherever it is solved: in the call of its chunk and alone. With calls of
/// one, two and eight columns the first five units have their rows, and the report is the same.
#[test]
fn the_units_with_exact_rows_do_not_depend_on_the_width_of_the_calls() {
    const FEW: u32 = 8;
    let hybrid = prepare(&panel(20_261_217));
    // The calls that solve the sixth unit vector (`exact_rows_with_calls_narrower_than_a_unit`).
    // Checkpoints 1 and 2 are for the centering, then every chunk of two widths has two calls.
    //  1: call 7 for the third chunk, whose units are solved again alone in calls 8 and 9.
    //  2: call 5 for the second chunk, call 6 for its first two units, calls 7 and 8 for each alone.
    //  8: call 3 for all units, call 4 for the first eight, calls 5 to 10 for the first six alone.
    let widths: [(usize, &[usize]); 3] = [(1, &[7, 9]), (2, &[5, 6, 8]), (8, &[3, 4, 10])];
    for direct in [false, true] {
        let mut found = Vec::new();
        for (width, calls) in widths {
            let mut fail = FailAt::at(ErrorCode::PcgMaxIterations, calls, None);
            let x = engine(&hybrid, 1_000, (FEW, width), direct, &mut fail)
                .unwrap_or_else(|e| panic!("width {width} direct {direct}: {e:?}"));
            assert_eq!(fail.failed, *calls.last().unwrap(), "width {width}");
            let report = x.component_inference.unwrap().split_panel.unwrap();
            assert_eq!(
                report.solves.exact_units, 5,
                "width {width} direct {direct}"
            );
            found.push(format!(
                "{:?}",
                (
                    report.covariance,
                    report.terms,
                    report.separable,
                    report.numerical_error
                )
            ));
        }
        for x in &found {
            assert_eq!(x, &found[0], "direct {direct}");
        }
    }
}

/// The number of threads sets the widths of the batches of probes, and the caller sets those of
/// the solver calls of the pass. Neither may change the result: with and without a control,
/// under the q = 0 and the q = 1 reference and on both routes, the point estimate and every
/// number of the report but its timings are the same bits in pools of 1, 3, 8 and 16 threads. With
/// sixteen the solves for the exact rows and the replicates stand beside the searches.
#[test]
fn the_report_does_not_depend_on_the_threads_or_the_batch_widths() {
    for control in [false, true] {
        let hybrid = prepare_with(&panel(20_261_217), control);
        // From the fifth on every match of a two-match worker has its own square, and the last two have
        // several choices of the prediction sets.
        for (q1, direct, blocks, squares, sets) in [
            (false, false, false, false, 1),
            (true, false, false, false, 1),
            (true, true, false, false, 1),
            (true, false, true, false, 1),
            (true, false, false, true, 1),
            (true, false, true, true, 1),
            (true, false, true, true, 4),
            (true, false, true, true, 3),
        ] {
            let label = format!(
                "control {control} q1 {q1} direct {direct} blocks {blocks} squares {squares} \
                 sets {sets}"
            );
            let mut widths = Vec::new();
            let mut found: Vec<String> = Vec::new();
            for (threads, width) in [(1, 8), (3, 3), (8, 2), (16, 8)] {
                let pool = rayon::ThreadPoolBuilder::new()
                    .num_threads(threads)
                    .build()
                    .unwrap();
                let x = pool.install(|| {
                    let mut execution = GenericJlaExecutionOptions {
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
                    let mut cmg = FullCmgPlanOptions::production(threads, 1.0e-12, None);
                    cmg.memory_budget = vckss_core::memory::MemoryBudget::Unspecified;
                    let options = ComponentInferenceOptions {
                        seed: 1_000,
                        probes: 4 * 32,
                        batch_width: width,
                        spectrum_iterations: 40,
                        reference_distribution: if q1 {
                            ComponentReferenceDistribution::Q1
                        } else {
                            ComponentReferenceDistribution::Q0
                        },
                        ..ComponentInferenceOptions::default()
                    };
                    let never = &mut NeverInterrupt;
                    let mut component =
                        prepare_split_sample_with_interrupt(&hybrid.problem, options, never)
                            .unwrap();
                    component.stayer_blocks = blocks;
                    component.two_match_squares = squares;
                    component.combinations.prediction_sets.count = sets;
                    let (problem, plan) = (&hybrid.problem, Some(&hybrid.plan));
                    if direct {
                        execution.routing.route = ModelSolverRoute::Cmg;
                        run_generic_jla_with_direct_attachments_interrupt(
                            problem,
                            execution,
                            None,
                            Some(&component),
                            plan,
                            cmg,
                            never,
                        )
                    } else {
                        run_generic_jla_with_resolved_execution_interrupt(
                            problem,
                            execution,
                            None,
                            Some(&component),
                            plan,
                            threads,
                            cmg,
                            never,
                        )
                    }
                    .unwrap()
                });
                let batch = x.receipt.execution.batch;
                widths.push((batch.leverage_active_width, batch.target_active_width));
                let inference = x.component_inference.unwrap();
                let mut report = inference.split_panel.unwrap();
                assert!(report.counts[4] > 0, "{label}: no exact rows");
                assert!(report.solves.exact_units > 0, "{label}");
                report.seconds = Default::default();
                assert_eq!(inference.split_leading.is_some(), q1, "{label}");
                found.push(format!(
                    "{:?}\n{:?}\n{:?}\n{report:?}\n{:?}\n{}",
                    x.corrected,
                    inference.covariance,
                    inference.influence,
                    inference.split_leading,
                    inference.solve_receipts.len()
                ));
            }
            // The widths do differ: the batches of eight threads are wider.
            assert_ne!(widths[0], widths[2], "{label}");
            for (k, x) in found.iter().enumerate().skip(1) {
                assert!(*x == found[0], "{label}: run {k} differs");
            }
        }
    }
}

/// A step of the first searches for the leading directions shares its solver call with the second
/// searches, the exact rows and the replicates. When such a call fails, the columns of the rows and
/// replicates are left out of the searches, then the second searches are made after the first ones, and a
/// first search that fails alone ends the pass. No number depends on where a column was solved, and
/// every solve is on the count. With few draws the calls take their pseudo-noise too.
#[test]
fn a_failed_call_of_the_searches_changes_no_number() {
    /// Fails at the first `label` after each of the chosen steps, which are counted from one, and, if
    /// `alone`, at every call of the exact rows and of their centering outside the searches.
    struct FailStep {
        at: Vec<usize>,
        label: &'static str,
        alone: bool,
        step: usize,
        failed: usize,
    }
    impl InterruptCheck for FailStep {
        fn checkpoint(&mut self, phase: &'static str) -> vckss_core::error::Result<()> {
            if phase == "leading_direction_step" {
                self.step += 1;
            }
            let chosen = self.failed < self.step && self.at.contains(&self.step);
            if (phase == self.label && chosen) || (phase == "split_panel_exact" && self.alone) {
                if chosen {
                    self.failed = self.step;
                }
                let code = ErrorCode::PcgMaxIterations;
                return Err(BackendError::new(code, phase, "injected failure"));
            }
            Ok(())
        }
    }
    let hybrid = prepare(&panel(20_261_217));
    let (problem, plan) = (&hybrid.problem, Some(&hybrid.plan));
    for (direct, label, draws) in [
        (true, "cmg_full_v2_solve", DRAWS),
        (true, "generic_full_cmg_certification", WIDTH as u32),
        (false, "model_diagonal_queue_collect", DRAWS),
        (false, "model_diagonal_queue_collect", WIDTH as u32),
    ] {
        let run_on = |threads: usize, at: &[usize], alone: bool| {
            let mut execution = GenericJlaExecutionOptions {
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
            let mut cmg = FullCmgPlanOptions::production(threads, 1.0e-12, None);
            cmg.memory_budget = vckss_core::memory::MemoryBudget::Unspecified;
            let options = ComponentInferenceOptions {
                seed: 1_000,
                probes: 4 * draws,
                batch_width: WIDTH,
                spectrum_iterations: 40,
                reference_distribution: ComponentReferenceDistribution::Q1,
                ..ComponentInferenceOptions::default()
            };
            let component =
                prepare_split_sample_with_interrupt(problem, options, &mut NeverInterrupt).unwrap();
            let mut fail = FailStep {
                at: at.to_vec(),
                label,
                alone,
                step: 0,
                failed: 0,
            };
            let component = Some(&component);
            let found = if direct {
                execution.routing.route = ModelSolverRoute::Cmg;
                run_generic_jla_with_direct_attachments_interrupt(
                    problem, execution, None, component, plan, cmg, &mut fail,
                )
            } else {
                run_generic_jla_with_resolved_execution_interrupt(
                    problem, execution, None, component, plan, threads, cmg, &mut fail,
                )
            };
            assert_eq!(fail.failed, at.last().copied().unwrap_or(0));
            found.map(|x| {
                let inference = x.component_inference.unwrap();
                let mut report = inference.split_panel.unwrap();
                report.seconds = Default::default();
                // Of a solve that nothing took the plugin does not hear.
                let leading = inference.split_leading.as_ref().unwrap();
                let search =
                    leading.direction_solves + leading.influence_solves + leading.kernel_solves;
                let taken = u64::from(6 * draws + 3 + report.replicate_solves + search);
                assert_eq!(
                    inference.used_solves() as u64,
                    taken + report.counts[4],
                    "direct {direct} threads {threads} steps {at:?}"
                );
                if alone {
                    // The rows solved for beside the searches are on the count, but not used.
                    assert_eq!(report.solves.exact_units, 0);
                    report.counts[4] = 0;
                }
                let numbers = format!(
                    "{:?}\n{report:?}\n{:?}\n{:?}",
                    inference.covariance,
                    inference.split_leading,
                    (
                        inference.maximum_iterations,
                        inference.maximum_reduced_residual,
                        inference.maximum_complete_residual
                    )
                );
                (numbers, inference.solve_receipts.len())
            })
        };
        let run = |at: &[usize]| run_on(16, at, false);
        let (numbers, solves) = run(&[]).unwrap();
        // Four threads leave no room for other columns in the calls of the searches.
        assert_eq!(run_on(4, &[], false).unwrap(), (numbers.clone(), solves));
        // Without the centering no unit has rows: the solutions found beside the searches, those for
        // pseudo-noise without these units among them, are not used. They are on the count and in the
        // largest residuals, the last line of the numbers.
        let (apart, fewest) = run_on(4, &[], true).unwrap();
        let (beside, count) = run_on(16, &[], true).unwrap();
        let report = |x: &str| x.rsplit_once('\n').unwrap().0.to_owned();
        assert_eq!(report(&beside), report(&apart));
        assert!(count > fewest);
        for step in [1, 3] {
            // The rows and replicates are solved for later, without a further solve.
            assert_eq!(run(&[step]).unwrap(), (numbers.clone(), solves));
            // The second searches begin again: their steps so far, three solves each, are made twice.
            let (found, count) = run(&[step, step + 1]).unwrap();
            assert_eq!(found, numbers);
            assert_eq!(count, solves + 3 * (step - 1));
            let error = run(&[step, step + 1, step + 2]).unwrap_err();
            assert_eq!(error.code, ErrorCode::PcgMaxIterations);
        }
    }
}

/// The solver's admitted capacity, which a memory budget can push below the width of the pass's
/// solver calls, caps the columns of every statistical call of the pass. On the diagonal queue
/// with explicit batches of probes the capacity is the larger of the leverage width and twice the
/// target width, 2, 3 or 5 here; on the direct solver a budget that cannot be met, with a warning,
/// gives the smallest batches. The report is the same bits as without a budget.
#[test]
fn the_report_does_not_depend_on_the_solver_capacity() {
    use vckss_core::generic_jla::run_generic_jla_with_diagonal_queue_attachments_interrupt as queued;
    use vckss_core::memory::{MemoryBudget, MemoryCheck};
    for control in [false, true] {
        let hybrid = prepare_with(&panel(20_261_217), control);
        let run = |route: Option<(usize, usize)>, direct: bool, budget: MemoryBudget| {
            let mut execution = GenericJlaExecutionOptions {
                estimator: GenericJlaOptions {
                    centering: Centering::Mean,
                    deletion: DeletionMode::Match,
                    nuisance: NuisanceMode::Joint,
                    probes: 200,
                    seed: 8_675_309,
                    memory_budget: budget,
                    ..GenericJlaOptions::default()
                },
                leverage_batch: BatchRequest::Auto,
                target_batch: BatchRequest::Auto,
                ..GenericJlaExecutionOptions::default()
            };
            let mut cmg = FullCmgPlanOptions::production(THREADS, 1.0e-12, None);
            cmg.memory_budget = budget;
            let options = ComponentInferenceOptions {
                seed: 1_000,
                probes: 4 * 32,
                spectrum_iterations: 40,
                reference_distribution: ComponentReferenceDistribution::Q1,
                ..ComponentInferenceOptions::default()
            };
            let never = &mut NeverInterrupt;
            let component =
                prepare_split_sample_with_interrupt(&hybrid.problem, options, never).unwrap();
            let (problem, plan) = (&hybrid.problem, Some(&hybrid.plan));
            let x = match (route, direct) {
                (Some((leverage, target)), _) => {
                    execution.routing.route = ModelSolverRoute::Diagonal;
                    execution.leverage_batch = BatchRequest::Explicit(leverage);
                    execution.target_batch = BatchRequest::Explicit(target);
                    queued(
                        problem,
                        execution,
                        None,
                        Some(&component),
                        plan,
                        THREADS,
                        never,
                    )
                }
                (None, true) => {
                    execution.routing.route = ModelSolverRoute::Cmg;
                    run_generic_jla_with_direct_attachments_interrupt(
                        problem,
                        execution,
                        None,
                        Some(&component),
                        plan,
                        cmg,
                        never,
                    )
                }
                (None, false) => run_generic_jla_with_resolved_execution_interrupt(
                    problem,
                    execution,
                    None,
                    Some(&component),
                    plan,
                    THREADS,
                    cmg,
                    never,
                ),
            }
            .unwrap_or_else(|e| panic!("control {control} {route:?} direct {direct}: {e:?}"));
            let receipt = &x.receipt.execution;
            let capacity = receipt
                .diagonal_queue
                .as_ref()
                .map(|queue| queue.plan.maximum_rhs)
                .or(receipt
                    .full_cmg
                    .as_ref()
                    .map(|cmg| cmg.setup.maximum_batch_rhs))
                .unwrap();
            let inference = x.component_inference.unwrap();
            let mut report = inference.split_panel.unwrap();
            report.seconds = Default::default();
            let found = format!(
                "{:?}\n{:?}\n{:?}\n{report:?}\n{:?}\n{}",
                x.corrected,
                inference.covariance,
                inference.influence,
                inference.split_leading,
                inference.solve_receipts.len()
            );
            (capacity, found)
        };
        let label = format!("control {control}");
        let unlimited = MemoryBudget::Unspecified;
        let (wide, reference) = run(None, false, unlimited);
        assert!(wide >= 32, "{label}: capacity {wide}");
        for (widths, capacity) in [((1, 1), 2), ((3, 1), 3), ((5, 2), 5)] {
            let (found, x) = run(Some(widths), false, unlimited);
            assert_eq!(found, capacity, "{label}");
            assert!(x == reference, "{label}: capacity {capacity} differs");
        }
        let (wide, reference) = run(None, true, unlimited);
        let warn = MemoryBudget::Explicit {
            bytes: 1,
            check: MemoryCheck::Warn,
        };
        let (narrow, x) = run(None, true, warn);
        assert!(
            narrow < 4 && narrow < wide,
            "{label}: capacity {narrow} of {wide}"
        );
        assert!(
            x == reference,
            "{label}: the direct solver's capacity {narrow} differs"
        );
    }
}

#[test]
fn separable_pair_sum_matches_the_dense_kernels() {
    separable_pair_sum_against_the_dense_kernels(None, 1);
}

/// With several choices of the prediction sets the draws estimate the mean of the sums with the products of
/// every choice, with as many solves as for one: the 2,048 pairs of draws are dealt to four choices in
/// turn, and for three they are drawn for random mixtures.
#[test]
fn the_mean_separable_pair_sum_of_several_choices_matches_the_dense_kernels() {
    for sets in [4, 3] {
        separable_pair_sum_against_the_dense_kernels(None, sets);
    }
}

/// A solve for exact rows that fails within a chunk leaves the units solved before it with
/// their rows (four of the first chunk of eight here) and the others in the draws; the pair
/// sum must then still agree with the dense kernels.
#[test]
fn separable_pair_sum_of_a_chunk_cut_short_matches_the_dense_kernels() {
    // Checkpoint 4 opens the call for all images, checkpoint 9 the one for those of the fifth unit
    // (failed_solves_for_exact_rows_leave_projected_entries), and checkpoint 10 the solve of
    // its first image alone.
    separable_pair_sum_against_the_dense_kernels(Some((&[4, 9, 10], 4)), 1);
}

fn separable_pair_sum_against_the_dense_kernels(cut: Option<(&[usize], u64)>, sets: usize) {
    let started = std::time::Instant::now();
    let p = panel(20_261_217);
    let hybrid = prepare(&p);
    let d = dense(&hybrid);
    let n = d.y.len();
    assert!(d.movers > 100 && n - d.movers > 100, "{} {n}", d.movers);

    let mut separable = Vec::new();
    let mut reference: Option<[f64; 4]> = None;
    for k in 0..SEEDS {
        let seed = 1_000 + k;
        let x = match cut {
            None if sets > 1 => {
                let set = |component: &mut PreparedComponentInference| {
                    component.combinations.prediction_sets.count = sets;
                };
                let estimate = (NuisanceMode::Joint, Centering::Mean);
                let (plan, seeds) = (Some(&hybrid.plan), (8_675_309, seed));
                engine_set(&hybrid.problem, plan, seeds, (DRAWS, 200), estimate, &set)
                    .unwrap()
                    .component_inference
                    .unwrap()
            }
            None => run(&hybrid, seed),
            Some((call, units)) => {
                let mut fail = FailAt::at(ErrorCode::PcgMaxIterations, call, None);
                let x = engine(&hybrid, seed, (DRAWS, WIDTH), false, &mut fail)
                    .unwrap()
                    .component_inference
                    .unwrap();
                assert!(fail.fired);
                let solves = x.split_panel.as_ref().unwrap().solves;
                assert_eq!(solves.exact_units, units, "seed {seed}");
                x
            }
        };
        let report = x.split_panel.unwrap();
        assert!(report.counts[4] >= 8, "exact units {:?}", report.counts);
        separable.push(report.separable);
        if reference.is_some() {
            continue;
        }
        // The point estimate's seed is fixed, so the ratios are the same in every run.
        let ratio: Vec<Vec<f64>> = (0..3)
            .map(|t| {
                (0..n)
                    .map(|u| x.target_diagonal[t][u] * x.maker_inverse[u])
                    .collect()
            })
            .collect();
        let sum: Vec<f64> = (0..n)
            .map(|u| ratio[0][u] + ratio[1][u] + 2.0 * ratio[2][u])
            .collect();
        let kernels: Vec<Vec<Vec<f64>>> = (0..4)
            .map(|t| d.kernel(t, if t == 3 { &sum } else { &ratio[t] }))
            .collect();
        // The run's loads C y validate the unit order, the scaling, the centering and the ratios.
        for t in 0..3 {
            let load: Vec<f64> = kernels[t]
                .iter()
                .map(|row| row.iter().zip(&d.y).map(|(c, y)| c * y).sum())
                .collect();
            let scale = load.iter().fold(0.0_f64, |a, x| a.max(x.abs()));
            let error = load
                .iter()
                .zip(&x.influence[t])
                .fold(0.0_f64, |a, (l, r)| a.max((l - r).abs()));
            eprintln!(
                "target {t}: influence error {:.2e} of {scale:.3e}",
                error / scale
            );
            assert!(error <= 1e-8 * scale, "target {t}: {error:e} of {scale:e}");
        }
        let panel = SplitPanel::plan(
            PanelUnits {
                worker: &d.worker,
                firm: &d.firm,
                mass: &d.mass,
                outcome: &d.y[..d.movers],
                movers: d.movers,
                workers: d.workers,
                firms: d.firms,
            },
            PanelOptions {
                seed,
                threads: THREADS,
                choices: ChoiceOptions {
                    count: sets,
                    ..ChoiceOptions::default()
                },
                ..PanelOptions::default()
            },
        )
        .unwrap();
        assert_eq!((report.choices, panel.choices()), (sets as u32, sets));
        let products = panel.products_of_choices(&d.y);
        let of = |t: usize, a: &[f64]| {
            let c = &kernels[t];
            (0..n)
                .map(|u| (0..n).map(|v| c[u][v] * c[u][v] * a[u] * a[v]).sum::<f64>())
                .sum::<f64>()
        };
        reference = Some(core::array::from_fn(|t| {
            let sums = products.iter().map(|x| of(t, &x[usize::from(t == 1)]));
            sums.sum::<f64>() / sets as f64
        }));
        // The sum differs between the choices by more than the test resolves, where it can.
        if sets > 1 {
            let (first, mean) = (of(1, &products[0][1]), reference.unwrap()[1]);
            assert!((first / mean - 1.0).abs() > 0.02, "{first} {mean}");
        }
    }
    // The runs differ only in the seed of the pseudo-noise, so their spread is the Monte Carlo
    // error of the draws; the pairs of the units solved for are exact in every run. The panel
    // takes 11 units out of the draws, 8 for their extreme outcomes and the others for the
    // projected entries. The pairs that touch them carry 109, 102, 100.4 and 94 per cent of the
    // dense sum of the worker variance, firm variance, covariance and sum, the drawn pairs -9,
    // -2.4, +0.4 and +6 per cent.
    // The drawn part is 20 to 50 times the error of one run except for the covariance (8 times).
    // Exact rows of C J instead of J C J move the four sums by -0.5, +0.8, +0.4 and +0.1 per cent,
    // 8, 19, 22 and 3 errors of the mean.
    let reference = reference.unwrap();
    let runs = SEEDS as f64;
    let mut failed = Vec::new();
    for t in 0..4 {
        let mean = separable.iter().map(|x| x[t]).sum::<f64>() / runs;
        let sd =
            (separable.iter().map(|x| (x[t] - mean).powi(2)).sum::<f64>() / (runs - 1.0)).sqrt();
        let dense = reference[t];
        let worst = separable
            .iter()
            .fold(0.0_f64, |a, x| a.max((x[t] - dense).abs()));
        eprintln!(
            "target {t}: dense {dense:.6e} mean {mean:.6e} ({:+.4} of dense), error of one run \
             {sd:.3e} ({:.4} of dense); mean off by {:.2} errors of the mean, worst run by {:.2}",
            (mean - dense) / dense.abs(),
            sd / dense.abs(),
            (mean - dense) / (sd / runs.sqrt()),
            worst / sd
        );
        // Power: the draws resolve the sum to well under 2 per cent with every row solved.
        if cut.is_none() && sd >= 0.02 * dense.abs() {
            failed.push(format!("target {t}: the draws are too noisy"));
        }
        if (mean - dense).abs() > 4.5 * sd / runs.sqrt() || worst > 4.5 * sd {
            failed.push(format!(
                "target {t}: separable {mean:e} (worst run off by {worst:e}) dense {dense:e} \
                 error of one run {sd:e}"
            ));
        }
    }
    eprintln!("{:.1}s", started.elapsed().as_secs_f64());
    assert!(failed.is_empty(), "{failed:#?}");
}

/// One two-match worker for every pair of fifteen firms, or seven for every pair of neighbours
/// on a ring of them: the same numbers of workers, firms, matches and records on two networks.
fn network(ring: bool) -> Panel {
    const FIRMS: usize = 15;
    let mut rng = Rng(20_261_218);
    let mut outcomes =
        |records: usize| -> Vec<f64> { (0..records).map(|_| rng.normal()).collect() };
    let pairs: Vec<(usize, usize)> = if ring {
        (0..FIRMS * 7)
            .map(|w| (w / 7, (w / 7 + 1) % FIRMS))
            .collect()
    } else {
        (0..FIRMS)
            .flat_map(|a| (a + 1..FIRMS).map(move |b| (a, b)))
            .collect()
    };
    let mut out = Panel {
        movers: Vec::new(),
        stayers: Vec::new(),
    };
    for (worker, &(a, b)) in pairs.iter().enumerate() {
        for firm in [a, b] {
            out.movers.push(Match {
                worker,
                firm,
                outcomes: outcomes(2),
            });
        }
    }
    for worker in 0..2 * FIRMS {
        out.stayers.push(Match {
            worker,
            firm: worker % FIRMS,
            outcomes: outcomes(3),
        });
    }
    out
}

#[test]
fn the_memory_forecast_holds_the_plan_of_the_pass() {
    use vckss_core::error::ErrorCode;
    use vckss_core::memory::{MemoryBudget, MemoryCheck};
    let run_sets = |hybrid: &PreparedExactStayerHybrid, budget: MemoryBudget, sets: usize| {
        let execution = GenericJlaExecutionOptions {
            estimator: GenericJlaOptions {
                centering: Centering::Mean,
                deletion: DeletionMode::Match,
                nuisance: NuisanceMode::Joint,
                probes: 64,
                seed: 8_675_309,
                memory_budget: budget,
                ..GenericJlaOptions::default()
            },
            leverage_batch: BatchRequest::Auto,
            target_batch: BatchRequest::Auto,
            ..GenericJlaExecutionOptions::default()
        };
        let mut cmg = FullCmgPlanOptions::production(THREADS, 1.0e-12, None);
        cmg.memory_budget = budget;
        let options = ComponentInferenceOptions {
            probes: 4 * 8,
            ..ComponentInferenceOptions::default()
        };
        let never = &mut NeverInterrupt;
        let mut component =
            prepare_split_sample_with_interrupt(&hybrid.problem, options, never).unwrap();
        component.combinations.prediction_sets.count = sets;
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
    };
    let run =
        |hybrid: &PreparedExactStayerHybrid, budget: MemoryBudget| run_sets(hybrid, budget, 1);
    let hard = |bytes: u64| MemoryBudget::Explicit {
        bytes,
        check: MemoryCheck::Error,
    };
    let [ring, complete] = [true, false].map(|ring| prepare(&network(ring)));
    let found = [&ring, &complete].map(|hybrid| {
        let result = run(hybrid, MemoryBudget::Unspecified).unwrap();
        let memory = result.receipt.execution.memory.clone();
        let batch = result.receipt.execution.batch;
        let inference = result.component_inference.unwrap();
        let report = inference.split_panel.unwrap();
        eprintln!(
            "listed {} frame {:?} peak {} component {} widths {} {}",
            report.listed_pairs,
            report.frame,
            memory.peak_bytes,
            memory.component_inference_peak_bytes,
            batch.leverage_active_width,
            batch.target_active_width
        );
        assert_eq!(batch.plan.selected_command_peak_bytes, memory.peak_bytes);
        assert_eq!(
            inference.peak_forecast_bytes,
            memory.component_inference_peak_bytes
        );
        (
            report.listed_pairs,
            memory.peak_bytes,
            memory.component_inference_peak_bytes,
            (batch.leverage_active_width, batch.target_active_width),
            inference.covariance.map(f64::to_bits),
        )
    });
    // The two panels differ in nothing that is known before the plan of the pass: the forecasts
    // of the point estimate agree, and those of the pass differ with the listed pairs alone.
    let [(pairs_a, peak_a, pass_a, ..), (pairs_b, peak_b, pass_b, ..)] = found;
    assert_eq!(peak_a - pass_a, peak_b - pass_b);
    assert_ne!(pairs_a, pairs_b);
    assert_eq!(pairs_a > pairs_b, pass_a > pass_b);
    // The entries of every listed pair, 32 bytes, are in the forecast.
    assert!(pass_a > 32 * pairs_a && pass_b > 32 * pairs_b);
    // Every further choice of the prediction sets adds its own, and a budget for one is not enough
    // for four.
    let four = run_sets(&complete, MemoryBudget::Unspecified, 4).unwrap();
    let pass = four.receipt.execution.memory.component_inference_peak_bytes;
    let pairs = four
        .component_inference
        .unwrap()
        .split_panel
        .unwrap()
        .listed_pairs;
    assert!(pairs > 3 * pairs_b && pass >= pass_b + 32 * (pairs - pairs_b));
    let refused = run_sets(&complete, hard(peak_b), 4).unwrap_err();
    assert_eq!(refused.code, ErrorCode::ResourceLimit);
    let (small, large, hybrid) = if peak_a < peak_b {
        (found[0], found[1], &complete)
    } else {
        (found[1], found[0], &ring)
    };
    // A budget of the forecast admits the run as it is; one byte less does not, and neither
    // does the budget that is enough for the panel with fewer pairs.
    let admitted = run(hybrid, hard(large.1)).unwrap();
    let batch = admitted.receipt.execution.batch;
    assert_eq!(admitted.receipt.execution.memory.peak_bytes, large.1);
    assert_eq!(
        (batch.leverage_active_width, batch.target_active_width),
        large.3
    );
    let inference = admitted.component_inference.unwrap();
    assert_eq!(inference.covariance.map(f64::to_bits), large.4);
    for bytes in [large.1 - 1, small.1] {
        let error = run(hybrid, hard(bytes)).unwrap_err();
        assert_eq!(error.code, ErrorCode::ResourceLimit, "{error}");
    }
}

/// The q = 1 reference takes the leave-out estimate of the variance of the leading score where it
/// is usable, above the pass's own estimate as well as below it, and the pass still reports its
/// own estimate. On the panel of seed 20,261,218 the leave-out estimate is the larger for the
/// worker variance, the firm variance and the covariance, and on the panel of seed 20,261,217
/// for no target; on both panels it is positive and is the variance used for every target.
#[test]
fn the_leave_out_variance_is_the_variance_of_the_leading_score() {
    for (seed, larger) in [
        (20_261_218, [true, true, true, false]),
        (20_261_217, [false; 4]),
    ] {
        let x = engine_q1(&prepare(&panel(seed)), 1_000);
        let leading = x.split_leading.unwrap();
        for t in 0..4 {
            let q = &leading.q1[t];
            let (fitted, leave_out) = (
                leading.leading_variance_fitted[t],
                q.leading_variance_correction,
            );
            assert_eq!(
                leave_out > fitted,
                larger[t],
                "{seed} {t}: {fitted:e} {leave_out:e}"
            );
            assert!(leave_out > 0.0 && fitted > 0.0, "{seed} {t}");
            assert_eq!(
                q.leading_variance.to_bits(),
                leave_out.to_bits(),
                "{seed} {t}: {fitted:e} {leave_out:e}"
            );
            assert_eq!(
                q.status,
                vckss_core::component_inference::ComponentQ1Status::Computed
            );
            assert!(q.standardized_determinant > 0.0 && q.confidence_lower < q.confidence_upper);
        }
    }
}

/// Stayers as blocks through the engine, on the panel whose stayers have two to five records.
/// The stayers' squares are those of a dense computation that replaces the outcomes of one stayer
/// after the other by their centres and forms the estimate again. The pair sum is that of the
/// movers alone. The variances for the lead shares, which the pass forms beside it with the pairs
/// that hold a stayer's record, are the reported ones of the run with independent records, up to
/// the noise of the draws, and so are the variances of the leading scores.
#[test]
fn stayers_as_blocks_through_the_engine() {
    let hybrid = prepare(&panel(20_261_217));
    let d = dense(&hybrid);
    let n = d.y.len();
    let runs: Vec<[_; 2]> = (0..4)
        .map(|k| [false, true].map(|blocks| engine_with(&hybrid, 1_000 + k, 1_024, blocks)))
        .collect();
    let x = &runs[0][1];
    let ratio: Vec<Vec<f64>> = (0..3)
        .map(|t| {
            (0..n)
                .map(|u| x.target_diagonal[t][u] * x.maker_inverse[u])
                .collect()
        })
        .collect();
    let sum: Vec<f64> = (0..n)
        .map(|u| ratio[0][u] + ratio[1][u] + 2.0 * ratio[2][u])
        .collect();
    let mut stayers: Vec<Vec<usize>> = Vec::new();
    for u in d.movers..n {
        match stayers.iter_mut().find(|g| d.worker[g[0]] == d.worker[u]) {
            Some(group) => group.push(u),
            None => stayers.push(vec![u]),
        }
    }
    let records: f64 = d.mass.iter().sum();
    for t in 0..4 {
        let c = d.kernel(t, if t == 3 { &sum } else { &ratio[t] });
        let form = |y: &[f64]| -> f64 {
            (0..n)
                .map(|u| y[u] * (0..n).map(|v| c[u][v] * y[v]).sum::<f64>())
                .sum()
        };
        let total = form(&d.y);
        let mut squares = 0.0;
        for group in &stayers {
            let others: f64 = (0..n)
                .filter(|&u| d.worker[u] != d.worker[group[0]])
                .map(|u| d.mass[u] * d.effect[d.worker[u] as usize])
                .sum::<f64>()
                / (records - group.len() as f64);
            let mut y = d.y.clone();
            for &u in group {
                y[u] = others + d.effect[d.workers + d.firm[u] as usize];
            }
            squares += (total - form(&y)).powi(2);
        }
        let report = x.split_panel.as_ref().unwrap();
        let found = report.terms[t].stayers;
        eprintln!("target {t}: stayers' squares {found:e} dense {squares:e}");
        assert!(
            (found - squares).abs() <= 1e-9 * squares,
            "target {t}: {found:e} against {squares:e}"
        );
        // The movers' pairs alone.
        let panel = SplitPanel::plan(
            PanelUnits {
                worker: &d.worker,
                firm: &d.firm,
                mass: &d.mass,
                outcome: &d.y[..d.movers],
                movers: d.movers,
                workers: d.workers,
                firms: d.firms,
            },
            PanelOptions::default(),
        )
        .unwrap();
        let a = &panel.leave_out_products(&d.y)[usize::from(t == 1)];
        let pairs: f64 = (0..d.movers)
            .map(|u| {
                (0..d.movers)
                    .map(|v| c[u][v] * c[u][v] * a[u] * a[v])
                    .sum::<f64>()
            })
            .sum();
        let of = |value: &dyn Fn(&[ComponentInferenceResult; 2]) -> f64| -> (f64, f64) {
            let x: Vec<f64> = runs.iter().map(value).collect();
            let mean = x.iter().sum::<f64>() / x.len() as f64;
            let square: f64 = x.iter().map(|x| (x - mean).powi(2)).sum();
            let runs = x.len() as f64;
            (mean, (square / (runs - 1.0) / runs).sqrt())
        };
        let (mean, error) = of(&|x| x[1].split_panel.as_ref().unwrap().separable[t]);
        eprintln!("target {t}: movers' pairs {mean:e} ({error:e}) dense {pairs:e}");
        assert!((mean - pairs).abs() <= 6.0 * error + 1e-9 * pairs.abs());
        let share =
            |x: &ComponentInferenceResult| x.split_panel.as_ref().unwrap().share_variance[t];
        let variance = runs[0][0].covariance[5 * t];
        assert_eq!(share(&runs[0][0]), variance);
        let (gap, error) = of(&|x| share(&x[1]) - share(&x[0]));
        eprintln!(
            "target {t}: share variance gap {:e} ({:e}) of {variance:e}; reported {:e}",
            gap / variance,
            error / variance,
            x.covariance[5 * t]
        );
        assert!(gap.abs() <= 6.0 * error + 1e-9 * variance, "target {t}");
        assert!(gap.abs() <= 0.02 * variance, "target {t}: {gap:e}");
        let [independent, block] = &runs[0];
        let of = |x: &ComponentInferenceResult| x.split_panel.as_ref().unwrap().share_score[t];
        assert_eq!(of(independent).to_bits(), of(block).to_bits(), "target {t}");
        assert_eq!(
            of(independent),
            independent.split_leading.as_ref().unwrap().q1[t].leading_variance
        );
        // The interval's own variance of the score holds the stayers' squares.
        let q = &block.split_leading.as_ref().unwrap().q1[t];
        assert!(q.leading_variance >= 0.0 && q.leading_variance.is_finite());
    }
}

/// With controls fitted from all records, the sum of the stayers' squares against the literal
/// changes of the reported point estimate: the engine runs once more for every stayer with its
/// outcomes at the fit of all other records, controls included. The seeds and the design are
/// the same, so the runs differ in the outcomes alone. With a third control that varies within
/// one stayer only, that stayer's centre is the mean of all other records.
///
/// The same runs give the literal changes of the leading score and of the remainder of the q = 1
/// interval, whose outer products the pass adds to the matrix of the two. Its first entry is the
/// movers' part of the leave-out variance of the score plus the stayers' squares. For the fixed-offset
/// estimate the movers' part is formed here from the weights of the score, one engine run per mover
/// unit, and a dense fit; that of the joint estimate has a test beside the loads in the engine.
#[test]
fn a_stayers_square_with_controls_is_the_change_of_the_reported_estimate() {
    let p = panel(20_261_217);
    // The correction of the joint estimate has one ratio per unit where the controls do not vary
    // within a mover's match (`varying` false) and is a matrix by unit where they do. Without
    // centring the correction holds the level of the outcomes.
    let (joint, offset) = (NuisanceMode::Joint, NuisanceMode::FixedOffset);
    let tolerance = 1e-8;
    for (own, varying, nuisance, centering) in [
        (false, false, joint, Centering::Mean),
        (false, false, offset, Centering::Mean),
        (true, false, joint, Centering::Mean),
        (false, true, offset, Centering::Mean),
        (false, true, joint, Centering::Mean),
        (false, true, joint, Centering::None),
        (true, true, joint, Centering::Mean),
    ] {
        // The records of the movers, then of the stayers, with their controls.
        let mut rng = Rng(20_261_221);
        let mut rows: Vec<(usize, usize, f64)> = Vec::new();
        let movers = p.movers.last().unwrap().worker + 1;
        for (first, list) in [(0, &p.movers), (movers, &p.stayers)] {
            for m in list {
                for &y in &m.outcomes {
                    rows.push((first + m.worker, m.firm, y));
                }
            }
        }
        let count = 2 + usize::from(own);
        let marked = movers + 4;
        let controls: Vec<Vec<f64>> = (0..count)
            .map(|k| {
                let mut column: Vec<f64> = Vec::new();
                for (r, x) in rows.iter().enumerate() {
                    let value = match k {
                        0 => rng.normal(),
                        1 => 0.4 * (x.1 % 3) as f64 + 0.3 * rng.normal(),
                        _ => f64::from(u8::from(x.0 == marked)) * (r % 5) as f64,
                    };
                    let same = r > 0 && (rows[r - 1].0, rows[r - 1].1) == (x.0, x.1);
                    column.push(if same && x.0 < movers && !varying {
                        column[r - 1]
                    } else {
                        value
                    });
                }
                column
            })
            .collect();
        for (row, x) in rows.iter_mut().enumerate() {
            x.2 += 0.3 * controls[0][row] - 0.2 * controls[1][row] + 2.0;
        }
        let run = |y: &[f64], inference: bool| {
            let mover_rows: usize = p.movers.iter().map(|m| m.outcomes.len()).sum();
            let ids = |range: std::ops::Range<usize>, of: &dyn Fn(usize) -> usize| -> Vec<u64> {
                range.map(|r| of(r) as u64 + 1).collect()
            };
            let split = |x: &[Vec<f64>], range: std::ops::Range<usize>| -> Vec<Vec<f64>> {
                x.iter().map(|x| x[range.clone()].to_vec()).collect()
            };
            let mut deletion = Vec::new();
            for (k, m) in p.movers.iter().enumerate() {
                deletion.extend(vec![k as u64 + 1; m.outcomes.len()]);
            }
            let mover = InputColumns {
                worker: ids(0..mover_rows, &|r| rows[r].0),
                firm: ids(0..mover_rows, &|r| rows[r].1),
                deletion,
                outcome: y[..mover_rows].to_vec(),
                frequency: vec![1; mover_rows],
                target_weight: vec![1.0; mover_rows],
                controls: split(&controls, 0..mover_rows),
            };
            let stayer_rows = rows.len() - mover_rows;
            let stayer = StayerAugmentationInput {
                worker: ids(mover_rows..rows.len(), &|r| rows[r].0 - movers),
                firm: ids(mover_rows..rows.len(), &|r| rows[r].1),
                outcome: y[mover_rows..].to_vec(),
                frequency: vec![1; stayer_rows],
                target_weight: vec![1.0; stayer_rows],
                controls: split(&controls, mover_rows..rows.len()),
            };
            let problem = CanonicalInput::from_validated(mover.validate().unwrap())
                .unwrap()
                .compress(&vec![true; mover_rows])
                .unwrap();
            let hybrid = prepare_exact_stayer_hybrid(&problem, stayer).unwrap();
            engine_centered(&hybrid, 7, 8, (inference, false), (nuisance, centering))
        };
        let y: Vec<f64> = rows.iter().map(|x| x.2).collect();
        let reported = run(&y, true);
        let of = |x: &GenericJlaResult| {
            let x = &x.corrected;
            [x.worker, x.firm, x.covariance, x.total]
        };
        let full = of(&reported);
        // Least squares on worker effects, firm effects but the last, and the controls.
        let workers = rows.iter().map(|x| x.0).max().unwrap() + 1;
        let firms = rows.iter().map(|x| x.1).max().unwrap() + 1;
        let parameters = workers + firms - 1 + count;
        let regressors = |r: usize| -> Vec<(usize, f64)> {
            let mut x = vec![(rows[r].0, 1.0)];
            if rows[r].1 + 1 < firms {
                x.push((workers + rows[r].1, 1.0));
            }
            x.extend((0..count).map(|k| (workers + firms - 1 + k, controls[k][r])));
            x
        };
        // Score and remainder of the leading direction of every target: the reported estimate less
        // the recentred leading square.
        let leading = |x: &GenericJlaResult| -> [[f64; 2]; 4] {
            let estimate = of(x);
            let x = x.component_inference.as_ref().unwrap();
            let q1 = &x.split_leading.as_ref().unwrap().q1;
            core::array::from_fn(|t| {
                let square = q1[t].leading_recentered_component;
                [q1[t].leading_score, estimate[t] - square]
            })
        };
        let full_leading = leading(&reported);
        let mut products = [[0.0; 3]; 4];
        let mut squares = [0.0; 4];
        let mut stayers: Vec<usize> = p.stayers.iter().map(|m| movers + m.worker).collect();
        stayers.dedup();
        for &worker in &stayers {
            let (group, rest): (Vec<usize>, Vec<usize>) =
                (0..rows.len()).partition(|&r| rows[r].0 == worker);
            let mean = |x: &dyn Fn(usize) -> f64| {
                rest.iter().map(|&r| x(r)).sum::<f64>() / rest.len() as f64
            };
            let mut replaced = y.clone();
            if own && worker == marked {
                let center = mean(&|r| y[r]);
                // The records keep the order of their outcomes, which addresses their projections.
                for &r in &group {
                    replaced[r] = center + 1e-10 * (y[r] - center);
                }
            } else {
                let mut a = vec![vec![0.0; parameters]; parameters];
                let mut b = vec![0.0; parameters];
                // The absent worker's effect is not in the fit.
                a[worker][worker] = 1.0;
                for &r in &rest {
                    let x = regressors(r);
                    for &(i, xi) in &x {
                        b[i] += xi * y[r];
                        for &(j, xj) in &x {
                            a[i][j] += xi * xj;
                        }
                    }
                }
                let beta: Vec<f64> = inverse(a)
                    .iter()
                    .map(|row| row.iter().zip(&b).map(|(a, b)| a * b).sum())
                    .collect();
                let level = mean(&|r| beta[rows[r].0]);
                for &r in &group {
                    let fit: f64 = regressors(r)[1..].iter().map(|&(i, x)| x * beta[i]).sum();
                    replaced[r] = level + fit;
                }
            }
            let result = run(&replaced, false);
            let (changed, changed_leading) = (of(&result), leading(&result));
            for t in 0..4 {
                squares[t] += (full[t] - changed[t]).powi(2);
                let [s, r] = [0, 1].map(|k| full_leading[t][k] - changed_leading[t][k]);
                for (sum, x) in products[t].iter_mut().zip([s * s, s * r, r * r]) {
                    *sum += x;
                }
            }
        }
        let inference = reported.component_inference.as_ref().unwrap();
        let split_leading = inference.split_leading.as_ref().unwrap();
        for (t, literal) in products.iter().enumerate() {
            let found = split_leading.stayer_products[t];
            let label = format!("own {own} varying {varying} {nuisance:?} target {t}");
            eprintln!("{label}: leading {found:?} literal {literal:?}");
            let scale = [literal[0], (literal[0] * literal[2]).sqrt(), literal[2]];
            // The outcome's centre moves with the stayer, and the score with it as far as the
            // direction, found to 1e-7, is not orthogonal to a constant: by its weights' sum times the
            // change of the mean outcome, which the pass leaves out.
            for k in 0..3 {
                assert!(
                    (found[k] - literal[k]).abs() <= 1e-7 * scale[k],
                    "{label} entry {k}: {found:?} against {literal:?}"
                );
            }
        }
        // The movers' part of the fixed-offset leave-out variance of the score: the squared weights of the units
        // times their leave-out products. Without variation of the controls within a mover's
        // match the deviations within the match have no part.
        if !varying && matches!(nuisance, NuisanceMode::FixedOffset) {
            let mut a = vec![vec![0.0; parameters]; parameters];
            let mut b = vec![0.0; parameters];
            for r in 0..rows.len() {
                let x = regressors(r);
                for &(i, xi) in &x {
                    b[i] += xi * y[r];
                    for &(j, xj) in &x {
                        a[i][j] += xi * xj;
                    }
                }
            }
            let beta: Vec<f64> = inverse(a)
                .iter()
                .map(|row| row.iter().zip(&b).map(|(a, b)| a * b).sum())
                .collect();
            let index = |r: usize| -> f64 {
                (0..count)
                    .map(|k| controls[k][r] * beta[workers + firms - 1 + k])
                    .sum()
            };
            let mean = (0..rows.len()).map(|r| y[r] - index(r)).sum::<f64>() / rows.len() as f64;
            let mut first = 0;
            let mut leave_out = [0.0; 4];
            for (u, m) in p.movers.iter().enumerate() {
                let unit = first..first + m.outcomes.len();
                first = unit.end;
                let root = (m.outcomes.len() as f64).sqrt();
                let mut moved = y.clone();
                let (mut outcome, mut residual) = (0.0, 0.0);
                for r in unit {
                    moved[r] += 1.0 / root;
                    let fit: f64 = regressors(r).iter().map(|&(i, x)| x * beta[i]).sum();
                    outcome += (y[r] - index(r) - mean) / root;
                    residual += (y[r] - fit) / root;
                }
                let moved = leading(&run(&moved, false));
                for t in 0..4 {
                    let weight = moved[t][0] - full_leading[t][0];
                    leave_out[t] +=
                        weight * weight * outcome * residual * inference.maker_inverse[u];
                }
            }
            for t in 0..4 {
                let found = split_leading.q1[t].leading_variance;
                let want = leave_out[t] + products[t][0];
                eprintln!("target {t}: score variance {found:e}, {want:e}");
                assert!(
                    (found - want).abs() <= 2e-5 * want.abs(),
                    "target {t}: {found:e} against {want:e}"
                );
                assert!(products[t][0] > 1e-3 * want, "target {t}");
            }
        }
        let report = reported.component_inference.unwrap().split_panel.unwrap();
        for (t, literal) in squares.into_iter().enumerate() {
            let found = report.terms[t].stayers;
            let label = format!("own {own} varying {varying} {nuisance:?} target {t}");
            eprintln!("{label}: {found:e} literal {literal:e}");
            assert!(
                (found - literal).abs() <= tolerance * literal,
                "{label}: {found:e} against {literal:e}"
            );
        }
    }
}

/// Three small panels of the review of the stayer bound: three or four movers without noise, a
/// control drawn per record, and one stayer whose outcomes take one of two vectors with equal
/// probability. The variance of the reported joint estimate is then the square of half its change,
/// and the stayer's square has at least this mean when it is the change of that estimate. With one
/// ratio per match in the loads the mean was 0.0001, 0.03 and 0.02 of the firm variance's.
#[test]
fn the_stayers_squares_cover_the_variance_on_the_reviews_small_panels() {
    // Firms by record, the control, the movers' outcomes and the stayer's two vectors. Every mover
    // has four records.
    type Case = (
        &'static str,
        &'static [f64],
        &'static [f64],
        [&'static [f64]; 2],
    );
    let cases: [Case; 3] = [
        (
            "BBAABBAAAABBBBAABBBB",
            &[
                -0.363, -0.004, 2.917, 1.754, -0.344, -0.976, -2.456, 1.46, 0.127, 2.096, -0.926,
                1.064, -0.47, -0.647, 0.145, 0.708, -1.325, -0.979, 0.507, 0.036,
            ],
            &[
                -2.427, -0.633, 14.199, 8.384, -2.351, -5.513, -12.687, 6.894, 0.501, 10.35, -4.99,
                4.963, -2.294, -3.182, 1.005, 3.82,
            ],
            [
                &[-8.799, -6.754, 0.92, -0.419],
                &[-6.195, -4.781, 2.41, -0.96],
            ],
        ),
        (
            "AABBAABBAABBAABBBB",
            &[
                0.102, 0.039, 0.867, 0.933, 0.465, -0.702, 0.625, -1.628, 0.033, -0.406, 0.693,
                0.864, 0.007, 0.367, 0.196, 0.811, 1.605, 0.296,
            ],
            &[
                0.67, 0.351, 4.582, 4.913, 2.359, -3.475, 3.246, -8.019, 0.275, -1.918, 3.665,
                4.516, 0.198, 1.997, 1.232, 4.31,
            ],
            [&[8.479, 2.656], &[8.348, 1.087]],
        ),
        (
            "BBAAAABBAABBAABBBBB",
            &[
                -0.184, -1.35, 1.596, 0.707, 0.558, 0.93, -0.176, -0.971, 1.345, -1.654, 0.683,
                -0.006, -0.248, 0.073, -0.56, -0.376, -0.097, 0.175, 0.758,
            ],
            &[
                -0.579, -6.405, 8.589, 4.143, 2.656, 4.516, -1.282, -5.253, 6.874, -8.124, 3.296,
                -0.148, -1.343, 0.26, -3.166, -2.251,
            ],
            [&[-0.69, 0.687, 2.983], &[-0.645, 0.699, 4.24]],
        ),
    ];
    for (case, (firms, control, movers, stayer)) in cases.into_iter().enumerate() {
        let firm: Vec<u64> = firms.bytes().map(|x| u64::from(x - b'A') + 1).collect();
        let rows = movers.len();
        let mover = InputColumns {
            worker: (0..rows).map(|r| r as u64 / 4 + 1).collect(),
            firm: firm[..rows].to_vec(),
            deletion: (0..rows).map(|r| r as u64 / 2 + 1).collect(),
            outcome: movers.to_vec(),
            frequency: vec![1; rows],
            target_weight: vec![1.0; rows],
            controls: vec![control[..rows].to_vec()],
        };
        let problem = CanonicalInput::from_validated(mover.validate().unwrap())
            .unwrap()
            .compress(&vec![true; rows])
            .unwrap();
        let runs = stayer.map(|outcome| {
            let stayer = StayerAugmentationInput {
                worker: vec![1; outcome.len()],
                firm: firm[rows..].to_vec(),
                outcome: outcome.to_vec(),
                frequency: vec![1; outcome.len()],
                target_weight: vec![1.0; outcome.len()],
                controls: vec![control[rows..].to_vec()],
            };
            let hybrid = prepare_exact_stayer_hybrid(&problem, stayer).unwrap();
            let rules = (NuisanceMode::Joint, Centering::Mean);
            let result = engine_centered(&hybrid, 7, 8, (true, true), rules);
            let inference = result.component_inference.unwrap();
            let terms = inference.split_panel.unwrap().terms;
            let x = result.corrected;
            (
                [x.worker, x.firm, x.covariance, x.total],
                terms.map(|x| x.stayers),
                core::array::from_fn::<f64, 4, _>(|t| inference.covariance[5 * t]),
            )
        });
        for t in 0..4 {
            let truth = ((runs[0].0[t] - runs[1].0[t]) / 2.0).powi(2);
            let squares = (runs[0].1[t] + runs[1].1[t]) / 2.0;
            let reported = (runs[0].2[t] + runs[1].2[t]) / 2.0;
            eprintln!(
                "case {case} target {t}: variance {truth:e}, squares {:.4}, reported {:.4}",
                squares / truth,
                reported / truth
            );
            assert!(truth > 0.0);
            assert!(squares >= (1.0 - 1e-9) * truth, "case {case} target {t}");
            assert!(reported >= squares, "case {case} target {t}");
        }
    }
}

/// The outside review's three movers with records AABB, a control of a worker-specific offset 1, 0,
/// -1 plus (1, -1, 1, -1), outcomes five times the control and a shock (S, -S) on the middle one's
/// records at A. The joint worker variance is -S/9 plus a constant, so its variance is 1/81.
/// Every unit is flagged and takes its bound. One ratio per match gave 0.00164609.
#[test]
fn a_shock_within_a_match_enters_the_loads_of_the_joint_estimate() {
    let mut found = [-1.0, 1.0].map(|shock| {
        let z = |r: usize| 1.0 - (r / 4) as f64 + 1.0 - 2.0 * (r % 2) as f64;
        let y = |r: usize| match r {
            4 => 5.0 * z(r) + shock,
            5 => 5.0 * z(r) - shock,
            _ => 5.0 * z(r),
        };
        let mover = InputColumns {
            worker: (0..12).map(|r| r / 4 + 1).collect(),
            firm: (0..12).map(|r| r / 2 % 2 + 1).collect(),
            deletion: (0..12).map(|r| r / 2 + 1).collect(),
            outcome: (0..12).map(y).collect(),
            frequency: vec![1; 12],
            target_weight: vec![1.0; 12],
            controls: vec![(0..12).map(z).collect()],
        };
        let problem = CanonicalInput::from_validated(mover.validate().unwrap())
            .unwrap()
            .compress(&[true; 12])
            .unwrap();
        let rules = (NuisanceMode::Joint, Centering::Mean);
        let result = engine_problem(&problem, None, 1_000, (8, 200), (false, false), rules);
        let inference = result.component_inference.unwrap();
        (result.corrected.worker, inference.covariance[0])
    });
    // The two estimates over the truth are 1.08 and 1.144 with exact kernel entries; these are the
    // projected estimate and its own variance.
    let truth = ((found[0].0 - found[1].0) / 2.0).powi(2);
    assert!((81.0 * truth - 1.0).abs() < 0.3, "{truth}");
    found.sort_by(|a, b| a.1.total_cmp(&b.1));
    let ratio = found.map(|x| x.1 / truth);
    eprintln!("variance {truth:e}, estimates over it {ratio:?}");
    assert!(ratio[0] >= 1.0 && ratio[1] < 1.3, "{ratio:?}");
}

/// The outside review's joint example of a flagged unit: three workers with one record at each of three
/// firms, one control, a shock of 1 or -1/99 with probabilities 0.01 and 0.99 on one record, and
/// two stayers for the engine's rank check. Every unit is flagged. The mean of the firm
/// variance's estimate with exact entries is 1.389 times the variance with the centring's part of
/// the kernel within a unit in the bound, and was 0.617 without it.
#[test]
fn a_flagged_unit_of_the_joint_fit_keeps_the_bound() {
    let z = [1.0, -1.0, -1.0, 3.0, -2.0, 3.0, 1.0, 1.0, 3.0];
    let [(rare, high), (common, low)] = [1.0, -1.0 / 99.0].map(|shock| {
        let y = |r: usize| {
            let level = [0.0, -0.005, 0.471][r / 3] + [0.0, 0.088, 0.0][r % 3];
            level - 0.235 * z[r] + if r == 4 { shock } else { 0.0 }
        };
        let mover = InputColumns {
            worker: (0..9).map(|r| r / 3 + 1).collect(),
            firm: (0..9).map(|r| r % 3 + 1).collect(),
            deletion: (1..10).collect(),
            outcome: (0..9).map(y).collect(),
            frequency: vec![1; 9],
            target_weight: vec![1.0; 9],
            controls: vec![z.to_vec()],
        };
        let problem = CanonicalInput::from_validated(mover.validate().unwrap())
            .unwrap()
            .compress(&[true; 9])
            .unwrap();
        let stayers = StayerAugmentationInput {
            worker: vec![1, 1, 2, 2],
            firm: vec![2; 4],
            outcome: vec![0.0; 4],
            frequency: vec![1; 4],
            target_weight: vec![1.0; 4],
            controls: vec![vec![-0.001, 0.001, -0.001, 0.001]],
        };
        let hybrid = prepare_exact_stayer_hybrid(&problem, stayers).unwrap();
        let rules = (NuisanceMode::Joint, Centering::Mean);
        let size = (8, 4_000);
        let result = engine_problem(
            &hybrid.problem,
            Some(&hybrid.plan),
            1_000,
            size,
            (false, false),
            rules,
        );
        let inference = result.component_inference.unwrap();
        assert_eq!(inference.split_panel.unwrap().flagged_solves, 3);
        (result.corrected.firm, inference.covariance[5])
    });
    let variance = 0.01 * 0.99 * (rare - common).powi(2);
    let ratio = (0.01 * high + 0.99 * low) / variance;
    eprintln!("mean estimate over the variance {ratio}");
    assert!((1.0..2.0).contains(&ratio), "{ratio}");
}

/// The command's engine with the q = 1 reference and 32 draws.
fn engine_q1(hybrid: &PreparedExactStayerHybrid, seed: u64) -> ComponentInferenceResult {
    engine_with(hybrid, seed, 32, false)
}

/// The same with a number of draws, and with every stayer as one block or with independent records.
fn engine_with(
    hybrid: &PreparedExactStayerHybrid,
    seed: u64,
    draws: u32,
    blocks: bool,
) -> ComponentInferenceResult {
    engine_nuisance(hybrid, seed, draws, blocks, NuisanceMode::Joint)
        .component_inference
        .unwrap()
}

fn engine_nuisance(
    hybrid: &PreparedExactStayerHybrid,
    seed: u64,
    draws: u32,
    blocks: bool,
    nuisance: NuisanceMode,
) -> GenericJlaResult {
    engine_rules(hybrid, seed, draws, (blocks, false), nuisance)
}

/// The same with every match of a two-match worker entering with its own square, or not.
fn engine_rules(
    hybrid: &PreparedExactStayerHybrid,
    seed: u64,
    draws: u32,
    rules: (bool, bool),
    nuisance: NuisanceMode,
) -> GenericJlaResult {
    engine_centered(hybrid, seed, draws, rules, (nuisance, Centering::Mean))
}

fn engine_centered(
    hybrid: &PreparedExactStayerHybrid,
    seed: u64,
    draws: u32,
    rules: (bool, bool),
    estimate: (NuisanceMode, Centering),
) -> GenericJlaResult {
    engine_problem(
        &hybrid.problem,
        Some(&hybrid.plan),
        seed,
        (draws, 200),
        rules,
        estimate,
    )
}

/// The same on a panel with or without stayers, with a number of draws and of projections.
fn engine_problem(
    problem: &CompressedProblem,
    stayers: Option<&ExactStayerHybridPlan>,
    seed: u64,
    size: (u32, u32),
    rules: (bool, bool),
    estimate: (NuisanceMode, Centering),
) -> GenericJlaResult {
    engine_seeds(problem, stayers, (8_675_309, seed), size, rules, estimate)
}

/// The same with a seed of the point estimate's projections and one of the pseudo-noise and the
/// sample of pairs.
fn engine_seeds(
    problem: &CompressedProblem,
    stayers: Option<&ExactStayerHybridPlan>,
    seeds: (u64, u64),
    size: (u32, u32),
    rules: (bool, bool),
    estimate: (NuisanceMode, Centering),
) -> GenericJlaResult {
    engine_limit(problem, stayers, seeds, size, rules, estimate, 0)
}

/// The same with exact geometry on a panel of at most `exact_limit` coefficients.
fn engine_limit(
    problem: &CompressedProblem,
    stayers: Option<&ExactStayerHybridPlan>,
    (projections, seed): (u64, u64),
    (draws, probes): (u32, u32),
    (blocks, squares): (bool, bool),
    estimate: (NuisanceMode, Centering),
    exact_limit: usize,
) -> GenericJlaResult {
    let seeds = (projections, seed);
    let set = |component: &mut PreparedComponentInference| {
        component.stayer_blocks = blocks;
        component.two_match_squares = squares;
        component.exact_limit = exact_limit;
    };
    engine_set(problem, stayers, seeds, (draws, probes), estimate, &set).unwrap()
}

/// The same with the rules and the further combinations of the components that `set` puts into the
/// request.
fn engine_set(
    problem: &CompressedProblem,
    stayers: Option<&ExactStayerHybridPlan>,
    (projections, seed): (u64, u64),
    (draws, probes): (u32, u32),
    (nuisance, centering): (NuisanceMode, Centering),
    set: &dyn Fn(&mut PreparedComponentInference),
) -> vckss_core::error::Result<GenericJlaResult> {
    let execution = GenericJlaExecutionOptions {
        estimator: GenericJlaOptions {
            centering,
            deletion: DeletionMode::Match,
            nuisance,
            probes,
            seed: projections,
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
        seed,
        probes: 4 * draws,
        spectrum_iterations: 100,
        spectrum_tolerance: 1e-7,
        reference_distribution: ComponentReferenceDistribution::Q1,
        ..ComponentInferenceOptions::default()
    };
    let mut component =
        prepare_split_sample_with_interrupt(problem, options, &mut NeverInterrupt).unwrap();
    set(&mut component);
    run_generic_jla_with_resolved_execution_interrupt(
        problem,
        execution,
        None,
        Some(&component),
        stayers,
        THREADS,
        cmg,
        &mut NeverInterrupt,
    )
}

/// Further linear combinations of the components beside the four targets: the numbers of the pass
/// stay as they are and it makes no solve more. The combination (1, 1, 2) is the sum and
/// (1, 0, 0) the worker variance to the last bit, with their numerical errors and replacements; (0, 0, 1)
/// is the covariance and (0, 1, 0) the firm variance likewise, but for the rounding of the numerical
/// error of the first. A multiple of a combination has the square of its factor times the variance.
/// With and without a control that varies within matches, under either nuisance rule, both rules for
/// the stayers and for two matches, and with exact or projected geometry.
#[test]
fn combinations_that_are_targets_have_their_variances() {
    let targets = [
        (3, [1.0, 1.0, 2.0]),
        (0, [1.0, 0.0, 0.0]),
        (2, [0.0, 0.0, 1.0]),
        (1, [0.0, 1.0, 0.0]),
    ];
    let others = [[1.0, -1.0, 0.0], [0.0, 1.0, -2.0], [1.0, 0.0, -4.0]];
    for (control, estimate) in [
        (false, (NuisanceMode::Joint, Centering::Mean)),
        (false, (NuisanceMode::Joint, Centering::None)),
        (true, (NuisanceMode::Joint, Centering::Mean)),
        (true, (NuisanceMode::FixedOffset, Centering::Mean)),
    ] {
        let hybrid = prepare_with(&panel(20_261_217), control);
        for (rules, exact) in [
            ((true, true), 0),
            ((true, false), 0),
            ((false, true), 0),
            ((false, false), 0),
            ((true, true), usize::MAX),
            ((false, true), usize::MAX),
        ] {
            let label = format!("control {control} {estimate:?} rules {rules:?} exact {exact}");
            let run = |weights: Vec<[f64; 3]>| {
                let set = |component: &mut PreparedComponentInference| {
                    (component.stayer_blocks, component.two_match_squares) = rules;
                    component.exact_limit = exact;
                    component.combinations.weights.clone_from(&weights);
                };
                let plan = Some(&hybrid.plan);
                let seeds = (8_675_309, 7);
                engine_set(&hybrid.problem, plan, seeds, (8, 200), estimate, &set).unwrap()
            };
            let plain = run(Vec::new());
            let with = run(targets.map(|x| x.1).to_vec());
            assert_eq!(
                format!("{:?}", plain.corrected),
                format!("{:?}", with.corrected)
            );
            let point = [
                plain.corrected.worker,
                plain.corrected.firm,
                plain.corrected.covariance,
            ];
            let [plain, with] = [plain, with].map(|x| x.component_inference.unwrap());
            assert!(plain.split_combinations.is_empty());
            let same = |a: &ComponentInferenceResult, b: &ComponentInferenceResult| {
                let of = |x: &ComponentInferenceResult| {
                    let mut report = x.split_panel.unwrap();
                    report.seconds = Default::default();
                    format!("{report:?} {:?} {:?}", x.split_leading, x.solve_receipts)
                };
                assert_eq!(of(a), of(b), "{label}");
            };
            same(&plain, &with);
            let report = with.split_panel.unwrap();
            assert_eq!(report.exact, exact > 0, "{label}");
            assert_eq!(with.split_combinations.len(), 4);
            for ((t, weights), found) in targets.into_iter().zip(&with.split_combinations) {
                assert_eq!(found.weights, weights);
                let estimate: f64 = weights.iter().zip(point).map(|(w, x)| w * x).sum();
                assert_eq!(found.estimate, estimate, "{label} target {t}");
                let variance = report.covariance[5 * t];
                assert!(variance > 0.0);
                assert_eq!(found.variance.to_bits(), variance.to_bits(), "{label} {t}");
                assert_eq!(found.replaced, report.replaced[t], "{label} {t}");
                let (a, b) = (found.numerical_error, report.numerical_error[t]);
                assert_eq!(b > 0.0, exact == 0, "{label} {t}");
                if t == 2 {
                    assert!((a - b).abs() <= 1e-12 * b, "{label}: {a:e} {b:e}");
                } else {
                    assert_eq!(a.to_bits(), b.to_bits(), "{label} {t}: {a:e} {b:e}");
                }
            }
            let of = |scale: f64| run(others.map(|x| x.map(|x| scale * x)).to_vec());
            // A power of two: some vectors of the pass are kept in single precision.
            let [one, four] = [of(1.0), of(-4.0)].map(|x| x.component_inference.unwrap());
            same(&plain, &one);
            for (a, b) in one.split_combinations.iter().zip(&four.split_combinations) {
                assert!(a.variance > 0.0, "{label} {a:?}");
                assert_eq!(a.replaced, b.replaced);
                assert_eq!(16.0 * a.variance, b.variance, "{label} {a:?} {b:?}");
                let gap = 16.0 * a.numerical_error - b.numerical_error;
                assert!(gap.abs() <= 1e-9 * b.numerical_error, "{label} {a:?} {b:?}");
            }
        }
    }
}

/// The correlation and the shares have the variances of the combinations whose weights are their
/// gradients at the point estimates, to the last bit, beside four combinations of the user, whose
/// numbers and those of the components stay as they are. The shares sum to one.
#[test]
fn the_correlation_and_the_shares_are_combinations_at_the_estimates() {
    let own = vec![
        [1.0, -1.0, 0.0],
        [0.0, 1.0, -2.0],
        [1.0, 0.0, -4.0],
        [0.0, 3.0, 0.0],
    ];
    for (control, exact) in [(false, 0), (true, 0), (true, usize::MAX)] {
        let hybrid = prepare_with(&panel(20_261_217), control);
        let run = |weights: &[[f64; 3]], others: bool| {
            let set = |component: &mut PreparedComponentInference| {
                (component.stayer_blocks, component.two_match_squares) = (true, true);
                component.exact_limit = exact;
                component.combinations = SplitCombinations {
                    weights: weights.to_vec(),
                    correlation: others,
                    shares: others,
                    ..SplitCombinations::default()
                };
            };
            let (plan, seeds) = (Some(&hybrid.plan), (8_675_309, 7));
            let estimate = (NuisanceMode::Joint, Centering::Mean);
            let result =
                engine_set(&hybrid.problem, plan, seeds, (8, 200), estimate, &set).unwrap();
            (result.corrected, result.component_inference.unwrap())
        };
        let (point, all) = run(&own, true);
        let found = &all.split_combinations;
        assert_eq!(found.len(), 8);
        let (_, first) = run(&own, false);
        assert_eq!(first.split_combinations[..], found[..4]);
        assert_eq!(all.covariance, first.covariance);
        assert_eq!(all.solve_receipts.len(), first.solve_receipts.len());
        let gradients: Vec<[f64; 3]> = found[4..].iter().map(|x| x.weights).collect();
        let (_, named) = run(&gradients, false);
        for (a, b) in found[4..].iter().zip(&named.split_combinations) {
            assert!(a.formed && a.variance > 0.0);
            assert_eq!(a.variance.to_bits(), b.variance.to_bits());
            assert_eq!(a.numerical_error.to_bits(), b.numerical_error.to_bits());
            assert_eq!(a.replaced, b.replaced);
        }
        let correlation = point.covariance / (point.worker * point.firm).sqrt();
        assert_eq!(found[4].kind, SplitQuantity::Correlation);
        assert!((found[4].estimate - correlation).abs() < 1e-15);
        let shares: f64 = found[5..].iter().map(|x| x.estimate).sum();
        assert!((shares - 1.0).abs() < 1e-14);
    }
}

/// Standard errors beside an exact point estimate: the run takes that estimate as the reported one. The
/// combinations, the correlation and the diagnostics are formed at it, and the numbers of the pass, whose
/// own estimate with exact ratios is the exact one, stay as they are to the last bit. The exact estimate has
/// certified every deletion, so a control that is constant within matches does not stop the run as it
/// stops one that has to certify them itself.
#[test]
fn beside_an_exact_estimate_the_quantities_are_formed_at_it() {
    let hybrid = prepare_with(&panel(20_261_217), true);
    for nuisance in [NuisanceMode::Joint, NuisanceMode::FixedOffset] {
        for constant in [false, true] {
            let mut problem = hybrid.problem.clone();
            if constant {
                let of = |cell: u32| (f64::from(cell) * 0.7).sin();
                problem.controls[0] = problem.row_cell.iter().map(|&cell| of(cell)).collect();
            }
            let exact = run_exact_stayer_hybrid(
                &problem,
                &hybrid.plan,
                ExactEstimatorOptions {
                    centering: Centering::Mean,
                    nuisance,
                    memory_budget: vckss_core::memory::MemoryBudget::Unspecified,
                    ..ExactEstimatorOptions::default()
                },
            )
            .unwrap()
            .estimator
            .corrected;
            let point = [exact.worker, exact.firm, exact.covariance];
            let run = |reported: Option<[f64; 3]>| {
                let set = |component: &mut PreparedComponentInference| {
                    (component.stayer_blocks, component.two_match_squares) = (true, true);
                    component.exact_limit = usize::MAX;
                    component.reported_point = reported;
                    component.combinations = SplitCombinations {
                        weights: vec![[1.0, -1.0, 0.0]],
                        correlation: true,
                        shares: false,
                        sensitivity: 21,
                        ..SplitCombinations::default()
                    };
                };
                let (plan, seeds) = (Some(&hybrid.plan), (8_675_309, 7));
                let estimate = (nuisance, Centering::Mean);
                engine_set(&problem, plan, seeds, (8, 200), estimate, &set)
            };
            let beside = run(Some(point)).unwrap().component_inference.unwrap();
            let [difference, correlation] = &beside.split_combinations[..] else {
                panic!("two quantities");
            };
            assert_eq!(difference.estimate, point[0] - point[1]);
            let expected = point[2] / (point[0] * point[1]).sqrt();
            assert!((correlation.estimate - expected).abs() < 1e-15);
            if nuisance == NuisanceMode::FixedOffset {
                // Under nuisance(joint) the leading squares are taken out of the fixed-offset estimate.
                let leading = beside.split_leading.as_ref().unwrap();
                for (t, x) in [exact.worker, exact.firm, exact.covariance, exact.total]
                    .into_iter()
                    .enumerate()
                {
                    let gap = (leading.q1[t].point_estimate - x).abs();
                    assert!(gap < 1e-9, "{t}: {gap:e}");
                }
            }
            let alone = run(None);
            if constant {
                assert_eq!(alone.unwrap_err().code, ErrorCode::UnverifiedDeletionRank);
                continue;
            }
            let alone = alone.unwrap();
            let own = alone.corrected;
            let alone = alone.component_inference.unwrap();
            let numbers = |x: &ComponentInferenceResult| {
                let mut report = x.split_panel.unwrap();
                report.seconds = Default::default();
                format!("{report:?} {:?} {:?}", x.split_leading, x.solve_receipts)
            };
            assert_eq!(numbers(&beside), numbers(&alone));
            assert_eq!(
                difference.variance.to_bits(),
                alone.split_combinations[0].variance.to_bits()
            );
            let [a, b] = [&beside, &alone].map(|x| x.split_sensitivity.as_ref().unwrap());
            assert_eq!(a.variance, b.variance);
            for (k, shift) in [point[0] - own.worker, exact.total - own.total]
                .into_iter()
                .enumerate()
            {
                assert!(shift != 0.0);
                let gap = a.by_record[k].estimate - b.by_record[k].estimate - shift;
                assert!(gap.abs() < 1e-14, "{gap:e}");
            }
        }
    }
}

/// The sensitivity diagnostics are an addition: with them the pass makes the same solves and reports the
/// same numbers bit for bit, and they do not depend on the treatment of two matches or on the widths of the
/// batches. The point estimates that they start from are the reported ones. Without controls the
/// version by record is the reported estimate plus sum w_g (s_g^2 - m) from the outcomes themselves.
#[test]
fn sensitivity_diagnostics_change_nothing_else() {
    let p = panel(20_261_217);
    for (control, exact, blocks) in [
        (false, 0, true),
        (false, usize::MAX, false),
        (true, 0, true),
        (true, usize::MAX, false),
    ] {
        let hybrid = prepare_with(&p, control);
        let run = |least: usize, squares: bool, draws: u32| {
            let set = |component: &mut PreparedComponentInference| {
                (component.stayer_blocks, component.two_match_squares) = (blocks, squares);
                component.exact_limit = exact;
                component.combinations.sensitivity = least;
            };
            let (plan, seeds) = (Some(&hybrid.plan), (8_675_309, 7));
            let estimate = (NuisanceMode::Joint, Centering::Mean);
            let result =
                engine_set(&hybrid.problem, plan, seeds, (draws, 200), estimate, &set).unwrap();
            (result.corrected, result.component_inference.unwrap())
        };
        let (_, plain) = run(0, true, 8);
        assert_eq!(plain.split_sensitivity, None);
        // Matches of two records alone have as many donors; those of one take the variance of a record.
        const LEAST: usize = 21;
        let (point, mut with) = run(LEAST, true, 8);
        let found = with.split_sensitivity.take().unwrap();
        let bits = |x: &ComponentInferenceResult| {
            let mut x = x.clone();
            x.peak_forecast_bytes = 0;
            let report = x.split_panel.as_mut().unwrap();
            report.seconds = Default::default();
            format!("{x:?}")
        };
        assert_eq!(bits(&plain), bits(&with), "control {control}");
        assert_eq!(run(LEAST, false, 8).1.split_sensitivity.unwrap(), found);
        let label = format!("control {control}: {found:?}");
        let given = SensitivityStatus::Given;
        assert!(found.variance.iter().all(|x| x.status == given), "{label}");
        assert!(found.by_length.iter().all(|x| x.status == given), "{label}");
        assert_eq!(found.stayers as usize, p.stayers.len());
        assert!(found.extrapolated > 0 && found.extrapolated < found.stayers);
        // What replaces the bound of the stayers and of the units with one prediction is smaller.
        let report = with.split_panel.unwrap();
        let (diagnostic, reported) = (found.variance[3].variance, report.covariance[15]);
        assert!(diagnostic < reported, "{label}");
        if control {
            // All of it is net of the control: five times the control more in every outcome changes nothing.
            let mut moved = panel(20_261_217);
            let mut rng = Rng(20_261_219);
            for m in moved.movers.iter_mut().chain(&mut moved.stayers) {
                for y in &mut m.outcomes {
                    *y += 5.0 * rng.normal();
                }
            }
            let hybrid = prepare_with(&moved, true);
            let set = |component: &mut PreparedComponentInference| {
                (component.stayer_blocks, component.two_match_squares) = (blocks, true);
                (component.exact_limit, component.combinations.sensitivity) = (exact, LEAST);
            };
            let (plan, seeds) = (Some(&hybrid.plan), (8_675_309, 7));
            let estimate = (NuisanceMode::Joint, Centering::Mean);
            let other = engine_set(&hybrid.problem, plan, seeds, (8, 200), estimate, &set).unwrap();
            let other = other
                .component_inference
                .unwrap()
                .split_sensitivity
                .unwrap();
            let gap = (other.record_variance / found.record_variance - 1.0).abs();
            assert!(gap < 1e-8, "{gap:e}");
            assert_eq!(other.donors, found.donors);
            for (a, b) in other.lengths.iter().zip(&found.lengths) {
                assert!((a.variance - b.variance).abs() < 1e-8 * found.unit_variance);
            }
            continue;
        }
        let records: f64 = hybrid.problem.physical_total as f64;
        let mut expected = 0.0;
        for m in &p.stayers {
            let n = m.outcomes.len() as f64;
            let mean = m.outcomes.iter().sum::<f64>() / n;
            let square = m.outcomes.iter().map(|y| (y - mean).powi(2)).sum::<f64>();
            let weight = n / records * (1.0 - n / records);
            expected += weight * (square / (n - 1.0) - found.record_variance);
        }
        for (got, point) in found.by_record.iter().zip([point.worker, point.total]) {
            assert!((got.estimate - point - expected).abs() < 1e-12, "{label}");
        }
    }
}

/// The reported numerical error against the spread of the variance estimates over 60 seeds of the
/// projections, the pseudo-noise and the sample of pairs: without controls, and with one that varies
/// within matches under either nuisance rule. The spread has a sampling error of 9 per cent, and one
/// report seven degrees of freedom for the first term, so the mean report is asked to be within a
/// factor of 1.6. The error of the pair sum alone falls short of half the spread for the worker variance.
/// The same for three further combinations of the components. That of the difference of the two variances
/// is not among them: on this small panel with the control its estimate is not positive for a part of
/// the seeds, and the jump to the bound that replaces it is no small change.
#[test]
fn the_numerical_error_is_the_spread_over_the_seeds() {
    const RUNS: u64 = 60;
    let weights = vec![[1.0, 1.0, 0.0], [0.0, 1.0, -2.0], [1.0, 0.0, -4.0]];
    // And for the mean over several choices of the prediction sets, for a number of these that
    // divides the four pairs of draws and for one that does not.
    for (control, nuisance, sets) in [
        (false, NuisanceMode::Joint, 1),
        (true, NuisanceMode::Joint, 1),
        (true, NuisanceMode::FixedOffset, 1),
        (false, NuisanceMode::Joint, 4),
        (true, NuisanceMode::Joint, 2),
        (false, NuisanceMode::Joint, 8),
    ] {
        let hybrid = prepare_with(&panel(20_261_217), control);
        let set = |component: &mut PreparedComponentInference| {
            (component.stayer_blocks, component.two_match_squares) = (true, true);
            component.combinations.weights.clone_from(&weights);
            component.combinations.prediction_sets.count = sets;
        };
        let results: Vec<_> = (0..RUNS)
            .map(|k| {
                engine_set(
                    &hybrid.problem,
                    Some(&hybrid.plan),
                    (1_000_003 * (k + 1), 5_000 + k),
                    (8, 200),
                    (nuisance, Centering::Mean),
                    &set,
                )
                .unwrap()
                .component_inference
                .unwrap()
            })
            .collect();
        let reports: Vec<_> = results.iter().map(|x| x.split_panel.unwrap()).collect();
        for t in 0..4 + weights.len() {
            let mean = |x: &dyn Fn(usize) -> f64| (0..reports.len()).map(x).sum::<f64>() / 60.0;
            let of = |k: usize| match t {
                0..4 => (reports[k].covariance[5 * t], reports[k].numerical_error[t]),
                _ => {
                    let x = &results[k].split_combinations[t - 4];
                    (x.variance, x.numerical_error)
                }
            };
            let variance = |k: usize| of(k).0;
            let center = mean(&variance);
            let spread = (mean(&|k| (variance(k) - center).powi(2)) * 60.0 / 59.0).sqrt();
            let reported = mean(&|k| of(k).1) / spread;
            let pair = mean(&|k| reports[k].pair_error.get(t).copied().unwrap_or(0.0)) / spread;
            eprintln!(
                "control {control} {nuisance:?} sets {sets} target {t}: spread {:.3} of the variance, \
                 reported {reported:.2} of it, pair sum {pair:.2}",
                spread / center
            );
            assert!((0.625..1.6).contains(&reported), "target {t}: {reported}");
            assert!(t != 0 || pair < 0.5, "{pair}");
        }
        // Three solves for each of eight groups.
        assert!(reports.iter().all(|x| x.replicate_solves == 24));
    }
}

/// One stayer with outcomes far from its level: the noise of its own projected ratios then makes most
/// of what the seed moves the worker variance's standard error and the sum's by, and the replicates have it. Over
/// 20 seeds, with the stayers as blocks and with independent records, with a control and without.
/// Before the stayers' records were in the groups the report was a few hundredths of the spread.
#[test]
fn the_numerical_error_holds_the_ratios_of_an_unusual_stayer() {
    const RUNS: usize = 20;
    for (control, blocks) in [(false, true), (true, true), (false, false)] {
        let mut p = panel(20_261_217);
        let outcomes = &mut p.stayers[0].outcomes;
        (outcomes[0], outcomes[1]) = (outcomes[0] + 6.0, outcomes[1] - 6.0);
        let hybrid = prepare_with(&p, control);
        let set = |component: &mut PreparedComponentInference| {
            (component.stayer_blocks, component.two_match_squares) = (blocks, true);
        };
        let reports: Vec<PanelReport> = (0..RUNS as u64)
            .map(|k| {
                engine_set(
                    &hybrid.problem,
                    Some(&hybrid.plan),
                    (1_000_003 * (k + 1), 5_000 + k),
                    (8, 200),
                    (NuisanceMode::Joint, Centering::Mean),
                    &set,
                )
                .unwrap()
                .component_inference
                .unwrap()
                .split_panel
                .unwrap()
            })
            .collect();
        for t in [0, 3] {
            let mean =
                |x: &dyn Fn(&PanelReport) -> f64| reports.iter().map(x).sum::<f64>() / RUNS as f64;
            let center = mean(&|x| x.covariance[5 * t]);
            let square = mean(&|x| (x.covariance[5 * t] - center).powi(2));
            let spread = (square * RUNS as f64 / (RUNS as f64 - 1.0)).sqrt();
            let reported = mean(&|x| x.numerical_error[t]) / spread;
            eprintln!(
                "control {control} blocks {blocks} target {t}: spread {:.3}, reported {reported:.2}",
                spread / center
            );
            assert!((0.8..1.8).contains(&reported), "target {t}: {reported}");
        }
    }
}

/// The outside review's two movers between two firms and one stayer: the four movers' units have exact
/// rows, so nothing of the pair sum is random and its error is zero, while the standard error of
/// the firm variance moves by 9 per cent with the seed of the projections.
#[test]
fn a_panel_without_noise_in_its_pair_sum_reports_that_of_its_ratios() {
    let mover = InputColumns {
        worker: vec![1, 1, 2, 2],
        firm: vec![1, 2, 1, 2],
        deletion: vec![1, 2, 3, 4],
        outcome: vec![11.0, 0.0, 10.0, 0.0],
        frequency: vec![1; 4],
        target_weight: vec![1.0; 4],
        controls: Vec::new(),
    };
    let stayer = StayerAugmentationInput {
        worker: vec![1, 1],
        firm: vec![1, 1],
        outcome: vec![0.0, 0.0],
        frequency: vec![1; 2],
        target_weight: vec![1.0; 2],
        controls: Vec::new(),
    };
    let problem = CanonicalInput::from_validated(mover.validate().unwrap())
        .unwrap()
        .compress(&[true; 4])
        .unwrap();
    let hybrid = prepare_exact_stayer_hybrid(&problem, stayer).unwrap();
    let found: Vec<[f64; 3]> = (1..=200)
        .map(|seed| {
            let report = engine_seeds(
                &hybrid.problem,
                Some(&hybrid.plan),
                (seed, 1_000),
                (8, 200),
                (false, false),
                (NuisanceMode::Joint, Centering::None),
            )
            .component_inference
            .unwrap()
            .split_panel
            .unwrap();
            assert_eq!(report.solves.exact_units, 4);
            [
                report.covariance[5],
                report.numerical_error[1],
                report.pair_error[1],
            ]
        })
        .collect();
    assert!(found.iter().all(|x| x[2] == 0.0 && x[1] > 0.0));
    let mean = |x: &dyn Fn(&[f64; 3]) -> f64| found.iter().map(x).sum::<f64>() / 200.0;
    let center = mean(&|x| x[0]);
    let spread = (mean(&|x| (x[0] - center).powi(2)) * 200.0 / 199.0).sqrt();
    let reported = mean(&|x| x[1]);
    eprintln!("spread {} reported {}", spread / center, reported / center);
    assert!((0.7..1.4).contains(&(reported / spread)));
}

/// The report of a small panel with exact geometry against one formed from the dense P and B: their
/// leave-out ratios, the loads C y, the pair sum over all units and the entries of the listed pairs.
/// With the stayers as blocks the pair sum is that of the movers' units.
#[test]
fn exact_geometry_reproduces_the_dense_calculation() {
    let hybrid = prepare(&panel(20_261_217));
    let d = dense(&hybrid);
    let n = d.y.len();
    let maker: Vec<f64> = (0..n).map(|u| 1.0 / (1.0 - d.p[u][u])).collect();
    let mut ratio: Vec<Vec<f64>> = (0..3)
        .map(|t| (0..n).map(|u| d.b[t][u][u] * maker[u]).collect())
        .collect();
    let sum = |x: &[Vec<f64>]| (0..n).map(|u| x[0][u] + x[1][u] + 2.0 * x[2][u]).collect();
    ratio.push(sum(&ratio));
    let kernels: Vec<Vec<Vec<f64>>> = (0..4).map(|t| d.kernel(t, &ratio[t])).collect();
    let product = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(x, y)| x * y).sum::<f64>();
    let load: Vec<Vec<f64>> = kernels
        .iter()
        .map(|c| c.iter().map(|row| product(row, &d.y)).collect())
        .collect();
    let left_out: Vec<f64> = (0..n)
        .map(|u| (d.y[u] - product(&d.p[u], &d.y)) * maker[u])
        .collect();
    for squares in [false, true] {
        let mut panel = SplitPanel::plan(
            PanelUnits {
                worker: &d.worker,
                firm: &d.firm,
                mass: &d.mass,
                outcome: &d.y[..d.movers],
                movers: d.movers,
                workers: d.workers,
                firms: d.firms,
            },
            PanelOptions {
                two_match_squares: squares,
                ..PanelOptions::default()
            },
        )
        .unwrap();
        panel.set_exact(|u, v| [d.p[u][v], d.b[0][u][v], d.b[1][u][v], d.b[2][u][v]]);
        let a = panel.leave_out_products(&d.y);
        let pairs = |units: usize| -> [f64; 4] {
            core::array::from_fn(|t| {
                let (a, c) = (&a[usize::from(t == 1)], &kernels[t]);
                let term = |u: usize, v: usize| c[u][v].powi(2) * a[u] * a[v];
                (0..units)
                    .map(|u| (0..units).map(|v| term(u, v)).sum::<f64>())
                    .sum()
            })
        };
        let input = PanelOutcome {
            outcome: &d.y,
            load: core::array::from_fn(|t| load[t].as_slice()),
            ratio: core::array::from_fn(|t| ratio[t].as_slice()),
            left_out: &left_out,
            maker_inverse: &maker,
            records: d.mass.iter().sum(),
            controls: None,
            blocks: None,
            leading: None,
        };
        let expected = panel.report(input, pairs(n), [0.0; 4]).unwrap();
        let of = |blocks: bool| {
            engine_limit(
                &hybrid.problem,
                Some(&hybrid.plan),
                (8_675_309, 1_000),
                (8, 40),
                (blocks, squares),
                (NuisanceMode::Joint, Centering::Mean),
                usize::MAX,
            )
            .component_inference
            .unwrap()
            .split_panel
            .unwrap()
        };
        let (found, blocks) = (of(false), of(true));
        assert!(found.exact && expected.exact);
        for t in 0..4 {
            let terms = |x: &TargetVariance| {
                [
                    x.variance,
                    x.first_split,
                    x.first_single,
                    x.first_contrast,
                    x.pair,
                    x.fallback,
                ]
            };
            let scale = expected.terms[t].fallback;
            for (a, b) in terms(&found.terms[t])
                .into_iter()
                .zip(terms(&expected.terms[t]))
            {
                assert!((a - b).abs() <= 1e-9 * scale, "target {t}: {a:e} {b:e}");
            }
            for (a, b) in [
                (found.separable[t], pairs(n)[t]),
                (blocks.separable[t], pairs(d.movers)[t]),
            ] {
                assert!((a - b).abs() <= 1e-9 * b.abs(), "target {t}: {a:e} {b:e}");
            }
            // What the lead shares rest on does not depend on the treatment of the stayers.
            let (a, b) = (blocks.share_variance[t], found.share_variance[t]);
            assert!((a - b).abs() <= 1e-9 * b, "target {t}: {a:e} {b:e}");
        }
    }
}

/// Several choices of the prediction sets on a small panel, through the engine, against the dense
/// kernels and a plan with the same choices: the terms are the means over the choices of terms that each
/// have the products, pairs and pair sum of their choice, and the spread is that of the complete estimates.
/// Then the mean is taken apart: a run with one choice has the terms of the first, the number of threads and the
/// seeds of the estimate change no bit, and another seed of the choices changes them. The means do not
/// depend on the order in which they are formed beyond rounding.
#[test]
fn several_choices_of_the_prediction_sets_are_averaged_through_the_engine() {
    const SETS: usize = 5;
    let hybrid = prepare(&panel(20_261_217));
    let d = dense(&hybrid);
    let n = d.y.len();
    let maker: Vec<f64> = (0..n).map(|u| 1.0 / (1.0 - d.p[u][u])).collect();
    let mut ratio: Vec<Vec<f64>> = (0..3)
        .map(|t| (0..n).map(|u| d.b[t][u][u] * maker[u]).collect())
        .collect();
    let sum = |x: &[Vec<f64>]| (0..n).map(|u| x[0][u] + x[1][u] + 2.0 * x[2][u]).collect();
    ratio.push(sum(&ratio));
    let kernels: Vec<Vec<Vec<f64>>> = (0..4).map(|t| d.kernel(t, &ratio[t])).collect();
    let product = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(x, y)| x * y).sum::<f64>();
    let load: Vec<Vec<f64>> = kernels
        .iter()
        .map(|c| c.iter().map(|row| product(row, &d.y)).collect())
        .collect();
    let left_out: Vec<f64> = (0..n)
        .map(|u| (d.y[u] - product(&d.p[u], &d.y)) * maker[u])
        .collect();
    let mut plan = SplitPanel::plan(
        PanelUnits {
            worker: &d.worker,
            firm: &d.firm,
            mass: &d.mass,
            outcome: &d.y[..d.movers],
            movers: d.movers,
            workers: d.workers,
            firms: d.firms,
        },
        PanelOptions {
            two_match_squares: true,
            choices: ChoiceOptions {
                count: SETS,
                ..ChoiceOptions::default()
            },
            ..PanelOptions::default()
        },
    )
    .unwrap();
    plan.set_exact(|u, v| [d.p[u][v], d.b[0][u][v], d.b[1][u][v], d.b[2][u][v]]);
    let products = plan.products_of_choices(&d.y);
    let by_choice: Vec<[f64; 4]> = products
        .iter()
        .map(|a| {
            core::array::from_fn(|t| {
                let (a, c) = (&a[usize::from(t == 1)], &kernels[t]);
                (0..n)
                    .map(|u| (0..n).map(|v| c[u][v].powi(2) * a[u] * a[v]).sum::<f64>())
                    .sum()
            })
        })
        .collect();
    let mean = core::array::from_fn(|t| by_choice.iter().map(|x| x[t]).sum::<f64>() / SETS as f64);
    let input = PanelOutcome {
        outcome: &d.y,
        load: core::array::from_fn(|t| load[t].as_slice()),
        ratio: core::array::from_fn(|t| ratio[t].as_slice()),
        left_out: &left_out,
        maker_inverse: &maker,
        records: d.mass.iter().sum(),
        controls: None,
        blocks: None,
        leading: None,
    };
    let expected = plan
        .report_of_choices(input, mean, [0.0; 4], &by_choice)
        .unwrap();
    let engine = |sets: (usize, u64), seeds: (u64, u64), threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let set = |component: &mut PreparedComponentInference| {
            (component.stayer_blocks, component.two_match_squares) = (false, true);
            component.exact_limit = usize::MAX;
            component.combinations.weights = vec![[1.0, 1.0, 2.0], [1.0, -1.0, 0.0]];
            let wanted = &mut component.combinations.prediction_sets;
            (wanted.count, wanted.seed) = sets;
        };
        let estimate = (NuisanceMode::Joint, Centering::Mean);
        let run = || {
            let (problem, plan) = (&hybrid.problem, Some(&hybrid.plan));
            engine_set(problem, plan, seeds, (8, 40), estimate, &set).unwrap()
        };
        let mut found = pool.install(run).component_inference.unwrap();
        found.split_panel.as_mut().unwrap().seconds = Default::default();
        (found.split_panel.unwrap(), found.split_combinations)
    };
    let seeds = (8_675_309, 1_000);
    let (found, combined) = engine((SETS, 1), seeds, THREADS);
    assert_eq!((found.choices, found.choice_seed), (SETS as u32, 1));
    assert_eq!(found.listed_pairs, plan.listed_pairs() as u64);
    assert!(found.exact && found.numerical_error == [0.0; 4]);
    let first = engine((1, 9), seeds, THREADS).0;
    assert_eq!((first.choices, first.choice_spread), (1, [0.0; 4]));
    for t in 0..4 {
        let terms = |x: &TargetVariance| [x.variance, x.first(), x.pair, x.fallback, x.records[0]];
        let scale = expected.terms[t].fallback;
        let pairs = terms(&found.terms[t])
            .into_iter()
            .zip(terms(&expected.terms[t]))
            .chain([
                (found.choice_spread[t], expected.choice_spread[t]),
                (found.separable[t], mean[t]),
            ]);
        for (a, b) in pairs {
            assert!((a - b).abs() <= 1e-9 * scale, "target {t}: {a:e} {b:e}");
        }
        assert_ne!(first.terms[t].pair, found.terms[t].pair);
    }
    // The spread of the firm variance over the choices is no rounding, and the mean moves by less.
    let relative = |x: f64| x / found.terms[1].variance;
    let (spread, move_) = (
        relative(found.choice_spread[1]),
        relative(first.terms[1].variance - found.terms[1].variance).abs(),
    );
    assert!(spread > 0.02 && move_ < 3.0 * spread, "{spread} {move_}");
    // The combination (1, 1, 2) is the sum of the averages too.
    assert_eq!(
        combined[0].variance.to_bits(),
        found.covariance[15].to_bits()
    );
    // Threads and seeds of the estimate against the seed of the choices.
    assert_eq!(engine((SETS, 1), seeds, 1), (found, combined.clone()));
    let (other, _) = engine((SETS, 1), (5, 77), THREADS);
    assert_eq!(other.covariance, found.covariance);
    let (other, _) = engine((SETS, 2), seeds, THREADS);
    assert_ne!(other.covariance[5], found.covariance[5]);
}

/// On a small panel no seed moves a number of the report, none of it is a numerical error, the point
/// estimate is the one without exact geometry to the last bit, and the variances are within four
/// standard deviations of those from projections. With and without controls that vary
/// within matches, under either nuisance rule and either rule for the stayers.
#[test]
fn exact_geometry_leaves_nothing_to_the_seeds() {
    for (control, nuisance) in [
        (false, NuisanceMode::Joint),
        (true, NuisanceMode::Joint),
        (true, NuisanceMode::FixedOffset),
    ] {
        let hybrid = prepare_with(&panel(20_261_217), control);
        let coefficients =
            hybrid.problem.workers() + hybrid.problem.firms() - 1 + usize::from(control);
        for blocks in [false, true] {
            let run = |seeds: (u64, u64), probes: u32, exact_limit: usize| {
                let result = engine_limit(
                    &hybrid.problem,
                    Some(&hybrid.plan),
                    seeds,
                    (8, probes),
                    (blocks, true),
                    (nuisance, Centering::Mean),
                    exact_limit,
                );
                let inference = result.component_inference.unwrap();
                let mut report = inference.split_panel.unwrap();
                report.seconds = Default::default();
                (result.corrected, report)
            };
            let label = format!("control {control} {nuisance:?} blocks {blocks}");
            let projected: Vec<_> = (0..12)
                .map(|k| run((1_000_003 * (k + 1), 5_000 + k), 2_000, coefficients - 1))
                .collect();
            assert!(projected.iter().all(|x| !x.1.exact), "{label}");
            let exact = run((1_000_003, 5_000), 2_000, coefficients);
            assert!(exact.1.exact, "{label}");
            assert_eq!(exact.0, projected[0].0, "{label}");
            assert_eq!(exact.1.numerical_error, [0.0; 4], "{label}");
            assert_eq!(exact.1.pair_error, [0.0; 4], "{label}");
            assert_eq!(exact.1.counts[4], 0, "{label}");
            assert_eq!((exact.1.replicate_solves, exact.1.flagged_solves), (0, 0));
            for seeds in [(2_000_006, 5_001), (7, 11)] {
                assert_eq!(run(seeds, 40, coefficients).1, exact.1, "{label}");
            }
            for t in 0..4 {
                let of = |x: &PanelReport| x.covariance[5 * t];
                let mean = projected.iter().map(|x| of(&x.1)).sum::<f64>() / 12.0;
                let square = projected.iter().map(|x| (of(&x.1) - mean).powi(2));
                let spread = (square.sum::<f64>() / 11.0).sqrt();
                eprintln!(
                    "{label} target {t}: exact over projected {:.4}, spread {:.4}",
                    of(&exact.1) / mean,
                    spread / mean
                );
                assert!((of(&exact.1) - mean).abs() < 4.0 * spread, "{label} {t}");
            }
        }
    }
}

/// The rule for the two matches of a two-match worker changes their first term for the worker
/// variance and the sum, and the matrix of the leading score and the remainder. The point
/// estimate, the pair term, the units with exact rows, the firm variance, the covariance and the
/// numbers behind the lead shares stay, with the stayers as blocks or as independent records,
/// with and without controls. The contrast rule gives what it gave before the choice.
#[test]
fn the_rule_for_two_matches_changes_their_own_first_term_alone() {
    for control in [false, true] {
        let hybrid = prepare_with(&panel(20_261_217), control);
        for blocks in [false, true] {
            let label = format!("control {control} blocks {blocks}");
            let [contrast, squares] = [false, true].map(|squares| {
                let x = engine_rules(&hybrid, 7, 8, (blocks, squares), NuisanceMode::Joint);
                let point = x.corrected;
                let x = x.component_inference.unwrap();
                (format!("{point:?}"), x)
            });
            assert_eq!(contrast.0, squares.0, "{label}");
            let of = |x: &ComponentInferenceResult| x.split_panel.unwrap();
            let (old, new) = (of(&contrast.1), of(&squares.1));
            assert_eq!(
                (old.two_match_squares, new.two_match_squares),
                (false, true)
            );
            assert_eq!(old.counts, new.counts, "{label}");
            assert_eq!(old.solves, new.solves, "{label}");
            for t in 0..4 {
                let (a, b) = (&old.terms[t], &new.terms[t]);
                let same = |x: f64, y: f64| {
                    assert_eq!(x.to_bits(), y.to_bits(), "{label} target {t}: {x:e} {y:e}")
                };
                same(old.separable[t], new.separable[t]);
                same(old.pair_error[t], new.pair_error[t]);
                same(a.first_split, b.first_split);
                same(a.first_single, b.first_single);
                same(a.stayers, b.stayers);
                same(a.pair, b.pair);
                same(a.fallback, b.fallback);
                if t == 1 || t == 2 {
                    same(a.variance, b.variance);
                } else {
                    assert!(b.first_contrast > 0.0 && b.first_contrast != a.first_contrast);
                }
                let gap = new.share_variance[t] - old.share_variance[t];
                assert!(
                    gap.abs() <= 1e-12 * a.first(),
                    "{label} target {t}: {gap:e}"
                );
                assert_eq!(old.share_replaced[t], new.share_replaced[t], "{label}");
                if !blocks {
                    same(old.share_variance[t], old.covariance[5 * t]);
                }
                // Each match has its own change of the remainder, which only the firm variance
                // sees through the contrast.
                let q = [&contrast.1, &squares.1]
                    .map(|x| x.split_leading.as_ref().unwrap().q1[t].remainder_variance);
                assert_eq!(q[0] == q[1], t == 1, "{label} target {t}: {q:?}");
                assert!(q[1].is_finite());
            }
        }
    }
}

/// The outside review's example of a choice that sees the contrast's own outcome through the
/// fitted controls: two AB movers and `movers` BC movers with one control and one stochastic
/// outcome, the first AB mover's wage, one with probability 1 - p and zero otherwise; and two
/// stayers at B with zero wages, without which the engine does not certify the deletions. With 20 BC
/// movers they are flagged for the leverage of the control, with 100 no unit is. The averages
/// that choose the square for its contrast run over the BC movers only, but at the coefficient of
/// the full sample they hold the wage, and the contrast's own square, which is zero then, was
/// taken in the rare outcome: the mean of the firm variance's estimate was 0.22 and 0.02 of the
/// variance of the point estimate for p = 0.1 and 0.01. At the coefficients without the worker it
/// is 1.12 and 1.01 with exact entries.
#[test]
fn a_contrasts_square_is_chosen_without_its_outcome_beside_controls() {
    let mut cmg = FullCmgPlanOptions::production(THREADS, 1.0e-12, None);
    cmg.memory_budget = vckss_core::memory::MemoryBudget::Unspecified;
    for (movers, p, want) in [
        (20_usize, 0.1, 1.12294),
        (20, 0.01, 1.00974),
        (100, 0.1, 1.12334),
        (100, 0.01, 1.0101),
    ] {
        let control = |w: usize| match w {
            0 => 0.05,
            1 => -0.05,
            _ => 1.0 - 2.0 * (w % 2) as f64,
        };
        let level = 0.0075 / (movers / 2) as f64;
        let workers = movers + 2;
        let run = |x: f64| -> (f64, f64) {
            let input = InputColumns {
                worker: (0..2 * workers).map(|r| r as u64 / 2 + 1).collect(),
                firm: (0..2 * workers)
                    .map(|r| (r % 2 + usize::from(r >= 4)) as u64 + 1)
                    .collect(),
                deletion: (0..2 * workers).map(|r| r as u64 + 1).collect(),
                outcome: (0..2 * workers)
                    .map(|r| match r {
                        0 => x,
                        2 => 1.0 - p,
                        _ if r % 2 == 1 => 0.0,
                        _ => level,
                    })
                    .collect(),
                controls: vec![(0..2 * workers)
                    .map(|r| control(r / 2) * (0.5 - (r % 2) as f64))
                    .collect()],
                frequency: vec![1; 2 * workers],
                target_weight: vec![1.0; 2 * workers],
            };
            let problem = CanonicalInput::from_validated(input.validate().unwrap())
                .unwrap()
                .compress(&vec![true; 2 * workers])
                .unwrap();
            let stayers = StayerAugmentationInput {
                worker: vec![1, 1, 2, 2],
                firm: vec![2; 4],
                outcome: vec![0.0; 4],
                frequency: vec![1; 4],
                target_weight: vec![1.0; 4],
                controls: vec![vec![0.5, -0.5, 0.5, -0.5]],
            };
            let hybrid = prepare_exact_stayer_hybrid(&problem, stayers).unwrap();
            let execution = GenericJlaExecutionOptions {
                estimator: GenericJlaOptions {
                    centering: Centering::Mean,
                    deletion: DeletionMode::Match,
                    nuisance: NuisanceMode::Joint,
                    probes: 20_000,
                    seed: 8_675_309,
                    memory_budget: vckss_core::memory::MemoryBudget::Unspecified,
                    ..GenericJlaOptions::default()
                },
                leverage_batch: BatchRequest::Auto,
                target_batch: BatchRequest::Auto,
                ..GenericJlaExecutionOptions::default()
            };
            let options = ComponentInferenceOptions {
                seed: 1_000,
                probes: 4 * 200,
                ..ComponentInferenceOptions::default()
            };
            let component =
                prepare_split_sample_with_interrupt(&hybrid.problem, options, &mut NeverInterrupt)
                    .unwrap();
            let result = run_generic_jla_with_resolved_execution_interrupt(
                &hybrid.problem,
                execution,
                None,
                Some(&component),
                Some(&hybrid.plan),
                THREADS,
                cmg,
                &mut NeverInterrupt,
            )
            .unwrap();
            let report = result.component_inference.unwrap().split_panel.unwrap();
            (result.corrected.firm, report.terms[1].variance)
        };
        let (common, rare) = (run(1.0), run(0.0));
        let truth = p * (1.0 - p) * (common.0 - rare.0).powi(2);
        let ratio = ((1.0 - p) * common.1 + p * rare.1) / truth;
        eprintln!("{movers} movers, p {p}: {ratio}");
        assert!((ratio - want).abs() < 0.03, "{movers} {p}: {ratio}");
    }
}

/// Six records with one control: workers 1 and 2 at firms AAB and ABB, the control (4, -2, 0,
/// 2, 2, 0) and the outcome (4, 4, 0, 6, 2, 2) + s (4, -4, 0, 0, 0, 0) with s = -1 or 1. Net of the
/// worker and firm effects the control is (3, -3, 0, 0, 1, -1): its unit sums are those of a
/// control without leverage on the predictions, while the first match holds 90 per cent of its
/// information within the match. The joint firm-variance estimate is 4 - 34 s / 15, of variance
/// 5.1378. The check of the leverage on the unit sums flagged no unit, and the estimates averaged
/// 0.1256; with the leverage on the deviations within a match every unit takes its bound.
#[test]
fn the_controls_leverage_within_a_match_flags_its_unit() {
    let mut cmg = FullCmgPlanOptions::production(THREADS, 1.0e-12, None);
    cmg.memory_budget = vckss_core::memory::MemoryBudget::Unspecified;
    let mut mean = 0.0;
    for s in [-1.0, 1.0] {
        let input = InputColumns {
            worker: vec![1, 1, 1, 2, 2, 2],
            firm: vec![1, 1, 2, 1, 2, 2],
            deletion: vec![1, 1, 2, 3, 4, 4],
            outcome: vec![4.0 + 4.0 * s, 4.0 - 4.0 * s, 0.0, 6.0, 2.0, 2.0],
            controls: vec![vec![4.0, -2.0, 0.0, 2.0, 2.0, 0.0]],
            frequency: vec![1; 6],
            target_weight: vec![1.0; 6],
        };
        let problem = CanonicalInput::from_validated(input.validate().unwrap())
            .unwrap()
            .compress(&[true; 6])
            .unwrap();
        let execution = GenericJlaExecutionOptions {
            estimator: GenericJlaOptions {
                centering: Centering::Mean,
                deletion: DeletionMode::Match,
                nuisance: NuisanceMode::Joint,
                probes: 4_000,
                seed: 8_675_309,
                memory_budget: vckss_core::memory::MemoryBudget::Unspecified,
                ..GenericJlaOptions::default()
            },
            leverage_batch: BatchRequest::Auto,
            target_batch: BatchRequest::Auto,
            ..GenericJlaExecutionOptions::default()
        };
        let options = ComponentInferenceOptions {
            seed: 1_000,
            probes: 4 * 8,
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
            None,
            THREADS,
            cmg,
            &mut NeverInterrupt,
        )
        .unwrap();
        let inference = result.component_inference.unwrap();
        let firm = inference.split_panel.unwrap().terms[1];
        // Every unit takes its bound and nothing is subtracted for it.
        assert_eq!(firm.pair, 0.0);
        assert_eq!(firm.variance.to_bits(), firm.fallback.to_bits());
        mean += firm.variance / 2.0;
    }
    assert!(mean > 5.1378, "{mean}");
}
