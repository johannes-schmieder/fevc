// SPDX-License-Identifier: MIT

//! Development ABI for split-sample inference on two-period differenced designs.
//!
//! One call runs the whole reference path (pruning, paths, plan, evaluation, reported
//! inference) and returns a fixed-layout result vector. The layout is shared with the C shim's
//! scalar names (`vckss_split_names` in cshim/stata_entry.c); append only.

use std::slice;

use vckss_core::error::BackendError;
use vckss_core::split_inference::driver::{
    equal_schedules, firm_variance, firm_variance_point, user_restrictions, with_threads,
    ComponentOutput, DriverOptions, Predictions, TestOutput, WorkerRows,
};
use vckss_core::split_inference::inference::normal_upper;
use vckss_core::split_inference::{
    BulkMode, GroupOptions, PairRule, SketchOptions, SplitResult, Withheld,
};
use vckss_core::split_panel::choices::{ChoiceOptions, MOST_CHOICES};
use vckss_core::split_panel::restriction::{Hypothesis, RestrictionTest, TestInput, TestOptions};

pub const SPLIT_OUTPUT_LEN: usize = 96;
/// Schema 4: 56 slots (raw estimate, fallback code and prediction-set telemetry appended) and
/// `flags` bits 1 (KSS predictions) and 2 (KSS's negative-variance replacement). Schema 5 adds
/// the match-bound entry (`matchboundv1`). Schema 6: 96 slots, `flags` bits 3 (report the
/// joint-year point, fevc's default), 4 (first-order variance of the year change) and 5
/// (KSS q = 1 inference); slots 56-86 hold the joint and fixed points and the q = 1 pieces.
/// Schema 7: the match-bound entry returns 72 slots, 63-67 the worker-level max bound.
/// Schema 8: mode 5, the test of many restrictions on a general panel (`restriction_test`).
/// Schema 9: mode 5 returns more than 43 slots, those after `seconds_evaluate`.
/// Schema 10: mode 5 averages over choices of the prediction sets: `entry_probes` is their number and
/// `n_firms` their seed, and the slots after `unadjusted` hold what was used.
/// Schema 11: mode 5 replaces an estimate that is not positive within each choice; the last slot is the
/// number of choices for which it did.
pub const SPLIT_SCHEMA_V1: u32 = 11;

fn withheld_code(w: Option<Withheld>) -> f64 {
    match w {
        None => 0.0,
        Some(Withheld::NonpositiveVariance) => 1.0,
        Some(Withheld::NumericallyUnresolved) => 2.0,
    }
}

fn common(out: &mut [f64], r: &SplitResult) {
    out[1] = r.theta;
    out[2] = r.variance;
    out[8] = r.first;
    out[9] = r.bulk;
    out[10] = r.bulk_mcse;
    out[11] = r.h_term;
    out[12] = r.addback;
    out[13] = r.addback_sign_branch;
    out[14] = r.comparator;
    out[15] = r.cancellation();
    out[16] = r.min_m;
    out[22] = r.exceptional_pairs as f64;
    out[23] = r.missing_rows as f64;
    out[27] = r.solves as f64;
    for c in 1..=6 {
        out[27 + c] = r.case_counts[c] as f64;
    }
    out[39] = r.timings.rows;
    out[40] = r.timings.frame;
    out[44] = r.pcg_iterations as f64;
}

fn fill_component(out: &mut [f64], c: &ComponentOutput, draws: u32) {
    common(out, &c.result);
    out[0] = withheld_code(c.interval.withheld);
    out[3] = c.interval.se.unwrap_or(f64::NAN);
    out[4] = c.interval.lower.unwrap_or(f64::NAN);
    out[5] = c.interval.upper.unwrap_or(f64::NAN);
    out[18] = c.sample.movers as f64;
    out[19] = c.sample.stayers as f64;
    out[20] = c.sample.firms as f64;
    out[21] = c.sample.person_years;
    fill_paths(out, &c.paths);
    out[38] = c.seconds;
    out[41] = draws as f64;
    out[42] = c.interval.se_relative_mcse;
    out[46] = c.year_offset;
    out[47] = c.variance_raw;
    out[48] = c.fallback as f64;
    if let Some(g) = &c.groups {
        out[49] = g.mean_size[0];
        out[50] = g.mean_size[1];
        out[51] = g.max_size as f64;
        let rows: usize = g.paths_hist.iter().sum();
        let used: usize = g.paths_hist.iter().enumerate().map(|(k, c)| k * c).sum();
        out[52] = used as f64 / rows.max(1) as f64;
        out[53] = g.seconds;
        out[54] = 1.0;
    } else {
        out[54] = 0.0;
    }
    out[56] = c.theta_joint;
    out[57] = c.theta_fixed;
    out[58] = c.offset_variance;
    if let Some(q) = &c.q1 {
        let vals = [
            q.lambda,
            q.second,
            q.share,
            q.tail,
            q.tail_mcse,
            q.residual,
            q.steps as f64,
            q.b,
            q.v_b,
            q.theta1,
            q.identity_error,
            q.sigma[0],
            q.sigma[1],
            q.sigma[2],
            q.s22_raw,
            q.fallback as f64,
            q.curvature,
            q.critical,
            q.lower,
            q.upper,
            q.status as f64,
            q.selected as u8 as f64,
            q.solves as f64,
            q.seconds,
            q.max_w2,
        ];
        out[59..59 + vals.len()].copy_from_slice(&vals);
    }
}

