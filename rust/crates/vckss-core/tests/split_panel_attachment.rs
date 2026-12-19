// SPDX-License-Identifier: MIT

//! The separable pair sum of the split-sample pass, sum over all ordered pairs of units of
//! C_uv^2 a_u a_v, against a dense computation of the kernels C from the design alone.

use vckss_core::batch_plan::BatchRequest;
use vckss_core::component_inference::{
    prepare_split_sample_with_interrupt, ComponentInferenceOptions, ComponentReferenceDistribution,
};
use vckss_core::full_cmg::FullCmgPlanOptions;
use vckss_core::generic_jla::{
    run_generic_jla_with_resolved_execution_interrupt, GenericJlaExecutionOptions,
    GenericJlaOptions,
};
use vckss_core::interrupt::NeverInterrupt;
use vckss_core::problem::CanonicalInput;
use vckss_core::split_inference::driver::bridges;
use vckss_core::split_panel::{PanelOptions, PanelUnits, SplitPanel};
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
    let mut mover = InputColumns {
        worker: Vec::new(),
        firm: Vec::new(),
        deletion: Vec::new(),
        outcome: Vec::new(),
        frequency: Vec::new(),
        target_weight: Vec::new(),
        controls: Vec::new(),
    };
    for (k, m) in p.movers.iter().enumerate() {
        for &y in &m.outcomes {
            mover.worker.push(m.worker as u64 + 1);
            mover.firm.push(m.firm as u64 + 1);
            mover.deletion.push(k as u64 + 1);
            mover.outcome.push(y);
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
    for m in &p.stayers {
        for &y in &m.outcomes {
            stayer.worker.push(m.worker as u64 + 1);
            stayer.firm.push(m.firm as u64 + 1);
            stayer.outcome.push(y);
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
    Dense {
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
        seed,
        probes: 4 * DRAWS,
        spectrum_iterations: 40,
        reference_distribution: ComponentReferenceDistribution::Q0,
        ..ComponentInferenceOptions::default()
    };
    let never = &mut NeverInterrupt;
    let component = prepare_split_sample_with_interrupt(&hybrid.problem, options, never).unwrap();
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
    .unwrap()
    .component_inference
    .unwrap()
}

#[test]
fn separable_pair_sum_matches_the_dense_kernels() {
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
        let x = run(&hybrid, seed);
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
                ..PanelOptions::default()
            },
        )
        .unwrap();
        let product = panel.leave_out_products(&d.y);
        reference = Some(core::array::from_fn(|t| {
            let a = &product[usize::from(t == 1)];
            let c = &kernels[t];
            (0..n)
                .map(|u| (0..n).map(|v| c[u][v] * c[u][v] * a[u] * a[v]).sum::<f64>())
                .sum()
        }));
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
        // Power: the draws resolve the sum to well under 2 per cent.
        if sd >= 0.02 * dense.abs() {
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
    let run = |hybrid: &PreparedExactStayerHybrid, budget: MemoryBudget| {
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
        let component =
            prepare_split_sample_with_interrupt(&hybrid.problem, options, never).unwrap();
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
