// SPDX-License-Identifier: MIT

//! Production direct-hybrid solver backed by the pinned full CMG library.
//!
//! The route solves the existing VCkss hybrid Laplacian directly and reuses
//! one graph, hierarchy, executor, plan, and admitted workspace pool across
//! mathematically independent RHS columns. Experimental fused and mixed-
//! precision implementations are intentionally absent from this module.

use std::ops::Range;
use std::sync::Mutex;
use std::time::Instant;

use cmg::{
    CmgError, CmgOptions as FullCmgOptions, Laplacian, ParallelOptions, ParallelPcgExecution,
    PcgOptions as FullPcgOptions, ValidationOptions,
};

use crate::cmg::{AggregationMethod, CmgLevelReceipt, CmgReceipt, HybridGraph};
use crate::error::{BackendError, ErrorCode, Result};
use crate::full_cmg_host::{ColumnResult, HostCmg, HostPool, WorkspacePool};
use crate::interrupt::{CancellationInterrupt, CancellationToken, InterruptCheck, NeverInterrupt};
use crate::krylov::{PcgOptions, PcgReceipt};
use crate::operator::{
    stable_norm, FullResidual, SymmetricOperator, TwoWayOperator, TwoWaySolution,
};
use crate::problem::CompressedProblem;

pub const FULL_CMG_SCHEMA: &str = "CMG_FULL_V2";
pub const CMG_SOURCE_COMMIT: &str = "e5613e81fb3b03c78de98658b372646fa802aabb";
const MAX_COMPRESSED_BATCH_RHS: usize = 64;
const DEFAULT_PROBE_TOLERANCE: f64 = 1.0e-6;
// The deterministic fit remains deliberately tighter because it has no Monte
// Carlo envelope. Probe solves use the public phase tolerance directly; the
// independent complete-system gate, not an internal Schur/Krylov intermediate,
// is the release-blocking numerical certificate.
const FIT_INNER_TOLERANCE_RATIO: f64 = 0.01;
const PROBE_INNER_TOLERANCE_RATIO: f64 = 1.0;
const ALLOCATOR_ALLOWANCE_DIVISOR: u64 = 5;
const REFINEMENT_FACTORS: [f64; 3] = [0.1, 0.01, 0.001];
// Original RHS, refinement RHS, warm-start block, and newly solved block can
// coexist while a failing batch is refined. Parallel RHS assembly additionally
// retains one worker-scaled temporary per active column. All are admitted
// before RNG.
const MAXIMUM_LIVE_BATCH_VECTOR_BLOCKS: u64 = 4;

#[derive(Clone, Copy, Debug)]
pub struct FullCmgPlanOptions {
    pub memory_budget: crate::memory::MemoryBudget,
    pub threads: usize,
    pub fit_tolerance: f64,
    pub probe_tolerance: f64,
    pub maximum_batch_rhs: usize,
    pub preparation_peak_bytes: u64,
    pub prepared_persistent_bytes: u64,
    pub non_cmg_command_peak_bytes: u64,
}

impl FullCmgPlanOptions {
    pub fn production(threads: usize, fit_tolerance: f64, probe_tolerance: Option<f64>) -> Self {
        Self {
            memory_budget: crate::memory::MemoryBudget::Legacy,
            threads,
            fit_tolerance,
            probe_tolerance: probe_tolerance.unwrap_or(DEFAULT_PROBE_TOLERANCE),
            maximum_batch_rhs: MAX_COMPRESSED_BATCH_RHS,
            preparation_peak_bytes: 0,
            prepared_persistent_bytes: 0,
            non_cmg_command_peak_bytes: 0,
        }
    }

    #[must_use]
    pub fn with_prepared_memory(
        mut self,
        preparation_peak_bytes: u64,
        prepared_persistent_bytes: u64,
    ) -> Self {
        self.preparation_peak_bytes = preparation_peak_bytes;
        self.prepared_persistent_bytes = prepared_persistent_bytes;
        self
    }

    #[must_use]
    pub fn with_non_cmg_command_peak(mut self, non_cmg_command_peak_bytes: u64) -> Self {
        self.non_cmg_command_peak_bytes = non_cmg_command_peak_bytes;
        self
    }

