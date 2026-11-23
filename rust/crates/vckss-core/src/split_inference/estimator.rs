// SPDX-License-Identifier: MIT

//! KSS split-sample variance estimator (Lemma 5 with the supplement's six-case adjustment).
//!
//! The pair sum is evaluated through the exact decomposition
//!
//!   sum_{i != l} C~_il pi_il = sum_{i != l} C_il^2 a_i a_l + 4 (H1 a)'(H2 a)
//!                              + sum_{(i,l) in E} C~_il (pi_il - a_i a_l),
//!
//! with a_i = y_i (y_i - P1[i] y), H_s = C o P_s and E the exceptional pairs (not in case 1,
//! or one row inside the other's first prediction). The first sum is the separable bulk, the
//! second runs along the paths and the third over a design-only pair frame built from inverted
//! support lists. The dense Python reference (fevc/tools/split_inference/reference.py) checks
//! the identity term by term.

use std::collections::HashMap;
use std::time::Instant;

use rayon::prelude::*;

use super::graph::{reroute, MoverGraph, SplitPaths, WitnessStatus};
use super::kernel::KernelContext;
use crate::error::{BackendError, ErrorCode, Result};
use crate::parallel::compensated_sum;

/// Which unbiased product a pair of rows receives when several are available.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PairRule {
    /// The supplement's ordering (KSS Lemma 5 when every row has two predictions).
    Published,
    /// Kline's ordering for pairs of fully split rows (s_i x sigma_{l,-i} whenever l is on
    /// neither path of i, then the reverse, then the two avoiding single predictions, then the
    /// conservative branch); pairs involving a one-split row keep the supplement's rule.
    Mixed,
}

/// How the separable bulk sum is evaluated.
#[derive(Clone, Copy, Debug)]
pub enum BulkMode {
    /// Full rows of C (n^2 work); the reference route.
    Exact,
    /// Signed-stratum Rademacher trace estimator with `draws` draws per sign stratum.
    SignedStrata { draws: usize, seed: u64 },
}

#[derive(Clone, Copy, Debug)]
pub struct SplitOptions {
    pub bulk: BulkMode,
    /// Smallest admissible M_ii; rows below it have no leave-one-out prediction.
    pub leverage_margin: f64,
    /// Upper bound on candidate shared-support pairs (sum_k d_k^2 / 2) before giving up.
    pub max_pair_frame: u64,
}

