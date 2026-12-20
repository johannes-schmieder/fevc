// SPDX-License-Identifier: MIT

//! End-to-end driver for the two-period differenced design: leave-one-out pruning, the
//! person-year-weighted firm variance with its split-sample standard error, and optional
//! restriction tests (equal firm schedules across two worker groups, or user restrictions).

use std::time::Instant;

use super::estimator::{BulkMode, PairRule, PlanOptions, SketchOptions, SplitPlan, SplitResult};
use super::graph::{
    certify_paths, split_paths, split_paths_fast, MoverGraph, PathTelemetry, SplitPaths,
};
use super::inference::{component_interval, restriction_test, ComponentInterval, RestrictionTest};
use super::kernel::{KernelContext, LaplacianSolver, RestrictionRank, Target};
use super::nuisance::{joint_point, year_terms, YearTerms};
use super::predictions::{kss_predictions, GroupOptions, GroupTelemetry};
use super::q1::{assemble_q1, leading_firm_direction, Q1Options, Q1Output};
use crate::error::{BackendError, ErrorCode, Result};

/// How the two split-sample predictions of each mover are built.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Predictions {
    /// Two edge-disjoint witness paths with unit weights.
    ShortPaths,
    /// KSS's construction: local least-squares fits on two disjoint sets of movers.
    Kss(GroupOptions),
}

/// One row per worker: firms in the two periods, wage change and group (0 or 1).
#[derive(Clone, Debug)]
pub struct WorkerRows<'a> {
    pub firm1: &'a [u32],
    pub firm2: &'a [u32],
    pub dy: &'a [f64],
    pub group: Option<&'a [u8]>,
    pub n_firms: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct DriverOptions {
    pub bulk: BulkMode,
    pub tolerance: f64,
    pub alpha: f64,
    pub component: bool,
    pub rule: PairRule,
    /// Random-projection leverages and entries (firm variance only); None uses exact solves.
    pub sketch: Option<SketchOptions>,
    /// Remove a common year change estimated once on the full retained sample (the OLS year
    /// coefficient of the two-way model, all workers including stayers) and hold it fixed in
    /// every leave-out fit: FEVC's nuisance(fixedoffset), KSS's residualized outcome. Results
    /// are conditional on the offset.
    pub year_offset: bool,
    pub predictions: Predictions,
    /// KSS's replacement of a negative variance estimate: the first (plug-in) term, then the
    /// conservative 4 sum_i (Cy)_i^2 (y_i - ybar)^2 if that is negative too. Off: withheld.
    pub fallback: bool,
    /// With `year_offset`: report fevc's default point, the year change estimated jointly
    /// (leave-one-worker-out over all retained workers), instead of the fixed-offset point.
    pub joint_point: bool,
    /// With `year_offset`: add the first-order variance of the estimated year change.
    pub offset_term: bool,
    /// KSS q = 1 inference for a dominant firm contrast (firm variance only).
    pub q1: Option<Q1Options>,
}

