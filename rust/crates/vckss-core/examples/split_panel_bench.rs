// SPDX-License-Identifier: MIT

//! Point estimates alone, with the model-based and with the split-sample standard errors, on
//! Veneto-like six-year panels, through the engine of the default command.
//!
//! cargo run --release -p vckss-core --example split_panel_bench -- \
//!     --workers 215000 --firms 17000 --threads 16 --reps 3 [--arms none,model,split] \
//!     [--degree 2] [--probes 200] [--seed N] [--draw N] [--export FILE.csv]
//!
//! --input FILE.csv reads a panel with the columns worker, firm and y instead.
//! --noise X scales the errors (standard deviation about 0.17).
//! --tail X multiplies the errors of one match in 500 by X.
//! --noise-seeds K repeats the split arm with K seeds of all random numbers and prints the
//! spread of its standard errors, which is their numerical noise (of the model-based ones with
//! --arms model). --vary point or --vary se
//! changes the seed of the point estimate's projections or of the standard errors only.
//! --years 1 adds year dummies, with year effects and a trend in the wages.
//!
//! --horizon T: panels of 2, 3, 6 (default) or 15 years.
//! --mix P is the share of moves that may change the region; a small one leaves a direction
//! that few movers identify.
//!
//! With --mc R and --q1 1 the q = 1 intervals are computed too, and the intervals of the
//! default rule: q = 1 where the leading direction carries more than a tenth of the variance.
//! With --mc R: coverage and mean standard error of the model and split arms over R outcome
//! draws on one panel.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use vckss_core::batch_plan::BatchRequest;
use vckss_core::component_inference::{
    prepare_repeat_measurement_with_interrupt, prepare_split_sample_with_interrupt,
    ComponentInferenceOptions, ComponentInferenceUnit, ComponentReferenceDistribution,
};
use vckss_core::full_cmg::FullCmgPlanOptions;
use vckss_core::generic_jla::{
    run_generic_jla_with_resolved_execution_interrupt, GenericJlaExecutionOptions,
    GenericJlaOptions,
};
use vckss_core::interrupt::NeverInterrupt;
use vckss_core::problem::CanonicalInput;
use vckss_core::split_inference::driver::bridges;
use vckss_core::stayer_hybrid::{
    prepare_exact_stayer_hybrid, PreparedExactStayerHybrid, StayerAugmentationInput,
};
use vckss_core::structured_variance::StructuredVarianceOptions;
use vckss_core::types::{Centering, DeletionMode, InputColumns, NuisanceMode};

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
    fn normal(&mut self) -> f64 {
        let (u, v) = (self.uniform().max(1e-300), self.uniform());
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }
}

/// Mover units (worker, firm) with the six-year Veneto mix: of all workers 29, 8.5 and 2.5 per
/// cent have two, three and four matches. Pareto firm sizes, moves mostly within regions of
/// about 250 firms.
fn movers(workers: usize, firms: usize, mix: f64, rng: &mut Rng) -> (Vec<u32>, Vec<u32>) {
    let regions = (firms / 250).max(1);
    let mut cumulative: Vec<Vec<f64>> = vec![Vec::new(); regions];
    for _ in 0..firms.div_ceil(regions) {
        for c in &mut cumulative {
            let size = (1.0 - rng.uniform()).powf(-1.0 / 1.3);
            let last = c.last().copied().unwrap_or(0.0);
            c.push(last + size);
        }
    }
    let per_region = cumulative[0].len();
    let total: Vec<f64> = cumulative.iter().map(|c| *c.last().unwrap()).collect();
    let mut region_cumulative = Vec::new();
    let mut sum = 0.0;
    for t in &total {
        sum += t;
        region_cumulative.push(sum);
    }
    let (mut w_out, mut f_out) = (Vec::new(), Vec::new());
    for w in 0..workers {
        let u = rng.uniform();
        let mut matches = 1;
        let mut below = 0.0;
        for share in match_shares() {
            below += share;
            if u >= below {
                matches += 1;
            }
        }
        let matches = matches.min(match_shares().len());
        if matches == 1 {
            continue;
        }
        let mut used: Vec<u32> = Vec::new();
        let mut region = usize::MAX;
        while used.len() < matches {
            if region == usize::MAX || rng.uniform() < mix {
                let x = rng.uniform() * sum;
                region = region_cumulative
                    .partition_point(|&c| c < x)
                    .min(regions - 1);
            }
            let x = rng.uniform() * total[region];
            let k = cumulative[region]
                .partition_point(|&c| c < x)
                .min(per_region - 1);
            let f = (region * per_region + k) as u32;
            if !used.contains(&f) {
                used.push(f);
                w_out.push(w as u32);
                f_out.push(f);
            }
        }
    }
    (w_out, f_out)
}

