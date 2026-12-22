// SPDX-License-Identifier: MIT

//! Split-sample standard errors under observation deletion.
//!
//! When every mover match of the sample is one record, the records are the units that match
//! deletion forms, and the pass must return on them what the match route returns. The two
//! routes agree to rounding only where they list these units in one order and so draw the same
//! pseudo-noise. The fixtures are built for that: the stayers' worker identifiers lie above the
//! movers', the movers' matches ascend in worker and firm, a stayer's records ascend in outcome,
//! outcomes and the control are continuous, and no stayer has two identical records. Two
//! identical records of a stayer are one semantic class under observation deletion and two
//! deletion units under match deletion: the routes then address their target probes differently
//! and agree only up to the noise of the projections.

use vckss_core::batch_plan::BatchRequest;
use vckss_core::component_inference::{
    prepare_split_sample_for_unit_with_interrupt, prepare_split_sample_with_interrupt,
    ComponentInferenceOptions, ComponentInferenceResult, ComponentInferenceUnit,
    ComponentReferenceDistribution,
};
use vckss_core::error::{BackendError, ErrorCode};
use vckss_core::full_cmg::FullCmgPlanOptions;
use vckss_core::generic_jla::{
    run_generic_jla_with_resolved_execution_interrupt, GenericJlaExecutionOptions,
    GenericJlaOptions, GenericJlaResult,
};
use vckss_core::interrupt::NeverInterrupt;
use vckss_core::problem::{CanonicalInput, CompressedProblem};
use vckss_core::split_panel::{
    PanelOptions, PanelOutcome, PanelReport, PanelUnits, SplitPanel, TargetVariance,
};
use vckss_core::stayer_hybrid::{
    prepare_exact_stayer_hybrid, PreparedExactStayerHybrid, StayerAugmentationInput,
};
use vckss_core::types::{Centering, DeletionMode, InputColumns, NuisanceMode};

const THREADS: usize = 4;
const DRAWS: u32 = 256;
const POINT_PROBES: u32 = 200;
const FIRMS: usize = 12;
const REFUSAL: &str =
    "split-sample standard errors under deletion(observation) need every mover match to have one observation";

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

#[derive(Clone, Copy, Debug)]
struct Record {
    worker: usize,
    firm: usize,
    outcome: f64,
    control: f64,
}

/// One record per unit, in the order in which both routes list their units: the movers' matches
/// ascending in worker and firm, then the stayers' records ascending in worker and outcome.
/// Workers are numbered from zero, the stayers after the movers.
struct Panel {
    records: Vec<Record>,
    mover_records: usize,
    mover_workers: usize,
    stayers: usize,
}

impl Panel {
    fn workers(&self) -> usize {
        self.mover_workers + self.stayers
    }
}

/// A panel in which every mover match is one record. A mover beyond the ring has between
/// `matches.0` and `matches.1` firms and a stayer between `records.0` and `records.1` records;
/// (2, 2) for both is a two-period panel. With `control` the outcome carries the control.
fn panel(seed: u64, matches: (usize, usize), records: (usize, usize), control: bool) -> Panel {
    let mut rng = Rng(seed);
    // Two movers join every pair of neighbours on a ring of the firms. No record of a mover is
    // then a bridge of the mobility network: whichever one is left out, its firm stays joined
    // to the others, so every unit has a leave-out prediction.
    let mut mover_firms: Vec<Vec<usize>> = (0..2 * FIRMS)
        .map(|k| vec![k / 2, (k / 2 + 1) % FIRMS])
        .collect();
    for _ in 0..30 {
        let count = matches.0 + rng.below(matches.1 - matches.0 + 1);
        let mut firms = Vec::new();
        while firms.len() < count {
            let firm = rng.below(FIRMS);
            if !firms.contains(&firm) {
                firms.push(firm);
            }
        }
        mover_firms.push(firms);
    }
    let stayer_firms: Vec<(usize, usize)> = (0..66)
        .map(|_| {
            (
                rng.below(FIRMS),
                records.0 + rng.below(records.1 - records.0 + 1),
            )
        })
        .collect();
    let firm_effect: Vec<f64> = (0..FIRMS).map(|_| 0.25 * rng.normal()).collect();
    let mover_workers = mover_firms.len();
    let worker_effect: Vec<f64> = (0..mover_workers + stayer_firms.len())
        .map(|_| 0.3 * rng.normal())
        .collect();
    let mut record = |worker: usize, firm: usize| {
        let x = rng.normal();
        Record {
            worker,
            firm,
            outcome: worker_effect[worker]
                + firm_effect[firm]
                + 0.1 * rng.normal()
                + if control { 0.2 * x } else { 0.0 },
            control: x,
        }
    };
    let mut out = Vec::new();
    for (worker, firms) in mover_firms.iter_mut().enumerate() {
        firms.sort_unstable();
        for &firm in firms.iter() {
            out.push(record(worker, firm));
        }
    }
    let mover_records = out.len();
    // Extreme outcomes, so that the units the pass solves for exactly carry much of the sum.
    for (k, shift) in [(3, 1.25), (17, -1.5), (40, 1.0), (61, -1.1)] {
        out[k % mover_records].outcome += shift;
    }
    for (k, &(firm, count)) in stayer_firms.iter().enumerate() {
        let mut own: Vec<Record> = (0..count)
            .map(|_| record(mover_workers + k, firm))
            .collect();
        if k % 20 == 2 {
            own[0].outcome += 1.5;
        }
        own.sort_by(|a, b| a.outcome.total_cmp(&b.outcome));
        assert!(
            own.windows(2).all(|pair| pair[0].outcome < pair[1].outcome),
            "a stayer has two records with one outcome"
        );
        out.extend(own);
    }
    Panel {
        records: out,
        mover_records,
        mover_workers,
        stayers: stayer_firms.len(),
    }
}

fn controls(records: &[Record], control: bool) -> Vec<Vec<f64>> {
    if control {
        vec![records.iter().map(|x| x.control).collect()]
    } else {
        Vec::new()
    }
}

/// Match deletion: the movers' records, each a deletion unit of its own, and the stayers'
/// records as the augmentation.
fn match_route(p: &Panel, control: bool) -> PreparedExactStayerHybrid {
    let (movers, stayers) = p.records.split_at(p.mover_records);
    let mover = InputColumns {
        worker: movers.iter().map(|x| x.worker as u64 + 1).collect(),
        firm: movers.iter().map(|x| x.firm as u64 + 1).collect(),
        deletion: (1..=movers.len() as u64).collect(),
        outcome: movers.iter().map(|x| x.outcome).collect(),
        frequency: vec![1; movers.len()],
        target_weight: vec![1.0; movers.len()],
        controls: controls(movers, control),
    };
    let stayer = StayerAugmentationInput {
        firm: stayers.iter().map(|x| x.firm as u64 + 1).collect(),
        worker: stayers
            .iter()
            .map(|x| (x.worker - p.mover_workers) as u64 + 1)
            .collect(),
        outcome: stayers.iter().map(|x| x.outcome).collect(),
        frequency: vec![1; stayers.len()],
        target_weight: vec![1.0; stayers.len()],
        controls: controls(stayers, control),
    };
    let problem = CanonicalInput::from_validated(mover.validate().unwrap())
        .unwrap()
        .compress(&vec![true; movers.len()])
        .unwrap();
    prepare_exact_stayer_hybrid(&problem, stayer).unwrap()
}

