// SPDX-License-Identifier: MIT
use super::*;
use vckss_plugin::ffi_engine::*;

fn ok(status: i32) {
    assert_eq!(
        status,
        0,
        "{}",
        unsafe { CStr::from_ptr(vckss_rust_engine_last_error()) }.to_string_lossy()
    );
}

fn request(
    deletion: u32,
    nuisance: u32,
    controls: u32,
    executor: u32,
    threads: u32,
    explicit: bool,
) -> VckssEngineSolveRequestV6 {
    let route = if executor == VCKSS_GENERIC_EXECUTION_DIAGONAL_QUEUE {
        VCKSS_ROUTE_DIAGONAL_PCG
    } else {
        VCKSS_ROUTE_CMG_PCG
    };
    let mode = if explicit {
        VCKSS_BATCH_MODE_EXPLICIT
    } else {
        VCKSS_BATCH_MODE_AUTO
    };
    let capability = planned_capability_request(
        VCKSS_ALGORITHM_JLA,
        VCKSS_ENGINE_GENERIC,
        route,
        deletion,
        nuisance,
        controls,
        mode,
        mode,
    );
    let mut v4 = planned_solve_request(
        capability,
        if explicit { 3 } else { 0 },
        if explicit { 2 } else { 0 },
    );
    v4.v3.v2.v1.struct_size = bytes::<VckssEngineSolveRequestV6>();
    v4.v3.v2.v1.probes = 17;
    VckssEngineSolveRequestV6 {
        v4,
        execution_mode: executor,
        threads,
        reserved_6: 0,
    }
}

fn work(generation: u64) -> VckssGenericExecutionReceiptV1 {
    let mut value = VckssGenericExecutionReceiptV1::default();
    ok(vckss_rust_engine_generic_execution_receipt_v1(
        generation, &mut value, 160,
    ));
    assert_eq!(value.struct_size, 160);
    assert_eq!(value.schema_version, 1);
    assert_eq!(value.generation, generation);
    assert_eq!(value.reserved, 0);
    assert_eq!(
        value.logical_rhs_count,
        value.fit_rhs_count
            + value.control_projection_rhs_count
            + value.point_probe_rhs_count
            + value.projection_rhs_count
            + value.component_rhs_count
            + value.gram_rhs_count
    );
    assert!(value.maximum_active_workers <= value.planned_workers);
    assert!(value.planned_workers <= value.permitted_threads);
    assert!(value.maximum_complete_residual <= 1e-11);
    assert!(value.command_peak_forecast_bytes > 0);
    if value.execution_mode == VCKSS_GENERIC_EXECUTION_DIAGONAL_QUEUE {
        assert_eq!(
            value.queued_rhs_count + value.fit_rhs_count,
            value.logical_rhs_count
        );
        assert_eq!(value.cmg_rhs_count, 0);
        assert_eq!(value.cmg_selected_concurrency, 0);
    } else {
        assert_eq!(
            value.cmg_rhs_count,
            value.logical_rhs_count + value.control_refinement_rhs_count
        );
        assert_eq!(value.queued_rhs_count, 0);
        assert_eq!(value.maximum_active_workers, 0);
        assert!(value.cmg_selected_concurrency > 0);
        assert!(value.cmg_selected_concurrency <= value.permitted_threads);
    }
    value
}

fn point(generation: u64) -> [f64; 4] {
    let mut value = VckssEngineResultV1::default();
    ok(vckss_rust_engine_result_v1(
        generation,
        &mut value,
        bytes::<VckssEngineResultV1>(),
    ));
    component_bits(value.corrected).map(f64::from_bits)
}

fn close(actual: &[f64], expected: &[f64]) {
    assert_eq!(actual.len(), expected.len());
    for (&actual, &expected) in actual.iter().zip(expected) {
        assert!(actual.is_finite() && expected.is_finite());
        assert!(
            (actual - expected).abs() <= 1e-8 * expected.abs().max(1.0),
            "{actual} != {expected}"
        );
    }
}

#[test]
fn v8_resolves_original_auto_requests_before_optional_diagonal_queue() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset();
    assert_eq!(bytes::<VckssEngineSolveRequestV8>(), 320);
    assert_eq!(bytes::<VckssEngineSolveRequestInterruptV8>(), 344);
    let mut default = VckssEngineSolveRequestV8::default();
    assert_eq!(
        vckss_rust_engine_default_solve_request_v8(&mut default, 319),
        ErrorCode::AbiMismatch as i32
    );
    ok(vckss_rust_engine_default_solve_request_v8(
        &mut default,
        320,
    ));
    let mut interrupt = VckssEngineSolveRequestInterruptV8::default();
    assert_eq!(
        vckss_rust_engine_default_solve_request_interrupt_v8(&mut interrupt, 343),
        ErrorCode::AbiMismatch as i32
    );
    ok(vckss_rust_engine_default_solve_request_interrupt_v8(
        &mut interrupt,
        344,
    ));
    let columns = OwnedColumns::generic_dense();
    for (algorithm, engine, deletion, exact_limit, selected_engine) in [
        (
            VCKSS_ALGORITHM_AUTO,
            VCKSS_ENGINE_AUTO_OR_UNSPECIFIED,
            VCKSS_DELETION_OBSERVATION,
            500,
            VCKSS_ENGINE_NOT_APPLICABLE,
        ),
        (
            VCKSS_ALGORITHM_JLA,
            VCKSS_ENGINE_AUTO_OR_UNSPECIFIED,
            VCKSS_DELETION_MATCH,
            2,
            VCKSS_ENGINE_COMPRESSED,
        ),
        (
            VCKSS_ALGORITHM_AUTO,
            VCKSS_ENGINE_AUTO_OR_UNSPECIFIED,
            VCKSS_DELETION_OBSERVATION,
            2,
            VCKSS_ENGINE_GENERIC,
        ),
        (
            VCKSS_ALGORITHM_JLA,
            VCKSS_ENGINE_GENERIC,
            VCKSS_DELETION_MATCH,
            2,
            VCKSS_ENGINE_GENERIC,
        ),
    ] {
        let capability = planned_capability_request(
            algorithm,
            engine,
            VCKSS_ROUTE_AUTO,
            deletion,
            VCKSS_NUISANCE_JOINT,
            0,
            VCKSS_BATCH_MODE_AUTO,
            VCKSS_BATCH_MODE_AUTO,
        );
        let mut baseline = planned_solve_request(capability, 0, 0);
        baseline.v3.v2.exact_estimator_limit = exact_limit;
        baseline.v3.v2.v1.probes = if selected_engine == VCKSS_ENGINE_GENERIC {
            200
        } else {
            17
        };
        let baseline_generation = prepare_with_controls(&columns, &[], deletion);
        ok(vckss_rust_engine_solve_v4(baseline_generation, &baseline));
        let baseline_point = point(baseline_generation);
        ok(vckss_rust_engine_release_v1(baseline_generation));

        let mut candidate = VckssEngineSolveRequestV8::default();
        candidate.v7.v6.v4 = baseline;
        candidate.v7.v6.v4.v3.v2.v1.struct_size = bytes::<VckssEngineSolveRequestV8>();
        candidate.v7.v6.threads = 7;
        let mut generation = prepare_with_controls(&columns, &[], deletion);
        if selected_engine == VCKSS_ENGINE_GENERIC {
            let mut wrong_signature = candidate;
            wrong_signature.v7.v6.v4.v3.request_signature ^= 1;
            assert_ne!(vckss_rust_engine_solve_v8(generation, &wrong_signature), 0);
            let mut snapshot = VckssEngineSnapshotV1::default();
            ok(vckss_rust_engine_snapshot_v1(
                &mut snapshot,
                bytes::<VckssEngineSnapshotV1>(),
            ));
            // Signature reconciliation runs inside the fail-closed solving
            // transaction. It leaves a failed generation, never a reusable one.
            assert_eq!(snapshot.state, 4);
            ok(vckss_rust_engine_release_v1(generation));
            generation = prepare_with_controls(&columns, &[], deletion);
        }
        ok(vckss_rust_engine_solve_v8(generation, &candidate));
        let mut plan = VckssExecutionPlanReceiptV1::default();
        ok(vckss_rust_engine_execution_plan_receipt_v1(
            generation,
            &mut plan,
            bytes::<VckssExecutionPlanReceiptV1>(),
        ));
        assert_eq!(plan.request_signature, baseline.v3.request_signature);
        assert_eq!(plan.resolution.algorithm_requested, algorithm);
        assert_eq!(plan.resolution.engine_requested, engine);
        assert_eq!(plan.resolution.engine_selected, selected_engine);
        close(&point(generation), &baseline_point);
        if selected_engine == VCKSS_ENGINE_GENERIC {
            assert_eq!(plan.solver.requested_route, VCKSS_ROUTE_AUTO);
            assert_eq!(plan.solver.selected_route, VCKSS_ROUTE_DIAGONAL_PCG);
            let receipt = work(generation);
            assert_eq!(
                receipt.execution_mode,
                VCKSS_GENERIC_EXECUTION_DIAGONAL_QUEUE
            );
            assert_eq!(receipt.permitted_threads, 7);
            assert!(receipt.queued_rhs_count > 0);
            assert_eq!(receipt.leverage_batch_width, 56);
            assert_eq!(receipt.target_batch_width, 32);
            assert_eq!(receipt.maximum_rhs_capacity, 64);
        } else {
            let mut receipt = VckssGenericExecutionReceiptV1::default();
            assert_ne!(
                vckss_rust_engine_generic_execution_receipt_v1(
                    generation,
                    &mut receipt,
                    bytes::<VckssGenericExecutionReceiptV1>(),
                ),
                0
            );
            assert_eq!(receipt.generation, 0);
        }
        ok(vckss_rust_engine_release_v1(generation));
    }
}

#[test]
fn v8_automatic_cmg_selection_uses_direct_execution() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset();
    let columns = OwnedColumns::structured_component_sized(8, 256);
    let capability = planned_capability_request(
        VCKSS_ALGORITHM_JLA,
        VCKSS_ENGINE_GENERIC,
        VCKSS_ROUTE_AUTO,
        VCKSS_DELETION_OBSERVATION,
        VCKSS_NUISANCE_JOINT,
        0,
        VCKSS_BATCH_MODE_AUTO,
        VCKSS_BATCH_MODE_AUTO,
    );
    let mut baseline = planned_solve_request(capability, 0, 0);
    baseline.v3.v2.v1.probes = 9;
    let baseline_generation = prepare_with_controls(&columns, &[], VCKSS_DELETION_OBSERVATION);
    ok(vckss_rust_engine_solve_v4(baseline_generation, &baseline));
    let reference = point(baseline_generation);
    ok(vckss_rust_engine_release_v1(baseline_generation));

    let mut candidate = VckssEngineSolveRequestV8::default();
    candidate.v7.v6.v4 = baseline;
    candidate.v7.v6.v4.v3.v2.v1.struct_size = bytes::<VckssEngineSolveRequestV8>();
    candidate.v7.v6.threads = 7;
    let generation = prepare_with_controls(&columns, &[], VCKSS_DELETION_OBSERVATION);
    ok(vckss_rust_engine_solve_v8(generation, &candidate));
    close(&point(generation), &reference);
    let mut plan = VckssExecutionPlanReceiptV1::default();
    ok(vckss_rust_engine_execution_plan_receipt_v1(
        generation,
        &mut plan,
        bytes::<VckssExecutionPlanReceiptV1>(),
    ));
    assert_eq!(plan.solver.requested_route, VCKSS_ROUTE_AUTO);
    assert_eq!(plan.solver.selected_route, VCKSS_ROUTE_CMG_PCG);
    let mut receipt = VckssGenericExecutionReceiptV1::default();
    ok(vckss_rust_engine_generic_execution_receipt_v1(
        generation,
        &mut receipt,
        bytes::<VckssGenericExecutionReceiptV1>(),
    ));
    assert_eq!(
        receipt.execution_mode,
        VCKSS_GENERIC_EXECUTION_DIRECT_ATTACHMENTS
    );
    assert_eq!(receipt.permitted_threads, 7);
    assert_eq!(receipt.logical_rhs_count, 28);
    assert_eq!(receipt.cmg_rhs_count, 28);
    assert_eq!(receipt.queued_rhs_count, 0);
    ok(vckss_rust_engine_release_v1(generation));
}