impl Default for DriverOptions {
    fn default() -> Self {
        Self {
            bulk: BulkMode::SignedStrata {
                draws: 32,
                seed: 20261119,
            },
            tolerance: 1e-10,
            alpha: 0.05,
            component: true,
            rule: PairRule::Published,
            sketch: None,
            year_offset: false,
            predictions: Predictions::ShortPaths,
            fallback: false,
            joint_point: false,
            offset_term: false,
            q1: None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SampleSummary {
    pub movers: usize,
    pub stayers: usize,
    pub firms: usize,
    pub person_years: f64,
}

#[derive(Clone, Debug)]
pub struct ComponentOutput {
    pub result: SplitResult,
    pub interval: ComponentInterval,
    pub sample: SampleSummary,
    pub paths: PathTelemetry,
    pub keep: Vec<bool>,
    pub seconds: f64,
    /// Fixed year offset removed from the wage changes (zero when not requested).
    pub year_offset: f64,
    /// The split estimate before any replacement (`result.variance` is the reported value).
    pub variance_raw: f64,
    /// 0: raw estimate reported; 1: replaced by the first term; 2: by the conservative
    /// comparator. Zero when the fallback is off.
    pub fallback: u8,
    /// Set telemetry of KSS predictions (None for short paths).
    pub groups: Option<GroupTelemetry>,
    /// Joint-year (fevc default) and fixed-offset points (NaN without a year change).
    pub theta_joint: f64,
    pub theta_fixed: f64,
    /// First-order variance of the estimated year change included in the variance.
    pub offset_variance: f64,
    pub q1: Option<Q1Output>,
}

#[derive(Clone, Debug)]
pub struct TestOutput {
    pub result: SplitResult,
    pub test: RestrictionTest,
    pub rank: RestrictionRank,
    /// |sum_i Q_ii - r|: trace certificate of the restricted projection.
    pub trace_error: f64,
    pub common_firms: usize,
    pub sample: SampleSummary,
    pub paths: PathTelemetry,
    pub keep: Vec<bool>,
    pub seconds: f64,
}

/// Bridges of an undirected multigraph (iterative Tarjan keyed by edge identity).
pub fn bridges(n: usize, tail: &[u32], head: &[u32]) -> Vec<bool> {
    let mut adj: Vec<Vec<(u32, u32)>> = vec![Vec::new(); n];
    for (k, (&a, &b)) in tail.iter().zip(head).enumerate() {
        adj[a as usize].push((b, k as u32));
        adj[b as usize].push((a, k as u32));
    }
    let mut disc = vec![u32::MAX; n];
    let mut low = vec![0_u32; n];
    let mut is_bridge = vec![false; tail.len()];
    let mut time = 0_u32;
    for root in 0..n {
        if disc[root] != u32::MAX {
            continue;
        }
        let mut stack: Vec<(u32, u32, usize)> = vec![(root as u32, u32::MAX, 0)];
        disc[root] = time;
        low[root] = time;
        time += 1;
        while let Some(top) = stack.last_mut() {
            let (v, pe) = (top.0, top.1);
            if top.2 < adj[v as usize].len() {
                let (w, e) = adj[v as usize][top.2];
                top.2 += 1;
                if e == pe {
                    continue;
                }
                if disc[w as usize] == u32::MAX {
                    disc[w as usize] = time;
                    low[w as usize] = time;
                    time += 1;
                    stack.push((w, e, 0));
                } else {
                    low[v as usize] = low[v as usize].min(disc[w as usize]);
                }
            } else {
                stack.pop();
                if let Some(&(p, _, _)) = stack.last() {
                    low[p as usize] = low[p as usize].min(low[v as usize]);
                    if low[v as usize] > disc[p as usize] {
                        is_bridge[pe as usize] = true;
                    }
                }
            }
        }
    }
    is_bridge
}

/// Leave-one-out connected set of a mover multigraph: repeatedly drop bridges and keep the
/// largest component (by movers). Returns the kept-edge mask and the compact firm relabeling.
pub fn leave_one_out_set(
    n_firms: usize,
    tail: &[u32],
    head: &[u32],
) -> (Vec<bool>, Vec<u32>, usize) {
    let mut keep = vec![true; tail.len()];
    loop {
        let idx: Vec<usize> = (0..tail.len()).filter(|&k| keep[k]).collect();
        let t: Vec<u32> = idx.iter().map(|&k| tail[k]).collect();
        let h: Vec<u32> = idx.iter().map(|&k| head[k]).collect();
        let br = bridges(n_firms, &t, &h);
        // Largest component of the bridge-free graph.
        let mut parent: Vec<u32> = (0..n_firms as u32).collect();
        fn find(p: &mut [u32], mut x: u32) -> u32 {
            while p[x as usize] != x {
                p[x as usize] = p[p[x as usize] as usize];
                x = p[x as usize];
            }
            x
        }
        for (j, (&a, &b)) in t.iter().zip(&h).enumerate() {
            if !br[j] {
                let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
                if ra != rb {
                    parent[ra as usize] = rb;
                }
            }
        }
        let mut size = vec![0_usize; n_firms];
        for (j, &a) in t.iter().enumerate() {
            if !br[j] {
                size[find(&mut parent, a) as usize] += 1;
            }
        }
        let big = (0..n_firms).max_by_key(|&c| size[c]).unwrap_or(0) as u32;
        let mut changed = false;
        for (j, &k) in idx.iter().enumerate() {
            let inside = !br[j] && find(&mut parent, t[j]) == big;
            if !inside {
                keep[k] = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut map = vec![u32::MAX; n_firms];
    let mut next = 0_u32;
    for k in 0..tail.len() {
        if keep[k] {
            for f in [tail[k], head[k]] {
                if map[f as usize] == u32::MAX {
                    map[f as usize] = next;
                    next += 1;
                }
            }
        }
    }
    (keep, map, next as usize)
}

struct Design {
    tail: Vec<u32>,
    head: Vec<u32>,
    dy: Vec<f64>,
    rows: Vec<usize>,
    n_firms: usize,
}

fn mover_design(
    w: &WorkerRows<'_>,
    select: impl Fn(usize) -> bool,
    firm_id: impl Fn(usize, u32) -> u32,
    n_ids: usize,
) -> (Design, Vec<u32>) {
    let mut rows = Vec::new();
    let (mut t, mut h, mut d) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..w.dy.len() {
        if select(i) && w.firm1[i] != w.firm2[i] {
            rows.push(i);
            t.push(firm_id(i, w.firm1[i]));
            h.push(firm_id(i, w.firm2[i]));
            d.push(w.dy[i]);
        }
    }
    let (keep, map, n) = leave_one_out_set(n_ids, &t, &h);
    let mut out = Design {
        tail: vec![],
        head: vec![],
        dy: vec![],
        rows: vec![],
        n_firms: n,
    };
    for k in 0..t.len() {
        if keep[k] {
            out.tail.push(map[t[k] as usize]);
            out.head.push(map[h[k] as usize]);
            out.dy.push(d[k]);
            out.rows.push(rows[k]);
        }
    }
    (out, map)
}

fn validate(w: &WorkerRows<'_>) -> Result<()> {
    let n = w.dy.len();
    if w.firm1.len() != n || w.firm2.len() != n || w.group.is_some_and(|g| g.len() != n) {
        return Err(BackendError::invalid(
            "split_driver",
            "worker columns differ in length",
        ));
    }
    if w.firm1
        .iter()
        .chain(w.firm2)
        .any(|&f| f as usize >= w.n_firms)
        || w.dy.iter().any(|v| !v.is_finite())
    {
        return Err(BackendError::invalid(
            "split_driver",
            "invalid firm index or nonfinite outcome",
        ));
    }
    Ok(())
}

/// Person-year-weighted firm variance in the leave-one-out connected set, with its SE.
pub fn firm_variance(w: &WorkerRows<'_>, options: DriverOptions) -> Result<ComponentOutput> {
    let start = Instant::now();
    validate(w)?;
    let (design, map) = mover_design(w, |_| true, |_, f| f, w.n_firms);
    if design.tail.is_empty() {
        return Err(BackendError::new(
            ErrorCode::InvalidInput,
            "split_driver",
            "no movers in the connected set",
        ));
    }
    // Mass: one person-year per mover endpoint, two per stayer at a retained firm.
    let mut mass = vec![0.0; design.n_firms];
    for (&a, &b) in design.tail.iter().zip(&design.head) {
        mass[a as usize] += 1.0;
        mass[b as usize] += 1.0;
    }
    let mut keep = vec![false; w.dy.len()];
    for &r in &design.rows {
        keep[r] = true;
    }
    let mut stayers = 0;
    let mut stayer_dy = Vec::new();
    for i in 0..w.dy.len() {
        if w.firm1[i] == w.firm2[i] && map[w.firm1[i] as usize] != u32::MAX {
            mass[map[w.firm1[i] as usize] as usize] += 2.0;
            keep[i] = true;
            stayers += 1;
            stayer_dy.push(w.dy[i]);
        }
    }
    let solver = LaplacianSolver::new(
        design.n_firms,
        &design.tail,
        &design.head,
        options.tolerance,
    )?;
    let target = Target::firm_variance(mass.clone())?;
    let ctx = KernelContext {
        tail: &design.tail,
        head: &design.head,
        solver: &solver,
        target: &target,
    };
    let year: Option<YearTerms> = if options.year_offset {
        Some(year_terms(&ctx, &design.dy, &stayer_dy)?)
    } else {
        None
    };
    let offset = year.as_ref().map_or(0.0, |t| t.delta);
    let dy: Vec<f64> = design.dy.iter().map(|v| v - offset).collect();
    let graph = MoverGraph::new(design.n_firms, design.tail.clone(), design.head.clone())?;
    let (paths, groups) = build_predictions(&graph, &options)?;
    let plan_options = PlanOptions {
        rule: options.rule,
        ..PlanOptions::default()
    };
    let plan = match options.sketch {
        Some(sketch) => SplitPlan::build_sketched(&ctx, &paths, plan_options, sketch)?,
        None => SplitPlan::build(&ctx, &paths, plan_options)?,
    };
    let mut result = plan.evaluate(&ctx, &paths, &dy, options.bulk)?;
    result.solves += plan.solves;
    result.pcg_iterations += plan.pcg_iterations;
    result.timings.frame = plan.timings.frame;
    result.timings.rows = plan.timings.rows;
    let s = plan.row_variances(&paths, &dy);
    let theta_offset = result.theta;
    let (mut theta_joint, mut theta_fixed, mut offset_variance) = (f64::NAN, f64::NAN, 0.0);
    if let Some(t) = &year {
        let (tj, tf, _) = joint_point(
            &ctx,
            t,
            &plan.p_diag,
            &plan.b_diag,
            &plan.d,
            &design.dy,
            &stayer_dy,
        )?;
        result.solves += t.solves + 1;
        theta_joint = tj;
        theta_fixed = tf;
        if options.offset_term {
            let g = -2.0 * crate::parallel::compensated_sum(&result.cy);
            offset_variance = g * g * t.var_delta(&s) + 4.0 * g * t.cov_delta(&result.cy, &s);
            result.variance += offset_variance;
            result.first += offset_variance;
            result.comparator += offset_variance;
        }
        if options.joint_point {
            result.theta = tj;
        }
    }
    let q1 = match options.q1 {
        Some(q) if options.component => {
            let t0 = Instant::now();
            let lead = leading_firm_direction(&ctx, q.max_steps, q.tolerance, q.probes, q.seed)?;
            let target1 = target.deflated(lead.deflation.clone())?;
            let ctx1 = KernelContext {
                tail: &design.tail,
                head: &design.head,
                solver: &solver,
                target: &target1,
            };
            let plan1 = match options.sketch {
                Some(sketch) => SplitPlan::build_sketched(&ctx1, &paths, plan_options, sketch)?,
                None => SplitPlan::build(&ctx1, &paths, plan_options)?,
            };
            let result1 = plan1.evaluate(&ctx1, &paths, &dy, options.bulk)?;
            let mut out = assemble_q1(
                &ctx,
                &lead,
                &plan.d,
                &plan.b_diag,
                &dy,
                &s,
                theta_offset,
                &result1,
                if options.offset_term {
                    year.as_ref()
                } else {
                    None
                },
                options.fallback,
                options.alpha,
                q,
            )?;
            out.solves += plan1.solves + result1.solves;
            out.seconds = t0.elapsed().as_secs_f64();
            Some(out)
        }
        _ => None,
    };
    let (variance_raw, fallback) = apply_fallback(&mut result, options.fallback);
    let interval = component_interval(&result, options.alpha);
    Ok(ComponentOutput {
        interval,
        sample: SampleSummary {
            movers: design.tail.len(),
            stayers,
            firms: design.n_firms,
            person_years: mass.iter().sum(),
        },
        paths: paths.telemetry.clone(),
        keep,
        result,
        seconds: start.elapsed().as_secs_f64(),
        year_offset: offset,
        variance_raw,
        fallback,
        groups,
        theta_joint,
        theta_fixed,
        offset_variance,
        q1,
    })
}

/// KSS's replacement of a nonpositive split estimate (replication code, `finish_SE`): the
/// first term, then the conservative comparator. Returns the raw estimate and the code
/// (0 none, 1 first term, 2 comparator); `result.variance` becomes the reported value.
pub fn apply_fallback(result: &mut SplitResult, enabled: bool) -> (f64, u8) {
    let raw = result.variance;
    if !enabled || raw > 0.0 {
        return (raw, 0);
    }
    if result.first > 0.0 {
        result.variance = result.first;
        (raw, 1)
    } else {
        result.variance = result.comparator;
        (raw, 2)
    }
}

/// Predictions for every mover, certified (unbiased, disjoint, no own weight). Short paths
/// use the fast search on the projection route and the reference search otherwise.
fn build_predictions(
    graph: &MoverGraph,
    options: &DriverOptions,
) -> Result<(SplitPaths, Option<GroupTelemetry>)> {
    let (paths, groups) = match options.predictions {
        Predictions::ShortPaths if options.sketch.is_some() => (split_paths_fast(graph)?, None),
        Predictions::ShortPaths => (split_paths(graph)?, None),
        Predictions::Kss(g) => {
            let (p, t) = kss_predictions(graph, g)?;
            (p, Some(t))
        }
    };
    certify_paths(graph, &paths)?;
    Ok((paths, groups))
}

/// Matched point-only route: identical pruning, masses and kernel, exact diagonals, no paths
/// and no variance estimate. Returns (theta, sample, seconds).
pub fn firm_variance_point(
    w: &WorkerRows<'_>,
    options: DriverOptions,
) -> Result<(f64, SampleSummary, Vec<bool>, f64, f64)> {
    let start = Instant::now();
    validate(w)?;
    let (design, map) = mover_design(w, |_| true, |_, f| f, w.n_firms);
    if design.tail.is_empty() {
        return Err(BackendError::new(
            ErrorCode::InvalidInput,
            "split_driver",
            "no movers in the connected set",
        ));
    }
    let mut mass = vec![0.0; design.n_firms];
    for (&a, &b) in design.tail.iter().zip(&design.head) {
        mass[a as usize] += 1.0;
        mass[b as usize] += 1.0;
    }
    let mut keep = vec![false; w.dy.len()];
    for &r in &design.rows {
        keep[r] = true;
    }
    let mut stayers = 0;
    let mut stayer_dy = Vec::new();
    for i in 0..w.dy.len() {
        if w.firm1[i] == w.firm2[i] && map[w.firm1[i] as usize] != u32::MAX {
            mass[map[w.firm1[i] as usize] as usize] += 2.0;
            keep[i] = true;
            stayers += 1;
            stayer_dy.push(w.dy[i]);
        }
    }
    let solver = LaplacianSolver::new(
        design.n_firms,
        &design.tail,
        &design.head,
        options.tolerance,
    )?;
    let target = Target::firm_variance(mass.clone())?;
    let ctx = KernelContext {
        tail: &design.tail,
        head: &design.head,
        solver: &solver,
        target: &target,
    };
    let year: Option<YearTerms> = if options.year_offset {
        Some(year_terms(&ctx, &design.dy, &stayer_dy)?)
    } else {
        None
    };
    let offset = year.as_ref().map_or(0.0, |t| t.delta);
    let dy: Vec<f64> = design.dy.iter().map(|v| v - offset).collect();
    let p = match options.sketch {
        Some(s) => super::estimator::point_estimate_sketched(
            &ctx,
            &dy,
            s.diagonal_probes,
            s.seed,
            s.refine_sd,
        )?,
        None => super::estimator::point_estimate(&ctx, &dy, 1e-9)?,
    };
    let theta = match (&year, options.joint_point) {
        (Some(t), true) => {
            joint_point(&ctx, t, &p.p_diag, &p.b_diag, &p.d, &design.dy, &stayer_dy)?.0
        }
        _ => p.theta,
    };
    let sample = SampleSummary {
        movers: design.tail.len(),
        stayers,
        firms: design.n_firms,
        person_years: mass.iter().sum(),
    };
    Ok((theta, sample, keep, start.elapsed().as_secs_f64(), offset))
}

/// Test that two worker groups share the same relative firm schedule on their common firms
/// (KSS Section 9.3). Each group's leave-one-out connected set is formed separately; firms in
/// only one group remain as nuisance levels; the restricted fit identifies common firms.
pub fn equal_schedules(w: &WorkerRows<'_>, options: DriverOptions) -> Result<TestOutput> {
    let start = Instant::now();
    validate(w)?;
    let group = w
        .group
        .ok_or_else(|| BackendError::invalid("split_driver", "group column required"))?;
    if group.iter().any(|&g| g > 1) {
        return Err(BackendError::invalid(
            "split_driver",
            "groups must be coded 0 and 1",
        ));
    }
    let nf = w.n_firms;
    let (mut tail, mut head, mut dy, mut rows) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut firm_maps = Vec::new();
    let mut offset = 0_u32;
    let mut sizes = [0_usize; 2];
    for g in 0..2_u8 {
        let (design, map) = mover_design(w, |i| group[i] == g, |_, f| f, nf);
        sizes[g as usize] = design.tail.len();
        tail.extend(design.tail.iter().map(|&a| a + offset));
        head.extend(design.head.iter().map(|&a| a + offset));
        dy.extend_from_slice(&design.dy);
        rows.extend_from_slice(&design.rows);
        firm_maps.push((map, offset));
        offset += design.n_firms as u32;
    }
    if sizes.iter().any(|&s| s == 0) {
        return Err(BackendError::new(
            ErrorCode::InvalidInput,
            "split_driver",
            "a group has no movers in its connected set",
        ));
    }
    let n_unres = offset as usize;
    // Restricted ids: group-0 ids stay; a group-1 firm common to both maps to its group-0 id.
    let (map0, _) = &firm_maps[0];
    let (map1, off1) = &firm_maps[1];
    let mut rmap: Vec<u32> = (0..n_unres as u32).collect();
    let mut common = 0;
    for f in 0..nf {
        if map0[f] != u32::MAX && map1[f] != u32::MAX {
            rmap[(map1[f] + off1) as usize] = map0[f];
            common += 1;
        }
    }
    if common < 2 {
        return Err(BackendError::new(
            ErrorCode::InvalidInput,
            "split_driver",
            "fewer than two common firms",
        ));
    }
    let mut compact = vec![u32::MAX; n_unres];
    let mut next = 0_u32;
    for v in rmap.iter_mut() {
        if compact[*v as usize] == u32::MAX {
            compact[*v as usize] = next;
            next += 1;
        }
        *v = compact[*v as usize];
    }
    let rank = common - 1;
    let rt: Vec<u32> = tail.iter().map(|&a| rmap[a as usize]).collect();
    let rh: Vec<u32> = head.iter().map(|&a| rmap[a as usize]).collect();
    let restricted = LaplacianSolver::new(next as usize, &rt, &rh, options.tolerance)?;
    let solver = LaplacianSolver::new(n_unres, &tail, &head, options.tolerance)?;
    let target = Target::Equality {
        restricted: Box::new(restricted),
        map: rmap,
        rank,
    };
    let ctx = KernelContext {
        tail: &tail,
        head: &head,
        solver: &solver,
        target: &target,
    };
    let graph = MoverGraph::new(n_unres, tail.clone(), head.clone())?;
    let (paths, _) = build_predictions(&graph, &options)?;
    let plan = SplitPlan::build(
        &ctx,
        &paths,
        PlanOptions {
            rule: options.rule,
            ..PlanOptions::default()
        },
    )?;
    let trace: f64 = plan.b_diag.iter().sum::<f64>() * rank as f64;
    let trace_error = (trace - rank as f64).abs();
    let bulk = match options.bulk {
        BulkMode::SignedStrata { draws, seed } => BulkMode::SignedStrata {
            draws,
            seed: seed ^ 0x7E57,
        },
        other => other,
    };
    let mut result = plan.evaluate(&ctx, &paths, &dy, bulk)?;
    result.solves += plan.solves;
    result.pcg_iterations += plan.pcg_iterations;
    result.timings.frame = plan.timings.frame;
    result.timings.rows = plan.timings.rows;
    let test = restriction_test(&result, rank, options.alpha);
    let mut keep = vec![false; w.dy.len()];
    for &r in &rows {
        keep[r] = true;
    }
    Ok(TestOutput {
        test,
        rank: RestrictionRank {
            submitted_rows: rank,
            rank,
            max_component_imbalance: 0.0,
        },
        trace_error,
        common_firms: common,
        sample: SampleSummary {
            movers: tail.len(),
            stayers: 0,
            firms: n_unres,
            person_years: 0.0,
        },
        paths: paths.telemetry.clone(),
        keep,
        result,
        seconds: start.elapsed().as_secs_f64(),
    })
}

/// Test user restrictions R psi = 0 on firm effects of the pooled connected set. Triplets are
/// (restriction row, original firm index, weight); a firm outside the set is an error.
pub fn user_restrictions(
    w: &WorkerRows<'_>,
    triplets: &[(usize, u32, f64)],
    rows: usize,
    options: DriverOptions,
) -> Result<TestOutput> {
    let start = Instant::now();
    validate(w)?;
    let (design, map) = mover_design(w, |_| true, |_, f| f, w.n_firms);
    let mut mapped = Vec::with_capacity(triplets.len());
    for &(r, f, wt) in triplets {
        let g = map.get(f as usize).copied().unwrap_or(u32::MAX);
        if g == u32::MAX {
            return Err(BackendError::new(
                ErrorCode::InvalidInput,
                "split_driver",
                format!(
                    "restriction row {r} uses firm {f} outside the leave-one-out connected set"
                ),
            ));
        }
        mapped.push((r, g as usize, wt));
    }
    let solver = LaplacianSolver::new(
        design.n_firms,
        &design.tail,
        &design.head,
        options.tolerance,
    )?;
    let graph = MoverGraph::new(design.n_firms, design.tail.clone(), design.head.clone())?;
    let (component, _) = graph.components();
    let (target, rank) = Target::low_rank(&solver, &component, &mapped, rows, 1e-10)?;
    let ctx = KernelContext {
        tail: &design.tail,
        head: &design.head,
        solver: &solver,
        target: &target,
    };
    let (paths, _) = build_predictions(&graph, &options)?;
    let plan = SplitPlan::build(
        &ctx,
        &paths,
        PlanOptions {
            rule: options.rule,
            ..PlanOptions::default()
        },
    )?;
    let trace: f64 = plan.b_diag.iter().sum::<f64>() * rank.rank as f64;
    let bulk = match options.bulk {
        BulkMode::SignedStrata { draws, seed } => BulkMode::SignedStrata {
            draws,
            seed: seed ^ 0x05E7,
        },
        other => other,
    };
    let mut result = plan.evaluate(&ctx, &paths, &design.dy, bulk)?;
    result.solves += plan.solves;
    result.pcg_iterations += plan.pcg_iterations;
    let test = restriction_test(&result, rank.rank, options.alpha);
    let mut keep = vec![false; w.dy.len()];
    for &r in &design.rows {
        keep[r] = true;
    }
    Ok(TestOutput {
        test,
        trace_error: (trace - rank.rank as f64).abs(),
        rank,
        common_firms: 0,
        sample: SampleSummary {
            movers: design.tail.len(),
            stayers: 0,
            firms: design.n_firms,
            person_years: 0.0,
        },
        paths: paths.telemetry.clone(),
        keep,
        result,
        seconds: start.elapsed().as_secs_f64(),
    })
}

/// Run `f` on a private pool of `threads` workers (the caller's global pool is untouched).
pub fn with_threads<T: Send>(threads: usize, f: impl FnOnce() -> T + Send) -> Result<T> {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads.max(1))
        .build()
        .map_err(|e| BackendError::invalid("split_driver", format!("thread pool: {e}")))?;
    Ok(pool.install(f))
}

#[cfg(test)]
mod fallback_tests {
    use super::*;

    #[test]
    fn fallback_replaces_only_nonpositive_estimates_in_kss_order() {
        let base = SplitResult {
            variance: 2.0,
            first: 3.0,
            comparator: 5.0,
            ..SplitResult::default()
        };
        let mut r = base.clone();
        assert_eq!(apply_fallback(&mut r, true), (2.0, 0));
        assert_eq!(r.variance, 2.0);
        let mut r = SplitResult {
            variance: -1.0,
            ..base.clone()
        };
        assert_eq!(apply_fallback(&mut r, true), (-1.0, 1));
        assert_eq!(r.variance, 3.0);
        let mut r = SplitResult {
            variance: 0.0,
            first: -0.5,
            ..base.clone()
        };
        assert_eq!(apply_fallback(&mut r, true), (0.0, 2));
        assert_eq!(r.variance, 5.0);
        let mut r = SplitResult {
            variance: -1.0,
            ..base
        };
        assert_eq!(apply_fallback(&mut r, false), (-1.0, 0));
        assert_eq!(r.variance, -1.0);
    }
}