/// Movers' units in the largest component with every bridge removed, to a fixed point.
/// Firms keep at least `degree` movers' matches.
fn prune(
    mut w: Vec<u32>,
    mut f: Vec<u32>,
    workers: usize,
    firms: usize,
    degree: u32,
) -> (Vec<u32>, Vec<u32>) {
    loop {
        let head: Vec<u32> = w.iter().map(|&x| firms as u32 + x).collect();
        let bridge = bridges(firms + workers, &f, &head);
        let mut parent: Vec<u32> = (0..(firms + workers) as u32).collect();
        fn find(p: &mut [u32], mut x: u32) -> u32 {
            while p[x as usize] != x {
                p[x as usize] = p[p[x as usize] as usize];
                x = p[x as usize];
            }
            x
        }
        for k in 0..w.len() {
            if !bridge[k] {
                let (a, b) = (find(&mut parent, f[k]), find(&mut parent, head[k]));
                parent[a as usize] = b;
            }
        }
        let mut size = vec![0_usize; firms + workers];
        for k in 0..w.len() {
            if !bridge[k] {
                size[find(&mut parent, f[k]) as usize] += 1;
            }
        }
        let best = (0..size.len()).max_by_key(|&c| size[c]).unwrap() as u32;
        let mut keep: Vec<bool> = (0..w.len())
            .map(|k| !bridge[k] && find(&mut parent, f[k]) == best)
            .collect();
        let mut count = vec![0_u32; workers];
        for k in 0..w.len() {
            count[w[k] as usize] += u32::from(keep[k]);
        }
        for k in 0..w.len() {
            keep[k] &= count[w[k] as usize] >= 2;
        }
        let mut count = vec![0_u32; firms];
        for k in 0..w.len() {
            count[f[k] as usize] += u32::from(keep[k]);
        }
        for k in 0..w.len() {
            keep[k] &= count[f[k] as usize] >= degree;
        }
        let before = w.len();
        let mut it = keep.iter();
        w.retain(|_| *it.next().unwrap());
        let mut it = keep.iter();
        f.retain(|_| *it.next().unwrap());
        if w.len() == before {
            return (w, f);
        }
    }
}

/// Length of the panel in years.
static HORIZON: AtomicUsize = AtomicUsize::new(6);

fn years() -> usize {
    HORIZON.load(Ordering::Relaxed)
}

/// Shares of workers with one, two, ... matches.
fn match_shares() -> &'static [f64] {
    match years() {
        2 => &[0.80, 0.20],
        3 => &[0.75, 0.20, 0.05],
        6 => &[0.60, 0.29, 0.085, 0.025],
        _ => &[0.35, 0.28, 0.18, 0.11, 0.08],
    }
}

struct Panel {
    worker: Vec<u32>,
    firm: Vec<u32>,
    records: Vec<u32>,
    /// Workers at `stayer_from..` have one match.
    stayer_from: usize,
}