#[test]
fn v8_resolved_queue_interrupts_on_caller_and_reuses_after_release() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset();
    let columns = OwnedColumns::generic_dense();
    let capability = planned_capability_request(
        VCKSS_ALGORITHM_AUTO,
        VCKSS_ENGINE_AUTO_OR_UNSPECIFIED,
        VCKSS_ROUTE_AUTO,
        VCKSS_DELETION_OBSERVATION,
        VCKSS_NUISANCE_JOINT,
        0,
        VCKSS_BATCH_MODE_AUTO,
        VCKSS_BATCH_MODE_AUTO,
    );
    let mut request = VckssEngineSolveRequestInterruptV8::default();
    request.options.v7.v6.v4 = planned_solve_request(capability, 0, 0);
    request.options.v7.v6.v4.v3.v2.exact_estimator_limit = 2;
    request.options.v7.v6.v4.v3.v2.v1.probes = 17;
    request.options.v7.v6.v4.v3.v2.v1.struct_size = bytes::<VckssEngineSolveRequestInterruptV8>();
    request.options.v7.v6.threads = 7;
    let mut poll = CallerPoll {
        inner: PollState {
            calls: 0,
            stop_at: 1,
            terminal_status: VCKSS_INTERRUPT_USER_BREAK,
        },
        caller: std::thread::current().id(),
        wrong_thread: false,
    };
    request.interrupt_poll = Some(caller_poll);
    request.interrupt_context = (&mut poll as *mut CallerPoll).cast();
    request.checkpoint_interval = 1;
    let generation = prepare_with_controls(&columns, &[], VCKSS_DELETION_OBSERVATION);
    assert_eq!(
        vckss_rust_engine_solve_interrupt_v8(generation, &request),
        ErrorCode::UserBreak as i32
    );
    assert!(poll.inner.calls > 0);
    assert!(!poll.wrong_thread);
    ok(vckss_rust_engine_release_v1(generation));

    poll.inner.calls = 0;
    poll.inner.stop_at = u32::MAX;
    let generation = prepare_with_controls(&columns, &[], VCKSS_DELETION_OBSERVATION);
    ok(vckss_rust_engine_solve_interrupt_v8(generation, &request));
    assert!(!poll.wrong_thread);
    work(generation);
    ok(vckss_rust_engine_release_v1(generation));
}

#[test]
fn v6_diagonal_point_batches_threads_and_legacy_meanings() {
    let _guard = TEST_LOCK.lock().unwrap();
    let columns = OwnedColumns::generic_dense();
    for deletion in [VCKSS_DELETION_MATCH, VCKSS_DELETION_OBSERVATION] {
        for nuisance in [VCKSS_NUISANCE_JOINT, VCKSS_NUISANCE_FIXED_OFFSET] {
            for q in [0, 1] {
                let controls = if q == 0 {
                    vec![]
                } else {
                    vec![one_generic_control(&columns)]
                };
                for explicit in [false, true] {
                    let mut reference = None;
                    let mut counter = None;
                    for threads in [0, 1, 2, 3, 4, 7, 14, 28, 64] {
                        reset();
                        let generation =
                            prepare_with_controls_memory(&columns, &controls, deletion, 1 << 30);
                        let request = request(
                            deletion,
                            nuisance,
                            q,
                            VCKSS_GENERIC_EXECUTION_DIAGONAL_QUEUE,
                            threads,
                            explicit,
                        );
                        if threads == 0 {
                            // V5 flag=0 still ignores threads, even u32::MAX.
                            let old = VckssEngineSolveRequestV5 {
                                v4: request.v4,
                                threads: u32::MAX,
                                tolerance_supplied: 0,
                                full_cmg_v2: 0,
                                reserved_5: 0,
                            };
                            ok(vckss_rust_engine_solve_v5(generation, &old));
                            let mut work = VckssGenericExecutionReceiptV1::default();
                            assert_eq!(
                                vckss_rust_engine_generic_execution_receipt_v1(
                                    generation, &mut work, 160
                                ),
                                ErrorCode::UnsupportedFeature as i32
                            );
                            reference = Some(point(generation));
                        } else {
                            ok(vckss_rust_engine_solve_v6(generation, &request));
                            let work = work(generation);
                            assert_eq!(work.permitted_threads, threads);
                            assert_eq!(work.control_projection_rhs_count, u64::from(q));
                            assert_eq!(
                                work.fit_rhs_count,
                                1 + u64::from(q > 0 && nuisance == VCKSS_NUISANCE_FIXED_OFFSET)
                            );
                            assert_eq!(work.point_probe_rhs_count, 51);
                            assert_eq!(work.leverage_batch_width, if explicit { 3 } else { 17 });
                            assert_eq!(work.target_batch_width, if explicit { 2 } else { 17 });
                            assert_eq!(work.maximum_rhs_capacity, if explicit { 4 } else { 34 });
                            close(&point(generation), &reference.unwrap());
                        }
                        let mut detail = VckssEngineDetailedReceiptV7::default();
                        ok(vckss_rust_engine_detailed_receipt_v7(
                            generation,
                            &mut detail,
                            bytes::<VckssEngineDetailedReceiptV7>(),
                        ));
                        let atoms = detail.execution.counter.total.actual_logical_atoms;
                        assert_eq!(atoms, *counter.get_or_insert(atoms));
                        assert_eq!(detail.execution.counter.completed, 1);
                        ok(vckss_rust_engine_release_v1(generation));
                    }
                }
            }
        }
    }
}

fn attach(generation: u64, grouped: bool, width: u32) {
    let mut augmentation = VckssComponentInferenceAugmentationRequestInterruptV1::default();
    augmentation.options.seed = 8_675_309;
    augmentation.options.probes = 33;
    augmentation.options.batch_width = width;
    augmentation.options.spectrum_probes = 17;
    augmentation.options.spectrum_iterations = 64;
    let function = if grouped {
        vckss_rust_engine_augment_match_component_inference_interrupt_v4
    } else {
        vckss_rust_engine_augment_component_inference_interrupt_v4
    };
    ok(function(generation, &augmentation, 513));
}

fn attach_automatic(generation: u64, grouped: bool) {
    let mut augmentation = VckssComponentInferenceAugmentationRequestInterruptV1::default();
    augmentation.options.seed = 8_675_309;
    augmentation.options.probes = 33;
    augmentation.options.batch_width = 0;
    augmentation.options.spectrum_probes = 17;
    augmentation.options.spectrum_iterations = 64;
    let function = if grouped {
        vckss_rust_engine_augment_match_component_inference_interrupt_v5
    } else {
        vckss_rust_engine_augment_component_inference_interrupt_v5
    };
    ok(function(generation, &augmentation, 513));
}

#[test]
fn v7_automatic_component_batches_are_distinct_from_literal_eight() {
    let _guard = TEST_LOCK.lock().unwrap();
    for grouped in [false, true] {
        let deletion = if grouped {
            VCKSS_DELETION_MATCH
        } else {
            VCKSS_DELETION_OBSERVATION
        };
        let nuisance = if grouped {
            VCKSS_NUISANCE_FIXED_OFFSET
        } else {
            VCKSS_NUISANCE_JOINT
        };
        let mut columns = OwnedColumns::structured_component();
        if grouped {
            for (row, key) in columns.deletion.iter_mut().enumerate() {
                *key = (row / 2 + 1) as f64;
            }
        }
        let mut reference: Option<(Vec<f64>, [f64; 4])> = None;
        for (executor, threads, automatic) in [
            (1, 1, false),
            (1, 1, true),
            (1, 7, true),
            (2, 1, true),
            (2, 7, true),
        ] {
            reset();
            let generation = prepare_with_controls_memory(&columns, &[], deletion, 1 << 30);
            if automatic {
                attach_automatic(generation, grouped);
            } else {
                attach(generation, grouped, 8);
            }
            let mut old = request(deletion, nuisance, 0, executor, threads, false);
            old.v4.v3.v2.v1.probes = 17;
            old.v4.v3.v2.v1.seed = 8_675_309;
            if automatic {
                let mut new = VckssEngineSolveRequestV7 {
                    v6: old,
                    ..Default::default()
                };
                new.v6.v4.v3.v2.v1.struct_size = bytes::<VckssEngineSolveRequestV7>();
                ok(vckss_rust_engine_solve_v7(generation, &new));
            } else {
                ok(vckss_rust_engine_solve_v6(generation, &old));
            }
            let work = work(generation);
            let mut batch = VckssComponentBatchReceiptV1::default();
            ok(vckss_rust_engine_component_batch_receipt_v1(
                generation,
                &mut batch,
                bytes::<VckssComponentBatchReceiptV1>(),
            ));
            assert_eq!(batch.struct_size, 88);
            assert_eq!(batch.generation, generation);
            assert_eq!(batch.policy, u32::from(automatic));
            assert_eq!(
                batch.declared_component_width,
                if automatic { 1 } else { 8 }
            );
            assert_eq!(batch.declared_gram_width, if automatic { 1 } else { 8 });
            assert_eq!(
                batch.component_width,
                if automatic {
                    (8 * threads).clamp(32, 33) as u64
                } else {
                    8
                }
            );
            assert_eq!(
                batch.gram_width,
                if automatic {
                    (8 * threads).clamp(32, 513) as u64
                } else {
                    8
                }
            );
            assert_eq!(batch.maximum_rhs_capacity, work.maximum_rhs_capacity);
            if automatic && threads == 7 {
                assert!(work.maximum_rhs_capacity > 34);
            }
            assert_eq!(
                batch.command_peak_forecast_bytes,
                work.command_peak_forecast_bytes
            );
            let science = (inference(generation).0, point(generation));
            if let Some((expected, expected_point)) = &reference {
                close(&science.0, expected);
                close(&science.1, expected_point);
            } else {
                reference = Some(science);
            }
            ok(vckss_rust_engine_release_v1(generation));
        }
    }
}

