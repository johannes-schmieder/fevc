/* SPDX-License-Identifier: MIT */

#include "vckss_rust.h"
_Static_assert(VCKSS_CORE_COMPONENT_CENTERING_V1_READY == UINT64_C(65536), "component centering capability bit");
_Static_assert(sizeof(VckssBackendCapabilitiesV1) == 32, "component centering preserves capability layout");
_Static_assert(sizeof(VckssProgressOptionsV1) == 32, "progress scope layout");
_Static_assert(sizeof(VckssProgressUpdateV1) == 96, "progress update layout");

_Static_assert(sizeof(VckssExactExecutionRequestV1) == 296, "exact opt-in request layout");
_Static_assert(sizeof(VckssExactExecutionRequestInterruptV1) == 320, "exact opt-in callback layout");
_Static_assert(sizeof(VckssExactExecutionReceiptV1) == 64, "exact opt-in receipt layout");
_Static_assert(offsetof(VckssExactExecutionRequestV1, threads) == 288, "exact opt-in prefix");

void vckss_exact_opt_in_header_signatures_compile(void)
{
    uint32_t (*capability)(void) = vckss_rust_exact_execution_schema_v1;
    int32_t (*solve)(uint64_t, const VckssExactExecutionRequestV1 *) =
        vckss_rust_engine_solve_exact_execution_v1;
    int32_t (*interrupt)(uint64_t, const VckssExactExecutionRequestInterruptV1 *) =
        vckss_rust_engine_solve_exact_execution_interrupt_v1;
    int32_t (*receipt)(uint64_t, VckssExactExecutionReceiptV1 *, uint32_t) =
        vckss_rust_engine_exact_execution_receipt_v1;
    (void)capability; (void)solve; (void)interrupt; (void)receipt;
}

_Static_assert(sizeof(VckssComponentInferenceResultReceiptV5) == 288, "component V5 layout changed");
_Static_assert(offsetof(VckssComponentInferenceResultReceiptV5, joint_status) == 208, "component V5 prefix changed");