fn fill_test(out: &mut [f64], t: &TestOutput, draws: u32) {
    common(out, &t.result);
    out[0] = withheld_code(t.test.withheld);
    out[3] = t.test.se.unwrap_or(f64::NAN);
    out[6] = t.test.z.unwrap_or(f64::NAN);
    out[7] = t.test.p_upper.unwrap_or(f64::NAN);
    out[17] = t.trace_error;
    out[18] = t.sample.movers as f64;
    out[20] = t.sample.firms as f64;
    out[24] = t.rank.rank as f64;
    out[25] = t.rank.submitted_rows as f64;
    out[26] = t.common_firms as f64;
    fill_paths(out, &t.paths);
    out[38] = t.seconds;
    out[41] = draws as f64;
    out[42] = t.test.leading_share;
}

fn fill_paths(out: &mut [f64], p: &vckss_core::split_inference::graph::PathTelemetry) {
    out[34] = p.max_route_length as f64;
    out[35] = p.mean_route_length;
    out[36] = p.max_column_load as f64;
    out[37] = p.sum_squared_load as f64;
    out[43] = p.two_paths as f64;
    out[45] = p.one_path as f64;
}

/// One test of many linear restrictions on the firm effects (mode 5). The outputs are named in the
/// same order by `vckss_test_names` in cshim/stata_entry.c; append only.
fn restriction_test(
    input: TestInput<'_>,
    outcome: &[f64],
    options: TestOptions,
    out: &mut [f64],
) -> Result<Vec<bool>, BackendError> {
    let test = RestrictionTest::new(input, options)?;
    let start = std::time::Instant::now();
    let x = test.evaluate(outcome)?;
    let count = |x: usize| x as f64;
    let values = [
        x.theta,
        count(x.rank),
        x.gain,
        x.correction,
        x.variance,
        f64::from(x.replaced),
        x.estimate,
        x.first.split,
        x.first.single,
        x.first.contrast,
        x.first.stayers,
        x.first.bound,
        x.separable,
        x.dependence,
        x.pair_correction,
        x.z.unwrap_or(f64::NAN),
        x.z.map_or(f64::NAN, normal_upper),
        x.variance_error,
        x.error_parts[0],
        x.error_parts[1],
        x.error_parts[2],
        x.error_parts[3],
        x.theta_error,
        x.largest_gain,
        x.largest_share,
        x.trace_error,
        f64::from(u8::from(x.exact)),
        count(x.units[0]),
        count(x.units[1]),
        count(x.units[2]),
        count(x.records),
        count(x.matches),
        count(x.workers[0]),
        count(x.workers[1]),
        count(x.firms[0]),
        count(x.firms[1]),
        count(x.firms[2]),
        count(x.groups),
        x.pairs as f64,
        x.solves as f64,
        test.seconds[0],
        test.seconds[1],
        start.elapsed().as_secs_f64(),
        count(x.exact_ratios),
        x.withheld.map_or(0.0, |reason| f64::from(reason as u8)),
        x.rounding,
        x.control_share,
        x.design.map_or(f64::NAN, |design| design.ratio),
        x.design.map_or(f64::NAN, |design| design.error),
        x.design.map_or(0.0, |design| count(design.draws)),
        x.unadjusted,
        count(x.choices),
        x.choice_seed as f64,
        x.choice_spread,
        count(x.replaced_sets),
    ];
    out[..values.len()].copy_from_slice(&values);
    Ok(test.keep().to_vec())
}