// The repeat-measurement source fits no Gram matrix: under both policies its
// receipt declares and selects no Gram width, which the C shim and the Stata
// receipt check accept beside the Gram case. Width 0 asks for the automatic
// policy (V5 attachment), any other width is literal (V4).
fn attach_repeat_measurement(generation: u64, grouped: bool, width: u32) {
    let mut augmentation = VckssComponentInferenceAugmentationRequestInterruptV1::default();
    ok(
        vckss_rust_engine_default_component_inference_augmentation_request_interrupt_v1(
            &mut augmentation,
            bytes::<VckssComponentInferenceAugmentationRequestInterruptV1>(),
        ),
    );
    augmentation.options.variance_source = VCKSS_COMPONENT_VARIANCE_REPEAT_MEASUREMENT;
    augmentation.options.seed = 8_675_309;
    augmentation.options.probes = 32;
    augmentation.options.batch_width = width;
    // As the Stata attachment sends: the automatic cap then follows threads.
    augmentation.options.spectrum_probes = 128;
    let function = match (grouped, width) {
        (false, 0) => vckss_rust_engine_augment_component_inference_interrupt_v5,
        (true, 0) => vckss_rust_engine_augment_match_component_inference_interrupt_v5,
        (false, _) => vckss_rust_engine_augment_component_inference_interrupt_v4,
        (true, _) => vckss_rust_engine_augment_match_component_inference_interrupt_v4,
    };
    ok(function(generation, &augmentation, 512));
}

#[test]
fn v7_automatic_component_batches_without_a_gram_fit_declare_no_gram_width() {
    let _guard = TEST_LOCK.lock().unwrap();
    for grouped in [false, true] {
        let deletion = if grouped {
            VCKSS_DELETION_MATCH
        } else {
            VCKSS_DELETION_OBSERVATION
        };
        let nuisance = if grouped {
            VCKSS_NUISANCE_FIXED_OFFSET
        } else {
            VCKSS_NUISANCE_JOINT
        };
        let mut columns = OwnedColumns::structured_component();
        if grouped {
            for (row, key) in columns.deletion.iter_mut().enumerate() {
                *key = (row / 2 + 1) as f64;
            }
        }
        let mut reference: Option<(Vec<f64>, [f64; 4])> = None;
        for (executor, threads, automatic) in [
            (1, 1, false),
            (1, 1, true),
            (1, 7, true),
            (2, 1, true),
            (2, 7, true),
        ] {
            reset();
            let generation = prepare_with_controls_memory(&columns, &[], deletion, 1 << 30);
            attach_repeat_measurement(generation, grouped, if automatic { 0 } else { 8 });
            let mut old = request(deletion, nuisance, 0, executor, threads, false);
            old.v4.v3.v2.v1.probes = 17;
            old.v4.v3.v2.v1.seed = 8_675_309;
            if automatic {
                let mut new = VckssEngineSolveRequestV7 {
                    v6: old,
                    ..Default::default()
                };
                new.v6.v4.v3.v2.v1.struct_size = bytes::<VckssEngineSolveRequestV7>();
                ok(vckss_rust_engine_solve_v7(generation, &new));
            } else {
                ok(vckss_rust_engine_solve_v6(generation, &old));
            }
            let work = work(generation);
            assert_eq!(work.gram_rhs_count, 0);
            let mut batch = VckssComponentBatchReceiptV1::default();
            ok(vckss_rust_engine_component_batch_receipt_v1(
                generation,
                &mut batch,
                bytes::<VckssComponentBatchReceiptV1>(),
            ));
            let cap = (8 * threads).clamp(32, 128) as u64;
            assert_eq!(batch.generation, generation);
            assert_eq!(batch.policy, u32::from(automatic));
            assert_eq!(
                batch.declared_component_width,
                if automatic { 1 } else { 8 }
            );
            assert_eq!((batch.declared_gram_width, batch.gram_width), (0, 0));
            assert_eq!(batch.component_width, if automatic { cap } else { 8 });
            assert_eq!(batch.automatic_cap, cap);
            assert_eq!(batch.permitted_threads, u64::from(threads));
            assert_eq!(batch.maximum_rhs_capacity, work.maximum_rhs_capacity);
            assert!(batch.maximum_rhs_capacity >= batch.component_width);
            assert_eq!(
                batch.command_peak_forecast_bytes,
                work.command_peak_forecast_bytes
            );
            let (science, receipt) = inference(generation);
            assert_eq!(receipt.gram_probes, 0);
            assert_eq!(receipt.variance_fit, 4);
            let science = (science, point(generation));
            if let Some((expected, expected_point)) = &reference {
                close(&science.0, expected);
                close(&science.1, expected_point);
            } else {
                reference = Some(science);
            }
            ok(vckss_rust_engine_release_v1(generation));
        }
    }
}

fn inference(generation: u64) -> (Vec<f64>, VckssComponentInferenceResultReceiptV5) {
    inference_with_q1(generation, false)
}

fn inference_with_q1(
    generation: u64,
    q1_requested: bool,
) -> (Vec<f64>, VckssComponentInferenceResultReceiptV5) {
    let mut primitive = [0.; 9];
    let mut covariance = [0.; 16];
    let mut mcse = [0.; 9];
    let mut spectrum = [0.; 60];
    let mut summaries = [0.; 24];
    let mut folds = [0.; 150];
    let mut cv = [0.; 490];
    let mut targets = [0.; 8];
    let mut q1 = [0.; 80];
    let mut receipt = VckssComponentInferenceResultReceiptV5::default();
    ok(vckss_rust_engine_component_inference_result_v5(
        generation,
        primitive.as_mut_ptr(),
        9,
        covariance.as_mut_ptr(),
        16,
        mcse.as_mut_ptr(),
        9,
        spectrum.as_mut_ptr(),
        60,
        if q1_requested {
            q1.as_mut_ptr()
        } else {
            ptr::null_mut()
        },
        if q1_requested { 80 } else { 0 },
        summaries.as_mut_ptr(),
        24,
        folds.as_mut_ptr(),
        150,
        cv.as_mut_ptr(),
        490,
        targets.as_mut_ptr(),
        8,
        &mut receipt,
        bytes::<VckssComponentInferenceResultReceiptV5>(),
    ));
    (
        primitive
            .into_iter()
            .chain(covariance)
            .chain(targets)
            .chain(q1.into_iter().take(if q1_requested { 80 } else { 0 }))
            .collect(),
        receipt,
    )
}

#[test]
fn v6_component_direct_gram_and_queue_native_equivalence() {
    let _guard = TEST_LOCK.lock().unwrap();
    for grouped in [false, true] {
        let deletion = if grouped {
            VCKSS_DELETION_MATCH
        } else {
            VCKSS_DELETION_OBSERVATION
        };
        let nuisance = if grouped {
            VCKSS_NUISANCE_FIXED_OFFSET
        } else {
            VCKSS_NUISANCE_JOINT
        };
        let mut columns = OwnedColumns::structured_component();
        if grouped {
            for (row, key) in columns.deletion.iter_mut().enumerate() {
                *key = (row / 2 + 1) as f64;
            }
        }
        for q in [0, 1] {
            let controls = if q == 0 {
                vec![]
            } else {
                vec![one_generic_control(&columns)]
            };
            for width in [7, 8] {
                let mut reference: Option<(Vec<f64>, [f64; 4])> = None;
                for (executor, threads, numerical) in [
                    (1, 0, false),
                    (1, 1, false),
                    (1, 7, false),
                    (2, 1, false),
                    (2, 7, false),
                    (1, 7, true),
                    (2, 7, true),
                ] {
                    reset();
                    let generation =
                        prepare_with_controls_memory(&columns, &controls, deletion, 1 << 30);
                    attach(generation, grouped, width);
                    let mut request = request(deletion, nuisance, q, executor, threads, false);
                    request.v4.v3.v2.v1.probes = 200;
                    request.v4.v3.v2.v1.seed = 8_675_309;
                    let mut attached = VckssNumericalRequestV2::default();
                    attached.v1.point = request.v4;
                    attached.v1.point.v3.v2.v1.struct_size = bytes::<VckssEngineSolveRequestV4>();
                    attached.v1.threads = threads;
                    attached.v1.controls_count = q;
                    attached.v1.component_requested = 1;
                    attached.execution_mode = executor;
                    if numerical {
                        ok(vckss_rust_engine_solve_numerical_interrupt_v2(
                            generation,
                            &attached,
                            None,
                            ptr::null_mut(),
                            0,
                        ));
                    } else if threads == 0 {
                        ok(vckss_rust_engine_solve_v4(generation, &request.v4));
                    } else {
                        ok(vckss_rust_engine_solve_v6(generation, &request));
                        let work = work(generation);
                        assert_eq!(work.point_probe_rhs_count, 600);
                        assert_eq!(work.gram_rhs_count, 513);
                        assert!(work.component_rhs_count > 0);
                        assert_eq!(work.projection_rhs_count, 0);
                        if executor == 2 {
                            let mut old = VckssFullCmgModelReceiptV1::default();
                            assert_eq!(
                                vckss_rust_engine_full_cmg_model_receipt_v1(
                                    generation, &mut old, 56
                                ),
                                ErrorCode::UnsupportedFeature as i32
                            );
                            // All fields are numeric scalars or byte arrays.
                            let mut cmg: VckssFullCmgReceiptV1 = unsafe { std::mem::zeroed() };
                            ok(vckss_rust_engine_full_cmg_receipt_v1(
                                generation, &mut cmg, 400,
                            ));
                            assert_eq!(cmg.probe_effective_tolerance, 1e-12);
                            assert_eq!(cmg.rhs_count, work.cmg_rhs_count);
                        }
                    }
                    if numerical {
                        numerical_work(generation, 200);
                    }
                    let (actual, receipt) = inference(generation);
                    assert_eq!(
                        receipt.v4.v3.v2.reference_distribution,
                        VCKSS_COMPONENT_REFERENCE_Q0
                    );
                    if let Some((expected, point_ref)) = &reference {
                        close(&actual, expected);
                        close(&point(generation), point_ref);
                    } else {
                        reference = Some((actual, point(generation)));
                    }
                    ok(vckss_rust_engine_release_v1(generation));
                }
            }
        }
    }
}