/// Retained matches with their number of records: movers, then stayers at retained firms.
fn panel(workers: usize, firms: usize, degree: u32, mix: f64, rng: &mut Rng) -> Panel {
    let (w, f) = movers(workers, firms, mix, rng);
    let (w, f) = prune(w, f, workers, firms, degree);
    let mut kept = vec![false; f.iter().max().map_or(0, |&x| x as usize + 1)];
    for &x in &f {
        kept[x as usize] = true;
    }
    let mut dense_firm = HashMap::new();
    let mut dense = |x: u32| {
        let next = dense_firm.len() as u32;
        *dense_firm.entry(x).or_insert(next)
    };
    let mut out = Panel {
        worker: Vec::new(),
        firm: Vec::new(),
        records: Vec::new(),
        stayer_from: 0,
    };
    let mut id = 0;
    let mut k = 0;
    while k < w.len() {
        let end = (k..w.len()).find(|&j| w[j] != w[k]).unwrap_or(w.len());
        let m = end - k;
        let years = if rng.uniform() < 0.55 {
            years()
        } else {
            m + (rng.uniform() * (years() - m + 1) as f64) as usize
        };
        let mut length = vec![1_u32; m];
        for _ in m..years {
            length[(rng.uniform() * m as f64) as usize] += 1;
        }
        for (j, n) in (k..end).zip(length) {
            out.worker.push(id);
            out.firm.push(dense(f[j]));
            out.records.push(n);
        }
        id += 1;
        k = end;
    }
    out.stayer_from = id as usize;
    // Stayers sit at firms in proportion to the movers' matches.
    for _ in 0..(workers as f64 * match_shares()[0]) as usize {
        let years = if rng.uniform() < 0.55 {
            years()
        } else {
            1 + (rng.uniform() * years() as f64) as usize
        };
        if years < 2 {
            continue;
        }
        let x = f[(rng.uniform() * f.len() as f64) as usize];
        out.worker.push(id);
        out.firm.push(dense(x));
        out.records.push(years as u32);
        id += 1;
    }
    out
}

/// A panel from a file with the columns worker, firm and y, already connected.
fn read(path: &str) -> (Panel, Vec<f64>) {
    let text = std::fs::read_to_string(path).unwrap();
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().unwrap().split(',').collect();
    let at = |name: &str| header.iter().position(|x| x.trim() == name).unwrap();
    let (w, f, y) = (at("worker"), at("firm"), at("y"));
    let mut rows: Vec<(u64, u64, f64)> = lines
        .map(|line| {
            let x: Vec<&str> = line.split(',').collect();
            let id = |k: usize| x[k].trim().parse::<f64>().unwrap() as u64;
            (id(w), id(f), x[y].trim().parse().unwrap())
        })
        .collect();
    rows.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    let mut out = Panel {
        worker: Vec::new(),
        firm: Vec::new(),
        records: Vec::new(),
        stayer_from: 0,
    };
    let mut outcome = Vec::new();
    let mut dense = HashMap::new();
    // Movers first, then workers with one match.
    for stayers in [false, true] {
        for group in rows.chunk_by(|a, b| a.0 == b.0) {
            if (group[0].1 == group[group.len() - 1].1) != stayers || (stayers && group.len() < 2) {
                continue;
            }
            let id = out.worker.last().map_or(0, |&x| x + 1);
            if !stayers {
                out.stayer_from = id as usize + 1;
            }
            for unit in group.chunk_by(|a, b| a.1 == b.1) {
                let next = dense.len() as u32;
                out.worker.push(id);
                out.firm.push(*dense.entry(unit[0].1).or_insert(next));
                out.records.push(unit.len() as u32);
                outcome.extend(unit.iter().map(|x| x.2));
            }
        }
    }
    (out, outcome)
}

