// SPDX-License-Identifier: MIT

//! Sample, units and firm levels of the restriction test.
//!
//! The leave-out set is that of the point estimate (`graph.rs`). For groups of workers it is
//! formed for every group by itself: one call for all groups on (firm, group) levels would keep the
//! largest of the disconnected parts. Records are put in one order by worker, firm level and their
//! values, so that no sum depends on the order in which they came.

use super::{Hypothesis, TestInput};
use crate::error::{BackendError, ErrorCode, Result};
use crate::graph::select_match_deletion_graph_with_interrupt;
use crate::interrupt::InterruptCheck;
use crate::problem::CanonicalInput;
use crate::types::InputColumns;

/// The retained records with both partitions of the firm effects.
#[derive(Debug)]
pub(super) struct Sample {
    /// Retained input records.
    pub keep: Vec<bool>,
    /// Input positions of the records in the order of the units: the movers' matches, then with
    /// controls the stayers' records, worker by worker.
    pub order: Vec<usize>,
    /// First record of every mover unit, and their end.
    pub start: Vec<usize>,
    /// Worker and unrestricted level of every mover unit, and its records.
    pub worker: Vec<u32>,
    pub level: Vec<u32>,
    pub mass: Vec<f64>,
    /// First record of every stayer, and their end. The first is the end of the movers' records.
    pub stayer: Vec<usize>,
    /// Number of workers with two matches or more.
    pub workers: usize,
    /// Level in the restricted model of every unrestricted level.
    pub restricted: Vec<u32>,
    pub restricted_levels: usize,
    /// Firms, those with a level in more than one group, and those with one level only.
    pub firms: [usize; 3],
    /// Groups of workers or classes of firms in the sample.
    pub groups: usize,
}

/// Dense codes in the order of the values, and their number.
fn dense(values: impl Iterator<Item = u64> + Clone) -> (Vec<u32>, usize) {
    let mut levels: Vec<u64> = values.clone().collect();
    levels.sort_unstable();
    levels.dedup();
    let code = |x: u64| levels.partition_point(|&y| y < x) as u32;
    (values.map(code).collect(), levels.len())
}

fn invalid(message: impl Into<String>) -> BackendError {
    BackendError::invalid("restriction_sample", message)
}

/// Retained movers' records among `rows`: the sample of the point estimate.
fn leave_out_set(
    input: &TestInput<'_>,
    rows: &[usize],
    what: &str,
    interrupt: &mut dyn InterruptCheck,
) -> Result<Vec<usize>> {
    let key = |&i: &usize| (u64::from(input.worker[i]) << 32) | u64::from(input.firm[i]);
    let (matches, _) = dense(rows.iter().map(key));
    // Identifiers of the canonical input are positive.
    let columns = InputColumns {
        worker: rows
            .iter()
            .map(|&i| u64::from(input.worker[i]) + 1)
            .collect(),
        firm: rows.iter().map(|&i| u64::from(input.firm[i]) + 1).collect(),
        deletion: matches.into_iter().map(|x| u64::from(x) + 1).collect(),
        outcome: vec![0.0; rows.len()],
        frequency: vec![1; rows.len()],
        target_weight: vec![1.0; rows.len()],
        controls: Vec::new(),
    };
    let found = columns
        .validate_with_interrupt(interrupt)
        .and_then(|x| CanonicalInput::from_validated_with_interrupt(x, interrupt))
        .and_then(|x| select_match_deletion_graph_with_interrupt(&x, interrupt));
    match found {
        Ok(found) => Ok(rows
            .iter()
            .zip(found.active)
            .filter_map(|(&i, keep)| keep.then_some(i))
            .collect()),
        Err(error) => Err(match error.code {
            ErrorCode::GraphEmpty => BackendError::new(
                error.code,
                "restriction_sample",
                format!("{what} has no movers in a leave-out connected set"),
            ),
            ErrorCode::GraphUnidentified => BackendError::new(
                error.code,
                "restriction_sample",
                format!("{what}: two connected components tie for the largest one"),
            ),
            _ => error,
        }),
    }
}