#[test]
fn v6_invalid_requests_are_atomic_and_receipts_are_generation_safe() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset();
    assert_eq!(bytes::<VckssEngineSolveRequestV6>(), 304);
    assert_eq!(bytes::<VckssEngineSolveRequestInterruptV6>(), 328);
    assert_eq!(bytes::<VckssGenericExecutionReceiptV1>(), 160);
    let mut default = VckssEngineSolveRequestV6::default();
    assert_eq!(
        vckss_rust_engine_default_solve_request_v6(&mut default, 303),
        ErrorCode::AbiMismatch as i32
    );
    ok(vckss_rust_engine_default_solve_request_v6(
        &mut default,
        304,
    ));
    let mut interrupt = VckssEngineSolveRequestInterruptV6::default();
    assert_eq!(
        vckss_rust_engine_default_solve_request_interrupt_v6(&mut interrupt, 327),
        ErrorCode::AbiMismatch as i32
    );
    ok(vckss_rust_engine_default_solve_request_interrupt_v6(
        &mut interrupt,
        328,
    ));
    let columns = OwnedColumns::generic_dense();
    let generation = prepare_with_controls(&columns, &[], VCKSS_DELETION_OBSERVATION);
    let good = request(
        VCKSS_DELETION_OBSERVATION,
        VCKSS_NUISANCE_JOINT,
        0,
        1,
        7,
        true,
    );
    for mutation in 0..9 {
        let mut bad = good;
        match mutation {
            0 => bad.reserved_6 = 1,
            1 => bad.v4.v3.v2.v1.struct_size = 303,
            2 => bad.threads = 0,
            3 => bad.execution_mode = 0,
            4 => bad.execution_mode = u32::MAX,
            5 => bad.v4.v3.v2.v1.solver_route = VCKSS_ROUTE_CMG_PCG,
            6 => bad.v4.v3.engine = VCKSS_ENGINE_AUTO_OR_UNSPECIFIED,
            7 => bad.v4.v3.v2.algorithm = VCKSS_ALGORITHM_EXACT,
            _ => bad.v4.v3.v2.v1.allow_automatic_cmg_setup_fallback = 1,
        }
        assert_ne!(vckss_rust_engine_solve_v6(generation, &bad), 0);
        let mut snapshot = VckssEngineSnapshotV1::default();
        ok(vckss_rust_engine_snapshot_v1(
            &mut snapshot,
            bytes::<VckssEngineSnapshotV1>(),
        ));
        assert_eq!(snapshot.state, 1);
    }
    ok(vckss_rust_engine_solve_v6(generation, &good));
    let mut value = VckssGenericExecutionReceiptV1 {
        generation: 42,
        ..Default::default()
    };
    assert_eq!(
        vckss_rust_engine_generic_execution_receipt_v1(generation, &mut value, 159),
        ErrorCode::AbiMismatch as i32
    );
    assert_eq!(value.generation, 42);
    work(generation);
    ok(vckss_rust_engine_release_v1(generation));
    assert_ne!(
        vckss_rust_engine_generic_execution_receipt_v1(generation, &mut value, 160),
        0
    );
    assert_eq!(value.generation, 42);
}

#[test]
fn v6_interrupts_both_executors_on_caller_and_reuses_after_release() {
    let _guard = TEST_LOCK.lock().unwrap();
    let columns = OwnedColumns::structured_component();
    for executor in [1, 2] {
        reset();
        let generation = prepare_with_controls(&columns, &[], VCKSS_DELETION_OBSERVATION);
        attach(generation, false, 7);
        let mut request = VckssEngineSolveRequestInterruptV6 {
            options: request(
                VCKSS_DELETION_OBSERVATION,
                VCKSS_NUISANCE_JOINT,
                0,
                executor,
                7,
                false,
            ),
            ..Default::default()
        };
        request.options.v4.v3.v2.v1.struct_size = 328;
        let mut poll = CallerPoll {
            inner: PollState {
                calls: 0,
                stop_at: 1,
                terminal_status: VCKSS_INTERRUPT_USER_BREAK,
            },
            caller: std::thread::current().id(),
            wrong_thread: false,
        };
        request.interrupt_poll = Some(caller_poll);
        request.interrupt_context = (&mut poll as *mut CallerPoll).cast();
        request.checkpoint_interval = 1;
        assert_eq!(
            vckss_rust_engine_solve_interrupt_v6(generation, &request),
            ErrorCode::UserBreak as i32
        );
        assert!(poll.inner.calls > 0);
        assert!(!poll.wrong_thread);
        ok(vckss_rust_engine_release_v1(generation));
        ok(vckss_rust_engine_release_v1(generation));
        let generation = prepare_with_controls(&columns, &[], VCKSS_DELETION_OBSERVATION);
        attach(generation, false, 7);
        request.options.v4.v3.v2.v1.probes = 200;
        request.options.v4.v3.v2.v1.seed = 8_675_309;
        poll.inner.calls = 0;
        poll.inner.stop_at = u32::MAX;
        ok(vckss_rust_engine_solve_interrupt_v6(generation, &request));
        assert!(!poll.wrong_thread);
        work(generation);
        ok(vckss_rust_engine_release_v1(generation));
    }
}

struct CallerPoll {
    inner: PollState,
    caller: std::thread::ThreadId,
    wrong_thread: bool,
}

unsafe extern "C" fn caller_poll(context: *mut c_void) -> i32 {
    // The synchronous test call retains unique ownership of this state.
    let state = unsafe { &mut *context.cast::<CallerPoll>() };
    state.wrong_thread |= std::thread::current().id() != state.caller;
    unsafe { injected_poll((&mut state.inner as *mut PollState).cast()) }
}

#[test]
fn v6_projection_outputs_and_psd_withholding_match_legacy() {
    let _guard = TEST_LOCK.lock().unwrap();
    // Existing public test_rust_projection.do fixture, including its declared
    // outcome location. This is an interface oracle, not a coverage campaign.
    let mut columns = OwnedColumns {
        worker: vec![],
        firm: vec![],
        deletion: vec![],
        outcome: vec![],
        frequency: vec![],
        target_weight: vec![],
    };
    let mut controls = vec![vec![]];
    let mut projects = [vec![]];
    for row in 0..240 {
        let worker = (row / 6) as f64;
        let time = (row % 6) as f64;
        let firm = ((row / 6 + (row % 6) / 2) % 20) as f64;
        let control = time - 2.5;
        let noise = 0.25 * (((row + 1) * 17) as f64 / 11.).sin()
            + 0.15 * (((row + 1) * 7) as f64 / 13.).cos();
        columns.worker.push(worker + 1.);
        columns.firm.push(firm + 1.);
        columns.deletion.push(worker * 20. + firm + 1.);
        columns
            .outcome
            .push(-4. + 0.08 * worker - 0.12 * firm + 0.3 * control + noise);
        columns.frequency.push(1.);
        columns.target_weight.push(1.);
        controls[0].push(control);
        // The projection preparation adds its own intercept.
        projects[0].push((worker / 5.).sin() + (firm / 3.).cos() + time / 20.);
    }
    let pointers = projects.each_ref().map(|column| column.as_ptr());
    let rows = columns.worker.len() as u64;
    let mut augmentation = VckssProjectionAugmentationRequestInterruptV1::default();
    augmentation.options.rows = rows;
    augmentation.options.project_count = 1;
    augmentation.options.effect = VCKSS_PROJECTION_EFFECT_FIRM;
    augmentation.options.caller_copy_bytes = rows * 8;
    let descriptor = VckssProjectionColumnsV1 {
        struct_size: bytes::<VckssProjectionColumnsV1>(),
        reserved: 0,
        rows,
        project: pointers.as_ptr(),
        project_count: 1,
        reserved_2: 0,
    };
    let mut successful_cells = 0;
    let mut withheld_cells = 0;
    for deletion in [VCKSS_DELETION_OBSERVATION, VCKSS_DELETION_MATCH] {
        for nuisance in [VCKSS_NUISANCE_JOINT, VCKSS_NUISANCE_FIXED_OFFSET] {
            let mut reference: Option<Vec<f64>> = None;
            let mut expected_status = None;
            for (executor, threads, numerical) in [
                (1, 0, false),
                (1, 1, false),
                (1, 7, false),
                (2, 1, false),
                (2, 7, false),
                (1, 7, true),
                (2, 7, true),
            ] {
                reset();
                let generation =
                    prepare_with_controls_memory(&columns, &controls, deletion, 1 << 30);
                ok(vckss_rust_engine_augment_projection_interrupt_v1(
                    generation,
                    &augmentation,
                    &descriptor,
                ));
                let mut request = request(deletion, nuisance, 1, executor, threads, false);
                request.v4.v3.v2.v1.probes = 200;
                let mut attached = VckssNumericalRequestV2::default();
                attached.v1.point = request.v4;
                attached.v1.point.v3.v2.v1.struct_size = bytes::<VckssEngineSolveRequestV4>();
                attached.v1.threads = threads;
                attached.v1.controls_count = 1;
                attached.v1.projection_requested = 1;
                attached.execution_mode = executor;
                let status = if numerical {
                    vckss_rust_engine_solve_numerical_interrupt_v2(
                        generation,
                        &attached,
                        None,
                        ptr::null_mut(),
                        0,
                    )
                } else if threads == 0 {
                    vckss_rust_engine_solve_v4(generation, &request.v4)
                } else {
                    vckss_rust_engine_solve_v6(generation, &request)
                };
                println!("projection deletion={deletion} nuisance={nuisance} executor={executor} threads={threads} status={status}");
                assert_eq!(status, *expected_status.get_or_insert(status));
                if status != 0 {
                    // This existing fixture is not a positive-covariance
                    // oracle in every nuisance mode. Preserve the same typed
                    // withholding in every executor, never relax the PSD gate.
                    assert_eq!(status, ErrorCode::JlaConstraintFailed as i32);
                    assert!(unsafe { CStr::from_ptr(vckss_rust_engine_last_error()) }
                        .to_string_lossy()
                        .contains("projection_covariance_psd"));
                    withheld_cells += usize::from(threads == 0);
                    ok(vckss_rust_engine_release_v1(generation));
                    continue;
                }
                successful_cells += usize::from(threads == 0);
                if threads > 0 && !numerical {
                    assert_eq!(work(generation).projection_rhs_count, 2);
                }
                let mut beta = [0.; 2];
                let mut covariance = [0.; 4];
                let mut naive = [0.; 4];
                if numerical {
                    numerical_work(generation, 200);
                }
                let mut receipt = VckssProjectionResultReceiptV1::default();
                ok(vckss_rust_engine_projection_result_v1(
                    generation,
                    beta.as_mut_ptr(),
                    2,
                    covariance.as_mut_ptr(),
                    4,
                    naive.as_mut_ptr(),
                    4,
                    &mut receipt,
                    152,
                ));
                assert!(receipt.maximum_complete_residual <= receipt.full_residual_tolerance);
                let actual: Vec<_> = beta.into_iter().chain(covariance).chain(naive).collect();
                if let Some(reference) = &reference {
                    close(&actual, reference);
                } else {
                    reference = Some(actual);
                }
                ok(vckss_rust_engine_release_v1(generation));
            }
        }
    }
    assert!(successful_cells > 0);
    assert!(withheld_cells > 0);
}

#[test]
fn v6_direct_requires_attachment_and_rejects_explicit_point_widths() {
    let _guard = TEST_LOCK.lock().unwrap();
    let columns = OwnedColumns::generic_dense();
    reset();
    let generation = prepare_with_controls(&columns, &[], VCKSS_DELETION_OBSERVATION);
    let explicit = request(
        VCKSS_DELETION_OBSERVATION,
        VCKSS_NUISANCE_JOINT,
        0,
        2,
        7,
        true,
    );
    assert_eq!(
        vckss_rust_engine_solve_v6(generation, &explicit),
        ErrorCode::UnsupportedFeature as i32
    );
    let automatic = request(
        VCKSS_DELETION_OBSERVATION,
        VCKSS_NUISANCE_JOINT,
        0,
        2,
        7,
        false,
    );
    assert_eq!(
        vckss_rust_engine_solve_v6(generation, &automatic),
        ErrorCode::InvalidInput as i32
    );
    ok(vckss_rust_engine_release_v1(generation));
}