    fn validate(self) -> Result<Self> {
        if self.threads == 0 || self.maximum_batch_rhs == 0 {
            return Err(BackendError::invalid(
                "cmg_full_v2",
                "thread count and maximum batch width must be positive",
            ));
        }
        for (name, tolerance) in [
            ("fit tolerance", self.fit_tolerance),
            ("probe tolerance", self.probe_tolerance),
        ] {
            if !tolerance.is_finite() || !(1.0e-15..=1.0e-4).contains(&tolerance) {
                return Err(BackendError::invalid(
                    "cmg_full_v2",
                    format!("{name} must lie in [1e-15, 1e-4]"),
                ));
            }
        }
        if self.non_cmg_command_peak_bytes != 0
            && self.non_cmg_command_peak_bytes < self.prepared_persistent_bytes
        {
            return Err(BackendError::invariant(
                "cmg_full_v2",
                "non-CMG command peak is below prepared persistent storage",
            ));
        }
        Ok(self)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FullCmgPhase {
    Fit,
    Probe,
}

#[derive(Clone, Copy, Debug)]
struct FullCmgTolerances {
    fit_effective: f64,
    probe_effective: f64,
    fit: PcgOptions,
    probe: PcgOptions,
    fit_complete_residual: f64,
    probe_complete_residual: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct FullCmgSetupReceipt {
    pub threads: usize,
    pub vertices: usize,
    pub edges: usize,
    pub hierarchy_levels: usize,
    pub terminal_vertices: usize,
    pub graph_copy_bytes: u64,
    /// Host worker handles, requested stacks, and heuristic Rayon heap allowance.
    pub runtime_allowance_bytes: u64,
    /// Requested OS stacks; excluded from allocator-only measurements.
    pub runtime_stack_bytes: u64,
    pub hierarchy_bytes: u64,
    pub plan_bytes: u64,
    pub workspace_bytes_each: u64,
    pub admitted_workspace_pool_bytes: u64,
    pub admitted_peak_bytes: u64,
    pub preparation_peak_bytes: u64,
    pub prepared_persistent_bytes: u64,
    pub non_cmg_command_peak_bytes: u64,
    pub pre_rng_forecast_bytes: u64,
    pub actual_retained_bytes: u64,
    pub allocator_allowance_bytes: u64,
    pub maximum_batch_rhs: usize,
    pub workspace_count: usize,
    pub fit_effective_tolerance: f64,
    pub probe_effective_tolerance: f64,
    pub fit_inner_tolerance: f64,
    pub probe_inner_tolerance: f64,
    pub graph_nanoseconds: u128,
    pub solver_nanoseconds: u128,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FullCmgPrebuildMemory {
    pub hybrid_bytes: u64,
    pub runtime_allowance_bytes: u64,
    pub graph_bytes: u64,
    pub hierarchy_bytes: u64,
    pub plan_bytes: u64,
    pub workspace_pool_bytes: u64,
    pub batch_vectors_bytes: u64,
    pub allocator_allowance_bytes: u64,
    pub full_cmg_peak_bytes: u64,
    pub whole_command_peak_bytes: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct FullCmgBatchReceipt {
    pub execution: FullCmgExecution,
    pub rhs_count: usize,
    pub concurrency: usize,
    pub extraction_concurrency: usize,
    pub rhs_nanoseconds: u128,
    pub solve_nanoseconds: u128,
    pub extraction_nanoseconds: u128,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FullCmgExecution {
    Serial,
    Planned,
    AcrossRightHandSides,
}

#[derive(Clone, Debug, Default)]
pub struct FullCmgModelDiagnostics {
    pub explicit_options_rhs_count: u64,
    pub controlled_rhs_count: u64,
    pub control_refinement_rhs_count: u64,
}

#[derive(Clone, Debug)]
pub struct FullCmgReceipt {
    pub schema: &'static str,
    pub source_commit: &'static str,
    /// Internal model-adapter diagnostics, deliberately outside the frozen
    /// native full-CMG receipt and public request layouts.
    pub model_diagnostics: FullCmgModelDiagnostics,
    pub setup: FullCmgSetupReceipt,
    pub batch_calls: u64,
    pub rhs_count: u64,
    pub maximum_concurrency: usize,
    pub serial_batches: u64,
    pub planned_batches: u64,
    pub across_rhs_batches: u64,
    pub total_iterations: u64,
    pub total_operator_applications: u64,
    pub total_preconditioner_applications: u64,
    pub maximum_reduced_residual: f64,
    pub maximum_complete_residual: f64,
    pub rhs_nanoseconds: u128,
    pub solve_nanoseconds: u128,
    pub extraction_nanoseconds: u128,
    pub refinement_attempts: u64,
    pub refined_columns: u64,
}

impl FullCmgReceipt {
    fn new(setup: FullCmgSetupReceipt) -> Self {
        Self {
            schema: FULL_CMG_SCHEMA,
            source_commit: CMG_SOURCE_COMMIT,
            model_diagnostics: FullCmgModelDiagnostics::default(),
            setup,
            batch_calls: 0,
            rhs_count: 0,
            maximum_concurrency: 0,
            serial_batches: 0,
            planned_batches: 0,
            across_rhs_batches: 0,
            total_iterations: 0,
            total_operator_applications: 0,
            total_preconditioner_applications: 0,
            maximum_reduced_residual: 0.0,
            maximum_complete_residual: 0.0,
            rhs_nanoseconds: 0,
            solve_nanoseconds: 0,
            extraction_nanoseconds: 0,
            refinement_attempts: 0,
            refined_columns: 0,
        }
    }

    fn record_solve(
        &mut self,
        logical_rhs_count: usize,
        batches: &[FullCmgBatchReceipt],
        pcg_attempts: &[PcgReceipt],
        solutions: &[TwoWaySolution],
        refinement_attempts: usize,
        refined_columns: usize,
        gate: f64,
    ) -> Result<()> {
        self.rhs_count = checked_add_receipt(
            self.rhs_count,
            to_u64(logical_rhs_count, "logical RHS count")?,
            "RHS count",
        )?;
        self.refinement_attempts = checked_add_receipt(
            self.refinement_attempts,
            to_u64(refinement_attempts, "refinement attempt count")?,
            "refinement attempt count",
        )?;
        self.refined_columns = checked_add_receipt(
            self.refined_columns,
            to_u64(refined_columns, "refined column count")?,
            "refined column count",
        )?;
        for batch in batches {
            self.batch_calls = checked_add_receipt(self.batch_calls, 1, "batch call count")?;
            self.maximum_concurrency = self.maximum_concurrency.max(batch.concurrency);
            let counter = match batch.execution {
                FullCmgExecution::Serial => &mut self.serial_batches,
                FullCmgExecution::Planned => &mut self.planned_batches,
                FullCmgExecution::AcrossRightHandSides => &mut self.across_rhs_batches,
            };
            *counter = checked_add_receipt(*counter, 1, "batch strategy count")?;
            self.rhs_nanoseconds = self.rhs_nanoseconds.saturating_add(batch.rhs_nanoseconds);
            self.solve_nanoseconds = self
                .solve_nanoseconds
                .saturating_add(batch.solve_nanoseconds);
            self.extraction_nanoseconds = self
                .extraction_nanoseconds
                .saturating_add(batch.extraction_nanoseconds);
        }
        for receipt in pcg_attempts {
            self.total_iterations = checked_add_receipt(
                self.total_iterations,
                u64::from(receipt.iterations),
                "iteration count",
            )?;
            self.total_operator_applications = checked_add_receipt(
                self.total_operator_applications,
                u64::from(receipt.operator_applications),
                "operator application count",
            )?;
            self.total_preconditioner_applications = checked_add_receipt(
                self.total_preconditioner_applications,
                u64::from(receipt.preconditioner_applications),
                "preconditioner application count",
            )?;
            self.maximum_reduced_residual =
                self.maximum_reduced_residual.max(receipt.relative_residual);
        }
        // A recorded column stands above the gate only where the caller deferred this solver's
        // verdict and certifies the column itself. The maximum stays that of the columns
        // certified here: its readers hold it against the gate.
        self.maximum_complete_residual = self.maximum_complete_residual.max(
            solutions
                .iter()
                .map(|solution| solution.residual.relative_norm)
                .filter(|&residual| residual <= gate)
                .fold(0.0_f64, f64::max),
        );
        Ok(())
    }
}

#[derive(Debug)]
pub(crate) struct FullCmgDirectSolve {
    pub solution: Vec<TwoWaySolution>,
    pub pcg: Vec<PcgReceipt>,
    pub receipt: FullCmgBatchReceipt,
}

#[derive(Debug)]
struct FullCmgSolvedColumn {
    hybrid_solution: Vec<f64>,
    iterations: usize,
    restarts: usize,
    initial_residual_norm: f64,
}

#[derive(Debug)]
struct FullCmgExtractedColumn {
    solution: TwoWaySolution,
    receipt: PcgReceipt,
}

#[derive(Debug)]
pub(crate) struct FullCmgDirectSolver {
    hybrid: HybridGraph,
    solver: HostCmg,
    workspace: Mutex<WorkspacePool>,
    setup: FullCmgSetupReceipt,
    pools_deferred: bool,
    receipt: Mutex<FullCmgReceipt>,
    compatibility_receipt: CmgReceipt,
    tolerances: FullCmgTolerances,
    cancellation: Option<CancellationToken>,
}

impl FullCmgDirectSolver {
    pub(crate) fn map_independent_ordered<Input, Output, Operation>(
        &self,
        input: Vec<Input>,
        operation: Operation,
    ) -> Vec<Output>
    where
        Input: Send,
        Output: Send,
        Operation: Fn(Input) -> Output + Send + Sync,
    {
        self.solver.map_ordered(input, operation)
    }

    #[cfg(test)]
    pub(crate) fn prepare_with_interrupt(
        problem: &CompressedProblem,
        pcg: PcgOptions,
        memory_limit_bytes: u64,
        plan: FullCmgPlanOptions,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<Self> {
        Self::prepare_with_pool_policy(problem, pcg, memory_limit_bytes, plan, interrupt, false)
    }

    pub(crate) fn prepare_with_pool_policy(
        problem: &CompressedProblem,
        pcg: PcgOptions,
        memory_limit_bytes: u64,
        plan: FullCmgPlanOptions,
        interrupt: &mut dyn InterruptCheck,
        defer_pools: bool,
    ) -> Result<Self> {
        interrupt.checkpoint("cmg_full_v2_prepare")?;
        let cancellation = interrupt.cancellation_token();
        let plan = plan.validate()?;
        let fit_tolerance = plan.fit_tolerance;
        let probe_tolerance = plan.probe_tolerance;
        let tolerances = FullCmgTolerances {
            fit_effective: fit_tolerance,
            probe_effective: probe_tolerance,
            fit: PcgOptions {
                tolerance: fit_tolerance * FIT_INNER_TOLERANCE_RATIO,
                ..pcg
            },
            probe: PcgOptions {
                tolerance: probe_tolerance * PROBE_INNER_TOLERANCE_RATIO,
                ..pcg
            },
            fit_complete_residual: complete_residual_tolerance(fit_tolerance),
            probe_complete_residual: complete_residual_tolerance(probe_tolerance),
        };
        tolerances.fit.validate()?;
        tolerances.probe.validate()?;
        let prebuild = prebuild_memory_forecast(problem, plan)?;
        if plan.memory_budget == crate::memory::MemoryBudget::Legacy
            && prebuild.whole_command_peak_bytes > memory_limit_bytes
        {
            return Err(BackendError::new(
                ErrorCode::ResourceLimit,
                "cmg_full_v2_memory_preflight",
                format!(
                    "full-CMG pre-RNG forecast {} exceeds the declared command limit {}",
                    prebuild.whole_command_peak_bytes, memory_limit_bytes
                ),
            ));
        }
        let workspace_budget = plan
            .memory_budget
            .hard_limit(memory_limit_bytes)
            .map(usize::try_from)
            .transpose()
            .map_err(|_| {
                BackendError::new(
                    ErrorCode::ResourceLimit,
                    "cmg_full_v2",
                    "workspace budget is not representable",
                )
            })?;

        let parallel_options = ParallelOptions {
            threads: plan.threads,
            workspace_memory_budget_bytes: workspace_budget,
            ..ParallelOptions::default()
        };
        let runtime = HostPool::new(parallel_options)
            .map_err(|error| map_setup_error(error, "host pool construction"))?;
        let graph_start = Instant::now();
        let hybrid = HybridGraph::from_problem_degree_four_with_interrupt(problem, interrupt)?;
        let graph = runtime
            .graph(
                hybrid.vertices(),
                hybrid.edges().iter().map(|edge| {
                    (
                        usize::try_from(edge.u).expect("validated compact endpoint"),
                        usize::try_from(edge.v).expect("validated compact endpoint"),
                        edge.weight,
                    )
                }),
                cancellation.as_ref().map(CancellationToken::atomic_flag),
            )
            .map_err(|error| map_setup_error(error, "graph conversion"))?;
        let graph_nanoseconds = graph_start.elapsed().as_nanos();
        interrupt.checkpoint("cmg_full_v2_graph_complete")?;

        let solver_start = Instant::now();
        let solver = HostCmg::build(
            &graph,
            FullCmgOptions {
                max_levels: 128,
                ..FullCmgOptions::default()
            },
            runtime,
            cancellation.as_ref().map(CancellationToken::atomic_flag),
        )
        .map_err(|error| map_setup_error(error, "hierarchy construction"))?;
        let solver_nanoseconds = solver_start.elapsed().as_nanos();
        interrupt.checkpoint("cmg_full_v2_solver_complete")?;

        let maximum_batch = solver
            .select_batch_execution(plan.maximum_batch_rhs)
            .map_err(|error| map_setup_error(error, "batch admission"))?;
        let graph_copy_bytes = graph_storage_bytes(&graph)?;
        let (hierarchy_bytes, plan_bytes) = solver
            .storage_bytes()
            .map_err(|error| map_setup_error(error, "CMG ownership accounting"))?;
        let hierarchy_bytes = to_u64(hierarchy_bytes, "retained hierarchy capacity")?;
        let plan_bytes = to_u64(plan_bytes, "unique plan capacity")?;
        let workspace_bytes_each = to_u64(
            maximum_batch.workspace_bytes_each(),
            "standalone workspace bytes",
        )?;
        let admitted_workspace_pool_bytes = to_u64(
            maximum_batch.workspace_pool_bytes(),
            "standalone workspace pool bytes",
        )?;
        let batch_vectors = admitted_batch_vector_bytes(
            to_u64(hybrid.vertices(), "hybrid vertices")?,
            to_u64(problem.workers(), "worker count")?,
            plan,
        )?;
        let runtime_allowance_bytes = to_u64(
            solver
                .runtime_bytes()
                .map_err(|error| map_setup_error(error, "host runtime accounting"))?,
            "host runtime allowance",
        )?;
        let full_cmg_retained = checked_sum_u64(&[
            runtime_allowance_bytes,
            hybrid.predicted_bytes(),
            if plan.memory_budget == crate::memory::MemoryBudget::Legacy {
                graph_copy_bytes
            } else {
                0
            },
            hierarchy_bytes,
            plan_bytes,
            admitted_workspace_pool_bytes,
            if plan.memory_budget == crate::memory::MemoryBudget::Legacy {
                batch_vectors
            } else {
                0
            },
        ])?;
        let allocator_allowance = full_cmg_retained / ALLOCATOR_ALLOWANCE_DIVISOR;
        let full_cmg_peak = checked_sum_u64(&[full_cmg_retained, allocator_allowance])?;
        let admitted_peak_bytes = plan.preparation_peak_bytes.max(checked_sum_u64(&[
            plan.non_cmg_command_peak_bytes,
            full_cmg_peak,
        ])?);
        if hybrid.predicted_bytes() > prebuild.hybrid_bytes
            || graph_copy_bytes > prebuild.graph_bytes
            || hierarchy_bytes > prebuild.hierarchy_bytes
            || plan_bytes > prebuild.plan_bytes
            || admitted_workspace_pool_bytes > prebuild.workspace_pool_bytes
            || batch_vectors > prebuild.batch_vectors_bytes
            || admitted_peak_bytes > prebuild.whole_command_peak_bytes
        {
            return Err(BackendError::invariant(
                "cmg_full_v2_memory_reconcile",
                format!("retained CMG exceeds pre-RNG forecast: hierarchy {hierarchy_bytes}/{}, plan {plan_bytes}/{}, workspace {admitted_workspace_pool_bytes}/{}, command {admitted_peak_bytes}/{}", prebuild.hierarchy_bytes, prebuild.plan_bytes, prebuild.workspace_pool_bytes, prebuild.whole_command_peak_bytes),
            ));
        }
        if plan.memory_budget == crate::memory::MemoryBudget::Legacy
            && plan
                .memory_budget
                .rejects(admitted_peak_bytes, memory_limit_bytes)
        {
            return Err(BackendError::new(
                ErrorCode::ResourceLimit,
                "cmg_full_v2",
                format!(
                    "full-CMG forecast {admitted_peak_bytes} exceeds CMG memory limit {memory_limit_bytes}"
                ),
            ));
        }

        let setup = FullCmgSetupReceipt {
            threads: plan.threads,
            vertices: hybrid.vertices(),
            edges: hybrid.edges().len(),
            hierarchy_levels: solver.preconditioner().hierarchy().levels().len(),
            terminal_vertices: solver
                .preconditioner()
                .hierarchy()
                .levels()
                .last()
                .expect("full-CMG hierarchy is nonempty")
                .graph()
                .vertex_count(),
            graph_copy_bytes,
            runtime_stack_bytes: checked_product_u64(&[
                to_u64(plan.threads, "host workers")?,
                crate::full_cmg_host::STACK_BYTES as u64,
            ])?,
            runtime_allowance_bytes,
            hierarchy_bytes,
            plan_bytes,
            workspace_bytes_each,
            admitted_workspace_pool_bytes,
            admitted_peak_bytes,
            preparation_peak_bytes: plan.preparation_peak_bytes,
            prepared_persistent_bytes: plan.prepared_persistent_bytes,
            non_cmg_command_peak_bytes: plan.non_cmg_command_peak_bytes,
            pre_rng_forecast_bytes: if plan.memory_budget == crate::memory::MemoryBudget::Legacy {
                prebuild.whole_command_peak_bytes
            } else {
                admitted_peak_bytes
            },
            actual_retained_bytes: full_cmg_retained,
            allocator_allowance_bytes: allocator_allowance,
            maximum_batch_rhs: plan.maximum_batch_rhs,
            workspace_count: maximum_batch.concurrency(),
            fit_effective_tolerance: tolerances.fit_effective,
            probe_effective_tolerance: tolerances.probe_effective,
            fit_inner_tolerance: tolerances.fit.tolerance,
            probe_inner_tolerance: tolerances.probe.tolerance,
            graph_nanoseconds,
            solver_nanoseconds,
        };
        let compatibility_receipt = compatibility_receipt(&solver, &setup)?;
        let workspace = Mutex::new(if defer_pools {
            WorkspacePool::default()
        } else {
            solver
                .prepared_workspace(
                    maximum_batch.concurrency(),
                    cancellation.as_ref().map(CancellationToken::atomic_flag),
                )
                .map_err(|error| map_setup_error(error, "scalar pool allocation"))?
        });
        let receipt = Mutex::new(FullCmgReceipt::new(setup));
        let prepared = Self {
            hybrid,
            solver,
            workspace,
            setup,
            pools_deferred: defer_pools,
            receipt,
            compatibility_receipt,
            tolerances,
            cancellation,
        };
        pcg.validate()?;
        Ok(prepared)
    }

    /// Freeze selected capacity while the scalar solve pool is still unallocated.
    pub(crate) fn configure_capacity(&mut self, maximum_rhs: usize) -> Result<()> {
        self.setup = self.forecast_capacity(maximum_rhs)?;
        self.refresh_capacity_receipts()
    }

    /// Price a candidate without allocating or changing the frozen capacity.
    pub(crate) fn forecast_capacity(&self, maximum_rhs: usize) -> Result<FullCmgSetupReceipt> {
        if !self.pools_deferred || maximum_rhs == 0 || maximum_rhs > self.setup.maximum_batch_rhs {
            return Err(BackendError::invariant(
                "cmg_capacity",
                "invalid pre-allocation capacity change",
            ));
        }
        let execution = self
            .solver
            .select_batch_execution(maximum_rhs)
            .map_err(|error| map_setup_error(error, "selected capacity"))?;
        let old_pool = self.setup.admitted_workspace_pool_bytes;
        let new_pool = to_u64(execution.workspace_pool_bytes(), "selected scalar pool")?;
        let mut setup = self.setup;
        setup.actual_retained_bytes = self
            .setup
            .actual_retained_bytes
            .checked_sub(old_pool)
            .and_then(|bytes| bytes.checked_add(new_pool))
            .ok_or_else(|| BackendError::invariant("cmg_capacity", "pool accounting mismatch"))?;
        setup.maximum_batch_rhs = maximum_rhs;
        setup.workspace_count = execution.concurrency();
        setup.admitted_workspace_pool_bytes =
            to_u64(execution.workspace_pool_bytes(), "selected scalar pool")?;
        setup.allocator_allowance_bytes = setup.actual_retained_bytes / ALLOCATOR_ALLOWANCE_DIVISOR;
        setup.admitted_peak_bytes = setup.preparation_peak_bytes.max(checked_sum_u64(&[
            setup.non_cmg_command_peak_bytes,
            setup.actual_retained_bytes,
            setup.allocator_allowance_bytes,
        ])?);
        setup.pre_rng_forecast_bytes = setup.admitted_peak_bytes;
        Ok(setup)
    }

    fn refresh_capacity_receipts(&mut self) -> Result<()> {
        self.setup.allocator_allowance_bytes =
            self.setup.actual_retained_bytes / ALLOCATOR_ALLOWANCE_DIVISOR;
        self.setup.admitted_peak_bytes =
            self.setup.preparation_peak_bytes.max(checked_sum_u64(&[
                self.setup.non_cmg_command_peak_bytes,
                self.setup.actual_retained_bytes,
                self.setup.allocator_allowance_bytes,
            ])?);
        self.setup.pre_rng_forecast_bytes = self.setup.admitted_peak_bytes;
        self.compatibility_receipt = compatibility_receipt(&self.solver, &self.setup)?;
        self.receipt
            .get_mut()
            .map_err(|_| BackendError::invariant("cmg_capacity", "receipt poisoned"))?
            .setup = self.setup;
        Ok(())
    }

    /// Called only after the complete selected command forecast is admitted.
    pub(crate) fn allocate_deferred_pools(&mut self) -> Result<()> {
        if !self.pools_deferred {
            return Err(BackendError::invariant(
                "cmg_capacity",
                "pool allocation called twice",
            ));
        }
        *self
            .workspace
            .get_mut()
            .map_err(|_| BackendError::invariant("cmg_capacity", "workspace poisoned"))? = self
            .solver
            .prepared_workspace(
                self.setup.workspace_count,
                self.cancellation
                    .as_ref()
                    .map(CancellationToken::atomic_flag),
            )
            .map_err(|error| map_setup_error(error, "selected scalar pool allocation"))?;
        self.pools_deferred = false;
        self.refresh_capacity_receipts()
    }

    pub(crate) fn compatibility_receipt(&self) -> &CmgReceipt {
        &self.compatibility_receipt
    }

    pub(crate) fn receipt(&self) -> Result<FullCmgReceipt> {
        self.receipt
            .lock()
            .map(|receipt| receipt.clone())
            .map_err(|_| {
                BackendError::new(
                    ErrorCode::ContextPoisoned,
                    "cmg_full_v2",
                    "full-CMG receipt mutex is poisoned",
                )
            })
    }

    /// Puts back a receipt read with `receipt()`. A caller that goes on after a failed call
    /// uses it so that the call leaves no work on this solver's count.
    pub(crate) fn restore_receipt(&self, saved: FullCmgReceipt) -> Result<()> {
        *self.receipt.lock().map_err(|_| {
            BackendError::new(
                ErrorCode::ContextPoisoned,
                "cmg_full_v2",
                "full-CMG receipt mutex is poisoned",
            )
        })? = saved;
        Ok(())
    }

    /// Counts the work since `before`, read with `receipt()`, once more, but for its time: its columns
    /// stand for as many further right-hand sides that take the same solutions.
    pub(crate) fn count_again(&self, before: &FullCmgReceipt) -> Result<()> {
        let mut receipt = self
            .receipt
            .lock()
            .map_err(|_| BackendError::invariant("cmg_full_v2", "receipt lock poisoned"))?;
        let counts = |x: &mut FullCmgReceipt, visit: &mut dyn FnMut(&mut u64)| {
            for count in [
                &mut x.rhs_count,
                &mut x.batch_calls,
                &mut x.serial_batches,
                &mut x.planned_batches,
                &mut x.across_rhs_batches,
                &mut x.total_iterations,
                &mut x.total_operator_applications,
                &mut x.total_preconditioner_applications,
                &mut x.refinement_attempts,
                &mut x.refined_columns,
            ] {
                visit(count);
            }
        };
        let mut earlier = Vec::new();
        counts(&mut before.clone(), &mut |count| earlier.push(*count));
        let mut earlier = earlier.into_iter();
        counts(&mut receipt, &mut |count| {
            *count += *count - earlier.next().unwrap_or(*count);
        });
        Ok(())
    }

    pub(crate) fn record_model_work(
        &self,
        explicit: usize,
        controlled: usize,
        refined: usize,
    ) -> Result<()> {
        let mut receipt = self.receipt.lock().map_err(|_| {
            BackendError::invariant("cmg_full_v2", "model diagnostics lock poisoned")
        })?;
        let d = &mut receipt.model_diagnostics;
        d.explicit_options_rhs_count = checked_add_receipt(
            d.explicit_options_rhs_count,
            to_u64(explicit, "strict RHS count")?,
            "strict model RHS count",
        )?;
        d.controlled_rhs_count = checked_add_receipt(
            d.controlled_rhs_count,
            to_u64(controlled, "controlled RHS count")?,
            "controlled model RHS count",
        )?;
        d.control_refinement_rhs_count = checked_add_receipt(
            d.control_refinement_rhs_count,
            to_u64(refined, "control refinement count")?,
            "control refinement RHS count",
        )?;
        Ok(())
    }

    pub(crate) fn reconcile_memory(&self, solve_peak: u64) -> Result<()> {
        let mut receipt = self
            .receipt
            .lock()
            .map_err(|_| BackendError::invariant("cmg_full_v2", "receipt lock poisoned"))?;
        let setup = &mut receipt.setup;
        // The final phase forecast includes the hierarchy, pool and reserve
        // once. Replace the preliminary maximum-width planning figure.
        setup.non_cmg_command_peak_bytes = solve_peak
            .checked_sub(setup.actual_retained_bytes + setup.allocator_allowance_bytes)
            .ok_or_else(|| {
                BackendError::invariant("cmg_full_v2", "final forecast omits retained CMG")
            })?;
        setup.admitted_peak_bytes = setup.preparation_peak_bytes.max(solve_peak);
        setup.pre_rng_forecast_bytes = setup.admitted_peak_bytes;
        Ok(())
    }

    pub(crate) fn maximum_complete_residual_tolerance(&self) -> f64 {
        self.tolerances
            .fit_complete_residual
            .max(self.tolerances.probe_complete_residual)
    }

    pub(crate) fn solve_batch_with_interrupt(
        &self,
        operator: &TwoWayOperator<'_>,
        worker_rhs: &[f64],
        firm_rhs: &[f64],
        columns: usize,
        phase: FullCmgPhase,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<FullCmgDirectSolve> {
        let (pcg, gate) = self.phase_options(phase);
        self.solve_batch_with_options_and_interrupt(
            operator, worker_rhs, firm_rhs, columns, pcg, gate, interrupt,
        )
    }

    pub(crate) fn phase_options(&self, phase: FullCmgPhase) -> (PcgOptions, f64) {
        match phase {
            FullCmgPhase::Fit => (self.tolerances.fit, self.tolerances.fit_complete_residual),
            FullCmgPhase::Probe => (
                self.tolerances.probe,
                self.tolerances.probe_complete_residual,
            ),
        }
    }

    /// Strict preparation/inference solves supply their own frozen options.
    /// They use the same owned pool, complete-system gate and warm-start
    /// refinement ladder; ordinary point-probe defaults never override them.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn solve_batch_with_options_and_interrupt(
        &self,
        operator: &TwoWayOperator<'_>,
        worker_rhs: &[f64],
        firm_rhs: &[f64],
        columns: usize,
        pcg: PcgOptions,
        full_residual_tolerance: f64,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<FullCmgDirectSolve> {
        self.solve_batch_deferring(
            operator,
            worker_rhs,
            firm_rhs,
            columns,
            pcg,
            full_residual_tolerance,
            (false, std::slice::from_ref(&(0..columns))),
            interrupt,
        )
    }

    /// As `solve_batch_with_options_and_interrupt`. With `defer`, a column that the frozen
    /// refinements leave above the gate is returned with its residual and not refused: the
    /// caller must certify every returned column by a complete residual of its own. This
    /// solver forms `rhs - diagonal * x - sum`, which cancels at firms with many records, so
    /// its residual can stand above the gate for a solution whose residual, formed row by
    /// row, is far below it. The gate still chooses the columns to refine and sets their
    /// targets, so a call whose columns all meet it does the same arithmetic either way.
    ///
    /// A column's arithmetic is its own but for the refinement, whose absolute target comes from
    /// all failing columns of a call. Here it comes from those of the same one of the `groups`,
    /// which cover the columns: the call returns bit for bit what one call for each group returns.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn solve_batch_deferring(
        &self,
        operator: &TwoWayOperator<'_>,
        worker_rhs: &[f64],
        firm_rhs: &[f64],
        columns: usize,
        pcg: PcgOptions,
        full_residual_tolerance: f64,
        (defer, groups): (bool, &[Range<usize>]),
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<FullCmgDirectSolve> {
        let _profile =
            crate::pipeline_profile::Scope::new(crate::pipeline_profile::Phase::DirectSolve);
        pcg.validate()?;
        if !full_residual_tolerance.is_finite()
            || full_residual_tolerance <= 0.0
            || full_residual_tolerance
                > complete_residual_tolerance(pcg.tolerance)
                    .max(self.maximum_complete_residual_tolerance())
        {
            return Err(BackendError::invalid(
                "cmg_full_v2",
                "invalid complete residual gate",
            ));
        }
        if self.pools_deferred || columns > self.setup.maximum_batch_rhs {
            return Err(BackendError::invariant(
                "cmg_full_v2",
                "solve exceeds the admitted workspace capacity",
            ));
        }
        validate_rhs(operator, worker_rhs, firm_rhs, columns)?;
        interrupt.checkpoint("cmg_full_v2_rhs")?;
        let rhs_start = Instant::now();
        let rhs_values = self.hybrid.vertices().checked_mul(columns).ok_or_else(|| {
            BackendError::new(
                ErrorCode::ResourceLimit,
                "cmg_full_v2_rhs",
                "direct hybrid RHS block length overflow",
            )
        })?;
        let mut right_hand_sides = fallible_zeroed(rhs_values, "direct hybrid RHS block")?;
        if columns > 1 && self.setup.threads > 1 {
            let mut column_indices = Vec::new();
            column_indices.try_reserve_exact(columns).map_err(|_| {
                BackendError::new(
                    ErrorCode::AllocationFailed,
                    "cmg_full_v2_rhs",
                    "could not allocate the admitted RHS-column index",
                )
            })?;
            column_indices.extend(0..columns);
            let schur_columns = self.solver.map_ordered(column_indices, |column| {
                let worker_begin = column * operator.problem().workers();
                let firm_begin = column * operator.problem().firms();
                match &self.cancellation {
                    Some(cancellation) => operator.schur_rhs_with_interrupt(
                        &worker_rhs[worker_begin..worker_begin + operator.problem().workers()],
                        &firm_rhs[firm_begin..firm_begin + operator.problem().firms()],
                        &mut CancellationInterrupt::new(cancellation.clone()),
                    ),
                    None => operator.schur_rhs(
                        &worker_rhs[worker_begin..worker_begin + operator.problem().workers()],
                        &firm_rhs[firm_begin..firm_begin + operator.problem().firms()],
                    ),
                }
            });
            for (column, schur) in schur_columns.into_iter().enumerate() {
                interrupt.checkpoint("cmg_full_v2_rhs_column_complete")?;
                let rhs_begin = column * self.hybrid.vertices();
                right_hand_sides[rhs_begin..rhs_begin + self.hybrid.firms()]
                    .copy_from_slice(&schur?);
            }
        } else {
            for column in 0..columns {
                interrupt.checkpoint("cmg_full_v2_rhs_column")?;
                let worker_begin = column * operator.problem().workers();
                let firm_begin = column * operator.problem().firms();
                let schur = operator.schur_rhs_with_interrupt(
                    &worker_rhs[worker_begin..worker_begin + operator.problem().workers()],
                    &firm_rhs[firm_begin..firm_begin + operator.problem().firms()],
                    interrupt,
                )?;
                let rhs_begin = column * self.hybrid.vertices();
                right_hand_sides[rhs_begin..rhs_begin + self.hybrid.firms()]
                    .copy_from_slice(&schur);
            }
        }
        let rhs_nanoseconds = rhs_start.elapsed().as_nanos();
        interrupt.checkpoint("cmg_full_v2_solve")?;

        let solve_start = Instant::now();
        let full_options = full_pcg_options(pcg)?;
        let (execution, solved_columns) =
            self.solve_scalar_columns(&right_hand_sides, None, columns, &|_| full_options)?;
        let solve_nanoseconds = solve_start.elapsed().as_nanos();
        interrupt.checkpoint("cmg_full_v2_solve_complete")?;

        let extraction_start = Instant::now();
        let mut initial_index = Vec::new();
        initial_index.try_reserve_exact(columns).map_err(|_| {
            BackendError::new(
                ErrorCode::AllocationFailed,
                "cmg_full_v2_extract",
                "could not allocate the admitted source-column index",
            )
        })?;
        initial_index.extend(0..columns);
        let extracted = self.extract_columns_with_interrupt(
            operator,
            worker_rhs,
            firm_rhs,
            &right_hand_sides,
            &initial_index,
            solved_columns,
            Some(full_residual_tolerance),
            interrupt,
        )?;
        let extraction_nanoseconds = extraction_start.elapsed().as_nanos();
        let extraction_concurrency = self.setup.threads.min(columns).max(1);
        let mut solution = Vec::new();
        let mut receipts = Vec::new();
        let mut pcg_attempts = Vec::new();
        solution.try_reserve_exact(columns).map_err(|_| {
            BackendError::new(
                ErrorCode::AllocationFailed,
                "cmg_full_v2_extract",
                "could not allocate the admitted final-column solution",
            )
        })?;
        receipts.try_reserve_exact(columns).map_err(|_| {
            BackendError::new(
                ErrorCode::AllocationFailed,
                "cmg_full_v2_extract",
                "could not allocate the admitted final-column receipt",
            )
        })?;
        pcg_attempts.try_reserve_exact(columns).map_err(|_| {
            BackendError::new(
                ErrorCode::AllocationFailed,
                "cmg_full_v2_extract",
                "could not allocate the admitted PCG-attempt receipt",
            )
        })?;
        for value in extracted {
            pcg_attempts.push(value.receipt.clone());
            receipts.push(value.receipt);
            solution.push(value.solution);
        }
        let initial_receipt = FullCmgBatchReceipt {
            execution,
            rhs_count: columns,
            concurrency: self
                .solver
                .select_batch_execution(columns)
                .map_err(|error| map_solve_error(error, "batch routing receipt"))?
                .concurrency(),
            extraction_concurrency,
            rhs_nanoseconds,
            solve_nanoseconds,
            extraction_nanoseconds,
        };
        let mut batch_receipts = vec![initial_receipt];
        let mut refinement_attempts = 0_usize;
        let mut refined_columns = 0_usize;
        for (round, factor) in REFINEMENT_FACTORS.into_iter().enumerate() {
            // The failing columns of all groups, and the numbers of those of each group.
            let mut failing = Vec::new();
            let mut together = Vec::new();
            for own in groups {
                let found = failing_columns(
                    &solution[own.clone()],
                    &receipts[own.clone()],
                    full_residual_tolerance,
                )?;
                if !found.is_empty() {
                    together.push(found.len());
                    failing.extend(found.into_iter().map(|column| own.start + column));
                }
            }
            if failing.is_empty() {
                break;
            }
            interrupt.checkpoint("cmg_full_v2_refinement")?;
            refinement_attempts += together.len();
            refined_columns = refined_columns.checked_add(failing.len()).ok_or_else(|| {
                BackendError::new(
                    ErrorCode::ResourceLimit,
                    "cmg_full_v2_refinement",
                    "refined-column count overflow",
                )
            })?;
            let refinement_rhs_start = Instant::now();
            let mut refinement_rhs = Vec::new();
            let mut refinement_initial = Vec::new();
            let refinement_values = self
                .hybrid
                .vertices()
                .checked_mul(failing.len())
                .ok_or_else(|| {
                    BackendError::new(
                        ErrorCode::ResourceLimit,
                        "cmg_full_v2_refinement",
                        "refinement RHS block length overflow",
                    )
                })?;
            refinement_rhs
                .try_reserve_exact(refinement_values)
                .map_err(|_| {
                    BackendError::new(
                        ErrorCode::AllocationFailed,
                        "cmg_full_v2_refinement",
                        "could not allocate the admitted refinement RHS block",
                    )
                })?;
            refinement_initial
                .try_reserve_exact(refinement_values)
                .map_err(|_| {
                    BackendError::new(
                        ErrorCode::AllocationFailed,
                        "cmg_full_v2_refinement",
                        "could not allocate the admitted refinement warm-start block",
                    )
                })?;
            refinement_initial.resize(refinement_values, 0.0);
            for (refinement_column, &column) in failing.iter().enumerate() {
                interrupt.checkpoint("cmg_full_v2_refinement_rhs")?;
                let begin = column * self.hybrid.vertices();
                refinement_rhs
                    .extend_from_slice(&right_hand_sides[begin..begin + self.hybrid.vertices()]);
                let initial_begin = refinement_column * self.hybrid.vertices();
                self.hybrid.lift_firm_into(
                    &solution[column].firm,
                    &mut refinement_initial[initial_begin..initial_begin + self.hybrid.vertices()],
                )?;
            }
            let refinement_rhs_nanoseconds = refinement_rhs_start.elapsed().as_nanos();
            let mut norms = refinement_rhs
                .chunks_exact(self.hybrid.vertices())
                .map(euclidean_norm);
            let mut refinement_options = Vec::with_capacity(failing.len());
            for count in together {
                let smallest_rhs_norm = norms.by_ref().take(count).fold(f64::INFINITY, f64::min);
                let options = refinement_pcg_options(
                    pcg,
                    factor,
                    full_residual_tolerance,
                    smallest_rhs_norm,
                )?;
                refinement_options.extend((0..count).map(|_| options));
            }
            let refinement_solve_start = Instant::now();
            let (refinement_execution, refined_solved) = self.solve_scalar_columns(
                &refinement_rhs,
                Some(&refinement_initial),
                failing.len(),
                &|column| refinement_options[column],
            )?;
            let refinement_solve_nanoseconds = refinement_solve_start.elapsed().as_nanos();
            interrupt.checkpoint("cmg_full_v2_refinement_solve_complete")?;
            let refinement_extract_start = Instant::now();
            let refined = self.extract_columns_with_interrupt(
                operator,
                worker_rhs,
                firm_rhs,
                &refinement_rhs,
                &failing,
                refined_solved,
                (round + 1 < REFINEMENT_FACTORS.len()).then_some(full_residual_tolerance),
                interrupt,
            )?;
            let refinement_extraction_nanoseconds = refinement_extract_start.elapsed().as_nanos();
            for (&column, value) in failing.iter().zip(refined) {
                pcg_attempts.push(value.receipt.clone());
                solution[column] = value.solution;
                receipts[column] = value.receipt;
            }
            batch_receipts.push(FullCmgBatchReceipt {
                execution: refinement_execution,
                rhs_count: failing.len(),
                concurrency: self
                    .solver
                    .select_batch_execution(failing.len())
                    .map_err(|error| map_solve_error(error, "refinement routing receipt"))?
                    .concurrency(),
                extraction_concurrency: self.setup.threads.min(failing.len()).max(1),
                rhs_nanoseconds: refinement_rhs_nanoseconds,
                solve_nanoseconds: refinement_solve_nanoseconds,
                extraction_nanoseconds: refinement_extraction_nanoseconds,
            });
        }
        // With `defer` only a residual that is not a finite number is still refused here.
        let refused = if defer {
            f64::INFINITY
        } else {
            full_residual_tolerance
        };
        let failing = failing_columns(&solution, &receipts, refused)?;
        if let Some(&column) = failing.first() {
            return Err(BackendError::new(
                ErrorCode::FullResidualFailed,
                "cmg_full_v2_refinement",
                format!(
                    "zero-based RHS column {column}: reduced residual {} or complete residual {} exceeds tolerance {full_residual_tolerance} after {} frozen same-route refinements",
                    receipts[column].relative_residual,
                    solution[column].residual.relative_norm,
                    REFINEMENT_FACTORS.len()
                ),
            ));
        }
        self.receipt
            .lock()
            .map_err(|_| {
                BackendError::new(
                    ErrorCode::ContextPoisoned,
                    "cmg_full_v2",
                    "full-CMG receipt mutex is poisoned",
                )
            })?
            .record_solve(
                columns,
                &batch_receipts,
                &pcg_attempts,
                &solution,
                refinement_attempts,
                refined_columns,
                full_residual_tolerance,
            )?;
        Ok(FullCmgDirectSolve {
            solution,
            pcg: receipts,
            receipt: initial_receipt,
        })
    }

    fn solve_scalar_columns(
        &self,
        right_hand_sides: &[f64],
        initial_guesses: Option<&[f64]>,
        columns: usize,
        // By column.
        options: &(dyn Fn(usize) -> FullPcgOptions + Sync),
    ) -> Result<(FullCmgExecution, Vec<FullCmgSolvedColumn>)> {
        let report = self
            .solver
            .select_batch_execution(columns)
            .map_err(|error| map_solve_error(error, "batch routing"))?;
        let mut workspace = self.workspace.lock().map_err(|_| {
            BackendError::new(
                ErrorCode::ContextPoisoned,
                "cmg_full_v2",
                "standalone CMG workspace mutex is poisoned",
            )
        })?;
        let solved = self
            .solver
            .solve_columns(
                right_hand_sides,
                initial_guesses,
                columns,
                options,
                &mut workspace,
                self.cancellation
                    .as_ref()
                    .map(CancellationToken::atomic_flag),
            )
            .map_err(|error| map_solve_error(error, "direct hybrid batch"))?;
        let execution = scalar_execution(report.execution());
        let mut columns = Vec::new();
        columns.try_reserve_exact(solved.len()).map_err(|_| {
            BackendError::new(
                ErrorCode::AllocationFailed,
                "cmg_full_v2_solve",
                "could not allocate the admitted solved-column receipt",
            )
        })?;
        columns.extend(solved.into_iter().map(scalar_column));
        Ok((execution, columns))
    }

    #[allow(clippy::too_many_arguments)]
    fn extract_columns_with_interrupt(
        &self,
        operator: &TwoWayOperator<'_>,
        worker_rhs: &[f64],
        firm_rhs: &[f64],
        right_hand_sides: &[f64],
        source_columns: &[usize],
        solved_columns: Vec<FullCmgSolvedColumn>,
        refined_above: Option<f64>,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<Vec<FullCmgExtractedColumn>> {
        if source_columns.len() != solved_columns.len() {
            return Err(BackendError::invariant(
                "cmg_full_v2_extract",
                "source-column and solved-column counts differ",
            ));
        }
        let extraction_concurrency = self.setup.threads.min(source_columns.len()).max(1);
        let mut output = Vec::new();
        output
            .try_reserve_exact(source_columns.len())
            .map_err(|_| {
                BackendError::new(
                    ErrorCode::AllocationFailed,
                    "cmg_full_v2_extract",
                    "could not allocate the admitted extracted-column result",
                )
            })?;
        let mut pending = source_columns
            .iter()
            .copied()
            .zip(solved_columns)
            .enumerate();
        loop {
            interrupt.checkpoint("cmg_full_v2_extract_chunk")?;
            let mut chunk = Vec::new();
            chunk
                .try_reserve_exact(extraction_concurrency)
                .map_err(|_| {
                    BackendError::new(
                        ErrorCode::AllocationFailed,
                        "cmg_full_v2_extract",
                        "could not allocate the admitted extraction chunk",
                    )
                })?;
            chunk.extend(pending.by_ref().take(extraction_concurrency));
            if chunk.is_empty() {
                break;
            }
            let extracted =
                self.solver
                    .map_ordered(
                        chunk,
                        |(rhs_column, (source_column, solved_column))| match &self.cancellation {
                            Some(cancellation) => self.extract_solved_column(
                                operator,
                                worker_rhs,
                                firm_rhs,
                                right_hand_sides,
                                source_column,
                                rhs_column,
                                solved_column,
                                refined_above,
                                &mut CancellationInterrupt::new(cancellation.clone()),
                            ),
                            None => self.extract_solved_column(
                                operator,
                                worker_rhs,
                                firm_rhs,
                                right_hand_sides,
                                source_column,
                                rhs_column,
                                solved_column,
                                refined_above,
                                &mut NeverInterrupt,
                            ),
                        },
                    );
            for extracted_column in extracted {
                interrupt.checkpoint("cmg_full_v2_extract_complete")?;
                output.push(extracted_column?);
            }
        }
        Ok(output)
    }

    fn finish_solved_column(
        &self,
        operator: &TwoWayOperator<'_>,
        solved: FullCmgSolvedColumn,
    ) -> Result<(Vec<f64>, Vec<f64>, PcgReceipt)> {
        let iterations = u32::try_from(solved.iterations).map_err(|_| {
            BackendError::new(
                ErrorCode::ResourceLimit,
                "cmg_full_v2",
                "standalone CMG iteration count exceeds u32",
            )
        })?;
        let replacements = u32::try_from(solved.restarts).map_err(|_| {
            BackendError::new(
                ErrorCode::ResourceLimit,
                "cmg_full_v2",
                "standalone CMG restart count exceeds u32",
            )
        })?;
        let zero_rhs = solved.initial_residual_norm == 0.0;
        let mut hybrid_solution = solved.hybrid_solution;
        self.hybrid.normalize_firm_mean(&mut hybrid_solution)?;
        let mut firm = Vec::new();
        firm.try_reserve_exact(self.hybrid.firms()).map_err(|_| {
            BackendError::new(
                ErrorCode::AllocationFailed,
                "cmg_full_v2_extract",
                "could not allocate the admitted firm solution",
            )
        })?;
        firm.extend_from_slice(&hybrid_solution[..self.hybrid.firms()]);
        let reduced = operator.reduce_full_firm(&firm)?;
        let operator_applications = iterations.checked_add(replacements).ok_or_else(|| {
            BackendError::new(
                ErrorCode::ResourceLimit,
                "cmg_full_v2",
                "standalone CMG operator-application count overflow",
            )
        })?;
        Ok((
            firm,
            reduced,
            PcgReceipt {
                iterations,
                relative_residual: 0.0,
                residual_replacements: replacements,
                operator_applications,
                preconditioner_applications: iterations,
                zero_rhs,
            },
        ))
    }

    /// The worker effects of a solved column and its residuals. A column is refined where its reduced or
    /// its complete residual is above the gate. Where a refinement can still follow, `refined_above`
    /// is the gate, and a column whose reduced residual is above it comes back without the
    /// worker effects and with an infinite complete residual: its refinement needs neither.
    #[allow(clippy::too_many_arguments)]
    fn extract_solved_column(
        &self,
        operator: &TwoWayOperator<'_>,
        worker_rhs: &[f64],
        firm_rhs: &[f64],
        right_hand_sides: &[f64],
        source_column: usize,
        rhs_column: usize,
        solved_column: FullCmgSolvedColumn,
        refined_above: Option<f64>,
        interrupt: &mut dyn InterruptCheck,
    ) -> Result<FullCmgExtractedColumn> {
        let worker_begin = source_column * operator.problem().workers();
        let firm_begin = source_column * operator.problem().firms();
        let (firm, reduced, mut receipt) = self.finish_solved_column(operator, solved_column)?;
        let rhs_begin = rhs_column * self.hybrid.vertices();
        receipt.relative_residual = reduced_relative_residual(
            operator,
            &reduced,
            &right_hand_sides[rhs_begin..rhs_begin + self.hybrid.firms()],
            interrupt,
        )?;
        receipt.zero_rhs =
            stable_norm(&right_hand_sides[rhs_begin..rhs_begin + self.hybrid.firms()]) == 0.0;
        let reduced_residual = receipt.relative_residual;
        if refined_above.is_some_and(|gate| reduced_residual > gate) {
            return Ok(FullCmgExtractedColumn {
                solution: TwoWaySolution {
                    worker: Vec::new(),
                    firm,
                    reduced_firm: reduced,
                    residual: FullResidual {
                        worker: Vec::new(),
                        firm: Vec::new(),
                        absolute_norm: f64::INFINITY,
                        relative_norm: f64::INFINITY,
                        rhs_norm: f64::NAN,
                    },
                },
                receipt,
            });
        }
        let worker = operator.reconstruct_worker_with_interrupt(
            &worker_rhs[worker_begin..worker_begin + operator.problem().workers()],
            &firm,
            interrupt,
        )?;
        let residual = operator.full_residual_with_interrupt(
            &worker,
            &firm,
            &worker_rhs[worker_begin..worker_begin + operator.problem().workers()],
            &firm_rhs[firm_begin..firm_begin + operator.problem().firms()],
            interrupt,
        )?;
        Ok(FullCmgExtractedColumn {
            solution: TwoWaySolution {
                worker,
                firm,
                reduced_firm: reduced,
                residual,
            },
            receipt,
        })
    }
}

fn complete_residual_tolerance(tolerance: f64) -> f64 {
    (10.0 * tolerance).max(1.0e-11)
}

fn full_pcg_options(options: PcgOptions) -> Result<FullPcgOptions> {
    options.validate()?;
    Ok(FullPcgOptions {
        relative_tolerance: options.tolerance,
        absolute_tolerance: 0.0,
        max_iterations: usize::try_from(options.maximum_iterations).map_err(|_| {
            BackendError::new(
                ErrorCode::ResourceLimit,
                "cmg_full_v2",
                "maximum iteration count is not representable",
            )
        })?,
        residual_recompute_interval: usize::try_from(options.residual_replacement_interval)
            .map_err(|_| {
                BackendError::new(
                    ErrorCode::ResourceLimit,
                    "cmg_full_v2",
                    "residual replacement interval is not representable",
                )
            })?,
        validation: ValidationOptions::default(),
    })
}

/// Refinement targets the gate's own norm, `||r|| <= factor * gate * ||b||`.
/// CMG's relative stop also scales by `||A|| ||x||`, so tightening only its
/// relative tolerance cannot rescue a column whose solution is large relative
/// to its right-hand side. One option set serves the batch, so the smallest
/// failing right-hand-side norm sets the shared absolute target.
fn refinement_pcg_options(
    pcg: PcgOptions,
    factor: f64,
    full_residual_tolerance: f64,
    smallest_rhs_norm: f64,
) -> Result<FullPcgOptions> {
    let mut options = full_pcg_options(pcg)?;
    let target = factor * full_residual_tolerance * smallest_rhs_norm;
    if target.is_finite() && target > 0.0 {
        options.relative_tolerance = 0.0;
        options.absolute_tolerance = target;
    } else {
        options.relative_tolerance = pcg.tolerance * factor;
    }
    Ok(options)
}

fn euclidean_norm(values: &[f64]) -> f64 {
    let scale = values.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    if scale == 0.0 || !scale.is_finite() {
        return scale;
    }
    scale
        * values
            .iter()
            .map(|v| (v / scale).powi(2))
            .sum::<f64>()
            .sqrt()
}

fn validate_rhs(
    operator: &TwoWayOperator<'_>,
    worker_rhs: &[f64],
    firm_rhs: &[f64],
    columns: usize,
) -> Result<()> {
    let worker_values = operator.problem().workers().checked_mul(columns);
    let firm_values = operator.problem().firms().checked_mul(columns);
    if columns == 0
        || worker_values != Some(worker_rhs.len())
        || firm_values != Some(firm_rhs.len())
    {
        return Err(BackendError::invalid(
            "cmg_full_v2",
            "direct hybrid batch RHS arrays have incompatible dimensions",
        ));
    }
    Ok(())
}

fn reduced_relative_residual(
    operator: &TwoWayOperator<'_>,
    solution: &[f64],
    rhs: &[f64],
    interrupt: &mut dyn InterruptCheck,
) -> Result<f64> {
    let mut action = fallible_zeroed(rhs.len(), "reduced residual workspace")?;
    operator.apply_with_interrupt(solution, &mut action, interrupt)?;
    for (value, expected) in action.iter_mut().zip(rhs) {
        *value = *expected - *value;
    }
    let residual = stable_norm(&action);
    let scale = stable_norm(rhs);
    Ok(if scale == 0.0 {
        residual
    } else {
        residual / scale
    })
}

fn failing_columns(
    solutions: &[TwoWaySolution],
    receipts: &[PcgReceipt],
    tolerance: f64,
) -> Result<Vec<usize>> {
    if solutions.len() != receipts.len() {
        return Err(BackendError::invalid(
            "cmg_full_v2_refinement",
            "solution and reduced-residual receipt counts differ",
        ));
    }
    let mut failing = Vec::new();
    failing.try_reserve_exact(solutions.len()).map_err(|_| {
        BackendError::new(
            ErrorCode::AllocationFailed,
            "cmg_full_v2_refinement",
            "could not allocate the admitted refinement-column index",
        )
    })?;
    for (column, (solution, receipt)) in solutions.iter().zip(receipts).enumerate() {
        let complete = solution.residual.relative_norm;
        let reduced = receipt.relative_residual;
        if !complete.is_finite()
            || complete > tolerance
            || !reduced.is_finite()
            || reduced > tolerance
        {
            failing.push(column);
        }
    }
    Ok(failing)
}

fn fallible_zeroed(length: usize, context: &'static str) -> Result<Vec<f64>> {
    let mut values = Vec::new();
    values.try_reserve_exact(length).map_err(|_| {
        BackendError::new(
            ErrorCode::AllocationFailed,
            "cmg_full_v2_memory",
            format!("could not allocate the admitted {context}"),
        )
    })?;
    values.resize(length, 0.0);
    Ok(values)
}

fn compatibility_receipt(solver: &HostCmg, setup: &FullCmgSetupReceipt) -> Result<CmgReceipt> {
    let levels = solver.preconditioner().hierarchy().levels();
    let fine_edges = levels[0].graph().edge_count();
    let fine_vertices = levels[0].graph().vertex_count();
    let edge_total = levels
        .iter()
        .map(|level| level.graph().edge_count())
        .sum::<usize>();
    let vertex_total = levels
        .iter()
        .map(|level| level.graph().vertex_count())
        .sum::<usize>();
    let mut level = Vec::with_capacity(levels.len());
    for (index, current) in levels.iter().enumerate() {
        level.push(CmgLevelReceipt {
            level: index,
            vertices: current.graph().vertex_count(),
            edges: current.graph().edge_count(),
            coarse_vertices: levels
                .get(index + 1)
                .map(|next| next.graph().vertex_count()),
            reduction: levels.get(index + 1).map(|next| {
                1.0 - next.graph().vertex_count() as f64 / current.graph().vertex_count() as f64
            }),
            method: levels
                .get(index + 1)
                .map(|_| AggregationMethod::CanonicalPacking),
        });
    }
    Ok(CmgReceipt {
        levels: levels.len(),
        fine_vertices,
        fine_edges,
        terminal_vertices: levels
            .last()
            .expect("standalone CMG hierarchy is nonempty")
            .graph()
            .vertex_count(),
        edge_complexity: edge_total as f64 / fine_edges.max(1) as f64,
        vertex_complexity: vertex_total as f64 / fine_vertices.max(1) as f64,
        structural_bytes: setup
            .graph_copy_bytes
            .checked_add(setup.hierarchy_bytes)
            .and_then(|value| value.checked_add(setup.plan_bytes))
            .ok_or_else(|| {
                BackendError::new(
                    ErrorCode::ResourceLimit,
                    "cmg_full_v2",
                    "compatibility structural-byte count overflow",
                )
            })?,
        workspace_bytes: setup.workspace_bytes_each,
        preconditioner_bytes: 0,
        dense_factor_bytes: 0,
        level,
    })
}

fn scalar_column(result: ColumnResult) -> FullCmgSolvedColumn {
    FullCmgSolvedColumn {
        iterations: result.iterations(),
        restarts: result.restarts(),
        initial_residual_norm: result.initial_residual_norm(),
        hybrid_solution: result.into_solution(),
    }
}

const fn scalar_execution(execution: ParallelPcgExecution) -> FullCmgExecution {
    match execution {
        ParallelPcgExecution::Serial => FullCmgExecution::Serial,
        ParallelPcgExecution::Planned => FullCmgExecution::Planned,
        ParallelPcgExecution::AcrossRightHandSides => FullCmgExecution::AcrossRightHandSides,
    }
}

fn graph_storage_bytes(graph: &Laplacian) -> Result<u64> {
    checked_sum_u64(&[
        checked_product_u64(&[to_u64(graph.edge_count(), "standalone edge count")?, 16])?,
        checked_product_u64(&[to_u64(graph.vertex_count(), "standalone vertex count")?, 8])?,
    ])
}

pub(crate) fn prebuild_memory_forecast(
    problem: &CompressedProblem,
    plan: FullCmgPlanOptions,
) -> Result<FullCmgPrebuildMemory> {
    let firms = to_u64(problem.firms(), "firm count")?;
    let workers = to_u64(problem.workers(), "worker count")?;
    let cells = to_u64(problem.cells(), "cell count")?;
    prebuild_memory_forecast_counts(firms, workers, cells, plan)
}

fn prebuild_memory_forecast_counts(
    firms: u64,
    workers: u64,
    cells: u64,
    plan: FullCmgPlanOptions,
) -> Result<FullCmgPrebuildMemory> {
    let vertices = firms.checked_add(workers).ok_or_else(|| {
        BackendError::new(
            ErrorCode::ResourceLimit,
            "cmg_full_v2_memory_preflight",
            "hybrid vertex upper bound overflow",
        )
    })?;
    // Degree four contributes six clique edges for four compressed cells;
    // all other degrees contribute no more than one edge per cell. Retain a
    // checked conservative upper bound before constructing the graph or RNG.
    let edges = cells
        .checked_mul(3)
        .and_then(|n| n.checked_add(1))
        .ok_or_else(|| {
            BackendError::new(
                ErrorCode::ResourceLimit,
                "cmg_full_v2_memory_preflight",
                "degree-four edge bound overflow",
            )
        })?
        / 2;
    let hybrid_bytes = checked_sum_u64(&[
        checked_product_u64(&[vertices, 48])?,
        checked_product_u64(&[edges, 40])?,
        checked_product_u64(&[workers, 4])?,
    ])?;
    let graph_bytes = checked_sum_u64(&[
        checked_product_u64(&[edges, 16])?,
        checked_product_u64(&[vertices, 8])?,
    ])?;
    let initial_nonzeros = edges
        .checked_mul(2)
        .and_then(|value| value.checked_add(vertices))
        .ok_or_else(|| {
            BackendError::new(
                ErrorCode::ResourceLimit,
                "cmg_full_v2_memory_preflight",
                "hybrid matrix-nonzero upper bound overflow",
            )
        })?;
    // The pinned hierarchy retains at most the fine graph plus five times its
    // initial matrix nonzeros before its deterministic fill guard terminates.
    // The byte multipliers cover graph/aggregation/centering metadata, CSR
    // plan copies, and every vector owned by one PCG/V-cycle workspace.
    // Unified controlled construction reserves the level descriptor bank up
    // front. Its capacity persists even when a tiny graph terminates at level 1.
    let hierarchy_bytes = checked_sum_u64(&[
        checked_product_u64(&[initial_nonzeros, 512])?,
        checked_product_u64(&[128, std::mem::size_of::<cmg::HierarchyLevel>() as u64])?,
    ])?;
    let plan_bytes = checked_product_u64(&[initial_nonzeros, 128])?;
    let workspace_each = checked_product_u64(&[initial_nonzeros, 512])?;
    let workspace_count = to_u64(plan.threads.min(plan.maximum_batch_rhs), "workspace count")?;
    let workspace_pool_bytes = checked_product_u64(&[workspace_each, workspace_count])?;
    let batch_vectors_bytes = admitted_batch_vector_bytes(vertices, workers, plan)?;
    let runtime_allowance_bytes = to_u64(
        crate::full_cmg_host::runtime_bytes(plan.threads)
            .map_err(|error| map_setup_error(error, "host runtime forecast"))?,
        "host runtime allowance",
    )?;
    let retained = checked_sum_u64(&[
        runtime_allowance_bytes,
        hybrid_bytes,
        graph_bytes,
        hierarchy_bytes,
        plan_bytes,
        workspace_pool_bytes,
        batch_vectors_bytes,
    ])?;
    let allocator_allowance_bytes = retained / ALLOCATOR_ALLOWANCE_DIVISOR;
    let full_cmg_peak_bytes = checked_sum_u64(&[retained, allocator_allowance_bytes])?;
    let whole_command_peak_bytes = plan.preparation_peak_bytes.max(checked_sum_u64(&[
        plan.non_cmg_command_peak_bytes,
        full_cmg_peak_bytes,
    ])?);
    Ok(FullCmgPrebuildMemory {
        runtime_allowance_bytes,
        hybrid_bytes,
        graph_bytes,
        hierarchy_bytes,
        plan_bytes,
        workspace_pool_bytes,
        batch_vectors_bytes,
        allocator_allowance_bytes,
        full_cmg_peak_bytes,
        whole_command_peak_bytes,
    })
}

fn admitted_batch_vector_bytes(
    vertices: u64,
    workers: u64,
    plan: FullCmgPlanOptions,
) -> Result<u64> {
    let maximum_batch_rhs = to_u64(plan.maximum_batch_rhs, "maximum batch RHS")?;
    let live_blocks = checked_product_u64(&[
        vertices,
        maximum_batch_rhs,
        8,
        MAXIMUM_LIVE_BATCH_VECTOR_BLOCKS,
    ])?;
    let parallel_rhs_workers = if plan.threads > 1 && plan.maximum_batch_rhs > 1 {
        checked_product_u64(&[
            workers,
            to_u64(
                plan.threads.min(plan.maximum_batch_rhs),
                "parallel RHS columns",
            )?,
            8,
        ])?
    } else {
        0
    };
    checked_sum_u64(&[
        live_blocks,
        parallel_rhs_workers,
        queue_metadata_bytes(plan.maximum_batch_rhs)?,
    ])
}

pub(crate) fn queue_metadata_bytes(columns: usize) -> Result<u64> {
    to_u64(
        HostCmg::queue_metadata_bytes(columns)
            .map_err(|error| map_setup_error(error, "queue metadata forecast"))?,
        "queue metadata bytes",
    )
}

fn to_u64(value: usize, context: &'static str) -> Result<u64> {
    u64::try_from(value).map_err(|_| {
        BackendError::new(
            ErrorCode::ResourceLimit,
            "cmg_full_v2",
            format!("{context} is not representable as u64"),
        )
    })
}

fn checked_product_u64(values: &[u64]) -> Result<u64> {
    values.iter().try_fold(1_u64, |product, value| {
        product.checked_mul(*value).ok_or_else(|| {
            BackendError::new(
                ErrorCode::ResourceLimit,
                "cmg_full_v2",
                "full-CMG memory product overflow",
            )
        })
    })
}

fn checked_sum_u64(values: &[u64]) -> Result<u64> {
    values.iter().try_fold(0_u64, |sum, value| {
        sum.checked_add(*value).ok_or_else(|| {
            BackendError::new(
                ErrorCode::ResourceLimit,
                "cmg_full_v2",
                "full-CMG memory sum overflow",
            )
        })
    })
}

fn checked_add_receipt(left: u64, right: u64, context: &'static str) -> Result<u64> {
    left.checked_add(right).ok_or_else(|| {
        BackendError::new(
            ErrorCode::ResourceLimit,
            "cmg_full_v2",
            format!("full-CMG {context} overflow"),
        )
    })
}

fn map_setup_error(error: CmgError, context: &'static str) -> BackendError {
    let code = match error {
        CmgError::AllocationFailed { .. } => ErrorCode::AllocationFailed,
        CmgError::Cancelled { .. } => ErrorCode::UserBreak,
        CmgError::MemoryBudgetExceeded { .. } => ErrorCode::ResourceLimit,
        _ => ErrorCode::CmgSetupFailed,
    };
    BackendError::new(code, "cmg_full_v2", format!("{context}: {error}"))
}

fn map_solve_error(error: CmgError, context: &'static str) -> BackendError {
    let code = match error {
        CmgError::AllocationFailed { .. } => ErrorCode::AllocationFailed,
        CmgError::Cancelled { .. } => ErrorCode::UserBreak,
        CmgError::MaximumIterations { .. } => ErrorCode::PcgMaxIterations,
        CmgError::PcgBreakdown { .. } => ErrorCode::PcgCurvatureBreakdown,
        CmgError::MemoryBudgetExceeded { .. } => ErrorCode::ResourceLimit,
        CmgError::ResidualVerificationFailed { .. } => ErrorCode::FullResidualFailed,
        _ => ErrorCode::CmgApplyFailed,
    };
    BackendError::new(code, "cmg_full_v2", format!("{context}: {error}"))
}

/// A network on which the complete residual of this solver's own check is dominated by its
/// rounding. Shared with the tests of the model adapter.
#[cfg(test)]
pub(crate) mod weak_link {
    use crate::problem::{CanonicalInput, CompressedProblem};
    use crate::types::InputColumns;

    pub(crate) struct WeakLink {
        pub problem: CompressedProblem,
        pub worker_rhs: Vec<f64>,
        pub firm_rhs: Vec<f64>,
        /// The exact prediction of every row.
        pub prediction: Vec<f64>,
    }

    /// Two blocks of 300 firms, each a ring with chords, joined by two movers. Firm `k` of a
    /// block has one stayer with `stayer(k)` records. The exact solution is a step between the
    /// blocks, with levels that are not dyadic so that products with them round. Only the four
    /// records of the two joining movers have a prediction other than zero: the right-hand
    /// side is small against the solution, and `rhs - diagonal * x - sum` in the firm
    /// equations cancels terms of the size of the stayers' records.
    pub(crate) fn weak_link(stayer: impl Fn(usize) -> u64) -> WeakLink {
        const BLOCK: usize = 300;
        let level = |firm: usize| {
            if firm < BLOCK {
                0.731_058_578_630_004_9
            } else {
                -0.268_941_421_369_995_1
            }
        };
        let mut worker = Vec::new();
        let mut firm = Vec::new();
        let mut frequency = Vec::new();
        let mut effect: Vec<f64> = Vec::new();
        let mut add = |firms: &[usize], records: u64, value: f64| {
            effect.push(value);
            for &j in firms {
                worker.push(effect.len() as u64);
                firm.push(j as u64 + 1);
                frequency.push(records);
            }
        };
        for base in [0, BLOCK] {
            for k in 0..BLOCK {
                add(&[base + k, base + (k + 1) % BLOCK], 1, -level(base));
                add(&[base + k, base + (7 * k + 3) % BLOCK], 1, -level(base));
                add(&[base + k], stayer(k), -level(base));
            }
        }
        add(&[0, BLOCK], 1, 0.0);
        add(&[5, BLOCK + 5], 1, 0.0);
        let rows = worker.len();
        let problem = CanonicalInput::from_validated(
            InputColumns {
                worker,
                firm,
                deletion: (1..=rows as u64).collect(),
                outcome: vec![0.0; rows],
                frequency,
                target_weight: vec![1.0; rows],
                controls: Vec::new(),
            }
            .validate()
            .expect("weak-link fixture"),
        )
        .expect("canonical")
        .compress(&vec![true; rows])
        .expect("compressed");
        let mut worker_rhs = vec![0.0; problem.workers()];
        let mut firm_rhs = vec![0.0; problem.firms()];
        let mut prediction = vec![0.0; problem.outcome.len()];
        for (row, prediction) in prediction.iter_mut().enumerate() {
            let (i, j) = (
                problem.row_worker[row] as usize,
                problem.row_firm[row] as usize,
            );
            *prediction = effect[i] + level(j);
            let weighted = problem.frequency[row] as f64 * *prediction;
            worker_rhs[i] += weighted;
            firm_rhs[j] += weighted;
        }
        WeakLink {
            problem,
            worker_rhs,
            firm_rhs,
            prediction,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interrupt::NeverInterrupt;
    use crate::problem::CanonicalInput;
    use crate::types::InputColumns;

    fn fixture() -> CompressedProblem {
        CanonicalInput::from_validated(
            InputColumns {
                worker: vec![1, 1, 2, 2, 3, 3, 4, 4],
                firm: vec![1, 2, 2, 3, 3, 4, 4, 1],
                deletion: (1..=8).collect(),
                outcome: vec![1.0, -0.5, 0.75, -1.25, 0.25, 1.5, -0.75, 0.5],
                frequency: vec![1; 8],
                target_weight: vec![1.0; 8],
                controls: Vec::new(),
            }
            .validate()
            .expect("fixture"),
        )
        .expect("canonical")
        .compress(&[true; 8])
        .expect("compressed")
    }

    fn test_plan() -> FullCmgPlanOptions {
        FullCmgPlanOptions::production(1, 1.0e-10, None)
            .with_prepared_memory(10_000, 2_000)
            .with_non_cmg_command_peak(20_000)
    }

    fn solution_with_residual(relative_norm: f64) -> TwoWaySolution {
        TwoWaySolution {
            worker: Vec::new(),
            firm: Vec::new(),
            reduced_firm: Vec::new(),
            residual: FullResidual {
                worker: Vec::new(),
                firm: Vec::new(),
                absolute_norm: relative_norm,
                relative_norm,
                rhs_norm: 1.0,
            },
        }
    }

    fn receipt_with_reduced_residual(relative_residual: f64) -> PcgReceipt {
        PcgReceipt {
            iterations: 1,
            relative_residual,
            residual_replacements: 1,
            operator_applications: 2,
            preconditioner_applications: 1,
            zero_rhs: false,
        }
    }

    #[test]
    fn memory_forecast_overflow_is_typed_before_allocation() {
        let error = prebuild_memory_forecast_counts(u64::MAX, 1, 1, test_plan())
            .expect_err("overflow must fail");
        assert_eq!(error.code, ErrorCode::ResourceLimit);
        assert_eq!(error.phase, "cmg_full_v2_memory_preflight");
    }

    #[test]
    fn degree_four_edge_forecast_rounds_up_and_rejects_overflow() {
        for (cells, edges) in [(0, 0), (1, 2), (2, 3), (3, 5), (4, 6), (5, 8)] {
            let forecast = prebuild_memory_forecast_counts(5, 1, cells, test_plan())
                .expect("bounded degree-four forecast");
            assert_eq!(forecast.graph_bytes, edges * 16 + 6 * 8);
            assert_eq!(forecast.hybrid_bytes, 6 * 48 + edges * 40 + 4);
        }
        let error = prebuild_memory_forecast_counts(5, 1, u64::MAX / 3 + 1, test_plan())
            .expect_err("degree-four edge multiplication must be checked");
        assert_eq!(error.code, ErrorCode::ResourceLimit);
        assert_eq!(error.phase, "cmg_full_v2_memory_preflight");
    }

    #[test]
    fn memory_forecast_boundary_and_retained_reconciliation_are_enforced() {
        let problem = fixture();
        let mut plan = test_plan();
        plan.maximum_batch_rhs = 2;
        let forecast = prebuild_memory_forecast(&problem, plan).expect("forecast");
        assert_eq!(
            forecast.batch_vectors_bytes,
            u64::try_from(problem.firms() + problem.workers()).unwrap()
                * u64::try_from(plan.maximum_batch_rhs).unwrap()
                * 8
                * MAXIMUM_LIVE_BATCH_VECTOR_BLOCKS
                + queue_metadata_bytes(plan.maximum_batch_rhs).unwrap()
        );
        let pcg = PcgOptions {
            tolerance: 1.0e-10,
            maximum_iterations: 200,
            residual_replacement_interval: 20,
        };
        let error = FullCmgDirectSolver::prepare_with_interrupt(
            &problem,
            pcg,
            forecast.whole_command_peak_bytes - 1,
            plan,
            &mut NeverInterrupt,
        )
        .expect_err("one byte below the forecast must fail");
        assert_eq!(error.code, ErrorCode::ResourceLimit);
        assert_eq!(error.phase, "cmg_full_v2_memory_preflight");

        let solver = FullCmgDirectSolver::prepare_with_interrupt(
            &problem,
            pcg,
            forecast.whole_command_peak_bytes,
            plan,
            &mut NeverInterrupt,
        )
        .expect("exact forecast boundary");
        let receipt = solver.receipt().expect("receipt");
        assert_eq!(
            receipt.setup.pre_rng_forecast_bytes,
            forecast.whole_command_peak_bytes
        );
        assert!(receipt.setup.admitted_peak_bytes <= receipt.setup.pre_rng_forecast_bytes);
        assert_eq!(
            receipt.setup.allocator_allowance_bytes,
            receipt.setup.actual_retained_bytes / ALLOCATOR_ALLOWANCE_DIVISOR
        );
        assert_eq!(receipt.setup.maximum_batch_rhs, 2);
        assert_eq!(receipt.setup.workspace_count, 1);
    }

    #[test]
    fn parallel_rhs_forecast_admits_worker_scaled_temporaries() {
        let problem = fixture();
        let mut plan = test_plan();
        plan.threads = 2;
        plan.maximum_batch_rhs = 3;
        let forecast = prebuild_memory_forecast(&problem, plan).expect("parallel forecast");
        let vertices = u64::try_from(problem.firms() + problem.workers()).unwrap();
        let live_blocks = vertices
            * u64::try_from(plan.maximum_batch_rhs).unwrap()
            * 8
            * MAXIMUM_LIVE_BATCH_VECTOR_BLOCKS;
        let worker_temporaries =
            u64::try_from(problem.workers()).unwrap() * u64::try_from(plan.threads).unwrap() * 8;
        assert_eq!(
            forecast.batch_vectors_bytes,
            live_blocks
                + worker_temporaries
                + queue_metadata_bytes(plan.maximum_batch_rhs).unwrap()
        );
    }

    #[test]
    fn deferred_capacity_forecasts_are_pure_and_match_realized_pools() {
        let problem = fixture();
        for threads in [1, 2, 3, 4, 7, 14, 28, 64] {
            let mut plan = test_plan();
            plan.threads = threads;
            plan.maximum_batch_rhs = 7;
            let mut solver = FullCmgDirectSolver::prepare_with_pool_policy(
                &problem,
                PcgOptions {
                    tolerance: 1e-10,
                    maximum_iterations: 1000,
                    residual_replacement_interval: 32,
                },
                u64::MAX,
                plan,
                &mut NeverInterrupt,
                true,
            )
            .unwrap();
            for capacity in [1, 7, 2, 4, 3] {
                let predicted = solver.forecast_capacity(capacity).unwrap();
                assert_eq!(solver.receipt().unwrap().setup.maximum_batch_rhs, 7);
                assert_eq!(predicted.maximum_batch_rhs, capacity);
                assert!(predicted.workspace_count <= threads);
            }
            assert!(solver.forecast_capacity(0).is_err());
            assert!(solver.forecast_capacity(8).is_err());
            assert!(solver.forecast_capacity(usize::MAX).is_err());
            let predicted = solver.forecast_capacity(3).unwrap();
            solver.configure_capacity(3).unwrap();
            solver.allocate_deferred_pools().unwrap();
            let actual = solver.receipt().unwrap().setup;
            assert_eq!(
                predicted.actual_retained_bytes,
                actual.actual_retained_bytes
            );
            assert_eq!(
                predicted.pre_rng_forecast_bytes,
                actual.pre_rng_forecast_bytes
            );
            assert_eq!(
                predicted.admitted_workspace_pool_bytes,
                actual.admitted_workspace_pool_bytes
            );
            assert_eq!(predicted.workspace_count, actual.workspace_count);
            assert!(solver.forecast_capacity(3).is_err());
        }
    }

    #[test]
    fn refinement_targets_the_acceptance_norm() {
        let pcg = PcgOptions {
            tolerance: 1.0e-10,
            maximum_iterations: 10_000,
            residual_replacement_interval: 100,
        };
        let options = refinement_pcg_options(pcg, 0.1, 1.0e-9, 4.0).unwrap();
        assert_eq!(options.relative_tolerance, 0.0);
        assert!((options.absolute_tolerance - 4.0e-10).abs() <= 1.0e-24);
        assert_eq!(options.max_iterations, 10_000);
        // A zero right-hand side keeps the original relative stop instead of an
        // invalid all-zero tolerance pair.
        let zero = refinement_pcg_options(pcg, 0.01, 1.0e-9, 0.0).unwrap();
        assert!((zero.relative_tolerance - 1.0e-12).abs() <= 1.0e-26);
        assert_eq!(zero.absolute_tolerance, 0.0);
        assert!((euclidean_norm(&[3.0e-200, 4.0e-200]) - 5.0e-200).abs() <= 1.0e-214);
        assert_eq!(euclidean_norm(&[0.0, 0.0]), 0.0);
    }

    /// A smooth, large firm solution on a weighted grid has a reduced right-hand
    /// side far smaller than `||A|| ||x||`. CMG's operator-scaled relative stop
    /// then accepts residuals above the `||r|| / ||b||` gate; refinement must
    /// still certify the column instead of returning `FullResidualFailed`.
    #[test]
    fn refinement_certifies_columns_with_small_rhs_relative_to_solution() {
        // Workers link adjacent grid firms; heavily weighted workers also link
        // each grid firm to one hub. The hub inflates the operator bound, so
        // the operator-scaled stop leaves the complete residual above the gate
        // unless refinement targets `||r|| / ||b||` directly.
        let side = 40_usize;
        let firms = side * side;
        let hub = firms as u64 + 1;
        const HUB_COPIES: u64 = 100_000;
        let mut worker = Vec::new();
        let mut firm = Vec::new();
        let mut frequency = Vec::new();
        let mut next_worker = 0_u64;
        for r in 0..side {
            for c in 0..side {
                let here = r * side + c;
                for there in [
                    (c + 1 < side).then(|| here + 1),
                    (r + 1 < side).then(|| here + side),
                ]
                .into_iter()
                .flatten()
                {
                    next_worker += 1;
                    for j in [here, there] {
                        worker.push(next_worker);
                        firm.push(j as u64 + 1);
                        frequency.push(1);
                    }
                }
                for _ in 0..20 {
                    next_worker += 1;
                    for (j, copies) in [(here as u64 + 1, 1), (hub, HUB_COPIES)] {
                        worker.push(next_worker);
                        firm.push(j);
                        frequency.push(copies);
                    }
                }
            }
        }
        let rows = worker.len();
        let problem = CanonicalInput::from_validated(
            InputColumns {
                worker,
                firm,
                deletion: (1..=rows as u64).collect(),
                outcome: vec![0.0; rows],
                frequency,
                target_weight: vec![1.0; rows],
                controls: Vec::new(),
            }
            .validate()
            .expect("grid fixture"),
        )
        .expect("canonical")
        .compress(&vec![true; rows])
        .expect("compressed");
        let operator = TwoWayOperator::new(&problem).expect("operator");
        // y = F psi with psi smooth, so the exact solution is (0, psi).
        let psi = |j: usize| {
            if j >= firms {
                return 0.0;
            }
            let (r, c) = ((j / side) as f64, (j % side) as f64);
            1.0e3
                * (std::f64::consts::PI * r / side as f64).cos()
                * (std::f64::consts::PI * c / side as f64).cos()
        };
        let mut worker_rhs = vec![0.0; problem.workers()];
        let mut firm_rhs = vec![0.0; problem.firms()];
        for row in 0..problem.outcome.len() {
            let f = problem.row_firm[row] as usize;
            let y = problem.frequency[row] as f64 * psi(f);
            worker_rhs[problem.row_worker[row] as usize] += y;
            firm_rhs[f] += y;
        }
        let pcg = PcgOptions {
            tolerance: 1.0e-10,
            maximum_iterations: 10_000,
            residual_replacement_interval: 100,
        };
        let solver = FullCmgDirectSolver::prepare_with_interrupt(
            &problem,
            pcg,
            u64::MAX,
            FullCmgPlanOptions::production(1, 1.0e-10, None),
            &mut NeverInterrupt,
        )
        .expect("prepared grid solver");
        let gate = complete_residual_tolerance(pcg.tolerance);
        let solved = solver
            .solve_batch_with_options_and_interrupt(
                &operator,
                &worker_rhs,
                &firm_rhs,
                1,
                pcg,
                gate,
                &mut NeverInterrupt,
            )
            .expect("refinement must certify the complete residual");
        assert!(solved.solution[0].residual.relative_norm <= gate);
        assert!(solved.pcg[0].relative_residual <= gate);
    }

    const WEAK_LINK_PCG: PcgOptions = PcgOptions {
        tolerance: 1.0e-10,
        maximum_iterations: 10_000,
        residual_replacement_interval: 100,
    };

    fn weak_link_solver(x: &weak_link::WeakLink) -> FullCmgDirectSolver {
        FullCmgDirectSolver::prepare_with_interrupt(
            &x.problem,
            WEAK_LINK_PCG,
            u64::MAX,
            FullCmgPlanOptions::production(1, 1.0e-10, None),
            &mut NeverInterrupt,
        )
        .expect("prepared weak-link solver")
    }

    fn weak_link_solve(
        x: &weak_link::WeakLink,
        solver: &FullCmgDirectSolver,
        defer: bool,
    ) -> Result<FullCmgDirectSolve> {
        solver.solve_batch_deferring(
            &TwoWayOperator::new(&x.problem).expect("operator"),
            &x.worker_rhs,
            &x.firm_rhs,
            1,
            WEAK_LINK_PCG,
            complete_residual_tolerance(WEAK_LINK_PCG.tolerance),
            (defer, std::slice::from_ref(&(0..1))),
            &mut NeverInterrupt,
        )
    }

    /// Largest error of a prediction, and the complete residual with the prediction of every
    /// row formed first, relative to the right-hand side.
    fn weak_link_accuracy(x: &weak_link::WeakLink, solution: &TwoWaySolution) -> (f64, f64) {
        let mut error = 0.0_f64;
        let mut worker = x.worker_rhs.clone();
        let mut firm = x.firm_rhs.clone();
        for row in 0..x.prediction.len() {
            let (i, j) = (
                x.problem.row_worker[row] as usize,
                x.problem.row_firm[row] as usize,
            );
            let prediction = solution.worker[i] + solution.firm[j];
            error = error.max((prediction - x.prediction[row]).abs());
            let weighted = x.problem.frequency[row] as f64 * prediction;
            worker[i] -= weighted;
            firm[j] -= weighted;
        }
        let norm = |a: &[f64], b: &[f64]| a.iter().chain(b).map(|v| v * v).sum::<f64>().sqrt();
        (
            error,
            norm(&worker, &firm) / norm(&x.worker_rhs, &x.firm_rhs),
        )
    }

    /// With stayers of 2^27 to 2^29 records the firm equations of this solver's check cancel
    /// terms near 1e8 and leave about 2e-7 of the right-hand side, while every stayer's
    /// prediction is exactly zero, so the residual formed row by row is at rounding. The plain
    /// call refuses the column after its three refinements. The deferring call does the same
    /// work and hands the column to its caller.
    #[test]
    fn deferring_call_returns_the_column_its_own_check_refuses() {
        let gate = complete_residual_tolerance(WEAK_LINK_PCG.tolerance);
        let heavy: [(&dyn Fn(usize) -> u64, bool); 2] = [
            (&|k| (1_u64 << 27) << (k % 3), true),
            // Records that are not powers of two: the recovered worker effects round, and
            // with them the solution's own residual is above the gate as well.
            (&|k| 100_000_000 * (1 + (k % 7) as u64), false),
        ];
        for (stayer, accurate) in heavy {
            let x = weak_link::weak_link(stayer);
            let solver = weak_link_solver(&x);
            let refused = weak_link_solve(&x, &solver, false).expect_err("plain call");
            assert_eq!(refused.code, ErrorCode::FullResidualFailed);
            assert_eq!(refused.phase, "cmg_full_v2_refinement");
            let before = solver.receipt().expect("receipt");
            assert_eq!((before.rhs_count, before.batch_calls), (0, 0));

            let solved = weak_link_solve(&x, &solver, true).expect("deferring call");
            let after = solver.receipt().expect("receipt");
            let own = solved.solution[0].residual.relative_norm;
            assert!(own.is_finite() && own > gate, "{own:e}");
            let (error, by_row) = weak_link_accuracy(&x, &solved.solution[0]);
            assert!(error <= 1.0e-12, "{error:e}");
            assert_eq!(by_row <= 1.0e-12, accurate, "{by_row:e}");
            // The refinements ran as in the plain call, and the column is counted.
            assert_eq!(after.rhs_count, 1);
            assert_eq!(after.batch_calls, 1 + REFINEMENT_FACTORS.len() as u64);
            assert_eq!(after.refinement_attempts, REFINEMENT_FACTORS.len() as u64);
            assert_eq!(after.refined_columns, REFINEMENT_FACTORS.len() as u64);
            assert!(after.total_iterations > 0);
            // The receipt's maximum is that of the columns this solver certified.
            assert_eq!(after.maximum_complete_residual, 0.0);
        }
    }

    /// Where the solver's own check is met, deferring changes no value and no count.
    #[test]
    fn deferring_call_equals_the_plain_call_where_the_gate_is_met() {
        let gate = complete_residual_tolerance(WEAK_LINK_PCG.tolerance);
        let x = weak_link::weak_link(|k| 1_000_000 * (1 + (k % 7) as u64));
        let work = |receipt: &FullCmgReceipt| {
            (
                receipt.rhs_count,
                receipt.batch_calls,
                receipt.refinement_attempts,
                receipt.refined_columns,
                receipt.total_iterations,
                receipt.total_operator_applications,
                receipt.total_preconditioner_applications,
                receipt.maximum_reduced_residual.to_bits(),
                receipt.maximum_complete_residual.to_bits(),
            )
        };
        let mut found = Vec::new();
        for defer in [false, true] {
            let solver = weak_link_solver(&x);
            let solved = weak_link_solve(&x, &solver, defer).expect("certified");
            assert!(solved.solution[0].residual.relative_norm <= gate);
            // Debug prints every float so that it reads back to the same bits.
            found.push((
                format!("{:?}", solved.solution),
                format!("{:?}", solved.pcg),
                work(&solver.receipt().expect("receipt")),
            ));
        }
        assert_eq!(found[0].2 .0, 1);
        assert_eq!(found[0].2 .2, 0);
        assert!(found[0] == found[1]);
    }

    #[test]
    fn deferred_verdict_still_refuses_nonfinite_residuals() {
        let solutions = vec![
            solution_with_residual(1.0e-7),
            solution_with_residual(f64::INFINITY),
            solution_with_residual(1.0e-2),
            solution_with_residual(f64::NAN),
            solution_with_residual(1.0e-7),
            solution_with_residual(1.0e-7),
        ];
        let receipts = vec![
            receipt_with_reduced_residual(1.0e-7),
            receipt_with_reduced_residual(1.0e-7),
            receipt_with_reduced_residual(1.0e-2),
            receipt_with_reduced_residual(1.0e-7),
            receipt_with_reduced_residual(f64::NAN),
            receipt_with_reduced_residual(f64::INFINITY),
        ];
        assert_eq!(
            failing_columns(&solutions, &receipts, f64::INFINITY).expect("selector"),
            vec![1, 3, 4, 5]
        );
    }

    #[test]
    fn receipt_maximum_covers_only_columns_within_the_gate() {
        let solver = FullCmgDirectSolver::prepare_with_interrupt(
            &fixture(),
            WEAK_LINK_PCG,
            u64::MAX,
            FullCmgPlanOptions::production(1, 1.0e-10, None),
            &mut NeverInterrupt,
        )
        .expect("prepared");
        let mut receipt = solver.receipt().expect("receipt");
        let solutions = [
            solution_with_residual(5.0e-10),
            solution_with_residual(3.0e-8),
            solution_with_residual(1.0e-9),
        ];
        receipt
            .record_solve(3, &[], &[], &solutions, 0, 0, 1.0e-9)
            .expect("recorded");
        assert_eq!(receipt.rhs_count, 3);
        assert_eq!(receipt.maximum_complete_residual, 1.0e-9);
        receipt
            .record_solve(1, &[], &[], &solutions[1..2], 0, 0, 1.0e-9)
            .expect("recorded");
        assert_eq!(receipt.rhs_count, 4);
        assert_eq!(receipt.maximum_complete_residual, 1.0e-9);
    }

    #[test]
    fn refinement_schedule_and_column_gate_are_frozen() {
        assert_eq!(REFINEMENT_FACTORS, [0.1, 0.01, 0.001]);
        let solutions = vec![
            solution_with_residual(1.0e-7),
            solution_with_residual(1.0e-5),
            solution_with_residual(1.0e-7),
            solution_with_residual(f64::NAN),
        ];
        let receipts = vec![
            receipt_with_reduced_residual(1.0e-7),
            receipt_with_reduced_residual(1.0e-7),
            receipt_with_reduced_residual(1.0e-5),
            receipt_with_reduced_residual(1.0e-7),
        ];
        assert_eq!(
            failing_columns(&solutions, &receipts, 1.0e-6).expect("selector"),
            vec![1, 2, 3]
        );
    }
}