/// Wages with worker and firm effects, sorting, and errors that share a component within a
/// match (correlation 0.6 for movers, none for stayers) with a variance of their own.
fn outcomes(p: &Panel, design: u64, draw: u64, (noise, tail): (f64, f64)) -> (Vec<f64>, [f64; 4]) {
    let mut rng = Rng(design);
    let firms = *p.firm.iter().max().unwrap() as usize + 1;
    let psi: Vec<f64> = (0..firms).map(|_| 0.15 * rng.normal()).collect();
    let workers = *p.worker.last().unwrap() as usize + 1;
    let mut alpha = vec![f64::NAN; workers];
    let mut mean = Vec::new();
    let mut scale = Vec::new();
    for k in 0..p.worker.len() {
        let w = p.worker[k] as usize;
        if alpha[w].is_nan() {
            alpha[w] = 0.6 * psi[p.firm[k] as usize] + 0.30 * rng.normal();
        }
        mean.push(alpha[w] + psi[p.firm[k] as usize]);
        scale.push((0.03 * (0.5 * rng.normal() - 0.125).exp()).sqrt());
    }
    // Record-weighted variance of the worker and firm effects, covariance, variance of the sum.
    let total: f64 = p.records.iter().map(|&x| f64::from(x)).sum();
    let moment = |a: &dyn Fn(usize) -> f64, b: &dyn Fn(usize) -> f64| {
        let average = |g: &dyn Fn(usize) -> f64| {
            (0..p.worker.len())
                .map(|k| f64::from(p.records[k]) * g(k))
                .sum::<f64>()
                / total
        };
        average(&|k| a(k) * b(k)) - average(a) * average(b)
    };
    let worker = |k: usize| alpha[p.worker[k] as usize];
    let firm = |k: usize| psi[p.firm[k] as usize];
    let (w, f, c) = (
        moment(&worker, &worker),
        moment(&firm, &firm),
        moment(&worker, &firm),
    );
    let truth = [w, f, c, w + f + 2.0 * c];
    let mut rng = Rng(design ^ 0x5bd1_e995 ^ (draw << 32));
    let mut out = Vec::new();
    for k in 0..p.worker.len() {
        let mover = (p.worker[k] as usize) < p.stayer_from;
        let common = rng.normal();
        let mut pick = Rng(design ^ ((k as u64) << 20) ^ 0x7a11);
        let noise = if pick.uniform() < 0.002 {
            noise * tail
        } else {
            noise
        };
        for _ in 0..p.records[k] {
            let own = rng.normal();
            let e = if mover {
                0.6_f64.sqrt() * common + 0.4_f64.sqrt() * own
            } else {
                own
            };
            out.push(mean[k] + noise * scale[k] * e);
        }
    }
    (out, truth)
}

/// Calendar year of each record: consecutive years of a worker from a first year that fits.
fn calendar(p: &Panel, design: u64) -> Vec<usize> {
    let mut rng = Rng(design ^ 0x0c_a1e5);
    let mut out = Vec::new();
    let mut k = 0;
    while k < p.worker.len() {
        let end = (k..p.worker.len())
            .find(|&j| p.worker[j] != p.worker[k])
            .unwrap_or(p.worker.len());
        let total = p.records[k..end].iter().sum::<u32>() as usize;
        let first = (rng.uniform() * (years().max(total) - total + 1) as f64) as usize;
        out.extend((0..total).map(|t| (first + t) % years()));
        k = end;
    }
    out
}

/// Outcomes with year effects, when there are year dummies.
fn add_years(y: &mut [f64], year: Option<&[usize]>) {
    if let Some(year) = year {
        for (y, &t) in y.iter_mut().zip(year) {
            *y += [0.0, 0.03, 0.02, 0.07, 0.08, 0.12][t % 6];
        }
    }
}