fn prepare_policy(columns: &OwnedColumns, budget: Option<u64>, mode: u32) -> u64 {
    let mut request = VckssEnginePrepareRequestInterruptV3::default();
    request.options.v3.v2.rows = columns.worker.len() as u64;
    request.options.v3.v2.memory_limit_bytes = budget.unwrap_or(0);
    request.options.v3.v2.caller_copy_bytes = columns.worker.len() as u64 * 48;
    request.options.v3.deletion_mode = VCKSS_DELETION_OBSERVATION;
    let descriptor = VckssEngineColumnsV3 {
        v2: VckssEngineColumnsV2 {
            v1: VckssEngineColumnsV1 {
                struct_size: bytes::<VckssEngineColumnsV3>(),
                ..columns.descriptor()
            },
            controls: ptr::null(),
            controls_count: 0,
            reserved_2: 0,
        },
        probe_order: ptr::null(),
        probeorder_supplied: 0,
        reserved_3: 0,
    };
    let policy = VckssMemoryPolicyV1 {
        struct_size: 24,
        schema_version: 1,
        budget_present: u32::from(budget.is_some()),
        check_mode: mode,
        budget_bytes: budget.unwrap_or(0),
    };
    let mut generation = 0;
    ok(vckss_rust_engine_prepare_memory_interrupt_v1(
        &request,
        &descriptor,
        &policy,
        &mut generation,
        8,
    ));
    generation
}

#[test]
fn v6_native_memory_policy_explicit_boundary_and_omitted_budget() {
    let _guard = TEST_LOCK.lock().unwrap();
    let columns = OwnedColumns::generic_dense();
    let request = request(
        VCKSS_DELETION_OBSERVATION,
        VCKSS_NUISANCE_JOINT,
        0,
        1,
        7,
        true,
    );
    reset();
    let generation = prepare_policy(&columns, None, 1);
    ok(vckss_rust_engine_solve_v6(generation, &request));
    let baseline = work(generation);
    ok(vckss_rust_engine_release_v1(generation));
    for (budget, mode, succeeds) in [
        (baseline.command_peak_forecast_bytes, 1, true),
        (baseline.command_peak_forecast_bytes - 1, 1, false),
        (1, 2, true),
        (1, 3, true),
    ] {
        let generation = prepare_policy(&columns, Some(budget), mode);
        let status = vckss_rust_engine_solve_v6(generation, &request);
        if succeeds {
            ok(status);
            let actual = work(generation);
            assert_eq!(actual.leverage_batch_width, 3);
            assert_eq!(actual.target_batch_width, 2);
            assert_eq!(
                actual.command_peak_forecast_bytes,
                baseline.command_peak_forecast_bytes
            );
        } else {
            assert_eq!(status, ErrorCode::ResourceLimit as i32);
        }
        ok(vckss_rust_engine_release_v1(generation));
    }
}

fn numerical_work(generation: u64, probes: u64) {
    let mut work = VckssGenericExecutionReceiptV2::default();
    ok(vckss_rust_engine_generic_execution_receipt_v2(
        generation,
        &mut work,
        bytes::<VckssGenericExecutionReceiptV2>(),
    ));
    assert_eq!((work.struct_size, work.schema_version), (176, 2));
    assert_eq!(work.replay_rhs_count, probes);
    assert_eq!(work.point_work.point_probe_rhs_count, 3 * probes);
    let mut diagnostic = VckssNumericalResultV1::default();
    ok(vckss_rust_engine_numerical_result_v1(
        generation,
        &mut diagnostic,
        bytes::<VckssNumericalResultV1>(),
    ));
    assert_eq!(diagnostic.executed_replay_rhs, probes);
    assert_eq!(
        vckss_rust_engine_generic_execution_receipt_v1(
            generation,
            &mut VckssGenericExecutionReceiptV1::default(),
            160
        ),
        ErrorCode::UnsupportedFeature as i32
    );
    assert_eq!(
        vckss_rust_engine_generic_execution_receipt_v2(generation, &mut work, 175),
        ErrorCode::AbiMismatch as i32
    );
}

#[test]
fn projection_mean_capability_lifecycle_and_execution_routes() {
    let _guard = TEST_LOCK.lock().unwrap();
    assert_eq!(vckss_rust_centering_schema_v1(), 1);
    assert_eq!(vckss_rust_projection_centering_schema_v1(), 1);
    let mut columns = OwnedColumns {
        worker: vec![],
        firm: vec![],
        deletion: vec![],
        outcome: vec![],
        frequency: vec![],
        target_weight: vec![],
    };
    let mut controls = vec![vec![]];
    let mut projects = [vec![]];
    for worker in 0..8 {
        for firm in 0..6 {
            for repeat in 0..(2 + (worker + firm) % 3) {
                let row = columns.outcome.len();
                let control = 1.5 + ((row * 7) % 13) as f64 / 5.0 + repeat as f64 / 3.0;
                columns.worker.push((10 + worker) as f64);
                columns.firm.push((100 + firm) as f64);
                columns.deletion.push((1000 + worker * 6 + firm) as f64);
                columns.frequency.push((1 + row % 3) as f64);
                columns.target_weight.push(0.5 + (row % 7) as f64 / 5.0);
                columns.outcome.push(
                    2.3 + 0.4 * control + 0.07 * worker as f64 - 0.09 * firm as f64
                        + 2.0 * ((row * 11 + 5) as f64).sin(),
                );
                controls[0].push(control);
                projects[0]
                    .push((firm as f64 / 2.0).sin() + worker as f64 / 30.0 + row as f64 / 700.0);
            }
        }
    }
    let pointers = projects.each_ref().map(|column| column.as_ptr());
    let rows = columns.worker.len() as u64;
    let mut augmentation = VckssProjectionAugmentationRequestInterruptV1::default();
    augmentation.options.rows = rows;
    augmentation.options.project_count = 1;
    augmentation.options.effect = VCKSS_PROJECTION_EFFECT_FIRM;
    augmentation.options.weight = VCKSS_PROJECTION_WEIGHT_TARGET;
    augmentation.options.caller_copy_bytes = rows * 8;
    let descriptor = VckssProjectionColumnsV1 {
        struct_size: bytes::<VckssProjectionColumnsV1>(),
        reserved: 0,
        rows,
        project: pointers.as_ptr(),
        project_count: 1,
        reserved_2: 0,
    };
    for deletion in [VCKSS_DELETION_OBSERVATION, VCKSS_DELETION_MATCH] {
        for nuisance in [VCKSS_NUISANCE_JOINT, VCKSS_NUISANCE_FIXED_OFFSET] {
            let mut mean_reference: Option<Vec<f64>> = None;
            for (executor, threads, numerical, configure_first) in [
                (1, 0, false, false),
                (1, 1, false, true),
                (2, 1, false, false),
                (1, 1, true, false),
                (2, 1, true, true),
            ] {
                reset();
                let generation =
                    prepare_with_controls_memory(&columns, &controls, deletion, 1 << 30);
                if configure_first {
                    ok(vckss_rust_engine_centering_v1(generation, 1));
                }
                ok(vckss_rust_engine_augment_projection_interrupt_v1(
                    generation,
                    &augmentation,
                    &descriptor,
                ));
                if !configure_first {
                    ok(vckss_rust_engine_centering_v1(generation, 1));
                }
                let mut request = request(deletion, nuisance, 1, executor, threads, false);
                request.v4.v3.v2.v1.probes = 200;
                let mut attached = VckssNumericalRequestV2::default();
                attached.v1.point = request.v4;
                attached.v1.point.v3.v2.v1.struct_size = bytes::<VckssEngineSolveRequestV4>();
                attached.v1.threads = threads;
                attached.v1.controls_count = 1;
                attached.v1.projection_requested = 1;
                attached.execution_mode = executor;
                let status = if numerical {
                    vckss_rust_engine_solve_numerical_interrupt_v2(
                        generation,
                        &attached,
                        None,
                        ptr::null_mut(),
                        0,
                    )
                } else if threads == 0 {
                    vckss_rust_engine_solve_v4(generation, &request.v4)
                } else {
                    vckss_rust_engine_solve_v6(generation, &request)
                };
                ok(status);
                let mut beta = [0.0; 2];
                let mut covariance = [0.0; 4];
                let mut naive = [0.0; 4];
                let mut receipt = VckssProjectionResultReceiptV1::default();
                ok(vckss_rust_engine_projection_result_v1(
                    generation,
                    beta.as_mut_ptr(),
                    2,
                    covariance.as_mut_ptr(),
                    4,
                    naive.as_mut_ptr(),
                    4,
                    &mut receipt,
                    bytes::<VckssProjectionResultReceiptV1>(),
                ));
                let actual: Vec<_> = beta.into_iter().chain(covariance).chain(naive).collect();
                if let Some(reference) = &mean_reference {
                    close(&actual, reference);
                } else {
                    mean_reference = Some(actual);
                }
                assert!(receipt.maximum_complete_residual <= receipt.full_residual_tolerance);
                assert_eq!(
                    vckss_rust_engine_centering_v1(generation, 1),
                    ErrorCode::ContextPoisoned as i32
                );
                ok(vckss_rust_engine_release_v1(generation));
            }
        }
    }
    for configure_first in [false, true] {
        reset();
        let generation =
            prepare_with_controls_memory(&columns, &controls, VCKSS_DELETION_OBSERVATION, 1 << 30);
        if configure_first {
            ok(vckss_rust_engine_centering_v1(generation, 2));
        }
        ok(vckss_rust_engine_augment_projection_interrupt_v1(
            generation,
            &augmentation,
            &descriptor,
        ));
        let status = if configure_first {
            let mut request = request(
                VCKSS_DELETION_OBSERVATION,
                VCKSS_NUISANCE_JOINT,
                1,
                1,
                1,
                false,
            );
            request.v4.v3.v2.v1.probes = 200;
            vckss_rust_engine_solve_v6(generation, &request)
        } else {
            vckss_rust_engine_centering_v1(generation, 2)
        };
        assert_eq!(status, ErrorCode::UnsupportedFeature as i32);
        assert!(unsafe { CStr::from_ptr(vckss_rust_engine_last_error()) }
            .to_string_lossy()
            .contains("centering"));
        ok(vckss_rust_engine_release_v1(generation));
    }
}