/// Observation deletion: all records, the stored row `row` holding the unit `order[row]`.
fn observation_route(p: &Panel, control: bool, order: &[usize]) -> CompressedProblem {
    let rows: Vec<Record> = order.iter().map(|&unit| p.records[unit]).collect();
    let input = InputColumns {
        worker: rows.iter().map(|x| x.worker as u64 + 1).collect(),
        firm: rows.iter().map(|x| x.firm as u64 + 1).collect(),
        deletion: (1..=rows.len() as u64).collect(),
        outcome: rows.iter().map(|x| x.outcome).collect(),
        frequency: vec![1; rows.len()],
        target_weight: vec![1.0; rows.len()],
        controls: controls(&rows, control),
    };
    let problem = CanonicalInput::from_validated(input.validate().unwrap())
        .unwrap()
        .compress(&vec![true; rows.len()])
        .unwrap();
    // The stored rows are the input rows in their order.
    assert!(problem
        .outcome
        .iter()
        .zip(&rows)
        .all(|(a, b)| a.to_bits() == b.outcome.to_bits()));
    problem
}

/// A fixed shuffle of the units into stored rows.
fn shuffled(units: usize, seed: u64) -> Vec<usize> {
    let mut order: Vec<usize> = (0..units).collect();
    let mut rng = Rng(seed);
    for i in (1..units).rev() {
        order.swap(i, rng.below(i + 1));
    }
    order
}

#[derive(Clone, Copy)]
struct Request {
    centering: Centering,
    nuisance: NuisanceMode,
    q1: bool,
    seed: u64,
    probes: u32,
}

impl Request {
    fn new(centering: Centering) -> Self {
        Self {
            centering,
            nuisance: NuisanceMode::Joint,
            q1: false,
            seed: 1_000,
            probes: POINT_PROBES,
        }
    }

    fn execution(self, deletion: DeletionMode) -> GenericJlaExecutionOptions {
        GenericJlaExecutionOptions {
            estimator: GenericJlaOptions {
                centering: self.centering,
                deletion,
                nuisance: self.nuisance,
                probes: self.probes,
                seed: 8_675_309,
                memory_budget: vckss_core::memory::MemoryBudget::Unspecified,
                ..GenericJlaOptions::default()
            },
            leverage_batch: BatchRequest::Auto,
            target_batch: BatchRequest::Auto,
            ..GenericJlaExecutionOptions::default()
        }
    }

    fn options(self) -> ComponentInferenceOptions {
        ComponentInferenceOptions {
            seed: self.seed,
            probes: 4 * DRAWS,
            spectrum_iterations: 40,
            reference_distribution: if self.q1 {
                ComponentReferenceDistribution::Q1
            } else {
                ComponentReferenceDistribution::Q0
            },
            ..ComponentInferenceOptions::default()
        }
    }
}

fn cmg() -> FullCmgPlanOptions {
    let mut cmg = FullCmgPlanOptions::production(THREADS, 1.0e-12, None);
    cmg.memory_budget = vckss_core::memory::MemoryBudget::Unspecified;
    cmg
}

fn run_match(hybrid: &PreparedExactStayerHybrid, request: Request) -> GenericJlaResult {
    let never = &mut NeverInterrupt;
    let component =
        prepare_split_sample_with_interrupt(&hybrid.problem, request.options(), never).unwrap();
    run_generic_jla_with_resolved_execution_interrupt(
        &hybrid.problem,
        request.execution(DeletionMode::Match),
        None,
        Some(&component),
        Some(&hybrid.plan),
        THREADS,
        cmg(),
        never,
    )
    .unwrap()
}

fn run_observation(
    problem: &CompressedProblem,
    request: Request,
) -> Result<GenericJlaResult, BackendError> {
    let never = &mut NeverInterrupt;
    let component = prepare_split_sample_for_unit_with_interrupt(
        problem,
        ComponentInferenceUnit::Observation,
        request.options(),
        never,
    )?;
    run_generic_jla_with_resolved_execution_interrupt(
        problem,
        request.execution(DeletionMode::Observation),
        None,
        Some(&component),
        None,
        THREADS,
        cmg(),
        never,
    )
}

/// The unit vectors of a result in the unit order of the fixture.
struct UnitState {
    leverage: Vec<f64>,
    maker_inverse: Vec<f64>,
    diagonal: [Vec<f64>; 3],
    influence: [Vec<f64>; 3],
}

impl UnitState {
    /// `row_of_unit` is the stored row of every unit when the result lists its vectors by
    /// stored row.
    fn of(x: &ComponentInferenceResult, row_of_unit: Option<&[usize]>) -> Self {
        let pick = |values: &Vec<f64>| -> Vec<f64> {
            match row_of_unit {
                Some(rows) => rows.iter().map(|&row| values[row]).collect(),
                None => values.clone(),
            }
        };
        Self {
            leverage: pick(&x.leverage),
            maker_inverse: pick(&x.maker_inverse),
            diagonal: core::array::from_fn(|t| pick(&x.target_diagonal[t])),
            influence: core::array::from_fn(|t| pick(&x.influence[t])),
        }
    }

    fn vectors(&self) -> Vec<(&'static str, &[f64])> {
        let mut out: Vec<(&'static str, &[f64])> = vec![
            ("leverage", &self.leverage),
            ("maker inverse", &self.maker_inverse),
        ];
        out.extend(self.diagonal.iter().map(|x| ("target diagonal", &x[..])));
        out.extend(self.influence.iter().map(|x| ("load", &x[..])));
        out
    }
}

fn inverse_order(order: &[usize]) -> Vec<usize> {
    let mut row_of_unit = vec![0; order.len()];
    for (row, &unit) in order.iter().enumerate() {
        row_of_unit[unit] = row;
    }
    row_of_unit
}

/// Largest gap of two vectors over the largest entry of the first. Missing values must match.
fn gap(a: &[f64], b: &[f64]) -> f64 {
    assert_eq!(a.len(), b.len());
    assert!(a.iter().zip(b).all(|(x, y)| x.is_nan() == y.is_nan()));
    let scale = a.iter().fold(0.0_f64, |s, x| s.max(x.abs()));
    let worst = a
        .iter()
        .zip(b)
        .fold(0.0_f64, |s, (x, y)| s.max((x - y).abs()));
    if scale > 0.0 {
        worst / scale
    } else {
        worst
    }
}