fn prepare(p: &Panel, y: &[f64], year: Option<&[usize]>) -> PreparedExactStayerHybrid {
    let dummies = if year.is_some() { years() - 1 } else { 0 };
    let mut mover = InputColumns {
        worker: Vec::new(),
        firm: Vec::new(),
        deletion: Vec::new(),
        outcome: Vec::new(),
        frequency: Vec::new(),
        target_weight: Vec::new(),
        controls: vec![Vec::new(); dummies],
    };
    let mut stayer = StayerAugmentationInput {
        firm: Vec::new(),
        worker: Vec::new(),
        outcome: Vec::new(),
        frequency: Vec::new(),
        target_weight: Vec::new(),
        controls: vec![Vec::new(); dummies],
    };
    let mut row = 0;
    for k in 0..p.worker.len() {
        for _ in 0..p.records[k] {
            let w = p.worker[k] as usize;
            if w < p.stayer_from {
                mover.worker.push(w as u64 + 1);
                mover.firm.push(u64::from(p.firm[k]) + 1);
                mover.deletion.push(k as u64 + 1);
                mover.outcome.push(y[row]);
                for (t, x) in mover.controls.iter_mut().enumerate() {
                    x.push(f64::from(u8::from(year.unwrap()[row] == t + 1)));
                }
            } else {
                stayer.worker.push((w - p.stayer_from) as u64 + 1);
                stayer.firm.push(u64::from(p.firm[k]) + 1);
                stayer.outcome.push(y[row]);
                for (t, x) in stayer.controls.iter_mut().enumerate() {
                    x.push(f64::from(u8::from(year.unwrap()[row] == t + 1)));
                }
            }
            row += 1;
        }
    }
    mover.frequency = vec![1; mover.worker.len()];
    mover.target_weight = vec![1.0; mover.worker.len()];
    stayer.frequency = vec![1; stayer.worker.len()];
    stayer.target_weight = vec![1.0; stayer.worker.len()];
    let rows = mover.worker.len();
    let problem = CanonicalInput::from_validated(mover.validate().unwrap())
        .unwrap()
        .compress(&vec![true; rows])
        .unwrap();
    prepare_exact_stayer_hybrid(&problem, stayer).unwrap()
}