#[test]
fn component_mean_capability_lifecycle_and_execution_routes() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut capabilities = VckssBackendCapabilitiesV1::default();
    ok(vckss_rust_backend_capabilities_v1(
        &mut capabilities,
        bytes::<VckssBackendCapabilitiesV1>(),
    ));
    assert_ne!(
        capabilities.core_ready_flags & VCKSS_CORE_COMPONENT_CENTERING_V1_READY,
        0
    );
    for grouped in [false, true] {
        let deletion = if grouped {
            VCKSS_DELETION_MATCH
        } else {
            VCKSS_DELETION_OBSERVATION
        };
        let nuisance = if grouped {
            VCKSS_NUISANCE_FIXED_OFFSET
        } else {
            VCKSS_NUISANCE_JOINT
        };
        let mut columns = OwnedColumns::structured_component_sized(12, 12);
        if grouped {
            for (row, key) in columns.deletion.iter_mut().enumerate() {
                *key = (row / 2 + 1) as f64;
                columns.frequency[row] = (1 + row % 3) as f64;
            }
        }
        for reference_distribution in [VCKSS_COMPONENT_REFERENCE_Q0, VCKSS_COMPONENT_REFERENCE_Q1] {
            let mut reference: Option<(Vec<f64>, [f64; 4])> = None;
            for (executor, threads, numerical, configure_first) in [
                (1, 0, false, false),
                (1, 2, false, true),
                (2, 2, false, false),
                (1, 2, true, false),
                (2, 2, true, true),
            ] {
                reset();
                let generation = prepare_with_controls_memory(&columns, &[], deletion, 1 << 30);
                if configure_first {
                    ok(vckss_rust_engine_centering_v1(generation, 1));
                }
                let mut augmentation =
                    VckssComponentInferenceAugmentationRequestInterruptV1::default();
                augmentation.options.seed = 8_675_309;
                augmentation.options.reference_distribution = reference_distribution;
                augmentation.options.probes = 33;
                augmentation.options.batch_width = 7;
                augmentation.options.spectrum_probes = 17;
                augmentation.options.spectrum_iterations = 128;
                augmentation.options.critical_simulations = 1000;
                let attach = if grouped {
                    vckss_rust_engine_augment_match_component_inference_interrupt_v4
                } else {
                    vckss_rust_engine_augment_component_inference_interrupt_v4
                };
                ok(attach(generation, &augmentation, 513));
                if !configure_first {
                    ok(vckss_rust_engine_centering_v1(generation, 1));
                }
                let mut request = request(deletion, nuisance, 0, executor, threads, false);
                request.v4.v3.v2.v1.probes = 200;
                request.v4.v3.v2.v1.seed = 8_675_309;
                let status = if numerical {
                    let mut attached = VckssNumericalRequestV2::default();
                    attached.v1.point = request.v4;
                    attached.v1.point.v3.v2.v1.struct_size = bytes::<VckssEngineSolveRequestV4>();
                    attached.v1.threads = threads;
                    attached.v1.component_requested = 1;
                    attached.execution_mode = executor;
                    vckss_rust_engine_solve_numerical_interrupt_v2(
                        generation,
                        &attached,
                        None,
                        ptr::null_mut(),
                        0,
                    )
                } else if threads == 0 {
                    vckss_rust_engine_solve_v4(generation, &request.v4)
                } else {
                    vckss_rust_engine_solve_v6(generation, &request)
                };
                ok(status);
                let (actual, receipt) = inference_with_q1(
                    generation,
                    reference_distribution == VCKSS_COMPONENT_REFERENCE_Q1,
                );
                assert_eq!(
                    receipt.v4.v3.v2.reference_distribution,
                    reference_distribution
                );
                assert_eq!(receipt.gram_probes, 513);
                if reference_distribution == VCKSS_COMPONENT_REFERENCE_Q1 {
                    assert!(receipt.v4.computed_targets > 0);
                    assert!(receipt.v4.v3.maximum_remainder_identity_error < 1e-8);
                }
                if let Some((expected, expected_point)) = &reference {
                    for (&actual, &expected) in actual.iter().zip(expected) {
                        if actual.is_nan() || expected.is_nan() {
                            assert!(actual.is_nan() && expected.is_nan());
                        } else {
                            close(&[actual], &[expected]);
                        }
                    }
                    close(&point(generation), expected_point);
                } else {
                    reference = Some((actual, point(generation)));
                }
                assert_eq!(
                    vckss_rust_engine_centering_v1(generation, 1),
                    ErrorCode::ContextPoisoned as i32
                );
                ok(vckss_rust_engine_release_v1(generation));
            }
        }
        for configure_first in [false, true] {
            reset();
            let generation = prepare_with_controls_memory(&columns, &[], deletion, 1 << 30);
            if configure_first {
                ok(vckss_rust_engine_centering_v1(generation, 2));
            }
            attach(generation, grouped, 7);
            let status = if configure_first {
                let request = request(deletion, nuisance, 0, 1, 1, false);
                vckss_rust_engine_solve_v6(generation, &request)
            } else {
                vckss_rust_engine_centering_v1(generation, 2)
            };
            assert_eq!(status, ErrorCode::UnsupportedFeature as i32);
            assert!(unsafe { CStr::from_ptr(vckss_rust_engine_last_error()) }
                .to_string_lossy()
                .contains("centering"));
            ok(vckss_rust_engine_release_v1(generation));
        }
    }
}

#[test]
fn mixed_component_automatic_batches_keep_partition_and_v2_unit_receipt() {
    let _guard = TEST_LOCK.lock().unwrap();
    let mut capability = VckssBackendCapabilitiesV1::default();
    ok(vckss_rust_backend_capabilities_v1(
        &mut capability,
        bytes::<VckssBackendCapabilitiesV1>(),
    ));
    assert_ne!(
        capability.core_ready_flags & VCKSS_CORE_MIXED_COMPONENT_V1_READY,
        0
    );
    let mut columns = OwnedColumns::structured_component_sized(12, 12);
    for (row, unit) in columns.deletion.iter_mut().enumerate() {
        *unit = (row / 2 + 1) as f64;
    }
    let firm: Vec<f64> = (0..128).map(|row| ((row / 4) % 12 + 1) as f64).collect();
    let worker: Vec<f64> = (0..128).map(|row| (row / 4 + 1) as f64).collect();
    let outcome: Vec<f64> = (0..128)
        .map(|row| row as f64 * 0.13 + ((row * 17) % 23) as f64 * 0.21)
        .collect();
    let frequency: Vec<f64> = (0..128).map(|row| (1 + row % 2) as f64).collect();
    let target = vec![1.0; 128];
    let descriptor = VckssStayerAugmentationColumnsV1 {
        struct_size: bytes::<VckssStayerAugmentationColumnsV1>(),
        rows: 128,
        firm: firm.as_ptr(),
        worker: worker.as_ptr(),
        outcome: outcome.as_ptr(),
        frequency: frequency.as_ptr(),
        target_weight: target.as_ptr(),
        controls: ptr::null(),
        controls_count: 0,
        reserved: 0,
        reserved_2: 0,
    };
    let mut reference: Option<(Vec<f64>, [f64; 4])> = None;
    for (executor, threads) in [(1, 1), (1, 7), (2, 1)] {
        reset();
        let generation = prepare_with_controls_memory(&columns, &[], VCKSS_DELETION_MATCH, 1 << 30);
        let augmentation = VckssStayerAugmentationRequestV1 {
            rows: 128,
            caller_copy_bytes: 128 * 5 * 8,
            ..Default::default()
        };
        ok(vckss_rust_engine_augment_stayers_v1(
            generation,
            &augmentation,
            &descriptor,
        ));
        let mut attachment = VckssComponentInferenceAugmentationRequestInterruptV1::default();
        attachment.options.variance_source = VCKSS_COMPONENT_VARIANCE_STRUCTURED_LEVERAGE;
        attachment.options.probes = 33;
        attachment.options.batch_width = 0;
        attachment.options.spectrum_probes = 17;
        attachment.options.spectrum_iterations = 128;
        ok(
            vckss_rust_engine_augment_match_component_inference_interrupt_v5(
                generation,
                &attachment,
                513,
            ),
        );
        let mut old = request(
            VCKSS_DELETION_MATCH,
            VCKSS_NUISANCE_FIXED_OFFSET,
            0,
            executor,
            threads,
            false,
        );
        let mut cap = planned_capability_request(
            VCKSS_ALGORITHM_JLA,
            VCKSS_ENGINE_GENERIC,
            if executor == 1 {
                VCKSS_ROUTE_DIAGONAL_PCG
            } else {
                VCKSS_ROUTE_CMG_PCG
            },
            VCKSS_DELETION_MATCH,
            VCKSS_NUISANCE_FIXED_OFFSET,
            0,
            VCKSS_BATCH_MODE_AUTO,
            VCKSS_BATCH_MODE_AUTO,
        );
        cap.v2.stayers_mode = VCKSS_STAYERS_ALL;
        old.v4 = planned_solve_request(cap, 0, 0);
        old.v4.v3.v2.v1.probes = 128;
        let mut solve = VckssEngineSolveRequestV7 {
            v6: old,
            ..Default::default()
        };
        solve.v6.v4.v3.v2.v1.struct_size = bytes::<VckssEngineSolveRequestV7>();
        ok(vckss_rust_engine_solve_v7(generation, &solve));
        let mut units = VckssComponentInferenceUnitReceiptV2::default();
        assert_eq!(bytes::<VckssComponentInferenceUnitReceiptV2>(), 80);
        assert_ne!(
            vckss_rust_engine_component_inference_unit_receipt_v2(generation, &mut units, 79),
            0
        );
        assert_eq!(units, VckssComponentInferenceUnitReceiptV2::default());
        ok(vckss_rust_engine_component_inference_unit_receipt_v2(
            generation, &mut units, 80,
        ));
        assert_eq!(
            (
                units.schema_version,
                units.mover_units,
                units.stayer_observations,
                units.independent_units
            ),
            (2, 144, 192, 336)
        );
        let mut old_units = VckssComponentInferenceUnitReceiptV1::default();
        assert_eq!(
            vckss_rust_engine_component_inference_unit_receipt_v1(generation, &mut old_units, 64),
            ErrorCode::UnsupportedFeature as i32
        );
        assert_eq!(old_units, VckssComponentInferenceUnitReceiptV1::default());
        let (actual, receipt) = inference_with_q1(generation, false);
        assert_eq!(receipt.ordering, 4);
        if let Some((expected, expected_point)) = &reference {
            close(&point(generation), expected_point);
            for (index, (&a, &b)) in actual.iter().zip(expected).enumerate() {
                if a.is_nan() || f64::is_nan(b) {
                    assert!(a.is_nan() && f64::is_nan(b));
                } else {
                    assert!(
                        (a - b).abs() <= 1e-8 * b.abs().max(1.0),
                        "executor={executor} threads={threads} index={index} {a} != {b}"
                    );
                }
            }
        } else {
            reference = Some((actual, point(generation)));
        }
        ok(vckss_rust_engine_release_v1(generation));
    }
}

pub(super) fn attach_leaveout_residual(generation: u64, grouped: bool, draws: u32) {
    let attach = if grouped {
        vckss_rust_engine_augment_match_component_inference_interrupt_v4
    } else {
        vckss_rust_engine_augment_component_inference_interrupt_v4
    };
    let mut augmentation = VckssComponentInferenceAugmentationRequestInterruptV1::default();
    ok(
        vckss_rust_engine_default_component_inference_augmentation_request_interrupt_v1(
            &mut augmentation,
            bytes::<VckssComponentInferenceAugmentationRequestInterruptV1>(),
        ),
    );
    augmentation.options.variance_source = VCKSS_COMPONENT_VARIANCE_LEAVEOUT_RESIDUAL;
    augmentation.options.seed = 8_675_309;
    augmentation.options.probes = 4 * draws;
    augmentation.options.batch_width = 16;
    ok(attach(generation, &augmentation, 512));
}

