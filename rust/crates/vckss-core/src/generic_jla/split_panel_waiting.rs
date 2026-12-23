// SPDX-License-Identifier: MIT

//! The solves for exact rows of the kernel and those of the replicates of the first term.
//!
//! None of them waits for the leading directions, and the searches for these take few columns at
//! a step, one step after the other, which leaves threads of the solver idle. So these solves fill the
//! calls of the searches. What is left when the searches end, or all of them without searches, is
//! solved in calls of its own. A column comes out the same, bit for bit, wherever it is solved
//! (`Deferred::solve_groups`).

use rayon::prelude::*;

use super::leading_direction::{on_pool, Filler};
use super::split_panel_attachment::{right_hand_sides, solve_certified, uncertified, Deferred};
use super::*;
use crate::interrupt::CancellationInterrupt;

#[derive(Clone, Copy, Debug)]
enum Column {
    /// The row of P of the k-th unit.
    Row(usize),
    /// Its image for a primitive target.
    Image(usize, usize),
    /// A further vector over the units.
    Other(usize),
    /// A vector of pseudo-noise.
    Vector(usize),
    /// A kernel image of one of these.
    VectorImage(usize),
}

/// Right-hand sides built for a call of the searches.
#[derive(Default)]
struct Offered {
    columns: Vec<Column>,
    groups: Vec<usize>,
    worker: Vec<f64>,
    firm: Vec<f64>,
}

/// The value of a further vector at a unit, given the vector and the unit.
pub(super) type Value<'a> = &'a (dyn Fn(usize, usize) -> f64 + Sync);

/// Writes the right-hand sides of an image, given its place and the fit of its vector.
type ImageOf<'a> = &'a (dyn Fn(
    usize,
    &ModelCoefficients,
    &mut [f64],
    &mut [f64],
    &mut dyn InterruptCheck,
) -> Result<()>
         + Sync);

/// The vectors of pseudo-noise of a batch of draws and their kernel images. Both are solved as in calls
/// of the width of the batch.
#[derive(Clone, Copy)]
pub(super) struct Noise<'a> {
    pub(super) vectors: usize,
    pub(super) value: Value<'a>,
    pub(super) images: usize,
    /// The vector of an image.
    pub(super) vector: &'a (dyn Fn(usize) -> usize + Sync),
    pub(super) image: ImageOf<'a>,
}

pub(super) struct Waiting<'a, 'b> {
    problem: &'a CompressedProblem,
    solver: &'a PreparedModelSolver<'b>,
    units: ComponentInferenceRows<'a>,
    wanted: &'a [u32],
    /// The unit vectors are solved as in calls of so many, and the images of a unit and every three
    /// of the further vectors as in a call of their own.
    width: usize,
    /// The primitive targets whose images can be zero up to rounding, and are then taken as zero.
    null: [bool; PRIMITIVE_TARGETS],
    value: Option<Value<'a>>,
    rows: Vec<Option<ModelSolve>>,
    images: Vec<Option<ModelSolve>>,
    others: Vec<Option<ModelSolve>>,
    noise: Option<Noise<'a>>,
    vectors: Vec<Option<ModelSolve>>,
    vector_images: Vec<Option<ModelSolve>>,
    offered: Offered,
    /// Of the solves for exact rows, and of the others.
    receipts: [Vec<ComponentInferenceSolveReceipt>; 2],
    /// A call with these columns failed: the searches go on without them.
    stopped: bool,
}

fn empty(count: usize) -> Vec<Option<ModelSolve>> {
    (0..count).map(|_| None).collect()
}

/// The place of the first column without a solution. The columns of a kind are solved in order.
fn solved(columns: &[Option<ModelSolve>]) -> usize {
    let first = columns.iter().position(Option::is_none);
    first.unwrap_or(columns.len())
}