impl Default for SplitOptions {
    fn default() -> Self {
        Self {
            bulk: BulkMode::Exact,
            leverage_margin: 1e-9,
            max_pair_frame: 200_000_000,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Timings {
    pub frame: f64,
    pub diagonal: f64,
    pub rows: f64,
    pub bulk: f64,
    pub total: f64,
}

/// Point estimate, variance estimate and the ledger of its signed terms.
#[derive(Clone, Debug, Default)]
pub struct SplitResult {
    pub theta: f64,
    pub variance: f64,
    pub first: f64,
    pub bulk: f64,
    pub bulk_mcse: f64,
    pub h_term: f64,
    pub addback: f64,
    /// Part of the add-back from the conservative sign branches (cases 4-6).
    pub addback_sign_branch: f64,
    /// 4 sum_i (Cy)_i^2 (y_i - ybar)^2, the one-application conservative comparator.
    pub comparator: f64,
    pub exceptional_pairs: usize,
    /// Ordered exceptional pairs by case (index 1..=6).
    pub case_counts: [usize; 7],
    pub missing_rows: usize,
    pub rows: usize,
    pub min_m: f64,
    pub solves: usize,
    pub pcg_iterations: usize,
    pub timings: Timings,
    pub p_diag: Vec<f64>,
    pub b_diag: Vec<f64>,
    pub cy: Vec<f64>,
}

impl SplitResult {
    /// sum of absolute signed terms divided by |V|: the cancellation diagnostic of the plan.
    pub fn cancellation(&self) -> f64 {
        let total =
            self.first.abs() + 2.0 * (self.bulk.abs() + self.h_term.abs() + self.addback.abs());
        total / self.variance.abs()
    }
}

/// Sorted copies of the supports for O(log L) membership and intersection tests.
struct Supports {
    offsets: [Vec<usize>; 2],
    sorted: [Vec<u32>; 2],
    missing: Vec<bool>,
}

impl Supports {
    fn new(paths: &SplitPaths) -> Self {
        let mut sorted = [paths.edges[0].clone(), paths.edges[1].clone()];
        for s in 0..2 {
            for i in 0..paths.rows() {
                sorted[s][paths.offsets[s][i]..paths.offsets[s][i + 1]].sort_unstable();
            }
        }
        Self {
            offsets: paths.offsets.clone(),
            sorted,
            missing: paths
                .status
                .iter()
                .map(|&s| s != WitnessStatus::Two)
                .collect(),
        }
    }

    fn get(&self, s: usize, i: usize) -> &[u32] {
        &self.sorted[s][self.offsets[s][i]..self.offsets[s][i + 1]]
    }

    fn contains(&self, s: usize, i: usize, l: usize) -> bool {
        self.get(s, i).binary_search(&(l as u32)).is_ok()
    }

    fn intersects(a: &[u32], b: &[u32]) -> bool {
        let (mut x, mut y) = (0, 0);
        while x < a.len() && y < b.len() {
            match a[x].cmp(&b[y]) {
                std::cmp::Ordering::Less => x += 1,
                std::cmp::Ordering::Greater => y += 1,
                std::cmp::Ordering::Equal => return true,
            }
        }
        false
    }

    /// Case (1-6) of the ordered pair (i, l), i != l, under `rule`.
    fn case(&self, i: usize, l: usize, rule: PairRule) -> u8 {
        if rule == PairRule::Mixed && !self.missing[i] && !self.missing[l] {
            let in_i = self.contains(0, i, l) || self.contains(1, i, l);
            let in_l = self.contains(0, l, i) || self.contains(1, l, i);
            if !in_i {
                return 2;
            }
            if !in_l {
                return 3;
            }
            let lo_i = self.get(if self.contains(0, i, l) { 1 } else { 0 }, i);
            let lo_l = self.get(if self.contains(0, l, i) { 1 } else { 0 }, l);
            return if Self::intersects(lo_i, lo_l) { 4 } else { 1 };
        }
        let in_i1 = self.contains(0, i, l);
        let in_i2 = self.contains(1, i, l);
        let in_l1 = self.contains(0, l, i);
        let in_l2 = self.contains(1, l, i);
        let qil = self.missing[i] && in_i1;
        let qli = self.missing[l] && in_l1;
        let lo_i = self.get(if in_i1 { 1 } else { 0 }, i);
        let lo_l = self.get(if in_l1 { 1 } else { 0 }, l);
        let shared = Self::intersects(lo_i, lo_l);
        if !shared && !qil && !qli {
            1
        } else if !(in_i1 || in_i2 || self.missing[i] || qli) {
            2
        } else if !(in_l1 || in_l2 || self.missing[l] || qil) {
            3
        } else if !qil {
            4
        } else if !qli {
            5
        } else {
            6
        }
    }
}

/// Design-only exceptional pair frame (unordered pairs i < l) with both ordered cases.
struct PairFrame {
    pairs: Vec<(u32, u32)>,
    cases: Vec<(u8, u8)>,
    index: HashMap<u64, u32>,
    by_first: Vec<Vec<(u32, u32)>>, // by_first[i] = [(l, pair index)] with i < l
}

fn key(i: u32, l: u32) -> u64 {
    let (a, b) = if i < l { (i, l) } else { (l, i) };
    ((a as u64) << 32) | b as u64
}

fn build_frame(
    paths: &SplitPaths,
    sup: &Supports,
    max_pairs: u64,
    rule: PairRule,
) -> Result<PairFrame> {
    let n = paths.rows();
    let n_edges = n;
    // Inverted lists: rows whose predictions use edge k.
    let mut count = vec![0_usize; n_edges + 1];
    for s in 0..2 {
        for &e in &paths.edges[s] {
            count[e as usize + 1] += 1;
        }
    }
    // Shared-support candidates: every pair of users of an edge (published rule), or only
    // pairs with at least one one-split user (mixed rule: fully split pairs need inclusions only).
    let mut q_count = vec![0_u64; n_edges + 1];
    for i in 0..n {
        if sup.missing[i] {
            for &e in sup.get(0, i) {
                q_count[e as usize + 1] += 1;
            }
        }
    }
    let frame_bound: u64 = match rule {
        PairRule::Published => count.iter().map(|&d| (d as u64) * (d as u64) / 2).sum(),
        PairRule::Mixed => count
            .iter()
            .zip(&q_count)
            .map(|(&d, &q)| (d as u64) * q)
            .sum(),
    };
    if frame_bound > max_pairs {
        return Err(BackendError::new(
            ErrorCode::InvalidInput,
            "split_frame",
            format!("shared-support pair frame {frame_bound} exceeds the budget {max_pairs}"),
        ));
    }
    for k in 0..n_edges {
        count[k + 1] += count[k];
    }
    let mut fill = count.clone();
    let mut users = vec![0_u32; count[n_edges]];
    for i in 0..n {
        for s in 0..2 {
            for &e in sup.get(s, i) {
                users[fill[e as usize]] = i as u32;
                fill[e as usize] += 1;
            }
        }
    }
    // Candidate keys: direct inclusions and shared support edges.
    let mut candidates: Vec<u64> = Vec::new();
    for i in 0..n {
        for s in 0..2 {
            for &l in sup.get(s, i) {
                candidates.push(key(i as u32, l));
            }
        }
    }
    let per_edge: Vec<Vec<u64>> = (0..n_edges)
        .into_par_iter()
        .map(|k| {
            let list = &users[count[k]..count[k + 1]];
            let mut out = Vec::new();
            for a in 0..list.len() {
                for b in a + 1..list.len() {
                    let keep = rule == PairRule::Published
                        || sup.missing[list[a] as usize]
                        || sup.missing[list[b] as usize];
                    if list[a] != list[b] && keep {
                        out.push(key(list[a], list[b]));
                    }
                }
            }
            out
        })
        .collect();
    for v in per_edge {
        candidates.extend(v);
    }
    candidates.par_sort_unstable();
    candidates.dedup();
    let classified: Vec<Option<((u32, u32), (u8, u8))>> = candidates
        .par_iter()
        .map(|&k| {
            let i = (k >> 32) as usize;
            let l = (k & 0xffff_ffff) as usize;
            let c1 = sup.case(i, l, rule);
            let c2 = sup.case(l, i, rule);
            let both_full = !sup.missing[i] && !sup.missing[l];
            let exceptional = if rule == PairRule::Mixed && both_full {
                // Default s_i a_l holds for case 2 unless the avoiding prediction of l is its second.
                c1 != 2 || sup.contains(0, l, i) || c2 != 2 || sup.contains(0, i, l)
            } else {
                c1 != 1 || c2 != 1 || sup.contains(0, i, l) || sup.contains(0, l, i)
            };
            if exceptional {
                Some(((i as u32, l as u32), (c1, c2)))
            } else {
                None
            }
        })
        .collect();
    let mut pairs = Vec::new();
    let mut cases = Vec::new();
    for (p, c) in classified.into_iter().flatten() {
        pairs.push(p);
        cases.push(c);
    }
    let mut index = HashMap::with_capacity(pairs.len());
    let mut by_first = vec![Vec::new(); n];
    for (idx, &(i, l)) in pairs.iter().enumerate() {
        index.insert(key(i, l), idx as u32);
        by_first[i as usize].push((l, idx as u32));
    }
    Ok(PairFrame {
        pairs,
        cases,
        index,
        by_first,
    })
}

/// One ordered exceptional pair's replacement product.
#[derive(Clone, Copy, Debug)]
pub struct OrderedProduct {
    pub p: u32,
    pub q: u32,
    pub case: u8,
    pub ctilde: f64,
    pub product: f64,
    pub default: f64,
}

/// Outcome-dependent residual products of every row.
struct Products {
    a1: Vec<f64>,
    a2: Vec<f64>,
    split: Vec<f64>,
    sq: Vec<f64>,
}

fn products(y: &[f64], paths: &SplitPaths, center: Option<f64>) -> Products {
    let n = y.len();
    let ybar = center.unwrap_or_else(|| compensated_sum(y) / n as f64);
    let pred = |s: usize, i: usize| -> f64 {
        let (edges, _) = paths.path(s, i);
        edges
            .iter()
            .zip(paths.weights_of(s, i))
            .map(|(&e, &w)| w * y[e as usize])
            .sum()
    };
    let mut out = Products {
        a1: vec![0.0; n],
        a2: vec![0.0; n],
        split: vec![0.0; n],
        sq: vec![0.0; n],
    };
    for i in 0..n {
        let e1 = y[i] - pred(0, i);
        let e2 = y[i] - pred(1, i);
        out.a1[i] = y[i] * e1;
        out.a2[i] = y[i] * e2;
        out.split[i] = e1 * e2;
        out.sq[i] = (y[i] - ybar) * (y[i] - ybar);
    }
    out
}

struct RowRaw {
    p_mm: f64,
    b_mm: f64,
    /// (B_ml, M_ml) for l on each prediction path of m, in path order.
    sup: [Vec<(f64, f64)>; 2],
    /// (B_ml, M_ml) for the exceptional partners frame.by_first[m].
    exc: Vec<(f64, f64)>,
    /// (B_ml, M_ml) for every l when the dense kernel is requested.
    full: Vec<(f64, f64)>,
    solves: usize,
    iterations: usize,
}

fn check_margin(m: impl Iterator<Item = f64>, margin: f64, result: &mut SplitResult) -> Result<()> {
    result.min_m = m.fold(f64::INFINITY, f64::min);
    if result.min_m <= margin {
        return Err(BackendError::new(
            ErrorCode::InvalidInput,
            "split_variance",
            format!("leverage margin violated: min M_ii = {:.3e}", result.min_m),
        ));
    }
    Ok(())
}

/// Counter-based Rademacher sign keyed by (seed, stream, draw, row): order invariant.
fn rademacher(seed: u64, stream: u64, draw: u64, row: u64) -> f64 {
    let mut z = seed
        ^ stream.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ draw.wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ row.wrapping_mul(0x94D0_49BB_1331_11EB);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    if z & 1 == 0 {
        1.0
    } else {
        -1.0
    }
}

/// Exact expected value of the split variance estimate and its sources of conservatism.
#[derive(Clone, Copy, Debug, Default)]
pub struct Expectation {
    pub truth: f64,
    pub linear: f64,
    pub expected: f64,
    /// 4 sum over one-split rows of E[(Cy)_i^2] (mu_i - b)^2.
    pub missing_slack: f64,
    /// 2 sum of C~ v v over sign-branch pairs with C~ >= 0 (their product is set to zero).
    pub sign_dropped: f64,
    /// Extra from replacing a variance by a centered square on pairs with C~ < 0.
    pub sign_widened: f64,
}

/// Design-only part of the estimator: diagonals, C on the supports, the exceptional frame
/// with its cases and C~ entries. Depends on the design and paths, not on the outcomes, so one
/// plan serves every outcome vector (Monte Carlo replications, several outcome adjustments).
#[derive(Clone, Debug)]
pub struct SplitPlan {
    pub n: usize,
    pub missing: Vec<bool>,
    pub d: Vec<f64>,
    pub p_diag: Vec<f64>,
    pub b_diag: Vec<f64>,
    pub min_m: f64,
    /// Signed C_{m,e} * sign for e on each prediction path of m, aligned with the paths CSR.
    sup_c: [Vec<f64>; 2],
    pairs: Vec<(u32, u32)>,
    cases: Vec<(u8, u8)>,
    /// Whether the leave-out prediction of (first, second) row in the pair is the second one.
    lo2: Vec<(bool, bool)>,
    ctilde: Vec<f64>,
    /// Row-major dense C when requested (small designs: Monte Carlo and references).
    dense: Option<Vec<f64>>,
    pub rule: PairRule,
    /// Cross-bank estimate of C_ii^2 for every row when the diagonals are sketched (the kernel
    /// is then not exactly hollow and the trace estimate includes sum a_i^2 C_ii^2).
    diag_c2: Option<Vec<f64>>,
    /// Two independent estimates (equal when exact) of the operator diagonal C_ii when the
    /// leave-out ratios are not exact. The first term uses the leave-own-out product
    /// sum_{l != i} C_il y_l = (Cy)_i - C_ii y_i, squared as a cross product of the two.
    diag_ab: Option<Vec<(f64, f64)>>,
    /// Whether the first term removes the own term (diagnostics can switch it off).
    pub own_term_correction: bool,
    /// Center of the squared residuals (one-path rows, sign branches); `None` is the mean of
    /// the outcomes evaluated. Replications of other conventions set it explicitly.
    pub center: Option<f64>,
    /// Center of a one-path row's first-term square when it differs from `center`.
    pub missing_center: Option<f64>,
    /// Rerouted ordered pairs: (pair index, order 0/1, rerouted row, path).
    third: Vec<(u32, u8, u32, Vec<(u32, i8)>)>,
    pub rerouted_pairs: usize,
    pub sign_branch_pairs: usize,
    pub solves: usize,
    pub pcg_iterations: usize,
    pub timings: Timings,
}

#[derive(Clone, Copy, Debug)]
pub struct PlanOptions {
    pub leverage_margin: f64,
    pub max_pair_frame: u64,
    /// Store the dense n x n kernel (refused above `dense_limit` rows).
    pub dense: bool,
    pub dense_limit: usize,
    /// Experimental: give one row of each sign-branch pair (cases 4-6) a pair-specific third
    /// prediction avoiding the other row and its leave-out support, so that the pair product
    /// is unbiased. Off by default; the published KSS rule is the reference.
    pub reroute: bool,
    pub rule: PairRule,
}

impl Default for PlanOptions {
    fn default() -> Self {
        Self {
            leverage_margin: 1e-9,
            max_pair_frame: 200_000_000,
            dense: false,
            dense_limit: 20_000,
            reroute: false,
            rule: PairRule::Published,
        }
    }
}

fn restricted_of<'a>(ctx: &'a KernelContext<'_>) -> Option<&'a super::kernel::LaplacianSolver> {
    match ctx.target {
        super::kernel::Target::Equality { restricted, .. } => Some(&**restricted),
        _ => None,
    }
}

impl SplitPlan {
    /// One pass of two solves per row (one plus a low-rank product for `LowRank`).
    pub fn build(
        ctx: &KernelContext<'_>,
        paths: &SplitPaths,
        options: PlanOptions,
    ) -> Result<Self> {
        Self::build_with_d(ctx, paths, options, None)
    }

    /// `build` with the leave-out ratios D replaced (diagnostics: exact entries of C under a
    /// projected D, isolating the leverage error from the entry error).
    pub fn build_with_d(
        ctx: &KernelContext<'_>,
        paths: &SplitPaths,
        options: PlanOptions,
        d_override: Option<&[f64]>,
    ) -> Result<Self> {
        let start = Instant::now();
        let n = ctx.n();
        if paths.rows() != n {
            return Err(BackendError::invalid("split_plan", "row counts differ"));
        }
        if paths.status.iter().any(|&s| s == WitnessStatus::None) {
            return Err(BackendError::new(
                ErrorCode::InvalidInput,
                "split_plan",
                "a mover has no leave-one-out prediction (bridge): outside the maintained design",
            ));
        }
        if options.dense && n > options.dense_limit {
            return Err(BackendError::invalid(
                "split_plan",
                "dense kernel refused above the row limit",
            ));
        }
        let mut timings = Timings::default();
        let sup = Supports::new(paths);
        let t0 = Instant::now();
        let frame = build_frame(paths, &sup, options.max_pair_frame, options.rule)?;
        timings.frame = t0.elapsed().as_secs_f64();
        let restricted = restricted_of(ctx);
        let t2 = Instant::now();
        let rows: Vec<RowRaw> = (0..n)
            .into_par_iter()
            .map_init(
                || (ctx.solver.workspace(), restricted.map(|r| r.workspace())),
                |(ws, wr), m| -> Result<RowRaw> {
                    let row = ctx.row(m, ws, wr.as_mut())?;
                    let raw = |l: usize| ctx.entries(&row, m, l);
                    let sup_entries = [0, 1].map(|s| {
                        let (edges, _) = paths.path(s, m);
                        edges.iter().map(|&e| raw(e as usize)).collect::<Vec<_>>()
                    });
                    let exc = frame.by_first[m]
                        .iter()
                        .map(|&(l, _)| raw(l as usize))
                        .collect();
                    let full = if options.dense {
                        (0..n).map(raw).collect()
                    } else {
                        Vec::new()
                    };
                    Ok(RowRaw {
                        p_mm: row.p_mm,
                        b_mm: row.b_mm,
                        sup: sup_entries,
                        exc,
                        full,
                        solves: row.solves,
                        iterations: row.iterations,
                    })
                },
            )
            .collect::<Result<_>>()?;
        timings.rows = t2.elapsed().as_secs_f64();
        let mut tmp = SplitResult::default();
        check_margin(
            rows.iter().map(|r| 1.0 - r.p_mm),
            options.leverage_margin,
            &mut tmp,
        )?;
        let p_diag: Vec<f64> = rows.iter().map(|r| r.p_mm).collect();
        let b_diag: Vec<f64> = rows.iter().map(|r| r.b_mm).collect();
        let d: Vec<f64> = match d_override {
            Some(x) => x.to_vec(),
            None => b_diag
                .iter()
                .zip(&p_diag)
                .map(|(b, p)| b / (1.0 - p))
                .collect(),
        };
        // Exact operator diagonal B_ii - D_i M_ii; zero (hollow) for the exact ratios.
        let diag_ab: Option<Vec<(f64, f64)>> = d_override.map(|_| {
            (0..n)
                .map(|i| {
                    let c = b_diag[i] - d[i] * (1.0 - p_diag[i]);
                    (c, c)
                })
                .collect()
        });
        let centry = |m: usize, l: usize, (b, mm): (f64, f64)| b - 0.5 * mm * (d[m] + d[l]);

        let per_row: Vec<([Vec<f64>; 2], Vec<(u32, f64)>)> = (0..n)
            .into_par_iter()
            .map(|m| {
                let mut cvals: [Vec<f64>; 2] = [Vec::new(), Vec::new()];
                for s in 0..2 {
                    let (edges, _) = paths.path(s, m);
                    let signs = paths.weights_of(s, m);
                    for (k, (&e, &g)) in edges.iter().zip(signs).enumerate() {
                        cvals[s].push(centry(m, e as usize, rows[m].sup[s][k]) * g);
                    }
                }
                let mut hpart = Vec::new();
                let (e0, _) = paths.path(0, m);
                let (e1, _) = paths.path(1, m);
                for (x, &ea) in e0.iter().enumerate() {
                    for (z, &eb) in e1.iter().enumerate() {
                        if let Some(&idx) = frame.index.get(&key(ea, eb)) {
                            hpart.push((idx, cvals[0][x] * cvals[1][z]));
                        }
                    }
                }
                (cvals, hpart)
            })
            .collect();
        let mut c_pair = vec![0.0; frame.pairs.len()];
        let mut h_pair = vec![0.0; frame.pairs.len()];
        for (m, r) in rows.iter().enumerate() {
            for (&(l, idx), &entry) in frame.by_first[m].iter().zip(&r.exc) {
                c_pair[idx as usize] = centry(m, l as usize, entry);
            }
        }
        for r in &per_row {
            for &(idx, value) in &r.1 {
                h_pair[idx as usize] += value;
            }
        }
        let ctilde: Vec<f64> = c_pair
            .iter()
            .zip(&h_pair)
            .map(|(c, h)| c * c + 2.0 * h)
            .collect();
        let lo2 = frame
            .pairs
            .iter()
            .map(|&(i, l)| {
                (
                    sup.contains(0, i as usize, l as usize),
                    sup.contains(0, l as usize, i as usize),
                )
            })
            .collect();
        let mut sup_c = [
            Vec::with_capacity(paths.edges[0].len()),
            Vec::with_capacity(paths.edges[1].len()),
        ];
        for r in &per_row {
            for s in 0..2 {
                sup_c[s].extend_from_slice(&r.0[s]);
            }
        }
        let dense = if options.dense {
            let mut c = vec![0.0; n * n];
            for (m, r) in rows.iter().enumerate() {
                for l in 0..n {
                    if l != m {
                        c[m * n + l] = centry(m, l, r.full[l]);
                    }
                }
            }
            // Symmetrize: C is symmetric exactly; the two triangles differ only by solver error.
            for m in 0..n {
                for l in m + 1..n {
                    let v = 0.5 * (c[m * n + l] + c[l * n + m]);
                    c[m * n + l] = v;
                    c[l * n + m] = v;
                }
            }
            Some(c)
        } else {
            None
        };
        let mut sign_branch_pairs = 0;
        for &(c1, c2) in &frame.cases {
            sign_branch_pairs += (c1 >= 4) as usize + (c2 >= 4) as usize;
        }
        let third = if options.reroute {
            third_predictions(ctx, &frame, &sup, n)?
        } else {
            Vec::new()
        };
        let rerouted_pairs = third.len();
        timings.total = start.elapsed().as_secs_f64();
        Ok(Self {
            diag_c2: diag_ab
                .as_ref()
                .map(|v| v.iter().map(|(a, b)| a * b).collect()),
            diag_ab,
            own_term_correction: true,
            center: None,
            missing_center: None,
            rule: options.rule,
            third,
            rerouted_pairs,
            sign_branch_pairs,
            n,
            missing: sup.missing.clone(),
            d,
            p_diag,
            b_diag,
            min_m: tmp.min_m,
            sup_c,
            pairs: frame.pairs,
            cases: frame.cases,
            lo2,
            ctilde,
            dense,
            solves: rows.iter().map(|r| r.solves).sum(),
            pcg_iterations: rows.iter().map(|r| r.iterations).sum(),
            timings,
        })
    }

    /// Exact expectation of the estimate for known means and variances with a fixed center b
    /// (the estimator uses the sample mean; the difference is O(V/n)). Requires the dense
    /// kernel. Returns the true variance and the two sources of conservatism:
    /// E[V] = V + missing_slack + sign_slack (KSS supplement, Lemma 3.1).
    pub fn expectation(
        &self,
        paths: &SplitPaths,
        mu: &[f64],
        v: &[f64],
        b: f64,
    ) -> Option<Expectation> {
        let c = self.dense.as_deref()?;
        let n = self.n;
        let mut cm = vec![0.0; n];
        let mut second = vec![0.0; n];
        let mut quad = Vec::with_capacity(n);
        for i in 0..n {
            let row = &c[i * n..(i + 1) * n];
            cm[i] = row.iter().zip(mu).map(|(x, z)| x * z).sum();
            let q: f64 = row.iter().zip(v).map(|(x, z)| x * x * z).sum();
            second[i] = cm[i] * cm[i] + q;
            quad.push(2.0 * q * v[i]);
        }
        let linear: f64 = (0..n).map(|i| 4.0 * cm[i] * cm[i] * v[i]).sum();
        let truth = linear + compensated_sum(&quad);
        let missing_slack: f64 = (0..n)
            .filter(|&i| self.missing[i])
            .map(|i| 4.0 * second[i] * (mu[i] - b) * (mu[i] - b))
            .sum();
        let sq = |i: usize| v[i] + (mu[i] - b) * (mu[i] - b);
        let (mut dropped, mut widened) = (0.0, 0.0);
        let rerouted: std::collections::HashSet<(u32, u8)> =
            self.third.iter().map(|t| (t.0, t.1)).collect();
        for (idx, &(i, l)) in self.pairs.iter().enumerate() {
            let (i, l) = (i as usize, l as usize);
            let ct = self.ctilde[idx];
            let (c1, c2) = self.cases[idx];
            for (order, (case, p, q)) in [(c1, i, l), (c2, l, i)].into_iter().enumerate() {
                if case < 4 || rerouted.contains(&(idx as u32, order as u8)) {
                    continue;
                }
                if ct >= 0.0 {
                    dropped += 2.0 * ct * v[p] * v[q];
                } else {
                    let e = match case {
                        4 => v[p] * sq(q),
                        5 => sq(p) * v[q],
                        _ => sq(p) * sq(q),
                    };
                    widened += 2.0 * ct * (v[p] * v[q] - e);
                }
            }
        }
        let _ = paths;
        Some(Expectation {
            truth,
            linear,
            expected: truth + missing_slack + dropped + widened,
            missing_slack,
            sign_dropped: dropped,
            sign_widened: widened,
        })
    }

    /// Each ordered exceptional pair (p, q) with its case, C~ and the product replacing the
    /// default a_p a_q (unrerouted). One function serves `evaluate` and the diagnostics.
    fn ordered_products(&self, pr: &Products, a: &[f64]) -> Vec<OrderedProduct> {
        let mut out = Vec::with_capacity(2 * self.pairs.len());
        for (idx, &(i, l)) in self.pairs.iter().enumerate() {
            let (i, l) = (i as usize, l as usize);
            let ct = self.ctilde[idx];
            let (c1, c2) = self.cases[idx];
            let (li, ll) = self.lo2[idx];
            let lo_i = if li { pr.a2[i] } else { pr.a1[i] };
            let lo_l = if ll { pr.a2[l] } else { pr.a1[l] };
            let neg = ct < 0.0;
            // Ordered (i, l) then (l, i); lo values are sigma^2_{i,-l} and sigma^2_{l,-i}.
            for (p, q, case, lp, lq) in [(i, l, c1, lo_i, lo_l), (l, i, c2, lo_l, lo_i)] {
                let (sp, sq, sqp, sqq) = (pr.split[p], pr.split[q], pr.sq[p], pr.sq[q]);
                let product = match case {
                    1 => lp * lq,
                    2 => sp * lq,
                    3 => lp * sq,
                    4 if neg => lp * sqq,
                    5 if neg => sqp * lq,
                    6 if neg => sqp * sqq,
                    _ => 0.0,
                };
                let default = match self.rule {
                    PairRule::Mixed if !self.missing[i] && !self.missing[l] => sp * a[q],
                    _ => a[p] * a[q],
                };
                out.push(OrderedProduct {
                    p: p as u32,
                    q: q as u32,
                    case,
                    ctilde: ct,
                    product,
                    default,
                });
            }
        }
        out
    }

    /// Ordered exceptional-pair products for one outcome (diagnostics and replications).
    pub fn pair_products(&self, paths: &SplitPaths, y: &[f64]) -> Vec<OrderedProduct> {
        let pr = products(y, paths, self.center);
        self.ordered_products(&pr, &pr.a1)
    }

    pub fn exceptional_pairs(&self) -> usize {
        self.pairs.len()
    }

    /// The variance product of each row as in the first term: the cross-fit product
    /// (y_i - yhat_i1)(y_i - yhat_i2) with two predictions, the centered square with one.
    pub fn row_variances(&self, paths: &SplitPaths, y: &[f64]) -> Vec<f64> {
        let pr = products(y, paths, self.center);
        (0..self.n)
            .map(|i| {
                if self.missing[i] {
                    self.missing_center
                        .map_or(pr.sq[i], |c| (y[i] - c) * (y[i] - c))
                } else {
                    pr.split[i]
                }
            })
            .collect()
    }

    /// The exceptional frame: unordered pairs (i < l), their ordered cases and C~_il.
    pub fn frame(&self) -> (&[(u32, u32)], &[(u8, u8)], &[f64]) {
        (&self.pairs, &self.cases, &self.ctilde)
    }

    pub fn dense_kernel(&self) -> Option<&[f64]> {
        self.dense.as_deref()
    }

    /// Evaluate the point estimate and its split variance for one outcome vector.
    pub fn evaluate(
        &self,
        ctx: &KernelContext<'_>,
        paths: &SplitPaths,
        y: &[f64],
        bulk: BulkMode,
    ) -> Result<SplitResult> {
        let start = Instant::now();
        let n = self.n;
        if y.len() != n {
            return Err(BackendError::invalid(
                "split_variance",
                "outcome length differs",
            ));
        }
        let mut result = SplitResult {
            rows: n,
            ..SplitResult::default()
        };
        result.missing_rows = self.missing.iter().filter(|&&q| q).count();
        result.exceptional_pairs = self.pairs.len();
        result.min_m = self.min_m;
        let pr = products(y, paths, self.center);
        let a = &pr.a1;
        // Separable default product as (outer, inner) weight pairs: sum_{i != l} C~_il x_i z_l.
        let weights: Vec<(Vec<f64>, Vec<f64>)> = match self.rule {
            PairRule::Published => vec![(a.clone(), a.clone())],
            PairRule::Mixed => {
                let g: Vec<f64> = (0..n)
                    .map(|i| if self.missing[i] { a[i] } else { pr.split[i] })
                    .collect();
                let fa: Vec<f64> = (0..n)
                    .map(|i| if self.missing[i] { 0.0 } else { a[i] })
                    .collect();
                let qa: Vec<f64> = (0..n)
                    .map(|i| if self.missing[i] { a[i] } else { 0.0 })
                    .collect();
                let mut w = vec![(g, fa)];
                if qa.iter().any(|&x| x != 0.0) {
                    w.push((a.clone(), qa));
                }
                w
            }
        };
        let restricted = restricted_of(ctx);
        let t3 = Instant::now();
        let cy: Vec<f64> = match (&self.dense, bulk) {
            (Some(c), _) => {
                let (cy, bulk_rows): (Vec<f64>, Vec<f64>) = (0..n)
                    .into_par_iter()
                    .map(|m| {
                        let row = &c[m * n..(m + 1) * n];
                        let cy: Vec<f64> = row.iter().zip(y).map(|(x, z)| x * z).collect();
                        let bk: f64 = weights
                            .iter()
                            .map(|(outer, inner)| {
                                let t: Vec<f64> =
                                    row.iter().zip(inner).map(|(x, z)| x * x * z).collect();
                                compensated_sum(&t) * outer[m]
                            })
                            .sum();
                        (compensated_sum(&cy), bk)
                    })
                    .unzip();
                if matches!(bulk, BulkMode::Exact) {
                    result.bulk = compensated_sum(&bulk_rows);
                }
                cy
            }
            (None, BulkMode::Exact) => {
                let (cy, bk, solves) = exact_rows(ctx, &self.d, y, &weights, restricted)?;
                result.bulk = bk.iter().sum();
                result.solves += solves;
                cy
            }
            (None, _) => {
                let mut wr = restricted.map(|r| r.workspace());
                let mut ws = ctx.solver.workspace();
                result.solves += 3;
                ctx.apply_c(y, &self.d, &mut ws, wr.as_mut())?
            }
        };
        if let BulkMode::SignedStrata { draws, seed } = bulk {
            let (mut mean, mut var) = (0.0, 0.0);
            for (w, (outer, inner)) in weights.iter().enumerate() {
                let stream_seed = seed ^ (w as u64).wrapping_mul(0xA24B_AED4_963E_E407);
                // The second weight pair has a one-split inner weight (about a tenth of the
                // rows); a quarter of the draws keeps its MCSE small relative to the first.
                let draws = if w == 0 { draws } else { (draws / 4).max(2) };
                let (m, mcse, solves) = match &self.dense {
                    Some(c) => signed_strata_dense(c, n, outer, inner, draws, stream_seed),
                    None => {
                        signed_strata(ctx, outer, inner, &self.d, draws, stream_seed, restricted)?
                    }
                };
                mean += m;
                var += mcse * mcse;
                result.solves += solves;
            }
            result.bulk = mean;
            result.bulk_mcse = var.sqrt();
        }
        if let Some(c2) = &self.diag_c2 {
            let diag: Vec<f64> = (0..n)
                .map(|i| c2[i] * weights.iter().map(|(o, z)| o[i] * z[i]).sum::<f64>())
                .collect();
            result.bulk -= compensated_sum(&diag);
        }
        result.timings.bulk = t3.elapsed().as_secs_f64();
        // sum_{i,l} 2 (H1'H2 + H2'H1)_il x_i z_l = 2 [(H1 x).(H2 z) + (H2 x).(H1 z)].
        let mut h = vec![0.0; n];
        for m in 0..n {
            let hv = |s: usize, v: &[f64]| -> f64 {
                let (b, e) = (paths.offsets[s][m], paths.offsets[s][m + 1]);
                (b..e)
                    .map(|k| self.sup_c[s][k] * v[paths.edges[s][k] as usize])
                    .sum()
            };
            h[m] = weights
                .iter()
                .map(|(x, z)| 2.0 * (hv(0, x) * hv(1, z) + hv(1, x) * hv(0, z)))
                .sum();
        }
        result.h_term = compensated_sum(&h);

        let mut add = Vec::with_capacity(2 * self.pairs.len());
        let mut add_sign = Vec::new();
        for t in self.ordered_products(&pr, a) {
            result.case_counts[t.case as usize] += 1;
            add.push(t.ctilde * (t.product - t.default));
            if t.case >= 4 {
                add_sign.push(t.ctilde * t.product);
            }
        }
        // Rerouted pairs replace their conservative product by an unbiased one.
        for (idx, order, row, path) in &self.third {
            let idx = *idx as usize;
            let (i, l) = self.pairs[idx];
            let (i, l) = (i as usize, l as usize);
            let (p, q) = if *order == 0 { (i, l) } else { (l, i) };
            let case = if *order == 0 {
                self.cases[idx].0
            } else {
                self.cases[idx].1
            };
            let ct = self.ctilde[idx];
            let row = *row as usize;
            let other = if row == p { q } else { p };
            let (li, ll) = self.lo2[idx];
            let lo_of = |r: usize| -> f64 {
                let use2 = if r == i { li } else { ll };
                if use2 {
                    pr.a2[r]
                } else {
                    pr.a1[r]
                }
            };
            let pred: f64 = path.iter().map(|&(e, g)| g as f64 * y[e as usize]).sum();
            let s3 = y[row] * (y[row] - pred);
            let neg = ct < 0.0;
            let old = match case {
                4 if neg => lo_of(p) * pr.sq[q],
                5 if neg => pr.sq[p] * lo_of(q),
                6 if neg => pr.sq[p] * pr.sq[q],
                _ => 0.0,
            };
            let new = lo_of(other) * s3;
            add.push(ct * (new - old));
            add_sign.push(ct * (new - old));
        }
        result.addback = compensated_sum(&add);
        result.addback_sign_branch = compensated_sum(&add_sign);

        // (Cy)_i^2 with the own term removed: (cy - a y)(cy - b y) for two independent
        // estimates a, b of C_ii (exact and equal when the ratios are exact; absent if hollow).
        let cy2: Vec<f64> = (0..n)
            .map(|i| match (&self.diag_ab, self.own_term_correction) {
                (Some(ab), true) => (cy[i] - ab[i].0 * y[i]) * (cy[i] - ab[i].1 * y[i]),
                _ => cy[i] * cy[i],
            })
            .collect();
        let first: Vec<f64> = (0..n)
            .map(|i| {
                4.0 * cy2[i]
                    * if self.missing[i] {
                        self.missing_center
                            .map_or(pr.sq[i], |c| (y[i] - c) * (y[i] - c))
                    } else {
                        pr.split[i]
                    }
            })
            .collect();
        result.first = compensated_sum(&first);
        let comp: Vec<f64> = (0..n).map(|i| 4.0 * cy2[i] * pr.sq[i]).collect();
        result.comparator = compensated_sum(&comp);
        let theta: Vec<f64> = (0..n).map(|i| y[i] * cy[i]).collect();
        result.theta = compensated_sum(&theta);
        result.variance = result.first - 2.0 * (result.bulk + result.h_term + result.addback);
        result.p_diag = self.p_diag.clone();
        result.b_diag = self.b_diag.clone();
        result.cy = cy;
        result.timings.total = start.elapsed().as_secs_f64();
        Ok(result)
    }
}

/// Streaming exact rows: Cy and sum_{m != l} a_m a_l C_ml^2 from full rows (2 solves per row).
fn exact_rows(
    ctx: &KernelContext<'_>,
    d: &[f64],
    y: &[f64],
    weights: &[(Vec<f64>, Vec<f64>)],
    restricted: Option<&super::kernel::LaplacianSolver>,
) -> Result<(Vec<f64>, Vec<f64>, usize)> {
    let n = y.len();
    let out: Vec<(f64, Vec<f64>, usize)> = (0..n)
        .into_par_iter()
        .map_init(
            || (ctx.solver.workspace(), restricted.map(|r| r.workspace())),
            |(ws, wr), m| -> Result<(f64, Vec<f64>, usize)> {
                let row = ctx.row(m, ws, wr.as_mut())?;
                let mut cy = Vec::with_capacity(n);
                let mut c2 = Vec::with_capacity(n);
                for l in 0..n {
                    let v = if l == m {
                        0.0
                    } else {
                        let (b, mm) = ctx.entries(&row, m, l);
                        b - 0.5 * mm * (d[m] + d[l])
                    };
                    cy.push(v * y[l]);
                    c2.push(v * v);
                }
                let bk: Vec<f64> = weights
                    .iter()
                    .map(|(outer, inner)| {
                        let t: Vec<f64> = c2.iter().zip(inner).map(|(x, z)| x * z).collect();
                        compensated_sum(&t) * outer[m]
                    })
                    .collect();
                Ok((compensated_sum(&cy), bk, row.solves))
            },
        )
        .collect::<Result<_>>()?;
    let forms: Vec<f64> = (0..weights.len())
        .map(|w| compensated_sum(&out.iter().map(|x| x.1[w]).collect::<Vec<f64>>()))
        .collect();
    Ok((
        out.iter().map(|x| x.0).collect(),
        forms,
        out.iter().map(|x| x.2).sum(),
    ))
}

/// Exact C y and the pair forms sum_{i != l} C_il^2 outer_i inner_l, one per weight pair, in a
/// single pass over the rows of C (diagnostics and infeasible benchmarks).
pub fn exact_pair_forms(
    ctx: &KernelContext<'_>,
    d: &[f64],
    y: &[f64],
    weights: &[(Vec<f64>, Vec<f64>)],
) -> Result<(Vec<f64>, Vec<f64>)> {
    let (cy, forms, _) = exact_rows(ctx, d, y, weights, restricted_of(ctx))?;
    Ok((cy, forms))
}

/// Signed-stratum estimator on a dense kernel (Monte Carlo of the randomized route).
fn signed_strata_dense(
    c: &[f64],
    n: usize,
    outer: &[f64],
    inner: &[f64],
    draws: usize,
    seed: u64,
) -> (f64, f64, usize) {
    let a = outer;
    let mut mean = 0.0;
    let mut var = 0.0;
    for stratum in 0..2_u64 {
        let scale: Vec<f64> = inner
            .iter()
            .map(|&x| {
                if stratum == 0 {
                    x.max(0.0).sqrt()
                } else {
                    (-x).max(0.0).sqrt()
                }
            })
            .collect();
        let vals: Vec<f64> = (0..draws)
            .into_par_iter()
            .map(|r| {
                let v: Vec<f64> = (0..n)
                    .map(|i| scale[i] * rademacher(seed, stratum, r as u64, i as u64))
                    .collect();
                let terms: Vec<f64> = (0..n)
                    .map(|m| {
                        let u: f64 = c[m * n..(m + 1) * n]
                            .iter()
                            .zip(&v)
                            .map(|(x, z)| x * z)
                            .sum();
                        a[m] * u * u
                    })
                    .collect();
                if stratum == 0 {
                    compensated_sum(&terms)
                } else {
                    -compensated_sum(&terms)
                }
            })
            .collect();
        let m = compensated_sum(&vals) / draws as f64;
        let v = if draws > 1 {
            vals.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / (draws - 1) as f64
        } else {
            f64::NAN
        };
        mean += m;
        var += v / draws as f64;
    }
    (mean, var.sqrt(), 0)
}

/// Split-sample variance of y'Cy for the kernel of `ctx`, with certified `paths`.
pub fn split_variance(
    ctx: &KernelContext<'_>,
    paths: &SplitPaths,
    y: &[f64],
    options: SplitOptions,
) -> Result<SplitResult> {
    let start = Instant::now();
    let plan = SplitPlan::build(
        ctx,
        paths,
        PlanOptions {
            leverage_margin: options.leverage_margin,
            max_pair_frame: options.max_pair_frame,
            ..PlanOptions::default()
        },
    )?;
    let mut r = plan.evaluate(ctx, paths, y, options.bulk)?;
    r.solves += plan.solves;
    r.pcg_iterations += plan.pcg_iterations;
    r.timings.frame = plan.timings.frame;
    r.timings.rows = plan.timings.rows;
    r.timings.total = start.elapsed().as_secs_f64();
    Ok(r)
}

/// Signed-stratum trace estimate of sum_{i,l} a_i a_l C_il^2 with its numerical MCSE.
fn signed_strata(
    ctx: &KernelContext<'_>,
    a: &[f64],
    inner: &[f64],
    d: &[f64],
    draws: usize,
    seed: u64,
    restricted: Option<&super::kernel::LaplacianSolver>,
) -> Result<(f64, f64, usize)> {
    let n = a.len();
    // Draws scale by the square roots of the inner weight's sign parts; a is the outer weight.
    let sp: Vec<f64> = inner.iter().map(|&x| x.max(0.0).sqrt()).collect();
    let sm: Vec<f64> = inner.iter().map(|&x| (-x).max(0.0).sqrt()).collect();
    let tasks: Vec<(usize, usize)> = (0..draws).flat_map(|r| [(0, r), (1, r)]).collect();
    let values: Vec<f64> = tasks
        .par_iter()
        .map_init(
            || (ctx.solver.workspace(), restricted.map(|r| r.workspace())),
            |(ws, wr), &(stratum, r)| -> Result<f64> {
                let scale = if stratum == 0 { &sp } else { &sm };
                if scale.iter().all(|&x| x == 0.0) {
                    return Ok(0.0);
                }
                let v: Vec<f64> = (0..n)
                    .map(|i| scale[i] * rademacher(seed, stratum as u64, r as u64, i as u64))
                    .collect();
                let u = ctx.apply_c(&v, d, ws, wr.as_mut())?;
                let terms: Vec<f64> = (0..n).map(|i| a[i] * u[i] * u[i]).collect();
                let sign = if stratum == 0 { 1.0 } else { -1.0 };
                Ok(sign * compensated_sum(&terms))
            },
        )
        .collect::<Result<_>>()?;
    let mut mean = 0.0;
    let mut var = 0.0;
    for stratum in 0..2 {
        let vals: Vec<f64> = values.iter().skip(stratum).step_by(2).copied().collect();
        let m = compensated_sum(&vals) / draws as f64;
        let v = if draws > 1 {
            vals.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / (draws - 1) as f64
        } else {
            f64::NAN
        };
        mean += m;
        var += v / draws as f64;
    }
    Ok((mean, var.sqrt(), 2 * draws * 3))
}

/// Point estimate y'Cy with exact diagonals and no inference: the matched T0 route.
#[derive(Clone, Debug, Default)]
pub struct PointResult {
    pub theta: f64,
    pub min_m: f64,
    pub solves: usize,
    pub pcg_iterations: usize,
    pub seconds: f64,
    /// Diagonals behind the estimate: P (or P_bar), B and the leave-out ratio D.
    pub p_diag: Vec<f64>,
    pub b_diag: Vec<f64>,
    pub d: Vec<f64>,
}

pub fn point_estimate(
    ctx: &KernelContext<'_>,
    y: &[f64],
    leverage_margin: f64,
) -> Result<PointResult> {
    let start = Instant::now();
    let n = ctx.n();
    let restricted = match ctx.target {
        super::kernel::Target::Equality { restricted, .. } => Some(&**restricted),
        _ => None,
    };
    let diag: Vec<(f64, f64, usize)> = (0..n)
        .into_par_iter()
        .map_init(
            || (ctx.solver.workspace(), restricted.map(|r| r.workspace())),
            |(ws, wr), m| ctx.diagonal(m, ws, wr.as_mut()),
        )
        .collect::<Result<_>>()?;
    let mut tmp = SplitResult::default();
    check_margin(diag.iter().map(|x| 1.0 - x.0), leverage_margin, &mut tmp)?;
    let d: Vec<f64> = diag.iter().map(|x| x.1 / (1.0 - x.0)).collect();
    let mut ws = ctx.solver.workspace();
    let mut wr = restricted.map(|r| r.workspace());
    let cy = ctx.apply_c(y, &d, &mut ws, wr.as_mut())?;
    let p_diag: Vec<f64> = diag.iter().map(|x| x.0).collect();
    let b_diag: Vec<f64> = diag.iter().map(|x| x.1).collect();
    let theta: Vec<f64> = y.iter().zip(&cy).map(|(a, b)| a * b).collect();
    let per_row = match ctx.target {
        super::kernel::Target::Equality { .. } => 2,
        _ => 1,
    };
    Ok(PointResult {
        theta: compensated_sum(&theta),
        min_m: tmp.min_m,
        solves: per_row * n + 3,
        pcg_iterations: diag.iter().map(|x| x.2).sum(),
        seconds: start.elapsed().as_secs_f64(),
        p_diag,
        b_diag,
        d,
    })
}

/// Pair-specific third predictions for sign-branch pairs (experimental; see PlanOptions).
///
/// For the ordered pair (i, l) the product sigma^2_{i,-l} sigma3^2_{l,-i} is unbiased for
/// v_i v_l when the third prediction of l avoids l, i and the leave-out support of i; the
/// roles are tried in that order, then exchanged. Pairs without such a path keep the rule.
fn third_predictions(
    ctx: &KernelContext<'_>,
    frame: &PairFrame,
    sup: &Supports,
    n: usize,
) -> Result<Vec<(u32, u8, u32, Vec<(u32, i8)>)>> {
    let graph = MoverGraph::new(ctx.solver.n_firms(), ctx.tail.to_vec(), ctx.head.to_vec())?;
    let mut jobs = Vec::new();
    for (idx, (&(i, l), &(c1, c2))) in frame.pairs.iter().zip(&frame.cases).enumerate() {
        if c1 >= 4 {
            jobs.push((idx as u32, 0_u8, i, l));
        }
        if c2 >= 4 {
            jobs.push((idx as u32, 1_u8, l, i));
        }
    }
    let j = ctx.solver.n_firms();
    let found: Vec<Option<(u32, u8, u32, Vec<(u32, i8)>)>> = jobs
        .par_iter()
        .map_init(
            || {
                (
                    vec![0_u32; n],
                    vec![0_u32; j],
                    vec![(0_u32, 0_u32); j],
                    0_u32,
                )
            },
            |(banned, node_stamp, parent, epoch), &(idx, order, i, l)| {
                for (row, other) in [(l, i), (i, l)] {
                    let (row_u, other_u) = (row as usize, other as usize);
                    let other_in_first = sup.contains(0, other_u, row_u);
                    if sup.missing[other_u] && other_in_first {
                        continue; // the other row has no prediction excluding `row`
                    }
                    *epoch += 1;
                    let stamp = *epoch;
                    for &e in sup.get(if other_in_first { 1 } else { 0 }, other_u) {
                        banned[e as usize] = stamp;
                    }
                    banned[other_u] = stamp;
                    if let Some(path) =
                        reroute(&graph, row, banned, stamp, node_stamp, parent, stamp)
                    {
                        return Some((idx, order, row, path));
                    }
                }
                None
            },
        )
        .collect();
    Ok(found.into_iter().flatten().collect())
}

/// Options of the sketched (random-projection) plan.
#[derive(Clone, Copy, Debug)]
pub struct SketchOptions {
    /// Probes of the leverage bank (the point estimate's JLA bank).
    pub diagonal_probes: usize,
    /// Probes of each of the two independent entry banks; zero takes the two entry banks
    /// from the halves of the diagonal bank (no extra solves; entries then share probes with
    /// the leverages, so products are unbiased only given the diagonals' own probe error).
    pub entry_probes: usize,
    pub seed: u64,
    /// Rows whose paired residual share M_bar is at or below this value get exact leverages
    /// (zero disables); the matched point estimate uses the same rule.
    pub refine_sd: f64,
}

/// Leverages from a JL bank with FEVC's paired projection treatment
/// (docs/JLA_FINITE_PROJECTION.md): U = (Pq)_i^2 and V = (Mq)_i^2 from the same probes,
/// M_bar = M_hat / (P_hat + M_hat), and the second-order finite-projection multiplier
/// 1 - V_i / M_bar^2 + B_i / M_bar on the leave-out ratio, so D_i = B_hat_ii / M_bar times it.
/// M_bar is always in (0, 1). Rows with M_bar at or below `refine_below` get exact leverages.
/// Returns (P_bar, B_hat, D, refined).
fn sketched_diagonals(
    ctx: &KernelContext<'_>,
    bank: &Bank,
    refine_below: f64,
) -> Result<(Vec<f64>, Vec<f64>, Vec<f64>, usize)> {
    let n = ctx.n();
    let (k, w, o) = (bank.k, bank.stride, bank.offset);
    let rk = k as f64;
    let restricted = restricted_of(ctx);
    let out: Vec<(f64, f64, f64, bool)> = (0..n)
        .into_par_iter()
        .map_init(
            || (ctx.solver.workspace(), restricted.map(|r| r.workspace())),
            |(ws, wr), m| -> Result<(f64, f64, f64, bool)> {
                let (h, t) = (ctx.head[m] as usize * w + o, ctx.tail[m] as usize * w + o);
                let (mut su, mut sv, mut suu, mut svv, mut suv, mut sb) =
                    (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
                for q in 0..k {
                    let pq = bank.zp[h + q] - bank.zp[t + q];
                    let r = gaussian(bank.seed, 2 * bank.stream, (o + q) as u64, m as u64);
                    let (u, v) = (pq * pq, (r - pq) * (r - pq));
                    su += u;
                    sv += v;
                    suu += u * u;
                    svv += v * v;
                    suv += u * v;
                    let bq = bank.zb[h + q] - bank.zb[t + q];
                    sb += bq * bq;
                }
                let (ph, mh, bh) = (su / rk, sv / rk, sb / rk);
                let mbar = mh / (ph + mh);
                let pbar = 1.0 - mbar;
                if mbar <= refine_below {
                    let (pe, be, _) = ctx.diagonal(m, ws, wr.as_mut())?;
                    return Ok((pe, be, be / (1.0 - pe), true));
                }
                let (mpp, mmm, mpm) = (suu / rk, svv / rk, suv / rk);
                let bias = (mbar * mpp - pbar * mmm + (mbar - pbar) * mpm) / rk;
                let var = (mbar * mbar * mpp + pbar * pbar * mmm - 2.0 * pbar * mbar * mpm) / rk;
                let multiplier = 1.0 - var / (mbar * mbar) + bias / mbar;
                Ok((pbar, bh, bh / mbar * multiplier, false))
            },
        )
        .collect::<Result<_>>()?;
    let refined = out.iter().filter(|x| x.3).count();
    Ok((
        out.iter().map(|x| x.0).collect(),
        out.iter().map(|x| x.1).collect(),
        out.iter().map(|x| x.2).collect(),
        refined,
    ))
}

/// Counter-based standard normal keyed by (seed, stream, probe, index).
fn gaussian(seed: u64, stream: u64, probe: u64, index: u64) -> f64 {
    let bits = |salt: u64| {
        let mut z = seed
            ^ stream.wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ probe.wrapping_mul(0xBF58_476D_1CE4_E5B9)
            ^ index.wrapping_mul(0x94D0_49BB_1331_11EB)
            ^ salt;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((z >> 11) as f64 + 0.5) / (1_u64 << 53) as f64
    };
    let (u, v) = (bits(0x51A7), bits(0xC0DE));
    (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
}

/// One JL bank for the firm-variance target: z_P = S^+ X' r and z_B = S^+ Phi' g per probe,
/// stored firm-major (J x k) so that x_m' z for all probes is a contiguous difference.
struct Bank {
    k: usize,
    zp: std::sync::Arc<Vec<f64>>,
    zb: std::sync::Arc<Vec<f64>>,
    /// Row stride of the shared storage and first probe of this bank (halves are views).
    stride: usize,
    offset: usize,
    seed: u64,
    stream: u64,
}

impl Bank {
    fn build(ctx: &KernelContext<'_>, k: usize, seed: u64, stream: u64) -> Result<Self> {
        let (mass, total) = match ctx.target {
            super::kernel::Target::FirmVariance { mass, total, .. } => (mass, *total),
            _ => {
                return Err(BackendError::invalid(
                    "split_sketch",
                    "the sketched route supports the firm-variance target only",
                ))
            }
        };
        let j = ctx.solver.n_firms();
        let n = ctx.n();
        let cols: Vec<(Vec<f64>, Vec<f64>)> = (0..k)
            .into_par_iter()
            .map_init(
                || ctx.solver.workspace(),
                |ws, q| -> Result<(Vec<f64>, Vec<f64>)> {
                    let r: Vec<f64> = (0..n)
                        .map(|i| gaussian(seed, 2 * stream, q as u64, i as u64))
                        .collect();
                    let rhs = super::kernel::apply_xt(ctx.tail, ctx.head, &r, j);
                    let (zp, _) = ctx.solver.solve(&rhs, ws)?;
                    // Phi' g with g ~ N(0, I_N): N^{-1/2} (sqrt(n) xi - n sum(sqrt(n) xi) / N).
                    let xi: Vec<f64> = (0..j)
                        .map(|f| {
                            mass[f].sqrt() * gaussian(seed, 2 * stream + 1, q as u64, f as u64)
                        })
                        .collect();
                    let sum: f64 = xi.iter().sum();
                    let scale = total.sqrt().recip();
                    let mut rhs_b: Vec<f64> = (0..j)
                        .map(|f| scale * (xi[f] - mass[f] * sum / total))
                        .collect();
                    // Deflated factor Phi_1' g = (I - sv v') Phi' g, so Phi_1'Phi_1 = A_1.
                    if let Some(d) = ctx.target.deflation() {
                        let c: f64 = d.v.iter().zip(&rhs_b).map(|(a, b)| a * b).sum();
                        rhs_b.iter_mut().zip(&d.sv).for_each(|(x, s)| *x -= c * s);
                    }
                    let (zb, _) = ctx.solver.solve(&rhs_b, ws)?;
                    Ok((zp, zb))
                },
            )
            .collect::<Result<_>>()?;
        let mut zp = vec![0.0; j * k];
        let mut zb = vec![0.0; j * k];
        for (q, (a, b)) in cols.into_iter().enumerate() {
            for f in 0..j {
                zp[f * k + q] = a[f];
                zb[f * k + q] = b[f];
            }
        }
        Ok(Self {
            k,
            zp: std::sync::Arc::new(zp),
            zb: std::sync::Arc::new(zb),
            stride: k,
            offset: 0,
            seed,
            stream,
        })
    }

    /// Unbiased (P_ml, B_ml) computed on the fly from the stored solves.
    fn entry_ml(&self, ctx: &KernelContext<'_>, m: usize, l: usize) -> (f64, f64) {
        let (k, w, o) = (self.k, self.stride, self.offset);
        let (hm, tm) = (ctx.head[m] as usize * w + o, ctx.tail[m] as usize * w + o);
        let (hl, tl) = (ctx.head[l] as usize * w + o, ctx.tail[l] as usize * w + o);
        let (mut p, mut b) = (0.0, 0.0);
        for q in 0..k {
            p += (self.zp[hm + q] - self.zp[tm + q]) * (self.zp[hl + q] - self.zp[tl + q]);
            b += (self.zb[hm + q] - self.zb[tm + q]) * (self.zb[hl + q] - self.zb[tl + q]);
        }
        (p / k as f64, b / k as f64)
    }

    /// The first and second halves of the probes as two banks (views, no copies).
    fn halves(&self, _j: usize) -> (Bank, Bank) {
        let h = self.k / 2;
        let view = |offset: usize| Bank {
            k: h,
            zp: self.zp.clone(),
            zb: self.zb.clone(),
            stride: self.stride,
            offset: self.offset + offset,
            seed: self.seed,
            stream: self.stream,
        };
        (view(0), view(h))
    }
}

impl SplitPlan {
    /// Sketched plan (experimental): leverages from one JL bank, entries of C on the supports
    /// and exceptional pairs from two further independent banks. Every product of two entries
    /// (H terms, C_il^2, the H part of C~, C_ii^2) takes one factor from each entry bank, so
    /// it is unbiased for the product given the diagonals. Solves: 2 k_d + 4 k_e.
    pub fn build_sketched(
        ctx: &KernelContext<'_>,
        paths: &SplitPaths,
        options: PlanOptions,
        sketch: SketchOptions,
    ) -> Result<Self> {
        Self::build_sketched_with_d(ctx, paths, options, sketch, None)
    }

    /// `build_sketched` with the leave-out ratios D replaced (diagnostics: projected entries
    /// of C under exact D).
    pub fn build_sketched_with_d(
        ctx: &KernelContext<'_>,
        paths: &SplitPaths,
        options: PlanOptions,
        sketch: SketchOptions,
        d_override: Option<&[f64]>,
    ) -> Result<Self> {
        let start = Instant::now();
        let n = ctx.n();
        if paths.rows() != n || paths.status.iter().any(|&s| s == WitnessStatus::None) {
            return Err(BackendError::invalid(
                "split_sketch",
                "rows differ or a row has no prediction",
            ));
        }
        let mut timings = Timings::default();
        let sup = Supports::new(paths);
        let t0 = Instant::now();
        let frame = build_frame(paths, &sup, options.max_pair_frame, options.rule)?;
        timings.frame = t0.elapsed().as_secs_f64();
        let t1 = Instant::now();
        let bank0 = Bank::build(ctx, sketch.diagonal_probes, sketch.seed, 0)?;
        let (bank_a, bank_b) = if sketch.entry_probes == 0 {
            bank0.halves(ctx.solver.n_firms())
        } else {
            (
                Bank::build(ctx, sketch.entry_probes, sketch.seed, 1)?,
                Bank::build(ctx, sketch.entry_probes, sketch.seed, 2)?,
            )
        };
        timings.diagonal = t1.elapsed().as_secs_f64();
        let t2 = Instant::now();
        let (p_diag, b_diag, d, refined) = sketched_diagonals(ctx, &bank0, sketch.refine_sd)?;
        let d = match d_override {
            Some(x) => x.to_vec(),
            None => d,
        };
        let mut tmp = SplitResult::default();
        check_margin(
            p_diag.iter().map(|p| 1.0 - p),
            options.leverage_margin,
            &mut tmp,
        )?;
        // Entries are computed on the fly from the stored solves (no n x k embeddings).
        let (ea, eb) = (&bank_a, &bank_b);
        let c_of = |bank: &Bank, m: usize, l: usize| -> f64 {
            let (p, b) = bank.entry_ml(ctx, m, l);
            let mm = if m == l { 1.0 - p } else { -p };
            b - 0.5 * mm * (d[m] + d[l])
        };
        let per_row: Vec<([Vec<f64>; 2], Vec<(u32, f64)>, (f64, f64))> = (0..n)
            .into_par_iter()
            .map(|m| {
                let mut cvals: [Vec<f64>; 2] = [Vec::new(), Vec::new()];
                for s in 0..2 {
                    let emb = if s == 0 { ea } else { eb };
                    let (edges, _) = paths.path(s, m);
                    let signs = paths.weights_of(s, m);
                    for (&e, &g) in edges.iter().zip(signs) {
                        cvals[s].push(c_of(emb, m, e as usize) * g);
                    }
                }
                let mut hpart = Vec::new();
                let (e0p, _) = paths.path(0, m);
                let (e1p, _) = paths.path(1, m);
                for (x, &u) in e0p.iter().enumerate() {
                    for (z, &w) in e1p.iter().enumerate() {
                        if let Some(&idx) = frame.index.get(&key(u, w)) {
                            hpart.push((idx, cvals[0][x] * cvals[1][z]));
                        }
                    }
                }
                let c2 = (c_of(ea, m, m), c_of(eb, m, m));
                (cvals, hpart, c2)
            })
            .collect();
        let c_pair2: Vec<f64> = frame
            .pairs
            .par_iter()
            .map(|&(i, l)| c_of(ea, i as usize, l as usize) * c_of(eb, i as usize, l as usize))
            .collect();
        let mut h_pair = vec![0.0; frame.pairs.len()];
        for r in &per_row {
            for &(idx, value) in &r.1 {
                h_pair[idx as usize] += value;
            }
        }
        let ctilde: Vec<f64> = c_pair2
            .iter()
            .zip(&h_pair)
            .map(|(c2, h)| c2 + 2.0 * h)
            .collect();
        let lo2 = frame
            .pairs
            .iter()
            .map(|&(i, l)| {
                (
                    sup.contains(0, i as usize, l as usize),
                    sup.contains(0, l as usize, i as usize),
                )
            })
            .collect();
        let mut sup_c = [Vec::new(), Vec::new()];
        let mut diag_c2 = Vec::with_capacity(n);
        let mut diag_ab = Vec::with_capacity(n);
        for r in &per_row {
            for s in 0..2 {
                sup_c[s].extend_from_slice(&r.0[s]);
            }
            diag_c2.push(r.2 .0 * r.2 .1);
            diag_ab.push(r.2);
        }
        let mut sign_branch_pairs = 0;
        for &(c1, c2) in &frame.cases {
            sign_branch_pairs += (c1 >= 4) as usize + (c2 >= 4) as usize;
        }
        timings.rows = t2.elapsed().as_secs_f64();
        timings.total = start.elapsed().as_secs_f64();
        Ok(Self {
            n,
            missing: sup.missing.clone(),
            d,
            p_diag,
            b_diag,
            min_m: tmp.min_m,
            sup_c,
            pairs: frame.pairs,
            cases: frame.cases,
            lo2,
            ctilde,
            dense: None,
            diag_c2: Some(diag_c2),
            diag_ab: Some(diag_ab),
            own_term_correction: true,
            center: None,
            missing_center: None,
            rule: options.rule,
            third: Vec::new(),
            rerouted_pairs: 0,
            sign_branch_pairs,
            solves: 2 * (sketch.diagonal_probes + 2 * sketch.entry_probes) + refined,
            pcg_iterations: 0,
            timings,
        })
    }
}

/// Point estimate with JLA leverages from the diagonal bank alone: the matched T0 of the
/// sketched route (2 k_d solves for the bank, 3 for y'Cy).
pub fn point_estimate_sketched(
    ctx: &KernelContext<'_>,
    y: &[f64],
    probes: usize,
    seed: u64,
    refine_sd: f64,
) -> Result<PointResult> {
    let start = Instant::now();
    let bank0 = Bank::build(ctx, probes, seed, 0)?;
    let (p_diag, b_diag, d, refined) = sketched_diagonals(ctx, &bank0, refine_sd)?;
    let mut tmp = SplitResult::default();
    check_margin(p_diag.iter().map(|p| 1.0 - p), 1e-9, &mut tmp)?;
    let mut ws = ctx.solver.workspace();
    let cy = ctx.apply_c(y, &d, &mut ws, None)?;
    let theta: Vec<f64> = y.iter().zip(&cy).map(|(a, b)| a * b).collect();
    Ok(PointResult {
        theta: compensated_sum(&theta),
        min_m: tmp.min_m,
        solves: 2 * probes + 3 + refined,
        pcg_iterations: refined,
        seconds: start.elapsed().as_secs_f64(),
        p_diag,
        b_diag,
        d,
    })
}

/// Exact sampling variance of y'Cy for known means `mu` and noise variances `v` (independent
/// rows, any distribution): theta = mu'C mu, linear = 4 sum (C mu)_i^2 v_i and
/// quadratic = 2 sum_{i != l} C_il^2 v_i v_l, from exact leverages and full rows of C
/// (3 solves per row). The oracle of known-DGP simulations.
#[derive(Clone, Copy, Debug, Default)]
pub struct TrueVariance {
    pub theta: f64,
    pub linear: f64,
    pub quadratic: f64,
    pub variance: f64,
    pub seconds: f64,
}

pub fn true_variance(ctx: &KernelContext<'_>, mu: &[f64], v: &[f64]) -> Result<TrueVariance> {
    Ok(true_variance_parts(ctx, mu, v)?.0)
}

/// `true_variance` together with the population influence C mu.
pub fn true_variance_parts(
    ctx: &KernelContext<'_>,
    mu: &[f64],
    v: &[f64],
) -> Result<(TrueVariance, Vec<f64>)> {
    let start = Instant::now();
    let n = ctx.n();
    if mu.len() != n || v.len() != n {
        return Err(BackendError::invalid("split_oracle", "lengths differ"));
    }
    let restricted = restricted_of(ctx);
    let diag: Vec<(f64, f64, usize)> = (0..n)
        .into_par_iter()
        .map_init(
            || (ctx.solver.workspace(), restricted.map(|r| r.workspace())),
            |(ws, wr), m| ctx.diagonal(m, ws, wr.as_mut()),
        )
        .collect::<Result<_>>()?;
    let mut tmp = SplitResult::default();
    check_margin(diag.iter().map(|x| 1.0 - x.0), 1e-9, &mut tmp)?;
    let d: Vec<f64> = diag.iter().map(|x| x.1 / (1.0 - x.0)).collect();
    let weights = vec![(v.to_vec(), v.to_vec())];
    let (cmu, quad, _) = exact_rows(ctx, &d, mu, &weights, restricted)?;
    let lin: Vec<f64> = (0..n).map(|i| 4.0 * cmu[i] * cmu[i] * v[i]).collect();
    let th: Vec<f64> = (0..n).map(|i| mu[i] * cmu[i]).collect();
    let linear = compensated_sum(&lin);
    let quadratic = 2.0 * quad[0];
    Ok((
        TrueVariance {
            theta: compensated_sum(&th),
            linear,
            quadratic,
            variance: linear + quadratic,
            seconds: start.elapsed().as_secs_f64(),
        },
        cmu,
    ))
}

/// Exact leave-out ratios D_i = B_ii / M_ii (one solve per row; diagnostics).
pub fn exact_ratios(ctx: &KernelContext<'_>) -> Result<Vec<f64>> {
    let restricted = restricted_of(ctx);
    let diag: Vec<(f64, f64, usize)> = (0..ctx.n())
        .into_par_iter()
        .map_init(
            || (ctx.solver.workspace(), restricted.map(|r| r.workspace())),
            |(ws, wr), m| ctx.diagonal(m, ws, wr.as_mut()),
        )
        .collect::<Result<_>>()?;
    Ok(diag.iter().map(|x| x.1 / (1.0 - x.0)).collect())
}

/// Projected leave-out ratios from a `probes`-probe bank with the paired P/M treatment.
pub fn projected_ratios(ctx: &KernelContext<'_>, probes: usize, seed: u64) -> Result<Vec<f64>> {
    let bank = Bank::build(ctx, probes, seed, 0)?;
    Ok(sketched_diagonals(ctx, &bank, 0.0)?.2)
}