pub(super) fn leaveout_residual_result(
    generation: u64,
) -> ([f64; 16], VckssComponentInferenceResultReceiptV5) {
    let mut primitive = [42.0; 9];
    let mut covariance = [42.0; 16];
    let mut mcse = [42.0; 9];
    let mut spectrum = [42.0; 60];
    let mut summaries = [42.0; 24];
    let mut folds = [42.0; 150];
    let mut cv = [42.0; 490];
    let mut targets = [42.0; 8];
    let mut receipt = VckssComponentInferenceResultReceiptV5::default();
    ok(vckss_rust_engine_component_inference_result_v5(
        generation,
        primitive.as_mut_ptr(),
        9,
        covariance.as_mut_ptr(),
        16,
        mcse.as_mut_ptr(),
        9,
        spectrum.as_mut_ptr(),
        60,
        ptr::null_mut(),
        0,
        summaries.as_mut_ptr(),
        24,
        folds.as_mut_ptr(),
        150,
        cv.as_mut_ptr(),
        490,
        targets.as_mut_ptr(),
        8,
        &mut receipt,
        288,
    ));
    assert_eq!(receipt.variance_fit, 3);
    assert_eq!(
        receipt.v4.v3.v2.variance_source,
        VCKSS_COMPONENT_VARIANCE_LEAVEOUT_RESIDUAL
    );
    assert_eq!(receipt.joint_status, 0);
    for target in 0..4 {
        assert!(covariance[5 * target] > 0.0 && covariance[5 * target].is_finite());
    }
    // The source-specific diagnostic must reconcile with the shared receipt.
    let diagnostic = leaveout_residual_diagnostic(generation);
    assert_eq!(4 * diagnostic.draws, receipt.v4.v3.v2.probes);
    assert_eq!(
        u64::from(receipt.v4.solver_columns),
        u64::from(receipt.v4.v3.v2.probes) + 3 + diagnostic.offset_pass_solves
    );
    assert_eq!(diagnostic.working_floor, receipt.positivity_floor);
    assert_eq!(diagnostic.working_floored, receipt.floored_predictions);
    assert!((1..=5).contains(&diagnostic.mover_terms) && diagnostic.stayer_terms <= 3);
    assert!(diagnostic.signal_truncation >= 0.0 && diagnostic.signal_truncation.is_finite());
    for target in 0..4 {
        let model = diagnostic.model_covariance[5 * target];
        assert!(model > 0.0 && model.is_finite());
        assert!(diagnostic.effective_rank[target] >= 1.0);
        for other in 0..4 {
            let (upper, lower) = (
                diagnostic.model_covariance[4 * target + other],
                diagnostic.model_covariance[4 * other + target],
            );
            assert!((upper - lower).abs() <= 1e-12 * upper.abs().max(lower.abs()));
        }
    }
    // Total is worker + firm + 2 x covariance under the model-based map too.
    let mapped = diagnostic.model_covariance[0]
        + diagnostic.model_covariance[1]
        + 2.0 * diagnostic.model_covariance[2];
    assert!((diagnostic.model_covariance[3] - mapped).abs() <= 1e-12 * mapped.abs().max(1.0));
    (covariance, receipt)
}

pub(super) fn leaveout_residual_diagnostic(generation: u64) -> VckssLeaveoutResidualDiagnosticV1 {
    let mut diagnostic = VckssLeaveoutResidualDiagnosticV1::default();
    assert_eq!(bytes::<VckssLeaveoutResidualDiagnosticV1>(), 368);
    // A short buffer is refused before anything is written.
    assert_ne!(
        vckss_rust_engine_leaveout_residual_diagnostic_v1(generation, &mut diagnostic, 367),
        0
    );
    assert_eq!(diagnostic, VckssLeaveoutResidualDiagnosticV1::default());
    ok(vckss_rust_engine_leaveout_residual_diagnostic_v1(
        generation,
        &mut diagnostic,
        368,
    ));
    assert_eq!(diagnostic.struct_size, 368);
    assert_eq!(diagnostic.schema_version, 1);
    assert_eq!(diagnostic.generation, generation);
    diagnostic
}

// The default request leaves the solver route and batches automatic. The
// resolved executor must carry leave-out residual standard errors on both of
// its executors without changing the point estimate.
#[test]
fn v8_resolved_execution_carries_leaveout_residual_standard_errors() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset();
    for (workers, firms, probes, executor) in [
        (20, 20, 200, VCKSS_GENERIC_EXECUTION_DIAGONAL_QUEUE),
        (8, 256, 9, VCKSS_GENERIC_EXECUTION_DIRECT_ATTACHMENTS),
    ] {
        let columns = OwnedColumns::structured_component_sized(workers, firms);
        let capability = planned_capability_request(
            VCKSS_ALGORITHM_JLA,
            VCKSS_ENGINE_GENERIC,
            VCKSS_ROUTE_AUTO,
            VCKSS_DELETION_OBSERVATION,
            VCKSS_NUISANCE_JOINT,
            0,
            VCKSS_BATCH_MODE_AUTO,
            VCKSS_BATCH_MODE_AUTO,
        );
        let mut baseline = planned_solve_request(capability, 0, 0);
        baseline.v3.v2.v1.probes = probes;
        let mut candidate = VckssEngineSolveRequestV8::default();
        candidate.v7.v6.v4 = baseline;
        candidate.v7.v6.v4.v3.v2.v1.struct_size = bytes::<VckssEngineSolveRequestV8>();
        candidate.v7.v6.threads = 7;

        let reference = prepare_with_controls(&columns, &[], VCKSS_DELETION_OBSERVATION);
        ok(vckss_rust_engine_solve_v8(reference, &candidate));
        let point_only = point(reference);
        ok(vckss_rust_engine_release_v1(reference));

        let generation = prepare_with_controls(&columns, &[], VCKSS_DELETION_OBSERVATION);
        attach_leaveout_residual(generation, false, 8);
        ok(vckss_rust_engine_solve_v8(generation, &candidate));
        close(&point(generation), &point_only);
        let receipt = work(generation);
        assert_eq!(receipt.execution_mode, executor);
        let (_, result) = leaveout_residual_result(generation);
        assert_eq!(result.v4.v3.v2.probes, 32);
        assert_eq!(result.v4.solver_columns, 35);
        ok(vckss_rust_engine_release_v1(generation));
    }
}

// Without stayers and without controls, engine(auto) selects the compressed
// engine, which carries no attachment. With standard errors attached the same
// request must select the generic engine instead of failing.
#[test]
fn mover_only_match_request_with_standard_errors_selects_the_generic_engine() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset();
    let mut columns = OwnedColumns::structured_component();
    for row in 0..columns.worker.len() {
        columns.deletion[row] = (row / 2 + 1) as f64;
        columns.frequency[row] = 2.0;
    }
    let capability = planned_capability_request(
        VCKSS_ALGORITHM_JLA,
        VCKSS_ENGINE_AUTO_OR_UNSPECIFIED,
        VCKSS_ROUTE_AUTO,
        VCKSS_DELETION_MATCH,
        VCKSS_NUISANCE_JOINT,
        0,
        VCKSS_BATCH_MODE_AUTO,
        VCKSS_BATCH_MODE_AUTO,
    );
    let mut baseline = planned_solve_request(capability, 0, 0);
    baseline.v3.v2.v1.probes = 200;
    let mut candidate = VckssEngineSolveRequestV8::default();
    candidate.v7.v6.v4 = baseline;
    candidate.v7.v6.v4.v3.v2.v1.struct_size = bytes::<VckssEngineSolveRequestV8>();
    candidate.v7.v6.threads = 7;

    let selected = |attach: bool| {
        let generation = prepare_with_controls(&columns, &[], VCKSS_DELETION_MATCH);
        if attach {
            attach_leaveout_residual(generation, true, 8);
        }
        ok(vckss_rust_engine_solve_v8(generation, &candidate));
        let mut plan = VckssExecutionPlanReceiptV1::default();
        ok(vckss_rust_engine_execution_plan_receipt_v1(
            generation,
            &mut plan,
            bytes::<VckssExecutionPlanReceiptV1>(),
        ));
        let estimate = point(generation);
        let covariance = attach.then(|| leaveout_residual_result(generation).0);
        ok(vckss_rust_engine_release_v1(generation));
        (plan.resolution.engine_selected, estimate, covariance)
    };
    let (engine, compressed_point, _) = selected(false);
    assert_eq!(engine, VCKSS_ENGINE_COMPRESSED);
    let (engine, generic_point, covariance) = selected(true);
    assert_eq!(engine, VCKSS_ENGINE_GENERIC);
    // Two engines, one estimand: the estimates agree within a few standard
    // errors plus their numerical noise.
    let covariance = covariance.unwrap();
    for target in 0..4 {
        let tolerance = 6.0 * covariance[5 * target].sqrt();
        assert!(
            (compressed_point[target] - generic_point[target]).abs() <= tolerance,
            "target {target}: {} versus {} (tolerance {tolerance})",
            compressed_point[target],
            generic_point[target]
        );
    }
}

// The default request with controls: match deletion, joint nuisance, engine,
// route and batches all automatic. The point estimate stays the joint one and
// the offset pass is counted with the attachment on either executor.
#[test]
fn default_request_with_controls_carries_standard_errors_through_the_offset_pass() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset();
    for (workers, firms, probes, executor) in [
        (20, 20, 200_u32, VCKSS_GENERIC_EXECUTION_DIAGONAL_QUEUE),
        (8, 256, 9, VCKSS_GENERIC_EXECUTION_DIRECT_ATTACHMENTS),
    ] {
        let mut columns = OwnedColumns::structured_component_sized(workers, firms);
        for row in 0..columns.worker.len() {
            columns.deletion[row] = (row / 2 + 1) as f64;
            columns.frequency[row] = 2.0;
        }
        let controls = vec![(0..columns.worker.len())
            .map(|row| ((row * 13 + 5) % 17) as f64 / 17.0 + 0.01 * columns.firm[row])
            .collect::<Vec<f64>>()];
        for row in 0..columns.worker.len() {
            columns.outcome[row] += 0.4 * controls[0][row];
        }
        let capability = planned_capability_request(
            VCKSS_ALGORITHM_JLA,
            VCKSS_ENGINE_AUTO_OR_UNSPECIFIED,
            VCKSS_ROUTE_AUTO,
            VCKSS_DELETION_MATCH,
            VCKSS_NUISANCE_JOINT,
            1,
            VCKSS_BATCH_MODE_AUTO,
            VCKSS_BATCH_MODE_AUTO,
        );
        let mut baseline = planned_solve_request(capability, 0, 0);
        baseline.v3.v2.v1.probes = probes;
        let mut candidate = VckssEngineSolveRequestV8::default();
        candidate.v7.v6.v4 = baseline;
        candidate.v7.v6.v4.v3.v2.v1.struct_size = bytes::<VckssEngineSolveRequestV8>();
        candidate.v7.v6.threads = 7;

        let reference = prepare_with_controls(&columns, &controls, VCKSS_DELETION_MATCH);
        ok(vckss_rust_engine_solve_v8(reference, &candidate));
        let point_only = point(reference);
        ok(vckss_rust_engine_release_v1(reference));

        let generation = prepare_with_controls(&columns, &controls, VCKSS_DELETION_MATCH);
        attach_leaveout_residual(generation, true, 8);
        ok(vckss_rust_engine_solve_v8(generation, &candidate));
        close(&point(generation), &point_only);
        let receipt = work(generation);
        assert_eq!(receipt.execution_mode, executor);
        let (_, result) = leaveout_residual_result(generation);
        assert_eq!(result.v4.v3.v2.probes, 32);
        // Three influence solves, four per draw, and two per point probe.
        assert_eq!(result.v4.solver_columns, 35 + 2 * probes);
        assert_eq!(receipt.component_rhs_count, 35 + 2 * u64::from(probes));
        let diagnostic = leaveout_residual_diagnostic(generation);
        assert_eq!(diagnostic.draws, 8);
        assert_eq!(diagnostic.controls, 1);
        assert_eq!(diagnostic.offset_pass_solves, 2 * u64::from(probes));
        assert_eq!(diagnostic.stayer_terms, 0);
        let mut units = VckssComponentInferenceUnitReceiptV1::default();
        ok(vckss_rust_engine_component_inference_unit_receipt_v1(
            generation, &mut units, 64,
        ));
        assert_eq!(units.nuisance_uncertainty_omitted, 0);
        ok(vckss_rust_engine_release_v1(generation));
    }
}

