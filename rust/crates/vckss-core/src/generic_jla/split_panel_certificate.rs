// SPDX-License-Identifier: MIT

//! A certificate that no eigenvalue of a component is larger than the one that a search found.
//!
//! The estimate of a component without its bias correction is b'A b, with b the least-squares
//! coefficients. As a form in the outcomes its nonzero eigenvalues are those of A against X'X, X the
//! design of the worker and firm effects and the controls. So lambda bounds their size if and only
//! if lambda X'X - A and lambda X'X + A are positive semidefinite, and two Cholesky factorizations show
//! that they are positive definite. Two searches from different starts can agree on another
//! eigenvalue; this cannot.
//!
//! The block of the worker effects is diagonal, plus a term of rank one for the worker variance, so the
//! workers are eliminated first and the matrices that are factored have one row for every firm but the
//! last and every control.
//!
//! Rounding. Let S be the reduced matrix, n its order, W and R the numbers of workers and of stored rows, e the
//! machine precision and T_k the sum of the sizes of the terms that make up S_kk. Every entry is made of sums of
//! at most W + R products, so its error is at most (W + R + 14) e g (T_k T_l)^(1/2). The factor g is for the two
//! differences that are divided by: a worker's lambda n - p, with n the records, and the pivot of the term of
//! rank one. It is the largest ratio of the sizes of their terms to the differences, and near one unless they
//! cancel. A Cholesky factorization that runs to its end has an error of at most (n + 2) e (S_kk S_ll)^(1/2). Both
//! matrices, scaled by the roots of T, have a norm of at most n times these. So if S less
//! n (n + W + R + 16) e g times the diagonal matrix of T has a Cholesky factor, S is positive definite in exact
//! arithmetic. The margin is four times that: about 1e-8 times g at 2,000 coefficients and 10,000 rows, beside a
//! tolerance of the searches of 2e-3. A margin that is too large refuses a direction and never accepts one.
//! The controls are taken as they are in the basis below, which is a change of their last digits.

use super::split_panel_exact::inner;
use super::*;

/// The design of a small panel by worker, for matrices X'X and A of the primitive targets.
pub(super) struct Certificate {
    /// By worker: records, share of the target mass, and the matches as (firm, records, share).
    workers: Vec<(f64, f64, Vec<(usize, f64, f64)>)>,
    /// By firm: records and share.
    firms: Vec<(f64, f64)>,
    /// Stored rows.
    rows: usize,
    /// The number of controls, their sums over the records of every worker and of every firm, control by
    /// control, and their cross product, all in a basis in which they are orthonormal net of the
    /// worker and firm effects, and less their means over the records.
    controls: usize,
    by_worker: Vec<f64>,
    by_firm: Vec<f64>,
    square: Vec<f64>,
}

impl Certificate {
    /// `columns` are the controls by stored row, and `factor` is L with L L' the inverse of the cross
    /// product of the controls net of the worker and firm effects.
    pub(super) fn new(problem: &CompressedProblem, columns: &[Vec<f64>], factor: &[f64]) -> Self {
        let (count, rows) = (problem.workers(), problem.outcome.len());
        let (q, firms) = (columns.len(), problem.firms());
        let mut cells = vec![[0.0_f64; 2]; problem.cells()];
        for (row, &cell) in problem.row_cell.iter().enumerate() {
            cells[cell as usize][0] += problem.frequency[row] as f64;
            cells[cell as usize][1] += problem.target_weight[row] / problem.target_total;
        }
        let mut out = Self {
            workers: vec![(0.0, 0.0, Vec::new()); count],
            firms: vec![(0.0, 0.0); firms],
            rows,
            controls: q,
            by_worker: vec![0.0; q * count],
            by_firm: vec![0.0; q * firms],
            square: vec![0.0; q * q],
        };
        for (cell, [records, share]) in cells.into_iter().enumerate() {
            let firm = problem.cell_firm[cell] as usize;
            let own = &mut out.workers[problem.cell_worker[cell] as usize];
            (own.0, own.1) = (own.0 + records, own.1 + share);
            own.2.push((firm, records, share));
            out.firms[firm] = (out.firms[firm].0 + records, out.firms[firm].1 + share);
        }
        let records: f64 = out.firms.iter().map(|x| x.0).sum();
        let weight = |r: usize| problem.frequency[r] as f64;
        let mean = |x: &Vec<f64>| (0..rows).map(|r| weight(r) * x[r]).sum::<f64>() / records;
        let means: Vec<f64> = columns.iter().map(mean).collect();
        let mut row = vec![0.0; q];
        for r in 0..rows {
            for (j, z) in row.iter_mut().enumerate() {
                *z = (j..q)
                    .map(|k| (columns[k][r] - means[k]) * factor[k * q + j])
                    .sum();
            }
            let (worker, firm) = (problem.row_worker[r], problem.row_firm[r]);
            for (k, z) in row.iter().enumerate() {
                out.by_worker[k * count + worker as usize] += weight(r) * z;
                out.by_firm[k * firms + firm as usize] += weight(r) * z;
                for (l, y) in row.iter().enumerate() {
                    out.square[k * q + l] += weight(r) * z * y;
                }
            }
        }
        out
    }

    /// Whether every eigenvalue of primitive target `t` is below `value` in size.
    pub(super) fn bounds(&self, t: usize, value: f64) -> bool {
        let definite = |sign: f64| self.definite(t, value, sign);
        let both = || rayon::join(|| definite(1.0), || definite(-1.0));
        value.is_finite() && value > 0.0 && both() == (true, true)
    }