/// Largest gap of two vectors, each entry over its own size.
fn gap_of_each(a: &[f64], b: &[f64]) -> f64 {
    a.iter()
        .zip(b)
        .fold(0.0_f64, |s, (x, y)| s.max(gap(&[*x], &[*y])))
}

fn assert_states_agree(label: &str, a: &UnitState, b: &UnitState) {
    for ((name, left), (_, right)) in a.vectors().into_iter().zip(b.vectors()) {
        let found = gap(left, right);
        assert!(found <= 1e-10, "{label}: {name} differs by {found:e}");
    }
}

fn terms(x: &TargetVariance) -> [f64; 10] {
    [
        x.variance,
        x.first_split,
        x.first_single,
        x.first_contrast,
        x.pair,
        x.sampling_error,
        x.entry_error,
        x.fallback,
        x.score[0],
        x.score[1],
    ]
}

/// Everything in two reports but their timings, to 1e-10.
fn assert_reports_agree(label: &str, a: &PanelReport, b: &PanelReport) {
    for t in 0..4 {
        let found = gap(&terms(&a.terms[t]), &terms(&b.terms[t]));
        assert!(
            found <= 1e-10,
            "{label}: terms of target {t} differ by {found:e}"
        );
    }
    let variances = |x: &PanelReport| [0, 5, 10, 15].map(|k| x.covariance[k]);
    for (name, found) in [
        ("covariance", gap(&a.covariance, &b.covariance)),
        ("variances", gap_of_each(&variances(a), &variances(b))),
        ("separable sums", gap_of_each(&a.separable, &b.separable)),
        (
            "numerical errors",
            gap_of_each(&a.numerical_error, &b.numerical_error),
        ),
        (
            "concentration",
            gap_of_each(&a.concentration, &b.concentration),
        ),
    ] {
        assert!(found <= 1e-10, "{label}: {name} differ by {found:e}");
    }
    assert_eq!(a.replaced, b.replaced, "{label}");
    assert_eq!(a.frame, b.frame, "{label}");
    assert_eq!(a.listed_pairs, b.listed_pairs, "{label}");
    assert_eq!(a.counts, b.counts, "{label}");
}

/// The results of the match route and of the observation route on one panel, and their unit
/// vectors in the unit order of the fixture.
struct Routes {
    result: [ComponentInferenceResult; 2],
    state: [UnitState; 2],
}

