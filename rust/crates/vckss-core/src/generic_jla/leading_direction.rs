// SPDX-License-Identifier: MIT

//! Leading direction of one reported target on the unit geometry.
//!
//! For a target `A_t` the direction is the eigenvector of `A_t v = lambda S v`
//! of largest absolute eigenvalue, where `S` is the normal matrix of the
//! worker-firm design. A thick-restart Lanczos iteration in the `S` inner
//! product finds both ends of the spectrum at once and needs one linear solve
//! per step. Power iteration is far slower exactly where the direction is not
//! dominant, because the leading eigenvalues are then close, and for the
//! covariance target they come with both signs.
//!
//! Nothing here depends on the outcome: the start vector is a fixed function
//! of the coefficient index or the direction of another target.
//!
//! With fitted controls the estimate is a form in the outcome net of them, `R y`
//! with `R = I - Z T^-1 Z'M_0` and `T = Z'M_0 Z`, so its plug-in matrix is
//! `R'B_0 R` with `B_0` the two-way one. The split-sample pass searches that
//! matrix (`ControlFit`). Its eigenvectors are `R'Xv` with
//! `B_0 (I + P Z T^-1 Z'P) X v = lambda X v`, `P` the two-way projection: with `G`
//! the two-way coefficients of the controls the coefficients satisfy
//! `S^-1 A_t (v + G T^-1 Z'Xv) = lambda v`, symmetric in the inner product
//! `u'S v + (Z'Xu)'T^-1 (Z'Xv)` of `R'Xu` and `R'Xv`. A step still takes one solve.
//!
//! A small residual shows that a direction is an eigenvector, not that its
//! eigenvalue is the largest. The second searches (`Second`) therefore look for a
//! larger one from a start of their own.
//!
//! The first searches follow each other, since each starts from the direction before it.
//! The second ones wait for nothing but the eigenvalue that ends them, so they run beside the first:
//! a step of all of them is one solver call. The work between two solves is spread over
//! the threads by vectors and by blocks of entries. No sum is cut, so every number is the one
//! that a single thread finds.
use rayon::prelude::*;

use super::*;
use crate::interrupt::CancellationInterrupt;
use split_panel_attachment::{side_by_side, uncertified, Deferred, Verdict};

/// Vectors kept before a restart, and Ritz vectors carried across it.
const BASIS: usize = 6;
const KEPT: usize = 3;

/// Entries that one thread takes at a time.
const BLOCK: usize = 1 << 14;

pub(super) struct LeadingDirection {
    /// Rayleigh quotient of the reported direction.
    pub eigenvalue: f64,
    /// Second Ritz value by magnitude: a lower bound in magnitude for the
    /// second eigenvalue, zero when the basis held one vector.
    pub second_eigenvalue: f64,
    /// Residual of the reported pair in the `S` norm over `|eigenvalue|`.
    pub residual: f64,
    /// Linear solves used.
    pub steps: u32,
    pub converged: bool,
    /// Unit-space weights `X v` with unit Euclidean norm. With a `ControlFit`
    /// `R'X v` has it.
    pub mode: Vec<f64>,
    pub coefficients: ModelCoefficients,
}

/// Worker and firm coefficients; there are none of controls.
type Pair = ModelCoefficients;

fn pair(worker: Vec<f64>, firm: Vec<f64>) -> Pair {
    ModelCoefficients {
        worker,
        firm,
        control: Vec::new(),
    }
}

fn inner(left: &Pair, right: &Pair) -> f64 {
    let mut value = StableAccumulator::default();
    for (a, b) in left.worker.iter().zip(&right.worker) {
        value.add(a * b);
    }
    for (a, b) in left.firm.iter().zip(&right.firm) {
        value.add(a * b);
    }
    value.finish()
}

/// Whether this thread belongs to a pool on which it can spread its work.
pub(super) fn on_pool() -> bool {
    rayon::current_thread_index().is_some_and(|_| rayon::current_num_threads() > 1)
}

/// Both results, side by side on a thread of the solver's pool, whose check for an interrupt can be
/// shared, and one after the other elsewhere.
fn both<A: Send, B: Send>(
    interrupt: &mut dyn InterruptCheck,
    first: impl FnOnce(&mut dyn InterruptCheck) -> A + Send,
    second: impl FnOnce(&mut dyn InterruptCheck) -> B + Send,
) -> (A, B) {
    match interrupt.cancellation_token().filter(|_| on_pool()) {
        Some(token) => rayon::join(
            || first(&mut CancellationInterrupt::new(token.clone())),
            || second(&mut CancellationInterrupt::new(token.clone())),
        ),
        None => (first(interrupt), second(interrupt)),
    }
}

/// `of` of every item, side by side where this thread has a pool.
fn each<T: Sync, R: Send>(items: &[T], of: impl Fn(&T) -> R + Send + Sync) -> Vec<R> {
    if on_pool() {
        items.par_iter().map(of).collect()
    } else {
        items.iter().map(of).collect()
    }
}

/// Adds the terms, scale times vector, to every entry in their order.
fn add_vectors(target: &mut [f64], terms: &[(f64, &[f64])]) {
    let of = |(block, target): (usize, &mut [f64])| {
        for (scale, source) in terms {
            for (a, b) in target.iter_mut().zip(&source[block * BLOCK..]) {
                *a += scale * b;
            }
        }
    };
    if on_pool() {
        target.par_chunks_mut(BLOCK).enumerate().for_each(of);
    } else {
        target.chunks_mut(BLOCK).enumerate().for_each(of);
    }
}