_Static_assert(sizeof(struct VckssPrepareRequestV1) == 24, "legacy request tag changed");
_Static_assert(sizeof(struct VckssColumnsV1) == 64, "legacy columns tag changed");
_Static_assert(sizeof(struct VckssPreparationReceiptV1) == 72, "legacy receipt tag changed");
_Static_assert(sizeof(struct VckssSessionSnapshotV1) == 24, "legacy snapshot tag changed");
_Static_assert(offsetof(VckssEngineDetailedReceiptV5, v4) == 0, "V5 lost V4 prefix");
_Static_assert(offsetof(VckssEnginePreparationReceiptV4, v3) == 0, "preparation V4 lost V3 prefix");
_Static_assert(sizeof(VckssBackendRequestCapabilityRequestV2) == 88, "capability request V2 size changed");
_Static_assert(sizeof(VckssBackendRequestCapabilityReceiptV2) == 104, "capability receipt V2 size changed");
_Static_assert(offsetof(VckssBackendRequestCapabilityRequestV2, v1) == 0, "capability request V2 lost V1 prefix");
_Static_assert(offsetof(VckssBackendRequestCapabilityReceiptV2, v1) == 0, "capability receipt V2 lost V1 prefix");
_Static_assert(offsetof(VckssBackendRequestCapabilityRequestV2, engine) == 48, "capability request V2 engine offset changed");
_Static_assert(offsetof(VckssBackendRequestCapabilityReceiptV2, engine) == 64, "capability receipt V2 engine offset changed");
_Static_assert(sizeof(VckssEngineSolveRequestV3) == 264, "solve request V3 size changed");
_Static_assert(sizeof(VckssEngineSolveRequestInterruptV3) == 288, "interrupt solve request V3 size changed");
_Static_assert(offsetof(VckssEngineSolveRequestV3, v2) == 0, "solve request V3 lost V2 prefix");
_Static_assert(offsetof(VckssEngineSolveRequestV3, engine) == 200, "solve request V3 engine offset changed");
_Static_assert(offsetof(VckssEngineSolveRequestInterruptV3, interrupt_poll) == 264, "interrupt solve request V3 callback offset changed");
_Static_assert(sizeof(VckssEngineDetailedReceiptV6) == 840, "detailed receipt V6 size changed");
_Static_assert(offsetof(VckssEngineDetailedReceiptV6, v5) == 0, "V6 lost V5 prefix");
_Static_assert(offsetof(VckssEngineDetailedReceiptV6, engine_requested) == 536, "V6 engine offset changed");
_Static_assert(offsetof(VckssEngineDetailedReceiptV6, rhs_v2_caller_copy_bytes) == 776, "V6 RHS copy offset changed");
_Static_assert(offsetof(VckssEngineDetailedReceiptV6, capability_schema) == 784, "V6 capability echo offset changed");
_Static_assert(offsetof(VckssEngineDetailedReceiptV6, request_signature) == 832, "V6 tail offset changed");
_Static_assert(sizeof(VckssEngineRhsReceiptV2) == 96, "RHS receipt V2 size changed");
_Static_assert(offsetof(VckssEngineRhsReceiptV2, v1) == 0, "RHS receipt V2 lost V1 prefix");
_Static_assert(offsetof(VckssEngineRhsReceiptV2, status) == 48, "RHS receipt V2 status offset changed");
_Static_assert(sizeof(VckssStayerAugmentationRequestV1) == 32, "stayer augmentation request size changed");
_Static_assert(sizeof(VckssStayerAugmentationRequestInterruptV1) == 56, "interrupt stayer augmentation request size changed");
_Static_assert(sizeof(VckssStayerAugmentationColumnsV1) == 72, "stayer augmentation columns size changed");
_Static_assert(sizeof(VckssStayerAugmentationReceiptV1) == 192, "stayer augmentation receipt size changed");
_Static_assert(sizeof(VckssStayerHybridResultV1) == 360, "stayer hybrid result size changed");
_Static_assert(sizeof(VckssEnginePerformanceReceiptV1) == 96, "performance receipt size changed");
_Static_assert(offsetof(VckssEnginePerformanceReceiptV1, ingest_ns) == 32, "performance timing offset changed");
_Static_assert(sizeof(VckssComponentInferenceUnitReceiptV1) == 64, "component unit receipt size changed");
_Static_assert(sizeof(VckssComponentInferenceUnitReceiptV2) == 80, "mixed unit receipt size");
_Static_assert(offsetof(VckssComponentInferenceUnitReceiptV2, mover_units) == 64, "mixed mover count offset");
_Static_assert(VCKSS_CORE_MIXED_COMPONENT_V1_READY == UINT64_C(131072), "mixed capability bit");
_Static_assert(VCKSS_CORE_RESIDUAL_SE_V1_READY == UINT64_C(262144), "residual standard-error capability bit");
_Static_assert(VCKSS_COMPONENT_VARIANCE_LEAVEOUT_RESIDUAL == 3u, "leave-out residual variance source");
_Static_assert(sizeof(VckssLeaveoutResidualDiagnosticV1) == 368, "leave-out residual diagnostic size");
_Static_assert(offsetof(VckssLeaveoutResidualDiagnosticV1, offset_pass_solves) == 32, "leave-out residual solve offset");
_Static_assert(offsetof(VckssLeaveoutResidualDiagnosticV1, effective_rank) == 64, "leave-out residual rank offset");
_Static_assert(offsetof(VckssLeaveoutResidualDiagnosticV1, model_covariance) == 96, "leave-out residual covariance offset");
_Static_assert(offsetof(VckssLeaveoutResidualDiagnosticV1, residual_noise) == 224, "leave-out residual calibration offset");
_Static_assert(VCKSS_CORE_REPEAT_SE_V1_READY == UINT64_C(524288), "repeat-measurement standard-error capability bit");
_Static_assert(VCKSS_COMPONENT_VARIANCE_REPEAT_MEASUREMENT == 4u, "repeat-measurement variance source");
_Static_assert(sizeof(VckssRepeatMeasurementDiagnosticV1) == 120, "repeat-measurement diagnostic size");
_Static_assert(sizeof(VckssRepeatMeasurementLeadingTargetV1) == 208, "repeat-measurement leading target size");
_Static_assert(sizeof(VckssRepeatMeasurementLeadingV1) == 872, "repeat-measurement leading size");
_Static_assert(offsetof(VckssRepeatMeasurementLeadingV1, target) == 40, "repeat-measurement leading target offset");
_Static_assert(VCKSS_CORE_SPLIT_SE_V1_READY == UINT64_C(1048576), "split-sample standard-error capability bit");
_Static_assert(VCKSS_COMPONENT_VARIANCE_SPLIT_SAMPLE == 5u, "split-sample variance source");
_Static_assert(VCKSS_COMPONENT_VARIANCE_SPLIT_SAMPLE_BLOCKS == 6u, "split-sample request with stayers as blocks");
_Static_assert(sizeof(VckssSplitPanelTargetV1) == 104, "split-sample target size");
_Static_assert(offsetof(VckssSplitPanelTargetV1, choice_spread) == 96, "split-sample choice spread offset");
_Static_assert(offsetof(VckssSplitPanelTargetV1, pair_error) == 88, "split-sample pair error offset");
_Static_assert(offsetof(VckssSplitPanelTargetV1, stayers) == 64, "split-sample stayers offset");
_Static_assert(VCKSS_COMPONENT_VARIANCE_SPLIT_SAMPLE_SQUARES == 7u, "split-sample request with single matches");
_Static_assert(VCKSS_COMPONENT_VARIANCE_SPLIT_SAMPLE_BLOCKS_SQUARES == 8u, "split-sample request with stayers as blocks and single matches");
_Static_assert(sizeof(VckssSplitPanelReportV1) == 728, "split-sample report size");
_Static_assert(offsetof(VckssSplitPanelReportV1, prediction_seed) == 720, "split-sample prediction seed offset");
_Static_assert(offsetof(VckssSplitPanelReportV1, prediction_sets) == 716, "split-sample prediction sets offset");
_Static_assert(offsetof(VckssSplitPanelReportV1, score_solves) == 712, "split-sample score solves offset");
_Static_assert(offsetof(VckssSplitPanelReportV1, replicate_solves) == 704, "split-sample replicate solves offset");
_Static_assert(offsetof(VckssSplitPanelReportV1, exact_geometry) == 708, "split-sample exact geometry offset");
_Static_assert(offsetof(VckssSplitPanelReportV1, control_share) == 696, "split-sample control share offset");
_Static_assert(offsetof(VckssSplitPanelReportV1, two_match_squares) == 688, "split-sample two-match rule offset");
_Static_assert(offsetof(VckssSplitPanelReportV1, stayer_blocks) == 680, "split-sample stayer treatment offset");
_Static_assert(offsetof(VckssSplitPanelReportV1, covariance) == 96, "split-sample covariance offset");
_Static_assert(offsetof(VckssSplitPanelReportV1, target) == 264, "split-sample target offset");
_Static_assert(sizeof(VckssSplitPanelSolvesV1) == 48, "split-sample solves size");
_Static_assert(offsetof(VckssSplitPanelSolvesV1, exact_units) == 16, "split-sample exact units offset");
_Static_assert(offsetof(VckssSplitPanelSolvesV1, deferred_residual) == 32, "split-sample deferred residual offset");
_Static_assert(sizeof(VckssSplitCombinationsRequestV1) == 128, "split-sample combinations request size");
_Static_assert(offsetof(VckssSplitCombinationsRequestV1, prediction_sets) == 112, "split-sample requested sets offset");
_Static_assert(offsetof(VckssSplitCombinationsRequestV1, prediction_seed) == 120, "split-sample requested seed offset");
_Static_assert(offsetof(VckssSplitCombinationsRequestV1, weights) == 16, "split-sample combination weights offset");
_Static_assert(sizeof(VckssSplitCombinationV1) == 56, "split-sample combination size");
_Static_assert(offsetof(VckssSplitCombinationV1, replaced) == 48, "split-sample combination replacement offset");
_Static_assert(offsetof(VckssSplitCombinationV1, kind) == 52, "split-sample combination kind offset");
_Static_assert(offsetof(VckssSplitCombinationsRequestV1, quantities) == 12, "split-sample quantities offset");
_Static_assert(sizeof(VckssSplitCombinationsV1) == 2424, "split-sample combinations size");
_Static_assert(offsetof(VckssSplitCombinationsV1, combination) == 24, "split-sample combinations offset");
_Static_assert(offsetof(VckssSplitCombinationsV1, sensitivity) == 472, "split-sample sensitivity offset");
_Static_assert(sizeof(VckssSplitSensitivityV1) == 1952, "split-sample sensitivity size");
_Static_assert(offsetof(VckssSplitSensitivityV1, row) == 56, "split-sample sensitivity rows offset");
_Static_assert(offsetof(VckssSplitSensitivityV1, length) == 312, "split-sample sensitivity lengths offset");
_Static_assert(sizeof(VckssSplitSensitivityRowV1) == 32, "split-sample sensitivity row size");
_Static_assert(sizeof(VckssSplitLengthV1) == 40, "split-sample length size");
_Static_assert(offsetof(VckssRepeatMeasurementLeadingTargetV1, eigenvalue) == 16, "repeat-measurement leading eigenvalue offset");
_Static_assert(offsetof(VckssRepeatMeasurementDiagnosticV1, scale_floored) == 24, "repeat-measurement floor count offset");
_Static_assert(offsetof(VckssRepeatMeasurementDiagnosticV1, scale_floor) == 56, "repeat-measurement scale floor offset");
_Static_assert(offsetof(VckssRepeatMeasurementDiagnosticV1, profile) == 72, "repeat-measurement profile offset");
_Static_assert(offsetof(VckssComponentInferenceUnitReceiptV1, independent_units) == 24, "component independent unit offset changed");
_Static_assert(offsetof(VckssComponentInferenceUnitReceiptV1, effective_match_count) == 32, "component match mass offset changed");