    /// Whether `value` X'X - `sign` A is positive definite, up to a common shift of the worker and firm
    /// effects, which changes neither matrix.
    fn definite(&self, t: usize, value: f64, sign: f64) -> bool {
        const WORKER: usize = 0;
        const FIRM: usize = 1;
        const COVARIANCE: usize = 2;
        let (count, last, q) = (self.workers.len(), self.firms.len() - 1, self.controls);
        let n = last + q;
        let terms = (count + self.rows + 14) as f64 * f64::EPSILON;
        // The workers' block is this diagonal, plus sign p p' for the worker variance, p their shares.
        let diagonal: Vec<f64> = self
            .workers
            .iter()
            .map(|&(records, share, _)| {
                value * records - if t == WORKER { sign * share } else { 0.0 }
            })
            .collect();
        // The sizes of the terms of the differences over the differences.
        let ratio = |(d, x): (&f64, &(f64, f64, _))| {
            let share = if t == WORKER { x.1 } else { 0.0 };
            if *d > 0.0 {
                (value * x.0 + share) / d
            } else {
                f64::INFINITY
            }
        };
        let cancelled = diagonal
            .iter()
            .zip(&self.workers)
            .map(ratio)
            .fold(1.0, f64::max);
        if cancelled * terms > 0.25 {
            return false;
        }
        let scale: Vec<f64> = diagonal.iter().map(|d| 1.0 / d.sqrt()).collect();
        let shares: Vec<f64> = self
            .workers
            .iter()
            .zip(&scale)
            .map(|(x, s)| x.1 * s)
            .collect();
        let square = inner(&shares, &shares);
        // The workers' block is definite if this is positive.
        let pivot = 1.0 + if t == WORKER { sign * square } else { 0.0 };
        if pivot <= 4.0 * terms * cancelled * (1.0 + square) {
            return false;
        }
        // K the cross block over the roots of the diagonal, without the part sign p q' / 2 of the covariance, q
        // the firms' shares. A worker has entries for its own firms and for the controls. The lower triangle of
        // K K' and the products of K with p over these roots.
        let (mut matrix, mut along) = (vec![0.0; n * n], vec![0.0; n]);
        let mut entries: Vec<(usize, f64)> = Vec::new();
        for (w, (_, _, matches)) in self.workers.iter().enumerate() {
            entries.clear();
            for &(firm, records, share) in matches.iter().filter(|x| x.0 < last) {
                let own = if t == COVARIANCE {
                    0.5 * sign * share
                } else {
                    0.0
                };
                entries.push((firm, (value * records - own) * scale[w]));
            }
            for k in 0..q {
                let sum = value * self.by_worker[k * count + w] * scale[w];
                entries.push((last + k, sum));
            }
            for &(i, x) in &entries {
                along[i] += x * shares[w];
                for &(j, y) in entries.iter().filter(|e| e.0 <= i) {
                    matrix[i * n + j] += x * y;
                }
            }
        }
        let share = |i: usize| if i < last { self.firms[i].1 } else { 0.0 };
        // An entry of the block of the firms and controls less what the workers take, `taken` that of K K', and
        // the sizes of its terms, which are used for the diagonal.
        let entry = |i: usize, j: usize, taken: f64| -> (f64, f64) {
            let own = match (i < last, j < last) {
                (true, true) => {
                    let one = f64::from(u8::from(i == j));
                    let firm = if t == FIRM {
                        sign * (one * share(i) - share(i) * share(j))
                    } else {
                        0.0
                    };
                    value * one * self.firms[i].0 - firm
                }
                (false, false) => value * self.square[(i - last) * q + j - last],
                _ => {
                    let (firm, control) = (i.min(j), i.max(j) - last);
                    value * self.by_firm[control * self.firms.len() + firm]
                }
            };
            let along_both = along[i] * along[j] / pivot;
            let rest = match t {
                WORKER => sign * along_both,
                COVARIANCE => {
                    // The cross block is K plus sign p q' / 2.
                    let mixed = along[i] * share(j) + share(i) * along[j];
                    -(0.5 * sign * mixed + 0.25 * square * share(i) * share(j))
                }
                _ => 0.0,
            };
            let size = own.abs()
                + 2.0 * taken.abs()
                + (1.0 + square) * share(i) * share(j)
                + if t == WORKER { along_both.abs() } else { 0.0 };
            (own - taken + rest, size)
        };
        let grown = cancelled * (1.0 + square) / pivot.min(1.0);
        let margin = 4.0 * n as f64 * ((n + 2) as f64 * f64::EPSILON + terms) * grown;
        for i in 0..n {
            for j in 0..=i {
                let (x, size) = entry(i, j, matrix[i * n + j]);
                matrix[i * n + j] = if i == j { x - margin * size } else { x };
            }
        }
        factors(&mut matrix, n)
    }
}

/// Whether a symmetric matrix, given by its lower triangle, has a Cholesky factor, which takes its place row by
/// row.
fn factors(matrix: &mut [f64], n: usize) -> bool {
    for i in 0..n {
        let (done, rest) = matrix.split_at_mut(i * n);
        let row = &mut rest[..n];
        for j in 0..i {
            let above = &done[j * n..(j + 1) * n];
            row[j] = (row[j] - inner(&row[..j], &above[..j])) / above[j];
        }
        let root = (row[i] - inner(&row[..i], &row[..i])).sqrt();
        if !root.is_finite() || root <= 0.0 {
            return false;
        }
        row[i] = root;
    }
    true
}