fn add_terms(target: &mut Pair, terms: &[(f64, &Pair)]) {
    let worker: Vec<(f64, &[f64])> = terms.iter().map(|x| (x.0, &x.1.worker[..])).collect();
    let firm: Vec<(f64, &[f64])> = terms.iter().map(|x| (x.0, &x.1.firm[..])).collect();
    add_vectors(&mut target.worker, &worker);
    add_vectors(&mut target.firm, &firm);
}

/// The fitted controls in the matrix whose directions are sought, control by control.
pub(super) struct ControlFit<'a> {
    /// The controls summed to units, `Z`, and `T^-1`.
    pub collapsed: &'a [f64],
    pub precision: &'a [f64],
    /// Their two-way coefficients `G`, each effect up to a constant, which the
    /// targets leave out.
    pub worker: &'a [f64],
    pub firm: &'a [f64],
}

/// With a `ControlFit`, what a vector `v` stands for beside itself: the
/// coefficients `v + G t` that the target is applied to, and `t = T^-1 Z'X v`.
type Dual = Option<(Pair, Vec<f64>)>;

/// One target's matrix in coefficient space.
struct Operator<'a, 'b> {
    problem: &'a CompressedProblem,
    solver: &'a PreparedModelSolver<'b>,
    rows: ComponentInferenceRows<'a>,
    control: Option<&'a ControlFit<'a>>,
}

/// The product with `v` in the operator's inner product of `S^-1 image`.
fn against(image: &Pair, vector: &Pair, dual: &Dual) -> f64 {
    inner(image, dual.as_ref().map_or(vector, |x| &x.0))
}