impl Sample {
    pub(super) fn new(
        input: &TestInput<'_>,
        hypothesis: Hypothesis,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<Self> {
        let n = input.worker.len();
        if input.firm.len() != n
            || input.code.len() != n
            || input.controls.iter().any(|x| x.len() != n)
        {
            return Err(invalid("the columns differ in length"));
        }
        let finite = |x: &&[f64]| x.iter().all(|x| x.is_finite());
        if !input.controls.iter().all(finite) {
            return Err(invalid("a control is not finite"));
        }
        if n == 0 {
            return Err(BackendError::new(
                ErrorCode::GraphEmpty,
                "restriction_sample",
                "no observations",
            ));
        }
        // The code is constant within worker or within firm.
        let owner = match hypothesis {
            Hypothesis::EqualGroups => input.worker,
            Hypothesis::EqualWithin => input.firm,
        };
        let (owners, count) = dense(owner.iter().map(|&x| u64::from(x)));
        let mut of_owner = vec![None; count];
        for (&o, &code) in owners.iter().zip(input.code) {
            if *of_owner[o as usize].get_or_insert(code) != code {
                return Err(invalid(match hypothesis {
                    Hypothesis::EqualGroups => "the group is not constant within worker",
                    Hypothesis::EqualWithin => "the class is not constant within firm",
                }));
            }
        }
        let mut keep = vec![false; n];
        match hypothesis {
            Hypothesis::EqualWithin => {
                let all: Vec<usize> = (0..n).collect();
                for i in leave_out_set(input, &all, "the sample", interrupt)? {
                    keep[i] = true;
                }
            }
            Hypothesis::EqualGroups => {
                let mut codes: Vec<u32> = input.code.to_vec();
                codes.sort_unstable();
                codes.dedup();
                if codes.len() < 2 {
                    return Err(invalid("the group takes one value only"));
                }
                for (k, &code) in codes.iter().enumerate() {
                    let rows: Vec<usize> = (0..n).filter(|&i| input.code[i] == code).collect();
                    let what = format!("group {}", k + 1);
                    for i in leave_out_set(input, &rows, &what, interrupt)? {
                        keep[i] = true;
                    }
                }
            }
        }
        // A level is a firm, or a firm in one group.
        let level = |i: usize| -> u64 {
            let group = match hypothesis {
                Hypothesis::EqualGroups => input.code[i],
                Hypothesis::EqualWithin => 0,
            };
            (u64::from(input.firm[i]) << 32) | u64::from(group)
        };
        let mut levels: Vec<u64> = (0..n).filter(|&i| keep[i]).map(level).collect();
        levels.sort_unstable();
        levels.dedup();
        let find = |i: usize| levels.binary_search(&level(i)).ok();

        let mut order: Vec<(u32, u32, usize)> = (0..n)
            .filter(|&i| keep[i])
            .filter_map(|i| Some((input.worker[i], find(i)? as u32, i)))
            .collect();
        let movers = order.len();
        // Stayers carry weight with controls only: one match at a retained level, two records.
        if !input.controls.is_empty() {
            let mut rest: Vec<(u32, u32, usize)> = (0..n)
                .filter(|&i| !keep[i])
                .map(|i| (input.worker[i], find(i).map_or(u32::MAX, |x| x as u32), i))
                .collect();
            // A mover who left the sample has records at more than one firm.
            rest.sort_unstable();
            for own in rest.chunk_by(|a, b| a.0 == b.0) {
                let one = own.iter().all(|x| input.firm[x.2] == input.firm[own[0].2]);
                if one && own[0].1 != u32::MAX && own.len() >= 2 {
                    order.extend_from_slice(own);
                }
            }
        }
        // One order whatever the order of the input.
        let by_value = |a: &(u32, u32, usize), b: &(u32, u32, usize)| {
            let mut out = (a.0, a.1).cmp(&(b.0, b.1));
            let columns = core::iter::once(&input.outcome).chain(input.controls.iter());
            for x in columns.filter(|x| !x.is_empty()) {
                out = out.then_with(|| x[a.2].total_cmp(&x[b.2]));
            }
            out
        };
        order[..movers].sort_by(by_value);
        order[movers..].sort_by(by_value);

        let mut out = Self {
            keep,
            order: order.iter().map(|x| x.2).collect(),
            start: Vec::new(),
            worker: Vec::new(),
            level: Vec::new(),
            mass: Vec::new(),
            stayer: Vec::new(),
            workers: 0,
            restricted: Vec::new(),
            restricted_levels: 0,
            firms: [0; 3],
            groups: 0,
        };
        for &(_, _, i) in &order[movers..] {
            out.keep[i] = true;
        }
        let mut last = None;
        for (k, &(worker, level, _)) in order[..movers].iter().enumerate() {
            if last == Some((worker, level)) {
                continue;
            }
            if last.is_none_or(|x| x.0 != worker) {
                out.workers += 1;
            }
            last = Some((worker, level));
            out.start.push(k);
            out.worker.push(out.workers as u32 - 1);
            out.level.push(level);
        }
        out.start.push(movers);
        out.mass = out.start.windows(2).map(|x| (x[1] - x[0]) as f64).collect();
        for k in movers..order.len() {
            if k == movers || order[k - 1].0 != order[k].0 {
                out.stayer.push(k);
            }
        }
        out.stayer.push(order.len());

        // Levels of the restricted model: the firm, or its class.
        let firm_of = |x: u64| (x >> 32) as u32;
        let mut class = std::collections::HashMap::new();
        if hypothesis == Hypothesis::EqualWithin {
            class.extend(input.firm.iter().copied().zip(input.code.iter().copied()));
        }
        let key = levels.iter().map(|&x| {
            let firm = firm_of(x);
            u64::from(class.get(&firm).copied().unwrap_or(firm))
        });
        (out.restricted, out.restricted_levels) = dense(key);
        let by_firm: Vec<usize> = levels
            .chunk_by(|&a, &b| firm_of(a) == firm_of(b))
            .map(<[u64]>::len)
            .collect();
        let shared = by_firm.iter().filter(|&&n| n > 1).count();
        out.firms = [by_firm.len(), shared, by_firm.len() - shared];
        out.groups = match hypothesis {
            Hypothesis::EqualWithin => out.restricted_levels,
            Hypothesis::EqualGroups => dense(levels.iter().map(|&x| x & u64::from(u32::MAX))).1,
        };
        Ok(out)
    }
}