/// Run one split-sample request.
///
/// mode 1: firm variance with SE; mode 2: equal firm schedules across `group` (0/1);
/// mode 3: user restrictions given as (row, firm, weight) triplets; mode 4: the matched
/// point-only firm variance (same pruning and kernel, no inference). bulk 0 is the exact
/// full-row bulk, bulk 1 the signed-stratum estimator with `draws` draws per stratum.
///
/// # Safety
/// Pointers must reference arrays of the stated lengths (`group` may be null unless mode 2;
/// restriction arrays may be null unless mode 3); `out` holds `out_len` doubles and `keep`
/// `rows` bytes.
/// Version 3 adds `flags` (bit 0: remove a fixed full-sample year offset; firm variance;
/// bit 1: KSS predictions, local least-squares fits on two disjoint sets of movers; bit 2:
/// KSS's replacement of a nonpositive firm-variance estimate).
///
/// Mode 5 is the test of many linear restrictions on a general panel, with one row per record and
/// its own reading of the arguments: `firm1` holds the workers, `firm2` the firms, `dy` the outcomes,
/// `r_firm` the groups of workers or classes of firms and `r_weight` the `r_rows` controls, one after
/// the other; `r_count` is `rows`, `entry_probes` the number of choices of the prediction sets, zero for
/// the automatic one, and `n_firms` their seed; `group`, `r_row` and `alpha` are not read. `bulk` is 0
/// for groups of workers and 1 for classes of firms, `rule` 1 for KSS's pair rules, `flags` bit 0 leaves the outcome as it is instead of net of its mean.
///
/// # Safety
/// As for `vckss_rust_split_inference_v1`.
#[no_mangle]
pub unsafe extern "C" fn vckss_rust_split_inference_v3(
    mode: u32,
    rows: u64,
    firm1: *const u32,
    firm2: *const u32,
    dy: *const f64,
    group: *const u8,
    n_firms: u64,
    r_count: u64,
    r_row: *const u64,
    r_firm: *const u32,
    r_weight: *const f64,
    r_rows: u64,
    bulk: u32,
    draws: u32,
    seed: u64,
    threads: u32,
    alpha: f64,
    rule: u32,
    projections: u32,
    entry_probes: u32,
    flags: u32,
    out: *mut f64,
    out_len: u64,
    keep: *mut u8,
) -> i32 {
    // SAFETY: forwarded under the same caller contract.
    unsafe {
        split_inference_impl(
            mode,
            rows,
            firm1,
            firm2,
            dy,
            group,
            n_firms,
            r_count,
            r_row,
            r_firm,
            r_weight,
            r_rows,
            bulk,
            draws,
            seed,
            threads,
            alpha,
            rule,
            projections,
            entry_probes,
            flags,
            out,
            out_len,
            keep,
        )
    }
}

/// Version 2 adds the pair rule (0 published, 1 mixed) and random-projection leverages and
/// entries for the firm-variance target: `projections` > 0 selects the sketched route with
/// that many leverage probes; `entry_probes` 0 takes the entry banks from its halves.
///
/// # Safety
/// As for `vckss_rust_split_inference_v1`.
#[no_mangle]
pub unsafe extern "C" fn vckss_rust_split_inference_v2(
    mode: u32,
    rows: u64,
    firm1: *const u32,
    firm2: *const u32,
    dy: *const f64,
    group: *const u8,
    n_firms: u64,
    r_count: u64,
    r_row: *const u64,
    r_firm: *const u32,
    r_weight: *const f64,
    r_rows: u64,
    bulk: u32,
    draws: u32,
    seed: u64,
    threads: u32,
    alpha: f64,
    rule: u32,
    projections: u32,
    entry_probes: u32,
    out: *mut f64,
    out_len: u64,
    keep: *mut u8,
) -> i32 {
    // SAFETY: forwarded under the same caller contract.
    unsafe {
        split_inference_impl(
            mode,
            rows,
            firm1,
            firm2,
            dy,
            group,
            n_firms,
            r_count,
            r_row,
            r_firm,
            r_weight,
            r_rows,
            bulk,
            draws,
            seed,
            threads,
            alpha,
            rule,
            projections,
            entry_probes,
            0,
            out,
            out_len,
            keep,
        )
    }
}