impl Operator<'_, '_> {
    /// `X v` by unit.
    fn predict(
        &self,
        vector: &Pair,
        output: &mut [f64],
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<()> {
        let ComponentInferenceRows::Match { plan, .. } = self.rows else {
            return component_predict(
                self.problem,
                self.rows,
                self.solver,
                vector,
                output,
                interrupt,
            );
        };
        if !on_pool() {
            return component_predict(
                self.problem,
                self.rows,
                self.solver,
                vector,
                output,
                interrupt,
            );
        }
        interrupt.checkpoint("grouped_component_predict")?;
        let of = |(block, output): (usize, &mut [f64])| -> bool {
            let first = block * BLOCK;
            let units = plan.cell[first..].iter().zip(&plan.physical_count[first..]);
            for (output, (&cell, &count)) in output.iter_mut().zip(units) {
                *output = (count as f64).sqrt()
                    * (vector.worker[self.problem.cell_worker[cell as usize] as usize]
                        + vector.firm[self.problem.cell_firm[cell as usize] as usize]);
            }
            output.iter().all(|x| x.is_finite())
        };
        let finite: Vec<bool> = output.par_chunks_mut(BLOCK).enumerate().map(of).collect();
        if finite.contains(&false) {
            return Err(nonfinite("collapsed-match prediction is nonfinite"));
        }
        Ok(())
    }

    /// `X'x` for a vector over the units.
    fn transpose(&self, x: &[f64], interrupt: &mut dyn InterruptCheck) -> Result<Pair> {
        let ComponentInferenceRows::Match { plan, .. } = self.rows else {
            let sum = component_transpose_rhs(self.problem, self.rows, x, interrupt)?;
            return Ok(pair(sum.0, sum.1));
        };
        let side = |count: usize, place: &[u32], interrupt: &mut dyn InterruptCheck| {
            let label = "grouped_component_transpose";
            let mut sum = zeroed_f64_with_interrupt(count, "component RHS side", interrupt, label)?;
            let units = plan.cell.iter().zip(&plan.physical_count).zip(x);
            for (group, ((&cell, &count), x)) in units.enumerate() {
                checkpoint_chunk(interrupt, group, label)?;
                sum[place[cell as usize] as usize] += (count as f64).sqrt() * x;
            }
            Ok(sum)
        };
        let (workers, firms) = (self.problem.workers(), self.problem.firms());
        let (worker, firm): (Result<Vec<f64>>, Result<Vec<f64>>) = both(
            interrupt,
            |interrupt| side(workers, &self.problem.cell_worker, interrupt),
            |interrupt| side(firms, &self.problem.cell_firm, interrupt),
        );
        Ok(pair(worker?, firm?))
    }

    /// `Z'x` for a vector over the units.
    fn moments(&self, control: &ControlFit<'_>, x: &[f64]) -> Result<Vec<f64>> {
        let columns: Vec<&[f64]> = control.collapsed.chunks(x.len()).collect();
        each(&columns, |column| component_prediction_inner(column, x))
            .into_iter()
            .collect()
    }

    /// Normalise a coefficient vector through its unit-space image, which is
    /// left in `prediction` as it was.
    fn normalise(
        &self,
        vector: &mut Pair,
        prediction: &mut [f64],
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<(f64, Dual)> {
        self.predict(vector, prediction, interrupt)?;
        let prediction = &*prediction;
        let (square, moments) = both(
            interrupt,
            |_| component_prediction_inner(prediction, prediction),
            |_| self.control.map(|x| Ok((x, self.moments(x, prediction)?))),
        );
        let mut square = square?;
        let mut fitted = None;
        if let Some((control, moments)) = moments.transpose()? {
            let t: Vec<f64> = control
                .precision
                .chunks(moments.len())
                .map(|row| row.iter().zip(&moments).map(|(a, b)| a * b).sum())
                .collect();
            square += moments.iter().zip(&t).map(|(a, b)| a * b).sum::<f64>();
            fitted = Some((control, t));
        }
        let norm = square.sqrt();
        if !norm.is_finite() {
            return Err(nonfinite("a leading-direction vector is nonfinite"));
        }
        if norm > 0.0 {
            for value in vector.worker.iter_mut().chain(vector.firm.iter_mut()) {
                *value /= norm;
            }
        }
        let dual = fitted.map(|(control, mut t)| {
            if norm > 0.0 {
                t.iter_mut().for_each(|x| *x /= norm);
            }
            let mut dual = vector.clone();
            for (target, columns) in [
                (&mut dual.worker, control.worker),
                (&mut dual.firm, control.firm),
            ] {
                let columns = columns.chunks(target.len());
                let terms: Vec<(f64, &[f64])> = t.iter().copied().zip(columns).collect();
                add_vectors(target, &terms);
            }
            (dual, t)
        });
        Ok((norm, dual))
    }

    /// An image no larger than the rounding of its own construction is the image of a vector
    /// in the target's null space, and is returned as exactly zero. The solver then reports a
    /// zero right-hand side, where the rounding left alone, along the worker--firm null
    /// direction, is a right-hand side without a solution. This happens where the targets are
    /// orthogonal on the design, as in a balanced panel in which every worker is at every firm.
    fn apply(
        &self,
        target: usize,
        vector: &Pair,
        dual: &Dual,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<Pair> {
        let vector = dual.as_ref().map_or(vector, |x| &x.0);
        let (rhs, rounding) = both(
            interrupt,
            |interrupt| reported_target_rhs(self.problem, vector, target, interrupt),
            |interrupt| target_rhs_rounding(self.problem, vector, interrupt),
        );
        let rhs = rhs?;
        let mut image = pair(rhs.0, rhs.1);
        let rounding = rounding?;
        if image
            .worker
            .iter()
            .chain(&image.firm)
            .all(|value| value.abs() <= rounding)
        {
            image.worker.fill(0.0);
            image.firm.fill(0.0);
        }
        settle_kernel_rhs(
            self.problem,
            self.solver,
            self.rows,
            Some(vector),
            |_| 0.0,
            &mut image.worker,
            &mut image.firm,
            interrupt,
        )?;
        Ok(image)
    }

    /// The fixed sequence from place `first` as a start.
    fn fixed_start(&self, first: u64) -> Pair {
        let (workers, firms) = (self.problem.workers() as u64, self.problem.firms() as u64);
        let of = |from: u64, count: u64| -> Vec<f64> {
            (0..count)
                .map(|index| start_value(first + from + index))
                .collect()
        };
        pair(of(0, workers), of(workers, firms))
    }

    fn units(&self) -> usize {
        self.rows.len(self.problem)
    }
}

/// Eigenvalues and eigenvectors of a small symmetric matrix by cyclic Jacobi
/// rotations. `matrix` is row-major of order `n`; column `k` of the returned
/// row-major matrix belongs to eigenvalue `k`.
pub(super) fn symmetric_eigen(n: usize, matrix: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let mut a = matrix.to_vec();
    let mut v = vec![0.0; n * n];
    for index in 0..n {
        v[index * n + index] = 1.0;
    }
    for _ in 0..64 {
        let mut off = 0.0_f64;
        let mut diagonal = 0.0_f64;
        for row in 0..n {
            diagonal += a[row * n + row] * a[row * n + row];
            for column in row + 1..n {
                off += a[row * n + column] * a[row * n + column];
            }
        }
        if off <= 1.0e-30 * diagonal.max(f64::MIN_POSITIVE) {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                let apq = a[p * n + q];
                if apq == 0.0 {
                    continue;
                }
                let theta = (a[q * n + q] - a[p * n + p]) / (2.0 * apq);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let t = if theta == 0.0 { 1.0 } else { t };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..n {
                    let (akp, akq) = (a[k * n + p], a[k * n + q]);
                    a[k * n + p] = c * akp - s * akq;
                    a[k * n + q] = s * akp + c * akq;
                }
                for k in 0..n {
                    let (apk, aqk) = (a[p * n + k], a[q * n + k]);
                    a[p * n + k] = c * apk - s * aqk;
                    a[q * n + k] = s * apk + c * aqk;
                }
                for k in 0..n {
                    let (vkp, vkq) = (v[k * n + p], v[k * n + q]);
                    v[k * n + p] = c * vkp - s * vkq;
                    v[k * n + q] = s * vkp + c * vkq;
                }
            }
        }
    }
    ((0..n).map(|index| a[index * n + index]).collect(), v)
}

/// A fixed standard-normal sequence by coefficient index.
fn start_value(index: u64) -> f64 {
    let mix = |mut z: u64| {
        z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    let unit = |z: u64| ((z >> 11) as f64 + 0.5) / (1_u64 << 53) as f64;
    let first = unit(mix(2 * index));
    let second = unit(mix(2 * index + 1));
    (-2.0 * first.ln()).sqrt() * (core::f64::consts::TAU * second).cos()
}

/// The search for the direction of one target, between two solves.
struct First {
    target: usize,
    basis: Vec<(Pair, Dual)>,
    /// The target on the basis, row by row.
    projected: Vec<f64>,
    /// The image of the last vector of the basis: the next right-hand side.
    image: Pair,
    prediction: Vec<f64>,
    steps: u32,
}

impl First {
    fn new(
        operator: &Operator<'_, '_>,
        target: usize,
        start: Option<&ModelCoefficients>,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<Self> {
        let (workers, firms) = (operator.problem.workers(), operator.problem.firms());
        let mut prediction = vec![0.0; operator.units()];
        let mut first: Pair = match start {
            Some(value) if value.worker.len() == workers && value.firm.len() == firms => {
                pair(value.worker.clone(), value.firm.clone())
            }
            Some(_) => return Err(invalid("leading-direction start has the wrong dimension")),
            None => operator.fixed_start(0),
        };
        let (norm, mut dual) = operator.normalise(&mut first, &mut prediction, interrupt)?;
        if norm <= 0.0 {
            return Err(invalid("leading-direction start vanishes on the units"));
        }
        let mut image = operator.apply(target, &first, &dual, interrupt)?;
        // The direction of another target can lie in this target's null space: the search then
        // starts again from the fixed sequence, which an image of zero leaves only for a target
        // with no spectrum at all.
        let mut values = image.worker.iter().chain(&image.firm);
        if start.is_some() && values.all(|&value| value == 0.0) {
            first = operator.fixed_start(0);
            let norm;
            (norm, dual) = operator.normalise(&mut first, &mut prediction, interrupt)?;
            if norm <= 0.0 {
                return Err(invalid("leading-direction start vanishes on the units"));
            }
            image = operator.apply(target, &first, &dual, interrupt)?;
        }
        Ok(Self {
            target,
            projected: vec![against(&image, &first, &dual)],
            basis: vec![(first, dual)],
            image,
            prediction,
            steps: 0,
        })
    }

    /// The step after the solve for `image`: the direction once the search has ended.
    fn advance(
        &mut self,
        operator: &Operator<'_, '_>,
        mut next: Pair,
        (cap, tolerance): (u32, f64),
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<Option<LeadingDirection>> {
        let target = self.target;
        self.steps += 1;
        let steps = self.steps;
        let (basis, prediction) = (&self.basis, &mut self.prediction);
        // `S`-orthogonalise against the basis. For u = S^-1 g the inner
        // product <u, v>_S is g'v.
        let size = basis.len();
        let subtract = |next: &mut Pair, weights: &[f64]| {
            let terms: Vec<(f64, &Pair)> = weights
                .iter()
                .zip(basis)
                .map(|(weight, (vector, _))| (-weight, vector))
                .collect();
            add_terms(next, &terms);
        };
        let image = &self.image;
        subtract(
            &mut next,
            &each(basis, |(vector, dual)| against(image, vector, dual)),
        );
        // The solve is inexact, and near convergence what is left of the new
        // vector is small beside what was removed. A second pass with the
        // normal matrix applied to the vector itself restores orthogonality
        // to rounding; it costs a prediction and a transpose, not a solve.
        operator.predict(&next, prediction, interrupt)?;
        let found = &*prediction;
        let (normal, moments) = both(
            interrupt,
            |interrupt| operator.transpose(found, interrupt),
            |_| operator.control.map(|x| operator.moments(x, found)),
        );
        let (normal, moments) = (normal?, moments.transpose()?);
        subtract(
            &mut next,
            &each(basis, |(vector, dual)| {
                let mut weight = inner(&normal, vector);
                if let (Some(moments), Some((_, t))) = (&moments, dual) {
                    weight += moments.iter().zip(t).map(|(a, b)| a * b).sum::<f64>();
                }
                weight
            }),
        );
        drop(normal);
        let (norm, next_dual) = operator.normalise(&mut next, prediction, interrupt)?;
        let (values, vectors) = symmetric_eigen(size, &self.projected);
        let mut order = (0..size).collect::<Vec<_>>();
        order.sort_by(|&a, &b| values[b].abs().total_cmp(&values[a].abs()));
        let lead = order[0];
        let scale = values[lead].abs();
        // A vanishing new vector closes an invariant subspace, and a target
        // without spectrum on the subspace has nothing left to find.
        let invariant = scale == 0.0 || norm <= 1.0e-12 * scale;
        let (border, next_image, residual) = if invariant {
            (Vec::new(), pair(Vec::new(), Vec::new()), 0.0)
        } else {
            let next_image = operator.apply(target, &next, &next_dual, interrupt)?;
            let border = each(basis, |(vector, dual)| against(&next_image, vector, dual));
            let mut residual = StableAccumulator::default();
            for index in 0..size {
                residual.add(border[index] * vectors[index * size + lead]);
            }
            let residual = if scale > 0.0 {
                residual.finish().abs() / scale
            } else {
                f64::INFINITY
            };
            (border, next_image, residual)
        };
        let zero = || {
            pair(
                vec![0.0; operator.problem.workers()],
                vec![0.0; operator.problem.firms()],
            )
        };
        let converged = invariant || (residual <= tolerance && steps >= 2);
        if converged || steps >= cap {
            let mut vector = zero();
            let terms: Vec<(f64, &Pair)> = basis
                .iter()
                .enumerate()
                .map(|(index, (member, _))| (vectors[index * size + lead], member))
                .collect();
            add_terms(&mut vector, &terms);
            let (length, dual) = operator.normalise(&mut vector, prediction, interrupt)?;
            if length <= 0.0 {
                return Err(nonfinite("the leading direction vanishes on the units"));
            }
            let mut mode = core::mem::take(prediction);
            for value in &mut mode {
                *value /= length;
            }
            let image = operator.apply(target, &vector, &dual, interrupt)?;
            let eigenvalue = against(&image, &vector, &dual);
            if !eigenvalue.is_finite() || !residual.is_finite() {
                return Err(nonfinite("the leading eigenvalue is nonfinite"));
            }
            return Ok(Some(LeadingDirection {
                eigenvalue,
                second_eigenvalue: if size > 1 { values[order[1]] } else { 0.0 },
                residual,
                steps,
                converged,
                mode,
                coefficients: vector,
            }));
        }
        if size >= BASIS {
            // Thick restart: the Ritz vectors of largest magnitude and the
            // new vector span the next basis; their residuals are all
            // multiples of the new vector.
            let kept = &order[..KEPT.min(size)];
            let mut reduced = Vec::with_capacity(kept.len() + 1);
            for &ritz in kept {
                let weight = |index: usize| vectors[index * size + ritz];
                let mut vector = zero();
                let terms: Vec<(f64, &Pair)> = basis
                    .iter()
                    .enumerate()
                    .map(|(index, (member, _))| (weight(index), member))
                    .collect();
                add_terms(&mut vector, &terms);
                let empty = |(_, t): &(Pair, Vec<f64>)| (zero(), vec![0.0; t.len()]);
                let mut dual = basis[0].1.as_ref().map(empty);
                if let Some((sum, t)) = &mut dual {
                    let members = || {
                        let own = basis.iter().enumerate();
                        own.filter_map(|(index, (_, own))| Some((weight(index), own.as_ref()?)))
                    };
                    let terms: Vec<(f64, &Pair)> =
                        members().map(|(weight, own)| (weight, &own.0)).collect();
                    add_terms(sum, &terms);
                    for (weight, own) in members() {
                        for (t, own) in t.iter_mut().zip(&own.1) {
                            *t += weight * own;
                        }
                    }
                }
                reduced.push((vector, dual));
            }
            let order_new = kept.len() + 1;
            let mut matrix = vec![0.0; order_new * order_new];
            for (position, &ritz) in kept.iter().enumerate() {
                matrix[position * order_new + position] = values[ritz];
                let mut coupling = StableAccumulator::default();
                for index in 0..size {
                    coupling.add(border[index] * vectors[index * size + ritz]);
                }
                let coupling = coupling.finish();
                matrix[position * order_new + kept.len()] = coupling;
                matrix[kept.len() * order_new + position] = coupling;
            }
            matrix[order_new * order_new - 1] = against(&next_image, &next, &next_dual);
            self.basis = reduced;
            self.projected = matrix;
        } else {
            let order_new = size + 1;
            let mut matrix = vec![0.0; order_new * order_new];
            for row in 0..size {
                for column in 0..size {
                    matrix[row * order_new + column] = self.projected[row * size + column];
                }
                matrix[row * order_new + size] = border[row];
                matrix[size * order_new + row] = border[row];
            }
            matrix[order_new * order_new - 1] = against(&next_image, &next, &next_dual);
            self.projected = matrix;
        }
        self.basis.push((next, next_dual));
        self.image = next_image;
        Ok(None)
    }
}

/// The first searches: one for every reported target, each started from the direction before it.
struct Chain<'a> {
    /// The start of the last target, where it has one of its own.
    last: Option<&'a ModelCoefficients>,
    limits: (u32, f64),
    found: Vec<LeadingDirection>,
    search: Option<First>,
}

impl Chain<'_> {
    /// Begins the search of the next target, if one is left.
    fn begin(
        &mut self,
        operator: &Operator<'_, '_>,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<()> {
        let target = self.found.len();
        self.search = None;
        if target < REPORTED_TARGETS {
            let previous = self.found.last().map(|previous| &previous.coefficients);
            let own = self.last.filter(|_| target == REPORTED_TARGETS - 1);
            self.search = Some(First::new(operator, target, own.or(previous), interrupt)?);
        }
        Ok(())
    }

    /// The step after a solve, with the start of the next search where one ends.
    fn advance(
        &mut self,
        operator: &Operator<'_, '_>,
        solution: Pair,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<()> {
        let Some(search) = &mut self.search else {
            return Ok(());
        };
        if let Some(found) = search.advance(operator, solution, self.limits, interrupt)? {
            self.found.push(found);
            self.begin(operator, interrupt)?;
        }
        Ok(())
    }

    /// The eigenvalue of a target whose search has ended.
    fn eigenvalue(&self, target: usize) -> Option<f64> {
        self.found.get(target).map(|x| x.eigenvalue)
    }
}

/// What the search from another start says of one direction.
#[derive(Clone, Copy, Debug)]
pub(super) struct Confirmation {
    /// Linear solves used.
    pub steps: u32,
    /// It settled without an eigenvalue larger in magnitude than the direction's.
    pub confirmed: bool,
}

impl Default for Confirmation {
    fn default() -> Self {
        Self {
            steps: 0,
            confirmed: true,
        }
    }
}

/// One target's search from another start: a Lanczos iteration of two vectors.
///
/// It tells whether the target's direction is that of the largest absolute eigenvalue, as far as
/// a search from an independent start can. Its Ritz values never exceed the largest eigenvalue, so
/// one above the direction's own by more than the tolerance proves the direction wrong. The search
/// ends there or when its own leading pair meets the tolerance of the first search; a direction is
/// not confirmed either when it does not settle within the cap. The first search can stop short of
/// the leading direction where its start, the direction of another target, has almost no part in it,
/// as on networks with a symmetry.
struct Second {
    target: usize,
    previous: Option<Pair>,
    vector: Pair,
    dual: Dual,
    /// The next right-hand side.
    image: Pair,
    prediction: Vec<f64>,
    /// The projected matrix, which is tridiagonal.
    diagonal: Vec<f64>,
    beside: Vec<f64>,
    /// By step the largest absolute Ritz value, and whether its pair meets the tolerance.
    history: Vec<(f64, bool)>,
    /// By step the receipt of its solve, with the verdict of the split-sample pass on it.
    receipts: Vec<(ComponentInferenceSolveReceipt, Option<Verdict>)>,
}

/// The place in the fixed sequence of the start of the second searches, beyond that of any
/// coefficient.
const SECOND_START: u64 = 1 << 40;

impl Second {
    /// The searches of the targets 0, 1, ... from their common start.
    fn begin(
        operator: &Operator<'_, '_>,
        targets: usize,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<Vec<Self>> {
        let mut prediction = vec![0.0; operator.units()];
        let mut vector = operator.fixed_start(SECOND_START);
        let (norm, dual) = operator.normalise(&mut vector, &mut prediction, interrupt)?;
        if norm <= 0.0 {
            return Err(invalid("leading-direction start vanishes on the units"));
        }
        (0..targets)
            .map(|target| {
                Ok(Self {
                    target,
                    previous: None,
                    image: operator.apply(target, &vector, &dual, interrupt)?,
                    vector: vector.clone(),
                    dual: dual.clone(),
                    prediction: prediction.clone(),
                    diagonal: Vec::new(),
                    beside: Vec::new(),
                    history: Vec::new(),
                    receipts: Vec::new(),
                })
            })
            .collect()
    }

    /// The step at which the search ends and what it says there, given the direction's eigenvalue.
    /// A search that ran beside the first one can have made steps after it.
    fn verdict(&self, eigenvalue: Option<f64>, tolerance: f64) -> Option<(usize, bool)> {
        let bound = eigenvalue?.abs() * (1.0 + tolerance);
        let end = |&(scale, settled): &(f64, bool)| scale > bound || settled;
        let step = self.history.iter().position(end)?;
        Some((step + 1, self.history[step].0 <= bound))
    }

    /// Whether the search needs another solve.
    fn open(&self, eigenvalue: Option<f64>, (cap, tolerance): (u32, f64)) -> bool {
        self.history.len() < cap as usize
            && !self.history.last().is_some_and(|x| x.1)
            && self.verdict(eigenvalue, tolerance).is_none()
    }

    fn advance(
        &mut self,
        operator: &Operator<'_, '_>,
        solution: Pair,
        eigenvalue: Option<f64>,
        limits: (u32, f64),
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<()> {
        let tolerance = limits.1;
        let own = against(&self.image, &self.vector, &self.dual);
        let mut next = solution;
        let mut terms = vec![(-own, &self.vector)];
        if let (Some(previous), Some(&beside)) = (&self.previous, self.beside.last()) {
            terms.push((-beside, previous));
        }
        add_terms(&mut next, &terms);
        let (norm, dual) = operator.normalise(&mut next, &mut self.prediction, interrupt)?;
        self.diagonal.push(own);
        let size = self.diagonal.len();
        let mut matrix = vec![0.0; size * size];
        for (k, own) in self.diagonal.iter().enumerate() {
            matrix[k * size + k] = *own;
        }
        for (k, beside) in self.beside.iter().enumerate() {
            matrix[k * size + k + 1] = *beside;
            matrix[(k + 1) * size + k] = *beside;
        }
        let (values, vectors) = symmetric_eigen(size, &matrix);
        let lead = (0..size)
            .max_by(|&a, &b| values[a].abs().total_cmp(&values[b].abs()))
            .unwrap_or(0);
        let scale = values[lead].abs();
        let residual = norm * vectors[(size - 1) * size + lead].abs();
        let settled =
            scale == 0.0 || norm <= 1.0e-12 * scale || (size >= 2 && residual <= tolerance * scale);
        self.history.push((scale, settled));
        self.beside.push(norm);
        self.previous = Some(core::mem::replace(&mut self.vector, next));
        self.dual = dual;
        if self.open(eigenvalue, limits) {
            self.image = operator.apply(self.target, &self.vector, &self.dual, interrupt)?;
        }
        Ok(())
    }
}

/// What the second searches found. A solve that the solver does not certify or that does not converge
/// ends them all, and then none of the directions is confirmed.
pub(super) struct Confirmed {
    pub confirmation: Vec<Confirmation>,
    pub receipts: Vec<ComponentInferenceSolveReceipt>,
    /// The verdicts on the same solves.
    verdicts: Vec<Verdict>,
    /// Solves on the solver's count that the searches did not need after all.
    pub spare: usize,
}

/// Solves that wait for nothing in the searches and fill the calls of their steps.
pub(super) trait Filler: Send {
    /// Takes the solutions of the columns offered last, and builds the next right-hand sides, at most
    /// `room` columns. On a thread of the solver's pool.
    fn prepare(
        &mut self,
        solutions: Vec<ModelSolve>,
        room: usize,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<()>;

    /// The right-hand sides built last: their worker and firm parts, and the numbers of columns that
    /// are solved as in a call of their own.
    fn offered(&mut self) -> (Vec<f64>, Vec<f64>, Vec<usize>);

    /// The call with them failed and is made again without them. No more are asked for.
    fn refused(&mut self);
}

type Task<'t> = Box<dyn FnOnce(&mut dyn InterruptCheck) -> Result<()> + Send + 't>;

/// The tasks side by side on the threads of the solver, also a single one, which can then spread its
/// own work.
fn together(
    solver: &PreparedModelSolver<'_>,
    mut tasks: Vec<Task<'_>>,
    interrupt: &mut dyn InterruptCheck,
) -> Result<()> {
    if tasks.len() == 1 {
        tasks.push(Box::new(|_| Ok(())));
    }
    side_by_side(
        solver,
        tasks.into_iter(),
        "leading_direction_work",
        |_, task, interrupt| task(interrupt),
        interrupt,
    )
}

/// The leading directions of the four reported targets. The last one starts from `last` where that is
/// given. With `second` the first so many targets are also searched from another start, each within so
/// many steps. The `filler` takes the threads that the searches leave to the solver.
#[allow(clippy::too_many_arguments)]
pub(super) fn leading_directions(
    problem: &CompressedProblem,
    solver: &PreparedModelSolver<'_>,
    inference_rows: ComponentInferenceRows<'_>,
    last: Option<&ModelCoefficients>,
    control: Option<&ControlFit<'_>>,
    limits: (u32, f64),
    second: Option<(usize, u32)>,
    receipts: &mut Vec<ComponentInferenceSolveReceipt>,
    // The split-sample pass certifies its solves through this entry; see `Deferred::solve`.
    mut deferred: Option<&mut Deferred>,
    mut filler: Option<&mut dyn Filler>,
    interrupt: &mut dyn InterruptCheck,
) -> Result<(Vec<LeadingDirection>, Option<Confirmed>)> {
    let (cap, tolerance) = limits;
    if cap < 2 || !tolerance.is_finite() || tolerance <= 0.0 {
        return Err(invalid("leading-direction inputs are invalid"));
    }
    let operator = Operator {
        problem,
        solver,
        rows: inference_rows,
        control,
    };
    let mut chain = Chain {
        last,
        limits,
        found: Vec::with_capacity(REPORTED_TARGETS),
        search: None,
    };
    let limits = (second.map_or(0, |x| x.1), tolerance);
    let mut confirmed = None;
    // Beside the first searches where the solver takes the columns of both at once. A failure of such a
    // call can come from a step that the second searches would not make once the eigenvalue is known,
    // so they are then made again after the first ones, as they are where the solver takes them alone.
    let mut spare = 0;
    let mut beside = match (second, deferred.as_deref()) {
        (Some((targets, _)), Some(deferred)) if deferred.takes(targets + 1) => Some(targets),
        _ => None,
    };
    let mut searches: Vec<Second> = Vec::new();
    let targets = beside.unwrap_or(0);
    let mut tasks: Vec<Task<'_>> = vec![Box::new(|i| chain.begin(&operator, i))];
    if targets > 0 {
        tasks.push(Box::new(|i| {
            searches = Second::begin(&operator, targets, i)?;
            Ok(())
        }));
    }
    // A call has a column for every thread at most, so that no search waits for another column.
    let threads = match &deferred {
        Some(deferred) => deferred.most(solver.owned_batch_workers()?),
        None => 0,
    };
    if let Some(filler) = filler.as_deref_mut() {
        let room = threads.saturating_sub(targets + 1);
        tasks.push(Box::new(move |i| filler.prepare(Vec::new(), room, i)));
    }
    together(solver, tasks, interrupt)?;
    loop {
        let known: Vec<Option<f64>> = searches
            .iter()
            .map(|x| chain.eigenvalue(x.target))
            .collect();
        let open: Vec<bool> = searches
            .iter()
            .zip(&known)
            .map(|(x, &known)| x.open(known, limits))
            .collect();
        let width = open.iter().filter(|&&x| x).count();
        let first = usize::from(chain.search.is_some());
        if first + width == 0 {
            // Without a search beside the first ones the second searches come now.
            match second.filter(|_| beside.is_none() && confirmed.is_none()) {
                Some((targets, _)) if searches.is_empty() => {
                    let begin: Task<'_> = Box::new(|i| {
                        searches = Second::begin(&operator, targets, i)?;
                        Ok(())
                    });
                    together(solver, vec![begin], interrupt)?;
                    continue;
                }
                _ => break,
            }
        }
        interrupt.checkpoint("leading_direction_step")?;
        let active = || searches.iter().zip(&open).filter(|x| *x.1).map(|x| x.0);
        let images = chain.search.iter().map(|x| &x.image);
        let images = images.chain(active().map(|x| &x.image));
        // The columns of the filler come first.
        let (mut worker, mut firm, mut groups) = filler
            .as_deref_mut()
            .map_or_else(Default::default, |x| x.offered());
        let beside_searches: usize = groups.iter().sum();
        for image in images {
            worker.extend_from_slice(&image.worker);
            firm.extend_from_slice(&image.firm);
        }
        groups.extend([first, width].into_iter().filter(|&x| x > 0));
        let solved = match deferred.as_deref_mut() {
            Some(deferred) => deferred.solve_apart(solver, &worker, &firm, &groups, interrupt),
            None => solver
                .solve_batch_with_interrupt(&worker, &firm, &[], 1, 1, interrupt)
                .map(|solved| (solved, Vec::new())),
        };
        drop((worker, firm));
        let (mut solved, mut verdicts) = match (solved, filler.as_deref_mut()) {
            (Ok((solved, verdicts)), _) => (solved.solution.into_iter(), verdicts.into_iter()),
            (Err(error), Some(filler)) if beside_searches > 0 && uncertified(&error) => {
                filler.refused();
                continue;
            }
            (Err(error), _) if width > 0 && uncertified(&error) => {
                if beside.take().is_some() {
                    spare += searches.iter().map(|x| x.history.len()).sum::<usize>();
                    searches.clear();
                } else {
                    confirmed = Some(collect(&searches, &known, tolerance, true));
                    searches.clear();
                }
                continue;
            }
            (Err(error), _) => return Err(error),
        };
        if let Some(deferred) = deferred.as_deref_mut() {
            // Those of the second searches wait until it is known which of the solves are needed.
            let own = verdicts.by_ref().take(beside_searches + first);
            own.for_each(|x| deferred.count(x));
        }
        let mut tasks: Vec<Task<'_>> = Vec::new();
        if let Some(filler) = filler.as_deref_mut() {
            let own: Vec<ModelSolve> = solved.by_ref().take(beside_searches).collect();
            let room = threads.saturating_sub(first + width);
            tasks.push(Box::new(move |i| filler.prepare(own, room, i)));
        }
        let (operator, chain) = (&operator, &mut chain);
        if let Some(search) = &chain.search {
            let solution = solved.next().ok_or_else(lost)?;
            receipts.push(component_solve_receipt(
                ComponentInferenceSolvePhase::SpectrumIteration,
                search.target as u32,
                &solution,
            ));
            let solution = solution.coefficients;
            let solution = pair(solution.worker, solution.firm);
            tasks.push(Box::new(move |i| chain.advance(operator, solution, i)));
        }
        let active = searches.iter_mut().zip(&open).zip(&known);
        for ((x, _), &known) in active.filter(|x| *x.0 .1) {
            let solution = solved.next().ok_or_else(lost)?;
            let receipt = component_solve_receipt(
                ComponentInferenceSolvePhase::SpectrumIteration,
                x.target as u32,
                &solution,
            );
            x.receipts.push((receipt, verdicts.next()));
            let solution = solution.coefficients;
            let solution = pair(solution.worker, solution.firm);
            tasks.push(Box::new(move |i| {
                x.advance(operator, solution, known, limits, i)
            }));
        }
        together(solver, tasks, interrupt)?;
    }
    if second.is_some() && confirmed.is_none() {
        let known: Vec<Option<f64>> = searches
            .iter()
            .map(|x| chain.eigenvalue(x.target))
            .collect();
        confirmed = Some(collect(&searches, &known, tolerance, false));
    }
    if let Some(confirmed) = &mut confirmed {
        confirmed.spare += spare;
        if let Some(deferred) = deferred {
            let own = confirmed.verdicts.drain(..);
            own.for_each(|x| deferred.count(x));
        }
    }
    Ok((chain.found, confirmed))
}

fn lost() -> BackendError {
    BackendError::invariant("leading_direction", "a solver call lost a column")
}

/// The findings of the second searches up to the steps at which they end, with their receipts step by
/// step.
fn collect(searches: &[Second], known: &[Option<f64>], tolerance: f64, failed: bool) -> Confirmed {
    let confirmation: Vec<Confirmation> = searches
        .iter()
        .zip(known)
        .map(|(x, &known)| {
            let (steps, confirmed) = x
                .verdict(known, tolerance)
                .unwrap_or((x.history.len(), false));
            Confirmation {
                steps: steps as u32,
                confirmed: confirmed && !failed,
            }
        })
        .collect();
    let most = confirmation.iter().map(|x| x.steps).max().unwrap_or(0);
    let solves: Vec<(ComponentInferenceSolveReceipt, Option<Verdict>)> = (0..most)
        .flat_map(|step| {
            let own = searches.iter().zip(&confirmation);
            own.filter(move |x| step < x.1.steps)
                .map(move |x| x.0.receipts[step as usize])
        })
        .collect();
    let made: usize = searches.iter().map(|x| x.history.len()).sum();
    Confirmed {
        confirmation,
        spare: made - solves.len(),
        receipts: solves.iter().map(|x| x.0).collect(),
        verdicts: solves.iter().filter_map(|x| x.1).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::symmetric_eigen;

    #[test]
    fn jacobi_reproduces_a_known_spectrum() {
        // Eigenvalues 1, 2 and 4 with a rotated basis.
        let q: [[f64; 3]; 3] = [
            [2.0 / 3.0, -2.0 / 3.0, 1.0 / 3.0],
            [1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0],
            [2.0 / 3.0, 1.0 / 3.0, -2.0 / 3.0],
        ];
        let d = [1.0, 2.0, 4.0];
        let mut matrix = [0.0; 9];
        for row in 0..3 {
            for column in 0..3 {
                matrix[row * 3 + column] = (0..3).map(|k| q[row][k] * d[k] * q[column][k]).sum();
            }
        }
        let (values, vectors) = symmetric_eigen(3, &matrix);
        let mut sorted = values.clone();
        sorted.sort_by(f64::total_cmp);
        for (value, expected) in sorted.iter().zip(d) {
            assert!((value - expected).abs() <= 1.0e-13);
        }
        for k in 0..3 {
            for row in 0..3 {
                let image: f64 = (0..3)
                    .map(|column| matrix[row * 3 + column] * vectors[column * 3 + k])
                    .sum();
                assert!((image - values[k] * vectors[row * 3 + k]).abs() <= 1.0e-13);
            }
        }
    }
}