fn main() {
    let mut args: HashMap<String, String> = HashMap::new();
    let list: Vec<String> = std::env::args().skip(1).collect();
    for x in list.chunks(2) {
        args.insert(x[0].trim_start_matches('-').to_owned(), x[1].clone());
    }
    let get = |k: &str, d: f64| args.get(k).map_or(d, |v| v.parse().unwrap());
    let (workers, firms) = (
        get("workers", 54_000.0) as usize,
        get("firms", 4_200.0) as usize,
    );
    // Every region has the same number of firms.
    let regions = (firms / 250).max(1);
    let firms = firms.div_ceil(regions) * regions;
    let errors = (get("noise", 1.0), get("tail", 1.0));
    HORIZON.store(get("horizon", 6.0) as usize, Ordering::Relaxed);
    let threads = get("threads", 16.0) as usize;
    let seed = get("seed", 20_261_216.0) as u64;
    let mut rng = Rng(seed);
    let (p, mut y) = if let Some(path) = args.get("input") {
        read(path)
    } else {
        let p = panel(
            workers,
            firms,
            get("degree", 2.0) as u32,
            get("mix", 0.15),
            &mut rng,
        );
        let y = outcomes(&p, seed, get("draw", 0.0) as u64, errors).0;
        (p, y)
    };
    let year = (get("years", 0.0) > 0.0).then(|| calendar(&p, seed));
    let year = year.as_deref();
    add_years(&mut y, year);
    if let Some(path) = args.get("export") {
        use std::io::Write;
        let mut out = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
        writeln!(out, "worker,firm,year,y").unwrap();
        let mut row = 0;
        for k in 0..p.worker.len() {
            for _ in 0..p.records[k] {
                writeln!(
                    out,
                    "{},{},{},{}",
                    p.worker[k] + 1,
                    p.firm[k] + 1,
                    year.map_or(0, |t| t[row]),
                    y[row]
                )
                .unwrap();
                row += 1;
            }
        }
        return;
    }
    let hybrid = prepare(&p, &y, year);
    println!(
        "records {} workers {} firms {} mover matches {} stayer records {}",
        y.len(),
        hybrid.receipt.combined_workers,
        hybrid.receipt.firms,
        hybrid.receipt.mover_deletion_units,
        hybrid.receipt.stayer_deletion_units
    );
    let execution = GenericJlaExecutionOptions {
        estimator: GenericJlaOptions {
            centering: Centering::Mean,
            deletion: DeletionMode::Match,
            nuisance: NuisanceMode::Joint,
            probes: get("probes", 200.0) as u32,
            seed: get("probeseed", 8_675_309.0) as u64,
            memory_budget: vckss_core::memory::MemoryBudget::Unspecified,
            ..GenericJlaOptions::default()
        },
        leverage_batch: BatchRequest::Auto,
        target_batch: BatchRequest::Auto,
        ..GenericJlaExecutionOptions::default()
    };
    let mut cmg = FullCmgPlanOptions::production(threads, 1.0e-10, None);
    cmg.memory_budget = vckss_core::memory::MemoryBudget::Unspecified;
    let inference = |reference| ComponentInferenceOptions {
        seed: get("seseed", 8_675_309.0) as u64,
        probes: 4 * get("draws", 8.0) as u32,
        spectrum_iterations: 40,
        reference_distribution: reference,
        ..ComponentInferenceOptions::default()
    };
    if let Some(seeds) = args.get("noise-seeds") {
        let seeds: u64 = seeds.parse().unwrap();
        let vary = args.get("vary").map_or("both", String::as_str);
        let model = args.get("arms").is_some_and(|x| x == "model");
        let mut found: Vec<[[f64; 3]; 4]> = Vec::new();
        for k in 0..seeds {
            let never = &mut NeverInterrupt;
            let mut options = inference(ComponentReferenceDistribution::Q0);
            if vary != "point" {
                options.seed += k;
            }
            let component = if model {
                prepare_repeat_measurement_with_interrupt(
                    &hybrid.problem,
                    ComponentInferenceUnit::Match,
                    options,
                    StructuredVarianceOptions::default(),
                    never,
                )
            } else {
                prepare_split_sample_with_interrupt(&hybrid.problem, options, never)
            }
            .unwrap();
            let mut execution = execution;
            if vary != "se" {
                execution.estimator.seed += k;
            }
            let x = run_generic_jla_with_resolved_execution_interrupt(
                &hybrid.problem,
                execution,
                None,
                Some(&component),
                Some(&hybrid.plan),
                threads,
                cmg,
                never,
            )
            .unwrap()
            .component_inference
            .unwrap();
            found.push(core::array::from_fn(|t| match &x.split_panel {
                Some(s) => [
                    s.terms[t].variance,
                    s.numerical_error[t],
                    s.terms[t].sampling_error,
                ],
                None => [x.covariance[5 * t], 0.0, 0.0],
            }));
        }
        let n = seeds as f64;
        for (t, name) in ["worker", "firm", "covariance", "sum"].iter().enumerate() {
            let mean = found.iter().map(|x| x[t][0]).sum::<f64>() / n;
            let sd =
                (found.iter().map(|x| (x[t][0] - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
            let rms = |k: usize| (found.iter().map(|x| x[t][k].powi(2)).sum::<f64>() / n).sqrt();
            println!(
                "{name:<10} se {:.4e} | noise of the se: actual {:.4} reported {:.4} of which pairs {:.4}",
                mean.max(0.0).sqrt(),
                sd / mean / 2.0,
                rms(1) / mean / 2.0,
                rms(2) / mean / 2.0
            );
        }
        return;
    }
    if let Some(draws) = args.get("mc") {
        let draws: u64 = draws.parse().unwrap();
        let arms = ["model", "split"];
        let mut estimate: Vec<[f64; 4]> = Vec::new();
        let mut variance: [Vec<[f64; 4]>; 2] = [Vec::new(), Vec::new()];
        let mut replaced = [0_u32; 4];
        let mut truth = [0.0; 4];
        let q1 = get("q1", 0.0) > 0.0;
        // By arm and target: q = 1 intervals that cover, their number, intervals of the rule
        // that cover, and how many of those are q = 1 intervals.
        let mut leading = [[[0_u32; 4]; 4]; 2];
        for draw in 1..=draws {
            let (mut y, target) = outcomes(&p, seed, draw, errors);
            add_years(&mut y, year);
            truth = target;
            let hybrid = prepare(&p, &y, year);
            for (k, variance) in variance.iter_mut().enumerate() {
                let never = &mut NeverInterrupt;
                let options = inference(if q1 {
                    ComponentReferenceDistribution::Q1
                } else {
                    ComponentReferenceDistribution::Q0
                });
                let component = if k == 1 {
                    prepare_split_sample_with_interrupt(&hybrid.problem, options, never)
                } else {
                    prepare_repeat_measurement_with_interrupt(
                        &hybrid.problem,
                        ComponentInferenceUnit::Match,
                        options,
                        StructuredVarianceOptions::default(),
                        never,
                    )
                }
                .unwrap();
                let mut execution = execution;
                execution.estimator.seed = 8_675_309 + draw;
                let result = run_generic_jla_with_resolved_execution_interrupt(
                    &hybrid.problem,
                    execution,
                    None,
                    Some(&component),
                    Some(&hybrid.plan),
                    threads,
                    cmg,
                    never,
                )
                .unwrap();
                let c = result.corrected;
                let x = result.component_inference.unwrap();
                if k == 1 {
                    estimate.push([c.worker, c.firm, c.covariance, c.total]);
                    for (n, r) in replaced.iter_mut().zip(x.split_panel.unwrap().replaced) {
                        *n += u32::from(r > 0);
                    }
                }
                let found = x.split_leading.as_ref().or_else(|| {
                    x.residual_noise
                        .as_ref()
                        .and_then(|d| d.repeat.as_ref())
                        .and_then(|r| r.leading.as_ref())
                });
                if let Some(found) = found {
                    for t in 0..4 {
                        let (z, v) = (&found.q1[t], x.covariance[5 * t]);
                        let inside =
                            |low: f64, high: f64| u32::from(low <= truth[t] && truth[t] <= high);
                        let interval = z.confidence_lower.is_finite();
                        let within = inside(z.confidence_lower, z.confidence_upper);
                        let (l, s11) = (found.spectrum[t].leading_eigenvalue, z.leading_variance);
                        let share = (4.0 * l * l * (z.leading_score.powi(2) - s11).max(0.0) * s11
                            + 2.0 * (l * s11).powi(2))
                            / v;
                        let use_q1 = interval && t < 3 && (v <= 0.0 || share > 0.1);
                        let half = 1.959_964 * v.max(0.0).sqrt();
                        let row = &mut leading[k][t];
                        row[0] += within;
                        row[1] += u32::from(interval);
                        row[2] += if use_q1 {
                            within
                        } else {
                            inside(z.point_estimate - half, z.point_estimate + half)
                        };
                        row[3] += u32::from(use_q1);
                    }
                }
                variance.push(core::array::from_fn(|t| x.covariance[5 * t]));
            }
        }
        let n = draws as f64;
        for t in 0..4 {
            let mean = estimate.iter().map(|x| x[t]).sum::<f64>() / n;
            let sd =
                (estimate.iter().map(|x| (x[t] - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
            print!(
                "{:<10} truth {:.6} bias/sd {:+.3} sd {sd:.3e}",
                ["worker", "firm", "covariance", "sum"][t],
                truth[t],
                (mean - truth[t]) / sd
            );
            for (k, arm) in arms.iter().enumerate() {
                let v = &variance[k];
                let se = v.iter().map(|x| x[t].max(0.0).sqrt()).sum::<f64>() / n;
                let spread = (v
                    .iter()
                    .map(|x| (x[t].max(0.0).sqrt() - se).powi(2))
                    .sum::<f64>()
                    / (n - 1.0))
                    .sqrt();
                let cover = v
                    .iter()
                    .zip(&estimate)
                    .filter(|(v, x)| (x[t] - truth[t]).abs() <= 1.959_964 * v[t].max(0.0).sqrt())
                    .count() as f64;
                print!(
                    " | {arm} se/sd {:.3} (cv {:.2}) cover {:.3}",
                    se / sd,
                    spread / se,
                    cover / n
                );
            }
            println!(" | replaced {}", replaced[t]);
            if q1 {
                for (k, arm) in arms.iter().enumerate() {
                    let row = leading[k][t].map(|x| f64::from(x) / n);
                    println!(
                        "           {arm}: q1 interval exists {:.3} covers {:.3} | rule covers {:.3}, q1 used {:.3}",
                        row[1], row[0], row[2], row[3]
                    );
                }
            }
        }
        return;
    }
    let arms = args
        .get("arms")
        .cloned()
        .unwrap_or_else(|| "none,model,modelq1,split".to_owned());
    let arms: Vec<&str> = arms.split(',').collect();
    let mut seconds: Vec<Vec<f64>> = vec![Vec::new(); arms.len()];
    let reference = |arm: &str| {
        if arm.ends_with("q1") {
            ComponentReferenceDistribution::Q1
        } else {
            ComponentReferenceDistribution::Q0
        }
    };
    for rep in 0..get("reps", 3.0) as usize {
        for step in 0..arms.len() {
            let k = (step + rep) % arms.len();
            let never = &mut NeverInterrupt;
            let component = match arms[k] {
                "none" => None,
                "split" | "splitq1" => Some(
                    prepare_split_sample_with_interrupt(
                        &hybrid.problem,
                        inference(reference(arms[k])),
                        never,
                    )
                    .unwrap(),
                ),
                arm => Some(
                    prepare_repeat_measurement_with_interrupt(
                        &hybrid.problem,
                        ComponentInferenceUnit::Match,
                        inference(if arm == "modelq1" {
                            ComponentReferenceDistribution::Q1
                        } else {
                            ComponentReferenceDistribution::Q0
                        }),
                        StructuredVarianceOptions::default(),
                        never,
                    )
                    .unwrap(),
                ),
            };
            let start = Instant::now();
            let result = run_generic_jla_with_resolved_execution_interrupt(
                &hybrid.problem,
                execution,
                None,
                component.as_ref(),
                Some(&hybrid.plan),
                threads,
                cmg,
                never,
            )
            .unwrap();
            let elapsed = start.elapsed().as_secs_f64();
            seconds[k].push(elapsed);
            if rep > 0 {
                continue;
            }
            let c = result.corrected;
            println!(
                "{:<8} {elapsed:8.2}s  point worker {:.6} firm {:.6} covariance {:.6} sum {:.6}",
                arms[k], c.worker, c.firm, c.covariance, c.total
            );
            if let Some(x) = result.component_inference {
                let se: Vec<String> = (0..4)
                    .map(|t| format!("{:.4e}", x.covariance[5 * t].sqrt()))
                    .collect();
                println!(
                    "         se worker, firm, covariance, sum: {}",
                    se.join("  ")
                );
                if let Some(s) = x.split_panel {
                    println!(
                        "         {:?}\n         {:?} listed {:.1}M counts {:?} replaced {:?}",
                        s.seconds,
                        s.frame,
                        s.listed_pairs as f64 / 1e6,
                        s.counts,
                        s.replaced
                    );
                    for (t, v) in s.terms.iter().enumerate() {
                        println!(
                            "         {:<10} split {:.3} single {:.3} contrast {:.3} pair {:.3} (se {:.3}) of the estimate, fallback {:.2}",
                            ["worker", "firm", "covariance", "sum"][t],
                            v.first_split / v.variance,
                            v.first_single / v.variance,
                            v.first_contrast / v.variance,
                            v.pair / v.variance,
                            s.numerical_error[t] / v.variance,
                            v.fallback / v.variance
                        );
                    }
                }
            }
        }
    }
    let median = |x: &[f64]| {
        let mut x = x.to_vec();
        x.sort_by(f64::total_cmp);
        x[x.len() / 2]
    };
    let base = arms
        .iter()
        .position(|&x| x == "none")
        .map(|k| median(&seconds[k]));
    for (arm, x) in arms.iter().zip(&seconds) {
        let m = median(x);
        println!(
            "{arm:<8} median {m:.2}s{}  runs {x:.2?}",
            base.map_or(String::new(), |b| format!("  = {:.2} x point only", m / b))
        );
    }
}
