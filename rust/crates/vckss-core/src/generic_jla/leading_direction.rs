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
//! eigenvalue is the largest. `larger_eigenvalue` therefore looks for a larger
//! one from a start of its own.
use super::*;

/// Vectors kept before a restart, and Ritz vectors carried across it.
const BASIS: usize = 6;
const KEPT: usize = 3;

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

type Pair = (Vec<f64>, Vec<f64>);

fn inner(left: &Pair, right: &Pair) -> f64 {
    let mut value = StableAccumulator::default();
    for (a, b) in left.0.iter().zip(&right.0) {
        value.add(a * b);
    }
    for (a, b) in left.1.iter().zip(&right.1) {
        value.add(a * b);
    }
    value.finish()
}

fn axpy(target: &mut Pair, scale: f64, source: &Pair) {
    for (a, b) in target.0.iter_mut().zip(&source.0) {
        *a += scale * b;
    }
    for (a, b) in target.1.iter_mut().zip(&source.1) {
        *a += scale * b;
    }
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

fn model(vector: &Pair) -> ModelCoefficients {
    ModelCoefficients {
        worker: vector.0.clone(),
        firm: vector.1.clone(),
        control: Vec::new(),
    }
}

/// The product with `v` in the operator's inner product of `S^-1 image`.
fn against(image: &Pair, vector: &Pair, dual: &Dual) -> f64 {
    inner(image, dual.as_ref().map_or(vector, |x| &x.0))
}

impl Operator<'_, '_> {
    /// `Z'x` for a vector over the units.
    fn moments(&self, control: &ControlFit<'_>, x: &[f64]) -> Result<Vec<f64>> {
        control
            .collapsed
            .chunks(x.len())
            .map(|column| component_prediction_inner(column, x))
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
        component_predict(
            self.problem,
            self.rows,
            self.solver,
            &model(vector),
            prediction,
            interrupt,
        )?;
        let mut square = component_prediction_inner(prediction, prediction)?;
        let mut fitted = None;
        if let Some(control) = self.control {
            let moments = self.moments(control, prediction)?;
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
            for value in vector.0.iter_mut().chain(vector.1.iter_mut()) {
                *value /= norm;
            }
        }
        let dual = fitted.map(|(control, mut t)| {
            if norm > 0.0 {
                t.iter_mut().for_each(|x| *x /= norm);
            }
            let mut dual = vector.clone();
            let columns = control
                .worker
                .chunks(vector.0.len())
                .zip(control.firm.chunks(vector.1.len()));
            for (t, (worker, firm)) in t.iter().zip(columns) {
                for (x, g) in dual.0.iter_mut().zip(worker) {
                    *x += t * g;
                }
                for (x, g) in dual.1.iter_mut().zip(firm) {
                    *x += t * g;
                }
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
        let vector = model(dual.as_ref().map_or(vector, |x| &x.0));
        let rhs = reported_target_rhs(self.problem, &vector, target, interrupt)?;
        let mut image = (rhs.0, rhs.1);
        let rounding = target_rhs_rounding(self.problem, &vector, interrupt)?;
        if image
            .0
            .iter()
            .chain(&image.1)
            .all(|value| value.abs() <= rounding)
        {
            image.0.fill(0.0);
            image.1.fill(0.0);
        }
        settle_kernel_rhs(
            self.problem,
            self.solver,
            self.rows,
            Some(&vector),
            |_| 0.0,
            &mut image.0,
            &mut image.1,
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
        (of(0, workers), of(workers, firms))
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

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(super) fn leading_direction(
    problem: &CompressedProblem,
    solver: &PreparedModelSolver<'_>,
    inference_rows: ComponentInferenceRows<'_>,
    target: usize,
    start: Option<&ModelCoefficients>,
    control: Option<&ControlFit<'_>>,
    (cap, tolerance): (u32, f64),
    receipts: &mut Vec<ComponentInferenceSolveReceipt>,
    // The split-sample pass certifies its solves through this entry; see `Deferred::solve`.
    mut deferred: Option<&mut split_panel_attachment::Deferred>,
    interrupt: &mut dyn InterruptCheck,
) -> Result<LeadingDirection> {
    let rows = inference_rows.len(problem);
    if cap < 2 || !tolerance.is_finite() || tolerance <= 0.0 || target >= REPORTED_TARGETS {
        return Err(invalid("leading-direction inputs are invalid"));
    }
    let (workers, firms) = (problem.workers(), problem.firms());
    let operator = Operator {
        problem,
        solver,
        rows: inference_rows,
        control,
    };
    let mut prediction = vec![0.0; rows];
    let vanishes = |image: &Pair| image.0.iter().chain(&image.1).all(|&value| value == 0.0);

    let mut first: Pair = match start {
        Some(value) if value.worker.len() == workers && value.firm.len() == firms => {
            (value.worker.clone(), value.firm.clone())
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
    if start.is_some() && vanishes(&image) {
        first = operator.fixed_start(0);
        let norm;
        (norm, dual) = operator.normalise(&mut first, &mut prediction, interrupt)?;
        if norm <= 0.0 {
            return Err(invalid("leading-direction start vanishes on the units"));
        }
        image = operator.apply(target, &first, &dual, interrupt)?;
    }
    let mut projected = vec![against(&image, &first, &dual)];
    let mut basis = vec![(first, dual)];
    let mut steps = 0_u32;
    let no_controls: [f64; 0] = [];
    loop {
        interrupt.checkpoint("leading_direction_step")?;
        let solved = match deferred.as_deref_mut() {
            Some(deferred) => deferred.solve(solver, &image.0, &image.1, 1, 1, interrupt)?,
            None => solver.solve_batch_with_interrupt(
                &image.0,
                &image.1,
                &no_controls,
                1,
                1,
                interrupt,
            )?,
        };
        steps += 1;
        let solution = &solved.solution[0];
        receipts.push(component_solve_receipt(
            ComponentInferenceSolvePhase::SpectrumIteration,
            target as u32,
            solution,
        ));
        let mut next: Pair = (
            solution.coefficients.worker.clone(),
            solution.coefficients.firm.clone(),
        );
        drop(solved);
        // `S`-orthogonalise against the basis. For u = S^-1 g the inner
        // product <u, v>_S is g'v.
        let size = basis.len();
        for (vector, dual) in &basis {
            let weight = against(&image, vector, dual);
            axpy(&mut next, -weight, vector);
        }
        // The solve is inexact, and near convergence what is left of the new
        // vector is small beside what was removed. A second pass with the
        // normal matrix applied to the vector itself restores orthogonality
        // to rounding; it costs a prediction and a transpose, not a solve.
        component_predict(
            problem,
            inference_rows,
            solver,
            &model(&next),
            &mut prediction,
            interrupt,
        )?;
        let normal = component_transpose_rhs(problem, inference_rows, &prediction, interrupt)?;
        let normal: Pair = (normal.0, normal.1);
        let moments = control
            .map(|control| operator.moments(control, &prediction))
            .transpose()?;
        for (vector, dual) in &basis {
            let mut weight = inner(&normal, vector);
            if let (Some(moments), Some((_, t))) = (&moments, dual) {
                weight += moments.iter().zip(t).map(|(a, b)| a * b).sum::<f64>();
            }
            axpy(&mut next, -weight, vector);
        }
        drop(normal);
        let (norm, next_dual) = operator.normalise(&mut next, &mut prediction, interrupt)?;
        let (values, vectors) = symmetric_eigen(size, &projected);
        let mut order = (0..size).collect::<Vec<_>>();
        order.sort_by(|&a, &b| values[b].abs().total_cmp(&values[a].abs()));
        let lead = order[0];
        let scale = values[lead].abs();
        // A vanishing new vector closes an invariant subspace, and a target
        // without spectrum on the subspace has nothing left to find.
        let invariant = scale == 0.0 || norm <= 1.0e-12 * scale;
        let (border, next_image, residual) = if invariant {
            (Vec::new(), (Vec::new(), Vec::new()), 0.0)
        } else {
            let next_image = operator.apply(target, &next, &next_dual, interrupt)?;
            let border = basis
                .iter()
                .map(|(vector, dual)| against(&next_image, vector, dual))
                .collect::<Vec<_>>();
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
        let converged = invariant || (residual <= tolerance && steps >= 2);
        if converged || steps >= cap {
            let mut vector: Pair = (vec![0.0; workers], vec![0.0; firms]);
            for (index, (member, _)) in basis.iter().enumerate() {
                axpy(&mut vector, vectors[index * size + lead], member);
            }
            let (length, dual) = operator.normalise(&mut vector, &mut prediction, interrupt)?;
            if length <= 0.0 {
                return Err(nonfinite("the leading direction vanishes on the units"));
            }
            for value in &mut prediction {
                *value /= length;
            }
            let image = operator.apply(target, &vector, &dual, interrupt)?;
            let eigenvalue = against(&image, &vector, &dual);
            if !eigenvalue.is_finite() || !residual.is_finite() {
                return Err(nonfinite("the leading eigenvalue is nonfinite"));
            }
            return Ok(LeadingDirection {
                eigenvalue,
                second_eigenvalue: if size > 1 { values[order[1]] } else { 0.0 },
                residual,
                steps,
                converged,
                mode: prediction,
                coefficients: model(&vector),
            });
        }
        if size >= BASIS {
            // Thick restart: the Ritz vectors of largest magnitude and the
            // new vector span the next basis; their residuals are all
            // multiples of the new vector.
            let kept = &order[..KEPT.min(size)];
            let mut reduced = Vec::with_capacity(kept.len() + 1);
            for &ritz in kept {
                let mut vector: Pair = (vec![0.0; workers], vec![0.0; firms]);
                let empty = |(_, t): &(Pair, Vec<f64>)| (vector.clone(), vec![0.0; t.len()]);
                let mut dual = basis[0].1.as_ref().map(empty);
                for (index, (member, own)) in basis.iter().enumerate() {
                    let weight = vectors[index * size + ritz];
                    axpy(&mut vector, weight, member);
                    if let (Some((pair, t)), Some(own)) = (&mut dual, own) {
                        axpy(pair, weight, &own.0);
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
            basis = reduced;
            projected = matrix;
        } else {
            let order_new = size + 1;
            let mut matrix = vec![0.0; order_new * order_new];
            for row in 0..size {
                for column in 0..size {
                    matrix[row * order_new + column] = projected[row * size + column];
                }
                matrix[row * order_new + size] = border[row];
                matrix[size * order_new + row] = border[row];
            }
            matrix[order_new * order_new - 1] = against(&next_image, &next, &next_dual);
            projected = matrix;
        }
        basis.push((next, next_dual));
        image = next_image;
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
struct Second {
    target: usize,
    previous: Option<Pair>,
    vector: Pair,
    dual: Dual,
    /// The projected matrix, which is tridiagonal.
    diagonal: Vec<f64>,
    beside: Vec<f64>,
    found: Option<bool>,
}

/// The place in the fixed sequence of the start of the second searches, beyond that of any
/// coefficient.
const SECOND_START: u64 = 1 << 40;

/// Whether the directions of the targets 0, 1, ... are those of the largest absolute eigenvalue, as far as
/// a search from an independent start tells. Its Ritz values never exceed the largest eigenvalue, so
/// one above a direction's own by more than `tolerance` proves the direction wrong. The search
/// ends there or when its own leading pair meets the tolerance of the first search; a direction is
/// not confirmed either when it does not settle within `cap` steps. The first search can stop short of the
/// leading direction where its start, the direction of another target, has almost no part in it, as on
/// networks with a symmetry. The targets share their solver calls.
#[allow(clippy::too_many_arguments)]
pub(super) fn larger_eigenvalue(
    problem: &CompressedProblem,
    solver: &PreparedModelSolver<'_>,
    inference_rows: ComponentInferenceRows<'_>,
    found: &[LeadingDirection],
    control: Option<&ControlFit<'_>>,
    (cap, tolerance): (u32, f64),
    receipts: &mut Vec<ComponentInferenceSolveReceipt>,
    deferred: &mut split_panel_attachment::Deferred,
    interrupt: &mut dyn InterruptCheck,
) -> Result<Vec<Confirmation>> {
    let operator = Operator {
        problem,
        solver,
        rows: inference_rows,
        control,
    };
    let mut prediction = vec![0.0; inference_rows.len(problem)];
    let mut vector = operator.fixed_start(SECOND_START);
    let (norm, dual) = operator.normalise(&mut vector, &mut prediction, interrupt)?;
    if norm <= 0.0 {
        return Err(invalid("leading-direction start vanishes on the units"));
    }
    let mut searches: Vec<Second> = (0..found.len())
        .map(|target| Second {
            target,
            previous: None,
            vector: vector.clone(),
            dual: dual.clone(),
            diagonal: Vec::new(),
            beside: Vec::new(),
            found: None,
        })
        .collect();
    drop((vector, dual));
    for step in 1..=cap {
        interrupt.checkpoint("leading_direction_step")?;
        let (mut images, mut worker, mut firm) = (Vec::new(), Vec::new(), Vec::new());
        for x in searches.iter().filter(|x| x.found.is_none()) {
            let image = operator.apply(x.target, &x.vector, &x.dual, interrupt)?;
            worker.extend_from_slice(&image.0);
            firm.extend_from_slice(&image.1);
            images.push(image);
        }
        let width = images.len();
        if width == 0 {
            break;
        }
        let solved = deferred.solve(solver, &worker, &firm, width, width, interrupt)?;
        drop((worker, firm));
        let active = searches.iter_mut().filter(|x| x.found.is_none());
        for ((x, image), solution) in active.zip(&images).zip(&solved.solution) {
            receipts.push(component_solve_receipt(
                ComponentInferenceSolvePhase::SpectrumIteration,
                x.target as u32,
                solution,
            ));
            let own = against(image, &x.vector, &x.dual);
            let mut next: Pair = (
                solution.coefficients.worker.clone(),
                solution.coefficients.firm.clone(),
            );
            axpy(&mut next, -own, &x.vector);
            if let (Some(previous), Some(&beside)) = (&x.previous, x.beside.last()) {
                axpy(&mut next, -beside, previous);
            }
            let (norm, dual) = operator.normalise(&mut next, &mut prediction, interrupt)?;
            x.diagonal.push(own);
            let size = x.diagonal.len();
            let mut matrix = vec![0.0; size * size];
            for (k, own) in x.diagonal.iter().enumerate() {
                matrix[k * size + k] = *own;
            }
            for (k, beside) in x.beside.iter().enumerate() {
                matrix[k * size + k + 1] = *beside;
                matrix[(k + 1) * size + k] = *beside;
            }
            let (values, vectors) = symmetric_eigen(size, &matrix);
            let lead = (0..size)
                .max_by(|&a, &b| values[a].abs().total_cmp(&values[b].abs()))
                .unwrap_or(0);
            let scale = values[lead].abs();
            let residual = norm * vectors[(size - 1) * size + lead].abs();
            if scale > found[x.target].eigenvalue.abs() * (1.0 + tolerance) {
                x.found = Some(false);
            } else if scale == 0.0
                || norm <= 1.0e-12 * scale
                || (step >= 2 && residual <= tolerance * scale)
            {
                x.found = Some(true);
            }
            x.beside.push(norm);
            x.previous = Some(core::mem::replace(&mut x.vector, next));
            x.dual = dual;
        }
    }
    Ok(searches
        .iter()
        .map(|x| Confirmation {
            steps: x.diagonal.len() as u32,
            confirmed: x.found == Some(true),
        })
        .collect())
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
