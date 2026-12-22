version 15.0
clear all
set more off
set varabbrev off

args suite inference_default
if "`suite'" == "" local suite quick
if !inlist("`suite'", "quick", "full") {
    di as error "unknown fevc test suite: `suite'"
    exit 198
}
if !inlist("`inference_default'", "", "default") {
    di as error "unknown second argument: `inference_default' (only default)"
    exit 198
}
* The suite was written for the point-only default and keeps it. The files
* on standard errors name their requests; test_default_inference.do checks
* the command's own default and restores this setting. The second argument
* default leaves the switch alone, so that the suite runs under the
* command's own default, inference(auto).
if "`inference_default'" == "" global FEVC_DEFAULT_INFERENCE "none"

local oldpwd `"`c(pwd)'"'
capture confirm file "fevc/fevc.ado"
if _rc {
    capture confirm file "../../fevc.ado"
    if _rc {
        di as error "run from the repository root or fevc/tests/stata"
        exit 601
    }
    quietly cd "../.."
    local pkgroot `"`c(pwd)'"'
}
else local pkgroot `"`c(pwd)'/fevc"'

adopath ++ `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_all_probe_preflight.do"'
do `"`pkgroot'/tests/stata/test_simulate_data.do"'
do `"`pkgroot'/tests/stata/test_stata_compatibility.do"' `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_load.do"'
do `"`pkgroot'/tests/stata/test_all_probe_reductions.do"'
do `"`pkgroot'/tests/stata/test_all_probe_math.do"'
do `"`pkgroot'/tests/stata/test_all_probe_replay.do"'
do `"`pkgroot'/tests/stata/test_all_probe_frontend.do"'
do `"`pkgroot'/tests/stata/test_all_probe_transport.do"'
do `"`pkgroot'/tests/stata/test_mcse_modes.do"' `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_centering_mean.do"' `"`pkgroot'"' mata
do `"`pkgroot'/tests/stata/test_centering_options.do"' `"`pkgroot'"' mata
do `"`pkgroot'/tests/stata/test_component_centering_exact.do"' `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_pooled_component_inference.do"' `"`pkgroot'"' mata structured_leverage
do `"`pkgroot'/tests/stata/test_pooled_component_inference.do"' `"`pkgroot'"' mata structured_common
do `"`pkgroot'/tests/stata/test_repeat_measurement_se.do"' `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_default_inference.do"' `"`pkgroot'"'
* Outside the native block below: without a plugin that carries
* inference(split) the file still checks every fallback and its reason.
do `"`pkgroot'/tests/stata/test_split_inference.do"' `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_restriction_test.do"' `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_projection_mean.do"' `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_centering_exact.do"' `"`pkgroot'"' mata
do `"`pkgroot'/tests/stata/test_centering_jla.do"' `"`pkgroot'"' mata
do `"`pkgroot'/tests/stata/test_centering_jla_map.do"' `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_timer_ownership.do"' `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_exact_fixture.do"'
do `"`pkgroot'/tests/stata/test_stayers_hybrid.do"'
do `"`pkgroot'/tests/stata/test_estat_sample_stayers.do"' `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_subsample_equivalence.do"' `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_backend_routing.do"' `"`pkgroot'"'
capture quietly fevc_rust probe
if !_rc {
    if r(numerical_api)==2 {
        do `"`pkgroot'/tests/stata/test_all_probe_native_frontend.do"' `"`pkgroot'"'
        do `"`pkgroot'/tests/stata/test_mcse_attachments.do"' `"`pkgroot'"'
        do `"`pkgroot'/tests/stata/test_full_cmg_default_mcse.do"' `"`pkgroot'"'
        do `"`pkgroot'/tests/stata/test_all_probe_shared_atoms.do"' `"`pkgroot'"'
    }
    quietly fevc_rust probe
    if r(progress_api)==2 do `"`pkgroot'/tests/stata/test_rust_progress.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_memory_policy.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_rust_exact_controls.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_rust_generic_jla.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_rust_planned_v4.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_rust_planned_compressed.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_rust_planned_compressed_post.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_rust_full_cmg_v2.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_explicit_cmg_inference.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_split_memory.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_rust_observation_full_cmg.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_rust_pooled_full_cmg.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_rust_point_routes_full_cmg.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_rust_controlled_full_cmg.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_rust_execution_paths.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_stayer_option_symmetry.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_rust_public_exact.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_rust_public_generic.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_rust_projection.do"' `"`pkgroot'"'
    quietly fevc_rust probe
    if r(projection_centering_api)==1 {
        do `"`pkgroot'/tests/stata/test_projection_mean_native.do"' `"`pkgroot'"'
    }
    quietly fevc_rust probe
    if r(component_centering_api)==1 {
        do `"`pkgroot'/tests/stata/test_component_centering_native.do"' `"`pkgroot'"'
    }
    do `"`pkgroot'/tests/stata/test_rust_component_inference.do"' `"`pkgroot'"'
    do `"`pkgroot'/tests/stata/test_rust_match_component_inference.do"' `"`pkgroot'"'
    quietly fevc_rust probe
    if r(component_mixed_api)==1 {
        do `"`pkgroot'/tests/stata/test_pooled_component_inference.do"' `"`pkgroot'"' rust structured_leverage
        do `"`pkgroot'/tests/stata/test_pooled_component_inference.do"' `"`pkgroot'"' rust structured_common
    }
    do `"`pkgroot'/tests/stata/test_rust_individual_inference.do"' `"`pkgroot'"'
}
else {
    di as txt "FEVC RUST ROUTE TESTS SKIPPED: no loadable developer artifact"
}
do `"`pkgroot'/tests/stata/test_output.do"'
do `"`pkgroot'/tests/stata/test_postestimation.do"'
do `"`pkgroot'/tests/stata/test_inference_display.do"' `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_replay.do"' `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_help_examples.do"'
do `"`pkgroot'/tests/stata/test_failures.do"'
do `"`pkgroot'/tests/stata/test_graph_pruning.do"'
do `"`pkgroot'/tests/stata/test_graph_multigraph.do"'
do `"`pkgroot'/tests/stata/test_pooled_deletion.do"' `"`pkgroot'"' `suite'
do `"`pkgroot'/tests/stata/test_probe_order.do"'
do `"`pkgroot'/tests/stata/test_control_anchor.do"'
do `"`pkgroot'/tests/stata/test_control_arithmetic.do"' `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_control_lanes.do"' `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_control_posterior.do"' `"`pkgroot'"'
do `"`pkgroot'/tests/stata/test_routing_api.do"'
do `"`pkgroot'/tests/stata/test_batch_invariance.do"'
do `"`pkgroot'/tests/stata/test_batch_memory_limit.do"'
do `"`pkgroot'/tests/stata/test_perf_exact_terminal.do"'
do `"`pkgroot'/tests/stata/test_solver_prod_fixes.do"'
do `"`pkgroot'/tests/stata/test_full_rhs_certificate.do"'
do `"`pkgroot'/tests/stata/test_scale_match_formula.do"'
do `"`pkgroot'/tests/stata/test_scale_compression.do"'
do `"`pkgroot'/tests/stata/test_scale_semantic_atoms.do"'
do `"`pkgroot'/tests/stata/test_scale_resource.do"'
do `"`pkgroot'/tests/stata/test_scale_lifecycle.do"'
do `"`pkgroot'/tests/stata/test_scale_fixtures.do"'
do `"`pkgroot'/tests/stata/test_scale_scc_driver.do"'
do `"`pkgroot'/tests/stata/test_scale_route_diagnostics.do"'
do `"`pkgroot'/tests/stata/test_scale_engine.do"'
do `"`pkgroot'/tests/stata/test_all_probe_scale.do"'
do `"`pkgroot'/tests/stata/test_scale_engine_reductions.do"'
do `"`pkgroot'/tests/stata/test_scale_command.do"'

if "`suite'" == "full" {
    do `"`pkgroot'/tests/stata/test_control_panel.do"' `"`pkgroot'"' mata
    do `"`pkgroot'/tests/stata/test_control_akm.do"'
    do `"`pkgroot'/tests/stata/test_lockstep_pcg.do"'
    do `"`pkgroot'/tests/stata/test_forced_cmg.do"'
    do `"`pkgroot'/tests/stata/test_frequency.do"'
    do `"`pkgroot'/tests/stata/test_semantics.do"'
    do `"`pkgroot'/tests/stata/test_jla_fixture.do"'
    do `"`pkgroot'/tests/stata/test_jla_convergence.do"'
    do `"`pkgroot'/tests/stata/test_perf_batch_runtime.do"'
    do `"`pkgroot'/tests/stata/test_scale_rng.do"'
    // This intentionally replaces only the JLA Mata bridge and must run
    // after every ordinary-estimator test.
    do `"`pkgroot'/tests/stata/test_forced_cmg_e2e.do"'
}

// This intentionally replaces the semantic build token and must run last.
do `"`pkgroot'/tests/stata/test_stale_runtime.do"'

quietly cd `"`oldpwd'"'
di as result "FEVC TEST SUITE PASS: `suite'"
exit 0