/// Point estimates, unit state, report and solve accounting of the two routes on one panel. The
/// observation route stores its rows in a shuffled order.
fn assert_routes_agree(label: &str, p: &Panel, control: bool, request: Request) -> Routes {
    let units = p.records.len();
    let order = shuffled(units, 4_242);
    let hybrid = match_route(p, control);
    let problem = observation_route(p, control, &order);
    let m = run_match(&hybrid, request);
    let o = run_observation(&problem, request).unwrap();
    let components = |x: &GenericJlaResult| {
        [
            x.corrected.worker,
            x.corrected.firm,
            x.corrected.covariance,
            x.corrected.total,
            x.plugin.worker,
            x.plugin.firm,
            x.plugin.covariance,
            x.plugin.total,
        ]
    };
    let found = gap(&components(&m), &components(&o));
    assert!(
        found <= 1e-10,
        "{label}: point estimates differ by {found:e}"
    );
    let (mc, oc) = (
        m.component_inference.unwrap(),
        o.component_inference.unwrap(),
    );
    let state = [
        UnitState::of(&mc, None),
        UnitState::of(&oc, Some(&inverse_order(&order))),
    ];
    assert_states_agree(label, &state[0], &state[1]);
    let (mr, or) = (
        mc.split_panel.as_ref().unwrap(),
        oc.split_panel.as_ref().unwrap(),
    );
    assert_reports_agree(label, mr, or);
    // The matrix of the four components adds up: sum = worker + firm + 2 covariance.
    assert!(mr.joint, "{label}");
    let scale = mr.covariance.iter().fold(0.0, |a: f64, x| a.max(x.abs()));
    for row in mr.covariance.chunks(4) {
        let gap = row[0] + row[1] + 2.0 * row[2] - row[3];
        assert!(gap.abs() <= 1e-12 * scale, "{label}: {gap:e} of {scale:e}");
    }
    assert_eq!(
        mr.counts[0], p.mover_records as u64,
        "{label}: mover records"
    );
    assert_eq!(mr.counts[3], p.stayers as u64, "{label}: stayers");
    assert!(mr.counts[4] >= 8, "{label}: exact rows {:?}", mr.counts);
    assert_eq!(mc.solve_receipts.len(), oc.solve_receipts.len(), "{label}");
    if !request.q1 {
        // Six solves per draw, three for the loads, the solves for exact rows, and with a control
        // the offset pass and three for the loads of the joint estimate. The plan of the
        // command holds all but those for exact rows and for the numerical error.
        let offset = 2 * POINT_PROBES as usize + 3;
        let own = 6 * DRAWS as usize + 3 + if control { offset } else { 0 };
        let besides = u64::from(mr.flagged_solves + mr.replicate_solves) + mr.counts[4];
        assert_eq!(mr.replicate_solves, 24, "{label}");
        assert_eq!(mc.solve_receipts.len(), own + besides as usize, "{label}");
        let point = 3 * POINT_PROBES as usize + 1 + usize::from(control);
        assert_eq!(m.receipt.execution.planned_rhs, point + own, "{label}");
    }
    assert_eq!(
        (mc.counter_atoms, mc.counter_words),
        (oc.counter_atoms, oc.counter_words),
        "{label}"
    );
    assert_eq!(
        mc.nuisance_uncertainty_conditioned_away, !control,
        "{label}"
    );
    assert_eq!(
        oc.nuisance_uncertainty_conditioned_away, !control,
        "{label}"
    );
    let offset = |x: &ComponentInferenceResult| {
        x.residual_noise
            .as_ref()
            .map(|diagnostic| diagnostic.offset_pass_solves)
    };
    let expected = if control {
        2 * POINT_PROBES as usize
    } else {
        0
    };
    assert_eq!(
        (offset(&mc), offset(&oc)),
        (Some(expected), Some(expected)),
        "{label}"
    );
    // The unit receipt of observation deletion holds records alone.
    assert_eq!(oc.inference_unit, ComponentInferenceUnit::Observation);
    assert_eq!(oc.independent_units, units as u64);
    assert_eq!(oc.mixed_units, None);
    assert_eq!(
        [
            oc.effective_match_count,
            oc.largest_match_mass_share,
            oc.largest_match_leverage,
            oc.smallest_maker_denominator
        ],
        [0.0; 4]
    );
    assert_eq!(mc.inference_unit, ComponentInferenceUnit::Match);
    assert_eq!(
        mc.mixed_units,
        Some((p.mover_records as u64, (units - p.mover_records) as u64))
    );
    Routes {
        result: [mc, oc],
        state,
    }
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

/// The projection P and the matrices B of the worker variance, the firm variance and the
/// covariance on the units of a panel, from its records alone. Every unit is one record.
struct Dense {
    p: Vec<Vec<f64>>,
    b: [Vec<Vec<f64>>; 3],
}

fn dense(p: &Panel) -> Dense {
    let n = p.records.len();
    let (workers, firms) = (p.workers(), FIRMS);
    let records = n as f64;
    // The last firm effect is normalized to zero: P and B do not depend on the generalized
    // inverse because the targets are blind to the one shift that X does not identify.
    let k = workers + firms - 1;
    let column = |u: usize| [p.records[u].worker, workers + p.records[u].firm];
    let mut xx = vec![vec![0.0; k]; k];
    for u in 0..n {
        for &i in &column(u) {
            for &j in &column(u) {
                if i < k && j < k {
                    xx[i][j] += 1.0;
                }
            }
        }
    }
    let g = inverse(xx);
    // H = X G, n by k.
    let h: Vec<Vec<f64>> = (0..n)
        .map(|u| {
            (0..k)
                .map(|j| column(u).iter().filter(|&&i| i < k).map(|&i| g[i][j]).sum())
                .collect()
        })
        .collect();
    let projection: Vec<Vec<f64>> = (0..n)
        .map(|u| {
            (0..n)
                .map(|v| column(v).iter().filter(|&&i| i < k).map(|&i| h[u][i]).sum())
                .collect()
        })
        .collect();
    // Record-weighted moments of the effects, over the full coefficient vector.
    let full = workers + firms;
    let mut count = vec![0.0; full];
    let mut joint = vec![vec![0.0; full]; full];
    for u in 0..n {
        let [i, j] = column(u);
        count[i] += 1.0;
        count[j] += 1.0;
        joint[i][j] += 1.0;
        joint[j][i] += 1.0;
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
    Dense { p: projection, b }
}

impl Dense {
    /// The kernel C of target t (the sum is t = 3) with the leave-out ratios of a run; J C J
    /// with J the projection off the constant when the outcome is centered.
    fn kernel(&self, t: usize, ratio: &[f64], centered: bool) -> Vec<Vec<f64>> {
        let n = ratio.len();
        let b = |u: usize, v: usize| match t {
            3 => self.b[0][u][v] + self.b[1][u][v] + 2.0 * self.b[2][u][v],
            _ => self.b[t][u][v],
        };
        let c: Vec<Vec<f64>> = (0..n)
            .map(|u| {
                (0..n)
                    .map(|v| {
                        b(u, v) + 0.5 * self.p[u][v] * (ratio[u] + ratio[v])
                            - if u == v { ratio[u] } else { 0.0 }
                    })
                    .collect()
            })
            .collect();
        if !centered {
            return c;
        }
        let total = n as f64;
        let row: Vec<f64> = c.iter().map(|row| row.iter().sum()).collect();
        let all: f64 = row.iter().sum();
        (0..n)
            .map(|u| {
                (0..n)
                    .map(|v| c[u][v] - (row[u] + row[v]) / total + all / (total * total))
                    .collect()
            })
            .collect()
    }
}

fn with_sum(x: &[Vec<f64>; 3]) -> [Vec<f64>; 4] {
    let sum = (0..x[0].len())
        .map(|u| x[0][u] + x[1][u] + 2.0 * x[2][u])
        .collect();
    [x[0].clone(), x[1].clone(), x[2].clone(), sum]
}

/// The outcomes of the units as the pass sees them.
fn outcomes(p: &Panel, centered: bool) -> Vec<f64> {
    let n = p.records.len() as f64;
    let mean = if centered {
        p.records.iter().map(|x| x.outcome).sum::<f64>() / n
    } else {
        0.0
    };
    p.records.iter().map(|x| x.outcome - mean).collect()
}

/// The leave-out ratios of the four targets from the unit state of a run.
fn ratios(state: &UnitState) -> [Vec<f64>; 4] {
    let ratio: [Vec<f64>; 3] = core::array::from_fn(|t| {
        state.diagonal[t]
            .iter()
            .zip(&state.maker_inverse)
            .map(|(b, m)| b * m)
            .collect()
    });
    with_sum(&ratio)
}

/// The kernels of the four targets with the ratios of a run.
fn kernels(d: &Dense, state: &UnitState, centered: bool) -> Vec<Vec<Vec<f64>>> {
    let ratio = ratios(state);
    (0..4).map(|t| d.kernel(t, &ratio[t], centered)).collect()
}

/// The report of the split pass with exact kernel entries, from the unit state of a run.
fn exact_report(
    p: &Panel,
    d: &Dense,
    panel: &SplitPanel,
    state: &UnitState,
    centered: bool,
) -> PanelReport {
    let n = p.records.len();
    let y = outcomes(p, centered);
    let ratio = ratios(state);
    let load = with_sum(&state.influence);
    let left_out: Vec<f64> = (0..n)
        .map(|u| {
            let fit: f64 = (0..n).map(|v| d.p[u][v] * y[v]).sum();
            (y[u] - fit) * state.maker_inverse[u]
        })
        .collect();
    let product = panel.leave_out_products(&y);
    let kernel = kernels(d, state, centered);
    let separable: [f64; 4] = core::array::from_fn(|t| {
        let (c, a) = (&kernel[t], &product[usize::from(t == 1)]);
        (0..n)
            .map(|u| (0..n).map(|v| c[u][v] * c[u][v] * a[u] * a[v]).sum::<f64>())
            .sum()
    });
    panel
        .report(
            PanelOutcome {
                outcome: &y,
                load: core::array::from_fn(|t| load[t].as_slice()),
                ratio: core::array::from_fn(|t| ratio[t].as_slice()),
                left_out: &left_out,
                maker_inverse: &state.maker_inverse,
                records: n as f64,
                controls: None,
                blocks: None,
                leading: None,
            },
            separable,
            [0.0; 4],
        )
        .unwrap()
}

/// The plan of the split pass on the units of a panel, with exact kernel entries.
fn exact_panel(p: &Panel, d: &Dense, centered: bool, seed: u64) -> SplitPanel {
    let worker: Vec<u32> = p.records.iter().map(|x| x.worker as u32).collect();
    let firm: Vec<u32> = p.records.iter().map(|x| x.firm as u32).collect();
    let mass = vec![1.0; p.records.len()];
    let y = outcomes(p, centered);
    let mut panel = SplitPanel::plan(
        PanelUnits {
            worker: &worker,
            firm: &firm,
            mass: &mass,
            outcome: &y[..p.mover_records],
            movers: p.mover_records,
            workers: p.workers(),
            firms: FIRMS,
        },
        PanelOptions {
            seed,
            threads: THREADS,
            ..PanelOptions::default()
        },
    )
    .unwrap();
    panel.set_exact(|u, v| [d.p[u][v], d.b[0][u][v], d.b[1][u][v], d.b[2][u][v]]);
    panel
}

const CENTERINGS: [(&str, Centering); 3] = [
    ("mean", Centering::Mean),
    ("none", Centering::None),
    ("corrected", Centering::Corrected),
];

/// With exact kernel entries. The loads of the observation route are C y of dense kernels
/// built with its own ratios, which checks its unit order, scaling and centering against the
/// design alone. One plan of the pass then gives one report from the unit state of either
/// route. Each run's own report, with projected entries, lies near that report. The 10 per cent
/// is a bound for this panel, not a property of the pass: the reported numerical error does
/// not bound the gap closely (over projection seeds it reached 4.7 errors for the covariance,
/// on either route), and on another panel of this design (seed 7) the firm variance with
/// projected entries was 13 per cent below the one with exact entries.
fn assert_exact_entries_agree(
    label: &str,
    p: &Panel,
    d: &Dense,
    request: Request,
    routes: &Routes,
) {
    let centered = request.centering != Centering::None;
    let y = outcomes(p, centered);
    let kernel = kernels(d, &routes.state[1], centered);
    for t in 0..3 {
        let load: Vec<f64> = kernel[t]
            .iter()
            .map(|row| row.iter().zip(&y).map(|(c, y)| c * y).sum())
            .collect();
        let found = gap(&load, &routes.state[1].influence[t]);
        assert!(
            found <= 1e-8,
            "{label}: loads of target {t} off by {found:e}"
        );
    }
    let panel = exact_panel(p, d, centered, request.seed);
    let exact = routes
        .state
        .each_ref()
        .map(|state| exact_report(p, d, &panel, state, centered));
    assert_reports_agree(&format!("{label}, exact entries"), &exact[0], &exact[1]);
    for (route, (run, exact)) in routes.result.iter().zip(&exact).enumerate() {
        let run = run.split_panel.as_ref().unwrap();
        for t in 0..4 {
            let (projected, exact) = (run.covariance[5 * t], exact.covariance[5 * t]);
            assert!(
                (projected - exact).abs() <= 0.1 * exact,
                "{label}, route {route}, target {t}: {projected:e} with projected entries, \
                 {exact:e} with exact entries"
            );
        }
    }
}

/// The report through the observation route is the report through the match route: with
/// projected kernel entries from the pass itself, with and without a control, and with exact
/// kernel entries where the dense kernels are those of the worker and firm effects alone.
#[test]
fn routes_agree_on_a_two_period_panel() {
    for control in [false, true] {
        let p = panel(20_261_218, (2, 2), (2, 2), control);
        assert_eq!((p.mover_records, p.records.len()), (108, 240));
        let d = (!control).then(|| dense(&p));
        for (name, centering) in CENTERINGS {
            let label = format!("{name} centering, control {control}");
            let request = Request::new(centering);
            let routes = assert_routes_agree(&label, &p, control, request);
            if let Some(d) = &d {
                assert_exact_entries_agree(&label, &p, d, request, &routes);
            }
        }
    }
}

/// Eligible beyond two periods: movers with two, three and four matches of one record, stayers
/// with two to five records. With and without a control, under the q = 0 and the q = 1
/// reference, and under q = 1 also without centering.
#[test]
fn routes_agree_on_a_longer_panel() {
    for control in [false, true] {
        let p = panel(20_261_219, (2, 4), (2, 5), control);
        let mut matches = [0_usize; 5];
        let mut stayer_records = [0_usize; 6];
        let mut count = vec![0_usize; p.workers()];
        for record in &p.records {
            count[record.worker] += 1;
        }
        for (worker, &records) in count.iter().enumerate() {
            if worker < p.mover_workers {
                matches[records] += 1;
            } else {
                stayer_records[records] += 1;
            }
        }
        assert!(matches[2..].iter().all(|&x| x >= 5), "{matches:?}");
        assert!(
            stayer_records[2..].iter().all(|&x| x >= 5),
            "{stayer_records:?}"
        );
        for (name, centering, q1) in [
            ("q = 0", Centering::Mean, false),
            ("q = 1", Centering::Mean, true),
            ("q = 1 without centering", Centering::None, true),
        ] {
            let request = Request {
                q1,
                ..Request::new(centering)
            };
            let label = format!("{name}, control {control}");
            let routes = assert_routes_agree(&label, &p, control, request);
            let [mc, oc] = &routes.result;
            assert_eq!(mc.split_leading.is_some(), q1, "{label}");
            let (Some(a), Some(b)) = (mc.split_leading.as_ref(), oc.split_leading.as_ref()) else {
                assert!(oc.split_leading.is_none(), "{label}");
                continue;
            };
            for t in 0..4 {
                assert_eq!(a.q1[t].status, b.q1[t].status, "{label}, target {t}");
                let pieces = |x: &vckss_core::residual_noise::RepeatLeading| {
                    [
                        x.spectrum[t].leading_eigenvalue,
                        x.q1[t].leading_variance,
                        x.q1[t].remainder_variance,
                        x.q1[t].confidence_lower,
                        x.q1[t].confidence_upper,
                        x.leading_variance_fitted[t],
                        x.remainder_pair_term[t],
                    ]
                };
                let found = gap(&pieces(a), &pieces(b));
                assert!(
                    found <= 1e-10,
                    "{label}, target {t}: q = 1 pieces differ by {found:e}"
                );
            }
            assert_eq!(
                (a.direction_solves, a.influence_solves, a.kernel_solves),
                (b.direction_solves, b.influence_solves, b.kernel_solves),
                "{label}"
            );
        }
    }
}

/// The order of the stored rows changes neither the report nor the unit vectors, which the
/// result lists by stored row: with a control on a longer panel, and on a panel of movers
/// alone. (The engine's rank certificate for a control needs cells of several records, so the
/// movers' panel has none.)
#[test]
fn stored_row_order_does_not_matter() {
    let request = Request::new(Centering::Mean);
    for control in [true, false] {
        let mut p = panel(20_261_219, (2, 4), (2, 5), control);
        if !control {
            p.records.truncate(p.mover_records);
            p.stayers = 0;
        }
        let units = p.records.len();
        let orders: [Vec<usize>; 3] = [
            (0..units).collect(),
            shuffled(units, 9),
            shuffled(units, 77),
        ];
        let runs: Vec<ComponentInferenceResult> = orders
            .iter()
            .map(|order| {
                run_observation(&observation_route(&p, control, order), request)
                    .unwrap()
                    .component_inference
                    .unwrap()
            })
            .collect();
        let first = UnitState::of(&runs[0], None);
        for (order, run) in orders.iter().zip(&runs).skip(1) {
            assert_reports_agree(
                "shuffled rows",
                runs[0].split_panel.as_ref().unwrap(),
                run.split_panel.as_ref().unwrap(),
            );
            assert_states_agree(
                "shuffled rows",
                &first,
                &UnitState::of(run, Some(&inverse_order(order))),
            );
        }
        let counts = runs[0].split_panel.as_ref().unwrap().counts;
        assert_eq!(
            (counts[0], counts[3]),
            (p.mover_records as u64, p.stayers as u64)
        );
        assert_eq!(runs[0].mixed_units, None);
    }
}

/// A sample with a mover match of two records is refused with its reason: when the attachment
/// is prepared, and again by the engine before any solve when an attachment prepared on another
/// sample is run on it.
#[test]
fn a_two_record_mover_match_is_refused() {
    let eligible = panel(20_261_218, (2, 2), (2, 2), false);
    let mut p = panel(20_261_218, (2, 2), (2, 2), false);
    // A second record in the first match of the first mover.
    let mut second = p.records[0];
    second.outcome += 0.05;
    p.records.insert(1, second);
    p.mover_records += 1;
    let units = p.records.len();
    let order: Vec<usize> = (0..units).collect();
    let problem = observation_route(&p, false, &order);
    let request = Request::new(Centering::Mean);
    let error = run_observation(&problem, request).unwrap_err();
    assert_eq!(error.code, ErrorCode::UnsupportedFeature);
    assert_eq!(error.message, REFUSAL);
    assert_eq!(error.phase, "component_inference_prepare");

    let never = &mut NeverInterrupt;
    let prepared = prepare_split_sample_for_unit_with_interrupt(
        &observation_route(&eligible, false, &order[..units - 1]),
        ComponentInferenceUnit::Observation,
        request.options(),
        never,
    )
    .unwrap();
    let error = run_generic_jla_with_resolved_execution_interrupt(
        &problem,
        request.execution(DeletionMode::Observation),
        None,
        Some(&prepared),
        None,
        THREADS,
        cmg(),
        never,
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::UnsupportedFeature);
    assert_eq!(error.message, REFUSAL);
}

/// The other conditions of the observation route: unit frequency weights, target weights equal
/// to them, and the joint model.
#[test]
fn the_other_conditions_of_observation_units_hold() {
    let p = panel(20_261_218, (2, 2), (2, 2), false);
    let order: Vec<usize> = (0..p.records.len()).collect();
    let request = Request::new(Centering::Mean);
    let prepare = |problem: &CompressedProblem| {
        prepare_split_sample_for_unit_with_interrupt(
            problem,
            ComponentInferenceUnit::Observation,
            request.options(),
            &mut NeverInterrupt,
        )
    };
    let problem = observation_route(&p, false, &order);
    let stayer_row = p.mover_records;

    let mut weighted = problem.clone();
    weighted.frequency[stayer_row] = 2;
    weighted.target_weight[stayer_row] = 2.0;
    let error = prepare(&weighted).unwrap_err();
    assert_eq!(error.code, ErrorCode::UnsupportedFeature);
    assert!(
        error.message.contains("unit frequency weights"),
        "{error:?}"
    );

    let mut targeted = problem.clone();
    targeted.target_weight[stayer_row] = 0.5;
    let error = prepare(&targeted).unwrap_err();
    assert_eq!(error.code, ErrorCode::UnsupportedFeature);
    assert!(
        error
            .message
            .contains("target weights equal to the frequency weights"),
        "{error:?}"
    );

    let fixed = Request {
        nuisance: NuisanceMode::FixedOffset,
        ..request
    };
    let error = run_observation(&problem, fixed).unwrap_err();
    assert_eq!(error.code, ErrorCode::UnsupportedFeature);
    assert!(error.message.contains("joint model"), "{error:?}");
}

/// Observation units go through the same pass: in pools of 1, 3 and 8 threads, whose batches of
/// probes differ in width, and with solver calls of different widths, the point estimate and the
/// whole report but its timings are the same bits, with and without a control and with the
/// q = 1 pieces.
#[test]
fn the_report_does_not_depend_on_the_threads_or_the_batch_widths() {
    for control in [false, true] {
        let p = panel(20_261_219, (2, 4), (2, 5), control);
        let order: Vec<usize> = (0..p.records.len()).collect();
        let problem = observation_route(&p, control, &order);
        let label = format!("control {control}");
        let request = Request {
            q1: true,
            ..Request::new(Centering::Mean)
        };
        let mut widths = Vec::new();
        let mut found: Vec<String> = Vec::new();
        for (threads, width) in [(1, 8), (3, 3), (8, 2)] {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap();
            let x = pool.install(|| {
                let never = &mut NeverInterrupt;
                let options = ComponentInferenceOptions {
                    batch_width: width,
                    ..request.options()
                };
                let component = prepare_split_sample_for_unit_with_interrupt(
                    &problem,
                    ComponentInferenceUnit::Observation,
                    options,
                    never,
                )
                .unwrap();
                let mut cmg = FullCmgPlanOptions::production(threads, 1.0e-12, None);
                cmg.memory_budget = vckss_core::memory::MemoryBudget::Unspecified;
                run_generic_jla_with_resolved_execution_interrupt(
                    &problem,
                    request.execution(DeletionMode::Observation),
                    None,
                    Some(&component),
                    None,
                    threads,
                    cmg,
                    never,
                )
                .unwrap()
            });
            let batch = x.receipt.execution.batch;
            widths.push((batch.leverage_active_width, batch.target_active_width));
            let inference = x.component_inference.unwrap();
            assert_eq!(
                inference.inference_unit,
                ComponentInferenceUnit::Observation
            );
            let mut report = inference.split_panel.unwrap();
            assert!(report.solves.exact_units > 0, "{label}");
            report.seconds = Default::default();
            assert!(inference.split_leading.is_some(), "{label}");
            found.push(format!(
                "{:?}\n{:?}\n{:?}\n{report:?}\n{:?}\n{}",
                x.corrected,
                inference.covariance,
                inference.influence,
                inference.split_leading,
                inference.solve_receipts.len()
            ));
        }
        assert_ne!(widths[0], widths[2], "{label}");
        for (k, x) in found.iter().enumerate().skip(1) {
            assert!(*x == found[0], "{label}: run {k} differs");
        }
    }
}

/// Observation units under a solver capacity below the width of the pass's calls: on the
/// diagonal queue with capacities 2, 3 and 5, and on the direct solver under a budget that
/// cannot be met, the report is the same bits as without a budget.
#[test]
fn the_report_does_not_depend_on_the_solver_capacity() {
    use vckss_core::generic_jla::{
        run_generic_jla_with_diagonal_queue_attachments_interrupt as queued,
        run_generic_jla_with_direct_attachments_interrupt,
    };
    use vckss_core::memory::{MemoryBudget, MemoryCheck};
    use vckss_core::model_solver::ModelSolverRoute;
    for control in [false, true] {
        let p = panel(20_261_219, (2, 4), (2, 5), control);
        let order: Vec<usize> = (0..p.records.len()).collect();
        let problem = observation_route(&p, control, &order);
        let label = format!("control {control}");
        let request = Request {
            q1: true,
            ..Request::new(Centering::Mean)
        };
        let run = |route: Option<(usize, usize)>, direct: bool, budget: MemoryBudget| {
            let never = &mut NeverInterrupt;
            let component = prepare_split_sample_for_unit_with_interrupt(
                &problem,
                ComponentInferenceUnit::Observation,
                request.options(),
                never,
            )
            .unwrap();
            let mut execution = request.execution(DeletionMode::Observation);
            execution.estimator.memory_budget = budget;
            let mut cmg = cmg();
            cmg.memory_budget = budget;
            let x = match (route, direct) {
                (Some((leverage, target)), _) => {
                    execution.routing.route = ModelSolverRoute::Diagonal;
                    execution.leverage_batch = BatchRequest::Explicit(leverage);
                    execution.target_batch = BatchRequest::Explicit(target);
                    queued(
                        &problem,
                        execution,
                        None,
                        Some(&component),
                        None,
                        THREADS,
                        never,
                    )
                }
                (None, true) => {
                    execution.routing.route = ModelSolverRoute::Cmg;
                    run_generic_jla_with_direct_attachments_interrupt(
                        &problem,
                        execution,
                        None,
                        Some(&component),
                        None,
                        cmg,
                        never,
                    )
                }
                (None, false) => run_generic_jla_with_resolved_execution_interrupt(
                    &problem,
                    execution,
                    None,
                    Some(&component),
                    None,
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

/// The leading score with a fitted control has the control-adjusted weights. Take `k` AB movers,
/// `k` BC movers and `3k` stayers of two records, half at A and half at C, every match one
/// record; let `w` be `(+1, -1) / sqrt(4k)` on the movers' records and `u` be `(+1, -1) /
/// sqrt(6k)` on the stayers' pairs, the control `z = sqrt(4k) (2w + u)`, the AB movers' means
/// `(+2, -2)` and all other means zero, with standard normal errors. The leading firm direction
/// is `w` with the eigenvalue `.8 / k`; fitting `z` turns its score weights into `w - 2u`, whose
/// variance is 5, while the leave-out variance with `w` itself has expectation 1. The pass scales the
/// direction so that the score weights have length one, and the eigenvalue is that of the matrix with
/// the control, five times as large. The variance of the score that the q = 1 interval uses, times the
/// ratio of the eigenvalues, is near 5 (5.09 in the dense reference with exact ratios), and with the
/// controls fitted jointly the same number recentres the leading square.
#[test]
fn the_leading_variance_with_a_control_has_the_adjusted_weights() {
    let k = 16;
    let mut rng = Rng(67_321);
    let (mut selected, mut recentring) = (Vec::new(), Vec::new());
    for _ in 0..8 {
        let mut p = Panel {
            records: Vec::new(),
            mover_records: 4 * k,
            mover_workers: 2 * k,
            stayers: 3 * k,
        };
        for worker in 0..5 * k {
            let (a, b) = if worker < k {
                (0, 1)
            } else if worker < 2 * k {
                (1, 2)
            } else if worker < 2 * k + 3 * k / 2 {
                (0, 0)
            } else {
                (2, 2)
            };
            let mut own: Vec<Record> = [(a, 1.0), (b, -1.0)]
                .into_iter()
                .map(|(firm, sign)| Record {
                    worker,
                    firm,
                    control: if worker < 2 * k {
                        2.0 * sign
                    } else {
                        sign * (2.0_f64 / 3.0).sqrt()
                    },
                    outcome: if worker < k { 2.0 * sign } else { 0.0 } + rng.normal(),
                })
                .collect();
            own.sort_by(|x, y| x.firm.cmp(&y.firm).then(x.outcome.total_cmp(&y.outcome)));
            p.records.extend(own);
        }
        let request = Request {
            q1: true,
            ..Request::new(Centering::Mean)
        };
        let result = run_match(&match_route(&p, true), request);
        let leading = result.component_inference.unwrap().split_leading.unwrap();
        let ratio = leading.spectrum[1].leading_eigenvalue * k as f64 / 0.8;
        assert!((ratio - 5.0).abs() < 1e-3, "{ratio}");
        selected.push(ratio * leading.q1[1].leading_variance);
        recentring.push(ratio * leading.q1[1].leading_variance_correction);
    }
    assert_eq!(selected, recentring);
    let mean = selected.iter().sum::<f64>() / selected.len() as f64;
    assert!((3.5..6.5).contains(&mean), "{mean}");
}

/// Match deletion with the movers' records in the deletion units `deletion`.
fn by_match(p: &Panel, deletion: Vec<u64>) -> PreparedExactStayerHybrid {
    let (movers, stayers) = p.records.split_at(p.mover_records);
    let mover = InputColumns {
        worker: movers.iter().map(|x| x.worker as u64 + 1).collect(),
        firm: movers.iter().map(|x| x.firm as u64 + 1).collect(),
        deletion,
        outcome: movers.iter().map(|x| x.outcome).collect(),
        frequency: vec![1; movers.len()],
        target_weight: vec![1.0; movers.len()],
        controls: controls(movers, true),
    };
    let stayer = StayerAugmentationInput {
        firm: stayers.iter().map(|x| x.firm as u64 + 1).collect(),
        worker: stayers
            .iter()
            .map(|x| (x.worker - p.mover_workers) as u64 + 1)
            .collect(),
        outcome: stayers.iter().map(|x| x.outcome).collect(),
        frequency: vec![1; stayers.len()],
        target_weight: vec![1.0; stayers.len()],
        controls: controls(stayers, true),
    };
    let problem = CanonicalInput::from_validated(mover.validate().unwrap())
        .unwrap()
        .compress(&vec![true; movers.len()])
        .unwrap();
    prepare_exact_stayer_hybrid(&problem, stayer).unwrap()
}

/// The last fallback is a sum of complete squares. Two workers with two records at each of two
/// firms and a stayer with two records, a control whose within-match deviations carry the
/// outcomes' and a perturbed first entry: the bound that keeps the larger of the two matches'
/// squares and both within-match terms is negative here, and the pass then stopped as if the
/// outcome had no variation left.
#[test]
fn the_fallback_with_a_control_is_not_negative() {
    let z = [2.001, 0.0, 0.0, -2.0, 2.0, 0.0, 0.0, -2.0, 1.0, 1.0];
    let y = [9.0, 1.0, -1.0, -9.0, -1.0, 7.0, -7.0, 1.0, 1.0, -1.0];
    let p = Panel {
        records: (0..10)
            .map(|i| Record {
                worker: i / 4,
                firm: if i < 8 { (i / 2) % 2 } else { 0 },
                outcome: y[i],
                control: z[i],
            })
            .collect(),
        mover_records: 8,
        mover_workers: 2,
        stayers: 1,
    };
    let deletion = (0..8).map(|i| i / 2 + 1).collect();
    let hybrid = by_match(&p, deletion);
    for q1 in [false, true] {
        let request = Request {
            q1,
            ..Request::new(Centering::Mean)
        };
        let result = run_match(&hybrid, request);
        let report = result.component_inference.unwrap().split_panel.unwrap();
        for t in 0..4 {
            assert!(
                report.terms[t].fallback >= 0.0,
                "{q1} {t}: {:?}",
                report.terms[t]
            );
            assert!(
                report.covariance[5 * t] > 0.0,
                "{q1} {t}: {:?}",
                report.terms[t]
            );
        }
    }
}

/// On random small panels with a control the last fallback of every target is not negative:
/// the panel of `the_fallback_with_a_control_is_not_negative` with its outcomes and control
/// perturbed by different amounts, and its stayer at either firm with two or three records.
#[test]
fn the_fallback_with_a_control_is_never_negative() {
    let z = [2.0, 0.0, 0.0, -2.0, 2.0, 0.0, 0.0, -2.0];
    let y = [9.0, 1.0, -1.0, -9.0, -1.0, 7.0, -7.0, 1.0];
    for seed in 0..48 {
        let mut rng = Rng(9_000 + seed);
        let scale = [0.001, 0.01, 0.1, 1.0][seed as usize % 4];
        let mut records: Vec<Record> = (0..8)
            .map(|i| Record {
                worker: i / 4,
                firm: (i / 2) % 2,
                outcome: y[i] + scale * rng.normal(),
                control: z[i] + scale * rng.normal(),
            })
            .collect();
        let firm = rng.below(2);
        for _ in 0..2 + rng.below(2) {
            records.push(Record {
                worker: 2,
                firm,
                outcome: rng.normal(),
                control: rng.normal(),
            });
        }
        let p = Panel {
            records,
            mover_records: 8,
            mover_workers: 2,
            stayers: 1,
        };
        let hybrid = by_match(&p, (0..8).map(|i| i / 2 + 1).collect());
        for q1 in [false, true] {
            let request = Request {
                q1,
                ..Request::new(Centering::Mean)
            };
            let result = run_match(&hybrid, request);
            let report = result.component_inference.unwrap().split_panel.unwrap();
            for t in 0..4 {
                let x = &report.terms[t];
                assert!(x.fallback >= 0.0, "{seed} {q1} {t}: {x:?}");
            }
        }
    }
}

/// The influences that give the correlations of the components take the residual of every unit
/// from its prediction, so an outcome of exactly zero has its residual like any other: setting
/// every third outcome to zero and to 1e-9, without centring so that the zeros reach the pass,
/// gives the same correlations to about 1e-6.
#[test]
fn an_outcome_of_zero_keeps_its_residual_in_the_correlations() {
    let correlations = |level: f64| {
        let mut p = panel(20_261_221, (2, 2), (2, 2), false);
        for k in (0..p.records.len()).step_by(3) {
            p.records[k].outcome = level;
        }
        let result = run_match(&match_route(&p, false), Request::new(Centering::None));
        let c = result
            .component_inference
            .unwrap()
            .split_panel
            .unwrap()
            .covariance;
        let mut out = Vec::new();
        for t in 0..4 {
            for s in t + 1..4 {
                out.push(c[4 * t + s] / (c[5 * t] * c[5 * s]).sqrt());
            }
        }
        out
    };
    let (zero, small) = (correlations(0.0), correlations(1e-9));
    for (a, b) in zero.iter().zip(&small) {
        assert!((a - b).abs() < 1e-6, "{zero:?} {small:?}");
    }
}

/// Three movers between firms A and B and two stayers at A, two records each, the control
/// z = (1, -1, 2, -2, -3, 3, 1, -1, 1, -1) and the outcome d z plus errors. With standard normal
/// errors the jointly fitted firm-variance estimate has variance 0.080752 + 0.40400331 d^2. The
/// loads of the estimate with the fitted controls held fixed do not depend on d, and with them the
/// standard error stayed at 0.347 while d went from 0 to 10 and the estimate from -0.25 to -10.3.
/// Under `nuisance(fixedoffset)` that is the estimate, and neither it nor its variance moves.
#[test]
fn the_variance_of_the_joint_estimate_moves_with_the_fitted_controls() {
    let z = [1.0, -1.0, 2.0, -2.0, -3.0, 3.0, 1.0, -1.0, 1.0, -1.0];
    let e = [0.8, -0.3, 1.03, 0.15, -0.1, 1.34, -0.44, 0.39, 0.5, 1.8];
    let found = |nuisance: NuisanceMode, d: f64| {
        let p = Panel {
            records: (0..10)
                .map(|i| Record {
                    worker: i / 2,
                    firm: if i < 6 { i % 2 } else { 0 },
                    outcome: d * z[i] + e[i],
                    control: z[i],
                })
                .collect(),
            mover_records: 6,
            mover_workers: 3,
            stayers: 2,
        };
        let request = Request {
            nuisance,
            q1: true,
            probes: 4_000,
            ..Request::new(Centering::Mean)
        };
        let result = run_match(&match_route(&p, true), request);
        let inference = result.component_inference.unwrap();
        let firm = inference.split_panel.unwrap().terms[1];
        // The control has too much leverage on every unit, so each enters with its bound.
        assert_eq!(firm.pair, 0.0);
        assert_eq!(firm.variance.to_bits(), firm.fallback.to_bits());
        let remainder = inference.split_leading.unwrap().q1[1].remainder_variance;
        (result.corrected.firm, firm.variance, remainder)
    };
    let mut last = [0.0; 2];
    for d in [0.0, 1.0, 3.0, 10.0] {
        let (_, variance, remainder) = found(NuisanceMode::Joint, d);
        let truth = 0.080752 + 0.40400331 * d * d;
        assert!(variance > truth, "d = {d}: {variance} against {truth}");
        // The remainder's estimate is a quadratic in d, whose least value is below one here.
        assert!(
            variance > last[0] && (remainder > last[1] || d == 1.0),
            "d = {d}: {remainder} after {last:?}"
        );
        last = [variance, remainder];
    }
    // The dense reference gives 4 sum_i F_i^2 = 302.9 at d = 10 with exact entries.
    assert!((200.0..450.0).contains(&last[0]), "{last:?}");
    let [a, b] = [0.0, 10.0].map(|d| found(NuisanceMode::FixedOffset, d));
    for (a, b) in [(a.0, b.0), (a.1, b.1), (a.2, b.2)] {
        assert!((a - b).abs() <= 1e-9 * a.abs(), "{a} {b}");
    }
}