void vckss_legacy_header_signatures_compile(void)
{
    int32_t (*prepare)(
        const VckssPrepareRequestV1 *,
        const VckssColumnsV1 *,
        uint64_t *
    ) = vckss_rust_session_prepare_v1;
    int32_t (*receipt)(uint64_t, VckssPreparationReceiptV1 *) =
        vckss_rust_session_preparation_receipt_v1;
    int32_t (*release)(uint64_t) = vckss_rust_session_release_v1;
    int32_t (*clear)(void) = vckss_rust_session_clear_abandoned_v1;
    int32_t (*snapshot)(VckssSessionSnapshotV1 *) = vckss_rust_session_snapshot_v1;
    const char *(*last_error)(void) = vckss_rust_session_last_error;
    int32_t (*request_capability)(
        const VckssBackendRequestCapabilityRequestV1 *,
        VckssBackendRequestCapabilityReceiptV1 *,
        uint32_t
    ) = vckss_rust_backend_request_capability_v1;
    int32_t (*request_capability_v2)(
        const VckssBackendRequestCapabilityRequestV2 *,
        VckssBackendRequestCapabilityReceiptV2 *,
        uint32_t
    ) = vckss_rust_backend_request_capability_v2;
    int32_t (*preparation_v4)(
        uint64_t,
        VckssEnginePreparationReceiptV4 *,
        uint32_t
    ) = vckss_rust_engine_preparation_receipt_v4;
    int32_t (*detailed_v5)(
        uint64_t,
        VckssEngineDetailedReceiptV5 *,
        uint32_t
    ) = vckss_rust_engine_detailed_receipt_v5;
    int32_t (*solve_v3)(uint64_t, const VckssEngineSolveRequestV3 *) =
        vckss_rust_engine_solve_v3;
    int32_t (*solve_interrupt_v3)(
        uint64_t,
        const VckssEngineSolveRequestInterruptV3 *
    ) = vckss_rust_engine_solve_interrupt_v3;
    int32_t (*detailed_v6)(
        uint64_t,
        VckssEngineDetailedReceiptV6 *,
        uint32_t
    ) = vckss_rust_engine_detailed_receipt_v6;
    int32_t (*rhs_v2)(uint64_t, VckssEngineRhsReceiptV2 *, uint64_t) =
        vckss_rust_engine_rhs_receipts_v2;
    int32_t (*augment_stayers)(
        uint64_t,
        const VckssStayerAugmentationRequestV1 *,
        const VckssStayerAugmentationColumnsV1 *
    ) = vckss_rust_engine_augment_stayers_v1;
    int32_t (*stayer_augmentation_receipt)(
        uint64_t,
        VckssStayerAugmentationReceiptV1 *,
        uint32_t
    ) = vckss_rust_engine_stayer_augmentation_receipt_v1;
    int32_t (*stayer_hybrid_result)(
        uint64_t,
        VckssStayerHybridResultV1 *,
        uint32_t
    ) = vckss_rust_engine_stayer_hybrid_result_v1;
    int32_t (*performance_receipt)(
        uint64_t,
        VckssEnginePerformanceReceiptV1 *,
        uint32_t
    ) = vckss_rust_engine_performance_receipt_v1;

    (void)prepare;
    (void)receipt;
    (void)release;
    (void)clear;
    (void)snapshot;
    (void)last_error;
    (void)request_capability;
    (void)request_capability_v2;
    (void)preparation_v4;
    (void)detailed_v5;
    (void)solve_v3;
    (void)solve_interrupt_v3;
    (void)detailed_v6;
    (void)rhs_v2;
    (void)augment_stayers;
    (void)stayer_augmentation_receipt;
    (void)stayer_hybrid_result;
    (void)performance_receipt;
    int32_t (*augment_match_component)(uint64_t,
        const VckssComponentInferenceAugmentationRequestInterruptV1 *) =
        vckss_rust_engine_augment_match_component_inference_interrupt_v1;
    int32_t (*component_units)(uint64_t, VckssComponentInferenceUnitReceiptV1 *, uint32_t) =
        vckss_rust_engine_component_inference_unit_receipt_v1;
    int32_t (*augment_component_v3)(uint64_t,
        const VckssComponentInferenceAugmentationRequestInterruptV1 *) =
        vckss_rust_engine_augment_component_inference_interrupt_v3;
    int32_t (*augment_match_component_v3)(uint64_t,
        const VckssComponentInferenceAugmentationRequestInterruptV1 *) =
        vckss_rust_engine_augment_match_component_inference_interrupt_v3;
    (void)augment_match_component;
    (void)component_units;
    (void)augment_component_v3;
    (void)augment_match_component_v3;
    int32_t (*augment_component_v4)(uint64_t,
        const VckssComponentInferenceAugmentationRequestInterruptV1 *, uint32_t) =
        vckss_rust_engine_augment_component_inference_interrupt_v4;
    int32_t (*augment_match_component_v4)(uint64_t,
        const VckssComponentInferenceAugmentationRequestInterruptV1 *, uint32_t) =
        vckss_rust_engine_augment_match_component_inference_interrupt_v4;
    (void)augment_component_v4;
    (void)augment_match_component_v4;
}