// The plain default command: match deletion, movers and stayers pooled, no
// controls, and engine, route and batches automatic. The stayer augmentation,
// the attachment and the resolved executor must compose, and the standard
// errors must cover one unit per mover deletion unit and per stayer
// observation.
#[test]
fn default_pooled_request_carries_leaveout_residual_standard_errors() {
    let _guard = TEST_LOCK.lock().unwrap();
    reset();
    let columns = OwnedColumns::structured_component_sized(20, 20);
    let stayer_rows = 24_usize;
    let worker: Vec<f64> = (0..stayer_rows).map(|row| (row / 3 + 1) as f64).collect();
    let outcome: Vec<f64> = (0..stayer_rows)
        .map(|row| 0.2 * (row / 3) as f64 + ((row * 7) % 5) as f64 / 9.0)
        .collect();
    // Each stayer worker keeps one firm across three observations.
    let firm: Vec<f64> = worker
        .iter()
        .map(|w| ((*w as usize - 1) % 20 + 1) as f64)
        .collect();
    let frequency = vec![1.0; stayer_rows];
    let target_weight = vec![1.0; stayer_rows];
    let descriptor = VckssStayerAugmentationColumnsV1 {
        struct_size: bytes::<VckssStayerAugmentationColumnsV1>(),
        reserved: 0,
        rows: stayer_rows as u64,
        firm: firm.as_ptr(),
        worker: worker.as_ptr(),
        outcome: outcome.as_ptr(),
        frequency: frequency.as_ptr(),
        target_weight: target_weight.as_ptr(),
        controls: ptr::null(),
        controls_count: 0,
        reserved_2: 0,
    };
    let stayers = VckssStayerAugmentationRequestV1 {
        rows: stayer_rows as u64,
        controls_count: 0,
        caller_copy_bytes: stayer_rows as u64 * 5 * 8,
        ..VckssStayerAugmentationRequestV1::default()
    };
    let mut capability = planned_capability_request(
        VCKSS_ALGORITHM_JLA,
        VCKSS_ENGINE_AUTO_OR_UNSPECIFIED,
        VCKSS_ROUTE_AUTO,
        VCKSS_DELETION_MATCH,
        VCKSS_NUISANCE_JOINT,
        0,
        VCKSS_BATCH_MODE_AUTO,
        VCKSS_BATCH_MODE_AUTO,
    );
    capability.v2.stayers_mode = VCKSS_STAYERS_ALL;
    let mut baseline = planned_solve_request(capability, 0, 0);
    baseline.v3.v2.v1.probes = 200;
    let mut candidate = VckssEngineSolveRequestV8::default();
    candidate.v7.v6.v4 = baseline;
    candidate.v7.v6.v4.v3.v2.v1.struct_size = bytes::<VckssEngineSolveRequestV8>();
    candidate.v7.v6.threads = 7;

    let mut reference: Option<[f64; 4]> = None;
    for attach in [false, true] {
        let generation = prepare_with_controls(&columns, &[], VCKSS_DELETION_MATCH);
        ok(vckss_rust_engine_augment_stayers_v1(
            generation,
            &stayers,
            &descriptor,
        ));
        if attach {
            attach_leaveout_residual(generation, true, 8);
        }
        ok(vckss_rust_engine_solve_v8(generation, &candidate));
        let mut plan = VckssExecutionPlanReceiptV1::default();
        ok(vckss_rust_engine_execution_plan_receipt_v1(
            generation,
            &mut plan,
            bytes::<VckssExecutionPlanReceiptV1>(),
        ));
        assert_eq!(plan.resolution.engine_selected, VCKSS_ENGINE_GENERIC);
        let estimate = point(generation);
        if let Some(old) = reference {
            close(&estimate, &old);
            let (_, result) = leaveout_residual_result(generation);
            assert_eq!(result.v4.solver_columns, 35);
            let mut units = VckssComponentInferenceUnitReceiptV2::default();
            ok(vckss_rust_engine_component_inference_unit_receipt_v2(
                generation,
                &mut units,
                bytes::<VckssComponentInferenceUnitReceiptV2>(),
            ));
            // One unit per mover deletion unit (each fixture row is its
            // own) and one per stayer observation.
            let mover_units = columns.worker.len() as u64;
            assert_eq!(units.independent_units, mover_units + stayer_rows as u64);
            assert_eq!(units.mover_units, mover_units);
            assert_eq!(units.stayer_observations, stayer_rows as u64);
        } else {
            reference = Some(estimate);
        }
        ok(vckss_rust_engine_release_v1(generation));
    }
}

/// The threads that a caller names set the widths of the batches of probes and, with automatic
/// component batches, of the solver calls of the split-sample pass. On both executors the point
/// estimate, the split-sample report, the covariance and the q = 1 pieces are the same bits with
/// 1, 3 and 8 threads, timings aside.
#[test]
fn split_sample_standard_errors_do_not_depend_on_the_threads() {
    let _guard = TEST_LOCK.lock().unwrap();
    // Movers with three matches of two observations each over a ring of firms.
    let mut columns = OwnedColumns::structured_component_sized(1, 1);
    for vector in [
        &mut columns.worker,
        &mut columns.firm,
        &mut columns.deletion,
        &mut columns.outcome,
        &mut columns.frequency,
        &mut columns.target_weight,
    ] {
        vector.clear();
    }
    for worker in 0..60_usize {
        for (spell, step) in [0_usize, 1, 3].into_iter().enumerate() {
            let firm = (worker + step * (1 + worker % 4)) % 12;
            for replicate in 0..2 {
                let row = columns.worker.len();
                columns.worker.push((worker + 1) as f64);
                columns.firm.push((firm + 1) as f64);
                columns.deletion.push((worker * 3 + spell + 1) as f64);
                let shock = (((row * 37 + 11) % 101) as f64 / 50.0 - 1.0) * 0.3;
                columns.outcome.push(
                    0.05 * worker as f64 - 0.2 * firm as f64 + 0.1 * replicate as f64 + shock,
                );
                columns.frequency.push(1.0);
                columns.target_weight.push(1.0);
            }
        }
    }
    for executor in [
        VCKSS_GENERIC_EXECUTION_DIAGONAL_QUEUE,
        VCKSS_GENERIC_EXECUTION_DIRECT_ATTACHMENTS,
    ] {
        let mut found = Vec::new();
        for threads in [1, 3, 8] {
            reset();
            let generation =
                prepare_with_controls_memory(&columns, &[], VCKSS_DELETION_MATCH, 1 << 30);
            let mut augmentation = VckssComponentInferenceAugmentationRequestInterruptV1::default();
            ok(
                vckss_rust_engine_default_component_inference_augmentation_request_interrupt_v1(
                    &mut augmentation,
                    bytes::<VckssComponentInferenceAugmentationRequestInterruptV1>(),
                ),
            );
            augmentation.options.variance_source = VCKSS_COMPONENT_VARIANCE_SPLIT_SAMPLE;
            augmentation.options.seed = 8_675_309;
            augmentation.options.probes = 64;
            augmentation.options.batch_width = 0;
            augmentation.options.reference_distribution = VCKSS_COMPONENT_REFERENCE_Q1;
            augmentation.options.spectrum_iterations = 40;
            augmentation.options.spectrum_tolerance = 1.0e-3;
            ok(
                vckss_rust_engine_augment_match_component_inference_interrupt_v5(
                    generation,
                    &augmentation,
                    513,
                ),
            );
            let mut old = request(
                VCKSS_DELETION_MATCH,
                VCKSS_NUISANCE_FIXED_OFFSET,
                0,
                executor,
                threads,
                false,
            );
            old.v4.v3.v2.v1.probes = 200;
            old.v4.v3.v2.v1.seed = 8_675_309;
            // The projections, not the exact geometry of a small panel.
            old.v4.v3.v2.exact_estimator_limit = 2;
            let mut solve = VckssEngineSolveRequestV7 {
                v6: old,
                ..Default::default()
            };
            solve.v6.v4.v3.v2.v1.struct_size = bytes::<VckssEngineSolveRequestV7>();
            ok(vckss_rust_engine_solve_v7(generation, &solve));
            let mut batch = VckssComponentBatchReceiptV1::default();
            ok(vckss_rust_engine_component_batch_receipt_v1(
                generation,
                &mut batch,
                bytes::<VckssComponentBatchReceiptV1>(),
            ));
            let mut result = VckssEngineResultV1::default();
            ok(vckss_rust_engine_result_v1(
                generation,
                &mut result,
                bytes::<VckssEngineResultV1>(),
            ));
            let mut primitive = [42.0; 9];
            let mut covariance = [42.0; 16];
            let mut mcse = [42.0; 9];
            let mut spectrum = [42.0; 60];
            let mut summaries = [42.0; 24];
            let mut folds = [42.0; 150];
            let mut cv = [42.0; 490];
            let mut targets = [42.0; 8];
            let mut receipt = VckssComponentInferenceResultReceiptV5::default();
            ok(vckss_rust_engine_component_inference_result_v5(
                generation,
                primitive.as_mut_ptr(),
                9,
                covariance.as_mut_ptr(),
                16,
                mcse.as_mut_ptr(),
                9,
                spectrum.as_mut_ptr(),
                60,
                ptr::null_mut(),
                0,
                summaries.as_mut_ptr(),
                24,
                folds.as_mut_ptr(),
                150,
                cv.as_mut_ptr(),
                490,
                targets.as_mut_ptr(),
                8,
                &mut receipt,
                288,
            ));
            let mut report = VckssSplitPanelReportV1::default();
            ok(vckss_rust_engine_split_panel_report_v1(
                generation,
                &mut report,
                688,
            ));
            assert!(report.counts[4] > 0);
            report.seconds = [0.0; 5];
            let mut solves = VckssSplitPanelSolvesV1::default();
            ok(vckss_rust_engine_split_panel_solves_v1(
                generation,
                &mut solves,
                48,
            ));
            let mut leading = VckssRepeatMeasurementLeadingV1::default();
            ok(vckss_rust_engine_repeat_measurement_leading_v1(
                generation,
                &mut leading,
                872,
            ));
            assert_eq!(leading.present, 1);
            // Generations differ from run to run.
            (report.generation, solves.generation, leading.generation) = (0, 0, 0);
            let bits = |x: &[f64]| x.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            found.push((
                batch.component_width,
                component_bits(result.corrected),
                [&primitive[..], &covariance, &spectrum, &targets].map(bits),
                format!("{report:?} {solves:?} {leading:?}"),
            ));
            ok(vckss_rust_engine_release_v1(generation));
        }
        // The calls of the pass are wider with more threads.
        assert!(found[0].0 < found[2].0, "executor {executor}");
        for (k, x) in found.iter().enumerate().skip(1) {
            let science =
                |x: &(u64, [u64; 4], [Vec<u64>; 4], String)| (x.1, x.2.clone(), x.3.clone());
            assert!(
                science(x) == science(&found[0]),
                "executor {executor}: run {k} differs"
            );
        }
    }
}