/// # Safety
/// See `vckss_rust_split_inference_v2`.
#[no_mangle]
pub unsafe extern "C" fn vckss_rust_split_inference_v1(
    mode: u32,
    rows: u64,
    firm1: *const u32,
    firm2: *const u32,
    dy: *const f64,
    group: *const u8,
    n_firms: u64,
    r_count: u64,
    r_row: *const u64,
    r_firm: *const u32,
    r_weight: *const f64,
    r_rows: u64,
    bulk: u32,
    draws: u32,
    seed: u64,
    threads: u32,
    alpha: f64,
    out: *mut f64,
    out_len: u64,
    keep: *mut u8,
) -> i32 {
    // SAFETY: forwarded under the same caller contract.
    unsafe {
        split_inference_impl(
            mode, rows, firm1, firm2, dy, group, n_firms, r_count, r_row, r_firm, r_weight, r_rows,
            bulk, draws, seed, threads, alpha, 0, 0, 0, 0, out, out_len, keep,
        )
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn split_inference_impl(
    mode: u32,
    rows: u64,
    firm1: *const u32,
    firm2: *const u32,
    dy: *const f64,
    group: *const u8,
    n_firms: u64,
    r_count: u64,
    r_row: *const u64,
    r_firm: *const u32,
    r_weight: *const f64,
    r_rows: u64,
    bulk: u32,
    draws: u32,
    seed: u64,
    threads: u32,
    alpha: f64,
    rule: u32,
    projections: u32,
    entry_probes: u32,
    flags: u32,
    out: *mut f64,
    out_len: u64,
    keep: *mut u8,
) -> i32 {
    crate::ffi_status(|| {
        let n = rows as usize;
        if out.is_null()
            || keep.is_null()
            || firm1.is_null()
            || firm2.is_null()
            || dy.is_null()
            || n == 0
        {
            return Err(BackendError::invalid("split_ffi", "null or empty input"));
        }
        if out_len as usize != SPLIT_OUTPUT_LEN {
            return Err(BackendError::invalid(
                "split_ffi",
                "result layout length mismatch",
            ));
        }
        // SAFETY: lengths are guaranteed by the caller contract above.
        let (f1, f2, y, out, keep) = unsafe {
            (
                slice::from_raw_parts(firm1, n),
                slice::from_raw_parts(firm2, n),
                slice::from_raw_parts(dy, n),
                slice::from_raw_parts_mut(out, SPLIT_OUTPUT_LEN),
                slice::from_raw_parts_mut(keep, n),
            )
        };
        if mode == 5 {
            let width = r_rows as usize;
            let read = r_firm.is_null() || (width > 0 && r_weight.is_null());
            let sets = entry_probes as usize;
            if read || r_count != rows || bulk > 1 || rule > 1 || flags > 1 || sets > MOST_CHOICES {
                return Err(BackendError::invalid(
                    "split_ffi",
                    "invalid restriction-test request",
                ));
            }
            // SAFETY: lengths are guaranteed by the caller contract above.
            let code = unsafe { slice::from_raw_parts(r_firm, n) };
            let controls: Vec<&[f64]> = (0..width)
                // SAFETY: as above, `width` columns of `n` values.
                .map(|k| unsafe { slice::from_raw_parts(r_weight.add(k * n), n) })
                .collect();
            let hypothesis = if bulk == 0 {
                Hypothesis::EqualGroups
            } else {
                Hypothesis::EqualWithin
            };
            let options = TestOptions {
                kss_pairs: rule == 1,
                probes: projections as usize,
                draws: draws as usize,
                seed,
                threads: threads as usize,
                center: flags & 1 == 0,
                choices: ChoiceOptions {
                    count: sets,
                    seed: n_firms,
                    ..ChoiceOptions::default()
                },
                ..TestOptions::new(hypothesis)
            };
            let input = TestInput {
                worker: f1,
                firm: f2,
                code,
                outcome: y,
                controls: &controls,
            };
            out.fill(f64::NAN);
            for (k, m) in keep
                .iter_mut()
                .zip(restriction_test(input, y, options, out)?)
            {
                *k = u8::from(m);
            }
            return Ok(());
        }
        let groups = if mode == 2 {
            if group.is_null() {
                return Err(BackendError::invalid("split_ffi", "group column required"));
            }
            // SAFETY: as above.
            Some(unsafe { slice::from_raw_parts(group, n) })
        } else {
            None
        };
        let bulk_mode = match bulk {
            0 => BulkMode::Exact,
            1 if draws >= 2 => BulkMode::SignedStrata {
                draws: draws as usize,
                seed,
            },
            _ => {
                return Err(BackendError::invalid(
                    "split_ffi",
                    "invalid bulk mode or draws",
                ))
            }
        };
        if !(alpha > 0.0 && alpha < 1.0) {
            return Err(BackendError::invalid(
                "split_ffi",
                "alpha must lie in (0, 1)",
            ));
        }
        let rule = match rule {
            0 => PairRule::Published,
            1 => PairRule::Mixed,
            _ => return Err(BackendError::invalid("split_ffi", "unknown pair rule")),
        };
        let sketch = (projections > 0).then_some(SketchOptions {
            diagonal_probes: projections as usize,
            entry_probes: entry_probes as usize,
            seed: seed ^ 0x005E_ED0F_5EED,
            refine_sd: 0.0,
        });
        if sketch.is_some() && mode != 1 && mode != 4 {
            return Err(BackendError::invalid(
                "split_ffi",
                "projections apply to the firm-variance target only",
            ));
        }
        let predictions = if flags & 2 == 2 {
            Predictions::Kss(GroupOptions::default())
        } else {
            Predictions::ShortPaths
        };
        let options = DriverOptions {
            rule,
            sketch,
            year_offset: flags & 1 == 1,
            predictions,
            fallback: flags & 4 == 4,
            joint_point: flags & 8 == 8,
            offset_term: flags & 16 == 16,
            q1: (flags & 32 == 32).then(|| vckss_core::split_inference::q1::Q1Options {
                seed: seed ^ 0x0071_0A11,
                ..Default::default()
            }),
            bulk: bulk_mode,
            alpha,
            ..DriverOptions::default()
        };
        let w = WorkerRows {
            firm1: f1,
            firm2: f2,
            dy: y,
            group: groups,
            n_firms: n_firms as usize,
        };
        out.iter_mut().for_each(|v| *v = f64::NAN);
        let mut trip: Vec<(usize, u32, f64)> = Vec::new();
        if mode == 3 {
            let m = r_count as usize;
            if m == 0 || r_row.is_null() || r_firm.is_null() || r_weight.is_null() {
                return Err(BackendError::invalid(
                    "split_ffi",
                    "restriction triplets required",
                ));
            }
            // SAFETY: lengths are guaranteed by the caller contract above.
            let (rr, rf, rw) = unsafe {
                (
                    slice::from_raw_parts(r_row, m),
                    slice::from_raw_parts(r_firm, m),
                    slice::from_raw_parts(r_weight, m),
                )
            };
            trip = (0..m).map(|k| (rr[k] as usize, rf[k], rw[k])).collect();
        }
        let mask = with_threads(threads as usize, || -> Result<Vec<bool>, BackendError> {
            match mode {
                1 => {
                    let c = firm_variance(&w, options)?;
                    fill_component(out, &c, draws);
                    Ok(c.keep)
                }
                2 => {
                    let t = equal_schedules(&w, options)?;
                    fill_test(out, &t, draws);
                    Ok(t.keep)
                }
                3 => {
                    let t = user_restrictions(&w, &trip, r_rows as usize, options)?;
                    fill_test(out, &t, draws);
                    Ok(t.keep)
                }
                4 => {
                    let (theta, sample, keep, seconds, offset) = firm_variance_point(&w, options)?;
                    out[46] = offset;
                    out[1] = theta;
                    out[18] = sample.movers as f64;
                    out[19] = sample.stayers as f64;
                    out[20] = sample.firms as f64;
                    out[21] = sample.person_years;
                    out[38] = seconds;
                    Ok(keep)
                }
                _ => Err(BackendError::invalid("split_ffi", "unknown mode")),
            }
        })??;
        for (k, m) in keep.iter_mut().zip(mask) {
            *k = m as u8;
        }
        Ok(())
    })
}

#[no_mangle]
pub extern "C" fn vckss_rust_split_schema_v1() -> u32 {
    SPLIT_SCHEMA_V1
}

pub const MATCH_OUTPUT_LEN: usize = 72;
const BOUNDED_MAX: usize = vckss_core::split_inference::levels::BOUNDED;

/// Match-independent bounds for the two-period levels design (opt-in prototype).
///
/// Layout of `out` (64 doubles), kernel order firm (all), sorting (all), worker, firm and
/// sorting (movers), worker (all; reference point only): 0-5 estimates; 6-11 estimated
/// conservative scale sqrt(U_kk) (missing for the reference point and when point-only);
/// 12-17 within-match coefficient; 18-23 eligibility (1 or 0); 24-48 joint bound (5 x 5,
/// row-major); 49-50 variance of the sum on movers and its bound; 51 critical value; 52-54
/// movers, stayers, firms; 55 year offset; 56 signal-identity error; 57-61 seconds (design,
/// diagonals, scores, bound, total); 62 solves; 63 reserved.
///
/// `center`: 0 coworker mean, 1 grand mean. `shrink`: design-only leverage shrinkage of the
/// fit weight (0 off). `flags` bit 0: remove a fixed full-sample year
/// coefficient; bit 1: point estimates only.
///
/// # Safety
/// `firm1`, `firm2`, `y1`, `y2` and `keep` hold `rows` elements and `out` holds `out_len`.
#[no_mangle]
pub unsafe extern "C" fn vckss_rust_match_bounds_v1(
    rows: u64,
    firm1: *const u32,
    firm2: *const u32,
    y1: *const f64,
    y2: *const f64,
    n_firms: u64,
    threads: u32,
    alpha: f64,
    fit_weight: f64,
    center: u32,
    eta: f64,
    shrink: f64,
    flags: u32,
    out: *mut f64,
    out_len: u64,
    keep: *mut u8,
) -> i32 {
    use vckss_core::split_inference::levels::BOUNDED;
    use vckss_core::split_inference::{match_bounds, Center, LevelRows, MatchBoundOptions};
    crate::ffi_status(|| {
        let n = rows as usize;
        if out.is_null()
            || keep.is_null()
            || firm1.is_null()
            || firm2.is_null()
            || y1.is_null()
            || y2.is_null()
            || n == 0
        {
            return Err(BackendError::invalid("match_ffi", "null or empty input"));
        }
        if out_len as usize != MATCH_OUTPUT_LEN {
            return Err(BackendError::invalid(
                "match_ffi",
                "result layout length mismatch",
            ));
        }
        if !(alpha > 0.0 && alpha < 1.0) {
            return Err(BackendError::invalid(
                "match_ffi",
                "alpha must lie in (0, 1)",
            ));
        }
        let center = match center {
            0 => Center::Coworker,
            1 => Center::Grand,
            _ => return Err(BackendError::invalid("match_ffi", "unknown center")),
        };
        // SAFETY: lengths are guaranteed by the caller contract above.
        let (f1, f2, a, b, out, keep) = unsafe {
            (
                slice::from_raw_parts(firm1, n),
                slice::from_raw_parts(firm2, n),
                slice::from_raw_parts(y1, n),
                slice::from_raw_parts(y2, n),
                slice::from_raw_parts_mut(out, MATCH_OUTPUT_LEN),
                slice::from_raw_parts_mut(keep, n),
            )
        };
        let w = LevelRows {
            firm1: f1,
            firm2: f2,
            y1: a,
            y2: b,
            n_firms: n_firms as usize,
        };
        let options = MatchBoundOptions {
            year_offset: flags & 1 == 1,
            point_only: flags & 2 == 2,
            fit_weight,
            shrink,
            center,
            eta,
            alpha,
            ..MatchBoundOptions::default()
        };
        let r = with_threads(threads as usize, || match_bounds(&w, options))??;
        out.iter_mut().for_each(|v| *v = f64::NAN);
        for k in 0..6 {
            out[k] = r.estimate[k];
            out[12 + k] = r.within_match[k];
            out[18 + k] = r.eligible[k] as u8 as f64;
        }
        for k in 0..BOUNDED {
            out[6 + k] = r.bound[k * BOUNDED + k].sqrt();
        }
        out[24..49].copy_from_slice(&r.bound);
        out[49] = r.sum_movers.0;
        out[50] = r.sum_movers.1;
        out[51] = r.critical;
        out[52] = r.movers as f64;
        out[53] = r.stayers as f64;
        out[54] = r.firms as f64;
        out[55] = r.year_offset;
        out[56] = r.signal_error;
        out[57] = r.seconds_design;
        out[58] = r.seconds_diagonals;
        out[59] = r.seconds_scores;
        out[60] = r.seconds_bound;
        out[61] = r.seconds;
        out[62] = r.solves as f64;
        out[63..63 + BOUNDED_MAX].copy_from_slice(&r.max_bound);
        for (k, m) in keep.iter_mut().zip(&r.keep) {
            *k = *m as u8;
        }
        Ok(())
    })
}