void vckss_numerical_header_signatures_compile(void)
{
    uint32_t (*schema)(void) = vckss_rust_numerical_schema_v1;
    int32_t (*preflight)(const VckssNumericalRequestV1 *) = vckss_rust_engine_numerical_preflight_v1;
    int32_t (*solve)(uint64_t, const VckssNumericalRequestV1 *) = vckss_rust_engine_solve_numerical_v1;
    int32_t (*interrupt)(uint64_t, const VckssNumericalRequestV1 *, VckssInterruptPollV1, void *, uint32_t) = vckss_rust_engine_solve_numerical_interrupt_v1;
    int32_t (*result)(uint64_t, VckssNumericalResultV1 *, uint32_t) = vckss_rust_engine_numerical_result_v1;
    int32_t (*rhs)(uint64_t, VckssNumericalRhsV1 *, uint64_t, uint64_t *) = vckss_rust_engine_numerical_rhs_v1;
    (void)schema; (void)preflight; (void)solve; (void)interrupt; (void)result; (void)rhs;
}

_Static_assert(sizeof(VckssNumericalRequestV2) == 344, "numerical V2 size");
_Static_assert(offsetof(VckssNumericalRequestV2, v1) == 0, "numerical V2 frozen prefix");
_Static_assert(offsetof(VckssNumericalRequestV2, execution_mode) == 328, "numerical V2 executor offset");
_Static_assert(sizeof(VckssGenericExecutionReceiptV2) == 176, "numerical combined work size");
_Static_assert(offsetof(VckssGenericExecutionReceiptV2, point_work) == 8, "numerical point work offset");
_Static_assert(offsetof(VckssGenericExecutionReceiptV2, replay_rhs_count) == 168, "numerical replay work offset");