impl<'a, 'b> Waiting<'a, 'b> {
    /// The rows of the units `wanted`, and so many further vectors with their values.
    pub(super) fn new(
        problem: &'a CompressedProblem,
        solver: &'a PreparedModelSolver<'b>,
        units: ComponentInferenceRows<'a>,
        (wanted, width, null): (&'a [u32], usize, [bool; PRIMITIVE_TARGETS]),
        other: Option<(usize, Value<'a>)>,
    ) -> Self {
        Self {
            problem,
            solver,
            units,
            wanted,
            width,
            null,
            value: other.map(|x| x.1),
            rows: empty(wanted.len()),
            images: empty(wanted.len() * PRIMITIVE_TARGETS),
            others: empty(other.map_or(0, |x| x.0)),
            noise: None,
            vectors: Vec::new(),
            vector_images: Vec::new(),
            offered: Offered::default(),
            receipts: [Vec::new(), Vec::new()],
            stopped: false,
        }
    }

    pub(super) fn add_noise(&mut self, noise: Noise<'a>) {
        self.vectors = empty(noise.vectors);
        self.vector_images = empty(noise.images);
        self.noise = Some(noise);
    }

    fn build(
        &self,
        column: Column,
        worker: &mut [f64],
        firm: &mut [f64],
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<()> {
        let (problem, solver, units) = (self.problem, self.solver, self.units);
        let rhs = match column {
            Column::Row(k) => {
                let one = |unit: usize| f64::from(u8::from(unit == self.wanted[k] as usize));
                settled_transpose_rhs(problem, solver, units, one, interrupt)?
            }
            Column::Image(k, target) => {
                let fit = self.rows[k].as_ref().ok_or_else(lost)?;
                let fit = &fit.coefficients;
                let (mut worker, mut firm, _) =
                    primitive_target_rhs(problem, fit, target, interrupt)?;
                let sides = (&mut worker[..], &mut firm[..]);
                if !self.null[target]
                    || !clear_null_rhs(problem, units, fit, |_| 0.0, sides, interrupt)?
                {
                    let (fit, w, f) = (Some(fit), &mut worker, &mut firm);
                    settle_kernel_rhs(problem, solver, units, fit, |_| 0.0, w, f, interrupt)?;
                }
                (worker, firm)
            }
            Column::Other(k) => {
                let value = self.value.ok_or_else(lost)?;
                settled_transpose_rhs(problem, solver, units, |unit| value(k, unit), interrupt)?
            }
            Column::Vector(k) => {
                let value = self.noise.ok_or_else(lost)?.value;
                settled_transpose_rhs(problem, solver, units, |unit| value(k, unit), interrupt)?
            }
            Column::VectorImage(k) => {
                let noise = self.noise.ok_or_else(lost)?;
                let fit = self.vectors[(noise.vector)(k)].as_ref().ok_or_else(lost)?;
                return (noise.image)(k, &fit.coefficients, worker, firm, interrupt);
            }
        };
        worker.copy_from_slice(&rhs.0);
        firm.copy_from_slice(&rhs.1);
        Ok(())
    }

    /// Whole groups of at most `room` columns that can be solved now: the unit vectors, then the
    /// images of units whose row is there, then the further vectors, then the pseudo-noise and the
    /// images whose vectors are there.
    fn next(&self, room: usize) -> Vec<Vec<Column>> {
        let (units, mut left, mut out) = (self.wanted.len(), room, Vec::new());
        let mut take = |group: Vec<Column>| -> bool {
            let fits = group.len() <= left;
            if fits {
                left -= group.len();
                out.push(group);
            }
            fits
        };
        let first = solved(&self.rows);
        for group in (first..units).step_by(self.width) {
            let end = units.min(group + self.width);
            if !take((group..end).map(Column::Row).collect()) {
                break;
            }
        }
        for k in solved(&self.images) / PRIMITIVE_TARGETS..first {
            let images = (0..PRIMITIVE_TARGETS).map(|t| Column::Image(k, t));
            if !take(images.collect()) {
                break;
            }
        }
        for group in (solved(&self.others)..self.others.len()).step_by(PRIMITIVE_TARGETS) {
            let end = self.others.len().min(group + PRIMITIVE_TARGETS);
            if !take((group..end).map(Column::Other).collect()) {
                break;
            }
        }
        let Some(noise) = self.noise else {
            return out;
        };
        let known = solved(&self.vectors);
        for group in (known..noise.vectors).step_by(self.width) {
            let end = noise.vectors.min(group + self.width);
            if !take((group..end).map(Column::Vector).collect()) {
                break;
            }
        }
        for group in (solved(&self.vector_images)..noise.images).step_by(self.width) {
            let end = noise.images.min(group + self.width);
            let ready = (group..end).all(|k| (noise.vector)(k) < known);
            if !ready || !take((group..end).map(Column::VectorImage).collect()) {
                break;
            }
        }
        out
    }

    fn store(&mut self, columns: &[Column], solutions: impl Iterator<Item = ModelSolve>) {
        for (&column, mut solution) in columns.iter().zip(solutions) {
            let receipt = match column {
                Column::Row(k) => Some((0, k)),
                Column::Image(k, target) => Some((0, k * PRIMITIVE_TARGETS + target)),
                Column::Other(k) => Some((1, k % PRIMITIVE_TARGETS)),
                // The caller makes those of the noise from the solutions.
                Column::Vector(_) | Column::VectorImage(_) => None,
            };
            if let Some((kind, label)) = receipt {
                self.receipts[kind].push(component_solve_receipt(
                    ComponentInferenceSolvePhase::Influence,
                    label as u32,
                    &solution,
                ));
            }
            // Only the coefficients are kept.
            solution.residual.worker = Vec::new();
            solution.residual.firm = Vec::new();
            let place = match column {
                Column::Row(k) => &mut self.rows[k],
                Column::Image(k, target) => &mut self.images[k * PRIMITIVE_TARGETS + target],
                Column::Other(k) => &mut self.others[k],
                Column::Vector(k) => &mut self.vectors[k],
                Column::VectorImage(k) => &mut self.vector_images[k],
            };
            *place = Some(solution);
        }
    }

    /// Solves the columns from `first` to `end` of a kind as in calls of `width`, and returns the place of
    /// the first one that fails as `uncertified` describes, with its error.
    fn solve(
        &mut self,
        (first, end, width): (usize, usize, usize),
        of: impl Fn(usize) -> Column + Sync,
        deferred: &mut Deferred,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<(usize, Option<BackendError>)> {
        if first >= end {
            return Ok((end, None));
        }
        let own = &*self;
        let rhs = right_hand_sides(
            self.problem,
            self.solver,
            end - first,
            |k, worker, firm, interrupt| own.build(of(first + k), worker, firm, interrupt),
            interrupt,
        )?;
        let inputs = (&rhs, end - first);
        let (found, failed) = solve_certified(self.solver, inputs, width, deferred, interrupt);
        let count = found.len();
        let columns: Vec<Column> = (first..first + count).map(&of).collect();
        self.store(&columns, found.into_iter());
        match failed {
            Err(error) if !uncertified(&error) => Err(error),
            failed => Ok((first + count, failed.err())),
        }
    }

    /// Solves what is left of the exact rows and returns the number of units, from the first, that
    /// have theirs: those before the first one with a column that fails as `uncertified` describes.
    pub(super) fn finish_rows(
        &mut self,
        deferred: &mut Deferred,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<usize> {
        let rows = (solved(&self.rows), self.wanted.len(), self.width);
        let (units, _) = self.solve(rows, Column::Row, deferred, interrupt)?;
        // The three images of a unit stand together. The direct solver refines all failing columns
        // of such a group to one absolute target, set by the smallest right-hand side among them;
        // an image of another unit with a large solution may not reach it.
        // A planned width below three splits a unit's images over groups, and a unit has its rows
        // when all three are solved.
        let images = (
            solved(&self.images),
            units * PRIMITIVE_TARGETS,
            self.width.min(PRIMITIVE_TARGETS),
        );
        let of = |k: usize| Column::Image(k / PRIMITIVE_TARGETS, k % PRIMITIVE_TARGETS);
        let (images, _) = self.solve(images, of, deferred, interrupt)?;
        Ok(units.min(images / PRIMITIVE_TARGETS))
    }

    /// The solutions of the further vectors, after those that are left.
    pub(super) fn finish_others(
        &mut self,
        deferred: &mut Deferred,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<Vec<ModelSolve>> {
        let others = (solved(&self.others), self.others.len(), PRIMITIVE_TARGETS);
        let (_, failed) = self.solve(others, Column::Other, deferred, interrupt)?;
        if let Some(error) = failed {
            return Err(error);
        }
        let others = core::mem::take(&mut self.others);
        others.into_iter().map(|x| x.ok_or_else(lost)).collect()
    }

    /// The fits of the vectors of pseudo-noise and their images, after those that are left. A call that
    /// fails ends the pass.
    pub(super) fn finish_noise(
        &mut self,
        deferred: &mut Deferred,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<(Vec<ModelSolve>, Vec<ModelSolve>)> {
        let vectors = (solved(&self.vectors), self.vectors.len());
        self.solve_rest(vectors, Column::Vector, deferred, interrupt)?;
        let images = (solved(&self.vector_images), self.vector_images.len());
        self.solve_rest(images, Column::VectorImage, deferred, interrupt)?;
        let all = |x: Vec<Option<ModelSolve>>| -> Result<Vec<ModelSolve>> {
            x.into_iter().map(|x| x.ok_or_else(lost)).collect()
        };
        let vectors = all(core::mem::take(&mut self.vectors))?;
        Ok((vectors, all(core::mem::take(&mut self.vector_images))?))
    }

    fn solve_rest(
        &mut self,
        (first, end): (usize, usize),
        of: fn(usize) -> Column,
        deferred: &mut Deferred,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<()> {
        if first >= end {
            return Ok(());
        }
        let own = &*self;
        let (worker, firm) = right_hand_sides(
            self.problem,
            self.solver,
            end - first,
            |k, worker, firm, interrupt| own.build(of(first + k), worker, firm, interrupt),
            interrupt,
        )?;
        let (solver, width) = (self.solver, self.width);
        let found = deferred.solve(solver, &worker, &firm, end - first, width, interrupt)?;
        let columns: Vec<Column> = (first..end).map(of).collect();
        self.store(&columns, found.solution.into_iter());
        Ok(())
    }

    /// The number of solves made for pseudo-noise.
    pub(super) fn solved_noise(&self) -> usize {
        solved(&self.vectors) + solved(&self.vector_images)
    }

    /// The k-th unit's row of P.
    pub(super) fn row(&self, k: usize) -> &ModelCoefficients {
        coefficients(&self.rows[k])
    }

    /// The images, those of the three targets of one unit after the other.
    pub(super) fn image(&self, k: usize) -> &ModelCoefficients {
        coefficients(&self.images[k])
    }

    /// The receipts of the solves for exact rows since the last call.
    pub(super) fn receipts_of_rows(&mut self) -> Vec<ComponentInferenceSolveReceipt> {
        core::mem::take(&mut self.receipts[0])
    }

    /// The receipts of the further vectors.
    pub(super) fn receipts_of_others(&mut self) -> Vec<ComponentInferenceSolveReceipt> {
        core::mem::take(&mut self.receipts[1])
    }

    pub(super) fn drop_rows(&mut self) {
        (self.rows, self.images) = (Vec::new(), Vec::new());
        self.wanted = &[];
    }
}

fn coefficients(solve: &Option<ModelSolve>) -> &ModelCoefficients {
    &solve.as_ref().expect("a solved column").coefficients
}

fn lost() -> BackendError {
    BackendError::invariant("split_panel_waiting", "the split pass lost a column")
}

impl Filler for Waiting<'_, '_> {
    fn prepare(
        &mut self,
        solutions: Vec<ModelSolve>,
        room: usize,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<()> {
        let columns = core::mem::take(&mut self.offered).columns;
        self.store(&columns, solutions.into_iter());
        if self.stopped {
            return Ok(());
        }
        let groups = self.next(room);
        let columns: Vec<Column> = groups.iter().flatten().copied().collect();
        let (workers, firms) = (self.problem.workers(), self.problem.firms());
        let mut worker = vec![0.0; workers * columns.len()];
        let mut firm = vec![0.0; firms * columns.len()];
        match interrupt.cancellation_token().filter(|_| on_pool()) {
            Some(token) => {
                let sides = worker
                    .par_chunks_mut(workers)
                    .zip(firm.par_chunks_mut(firms));
                let build = |((worker, firm), &column): ((&mut [f64], &mut [f64]), &Column)| {
                    let interrupt = &mut CancellationInterrupt::new(token.clone());
                    self.build(column, worker, firm, interrupt)
                };
                sides
                    .zip(&columns)
                    .map(build)
                    .collect::<Result<Vec<()>>>()?;
            }
            None => {
                let sides = worker.chunks_mut(workers).zip(firm.chunks_mut(firms));
                for ((worker, firm), &column) in sides.zip(&columns) {
                    self.build(column, worker, firm, interrupt)?;
                }
            }
        }
        self.offered = Offered {
            groups: groups.iter().map(Vec::len).collect(),
            columns,
            worker,
            firm,
        };
        Ok(())
    }

    fn offered(&mut self) -> (Vec<f64>, Vec<f64>, Vec<usize>) {
        let own = &mut self.offered;
        (
            core::mem::take(&mut own.worker),
            core::mem::take(&mut own.firm),
            core::mem::take(&mut own.groups),
        )
    }

    fn refused(&mut self) {
        self.offered = Offered::default();
        self.stopped = true;
    }
}
