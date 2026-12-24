# SPDX-License-Identifier: MIT
"""Static interface checks for the split-sample standard errors of KSS (2020)
without a variance model: inference(split), and inference(auto) where the
request carries them.

The method has its own variance-source code (5) and fit code (5) at every
layer: the plugin, the C header and shim, and the Stata front end. It shares
the native pass of repeat-measurement standard errors but is never reported
as code 4. These checks pin the identifiers that the layers must agree on.
They do not run Stata.
"""
from __future__ import annotations

import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]


def read(path: str) -> str:
    return (ROOT / path).read_text(encoding="utf-8")


def test_capability_bit_and_source_code_agree_across_layers():
    plugin = read("rust/crates/vckss-plugin/src/ffi_engine.rs")
    header = read("rust/stata_backend/include/vckss_rust.h")
    shim = read("rust/stata_backend/cshim/stata_entry.c")
    abi = read("rust/stata_backend/tests/abi_header_compat_test.c")
    assert "pub const VCKSS_CORE_SPLIT_SE_V1_READY: u64 = 1 << 20;" in plugin
    assert "| VCKSS_CORE_SPLIT_SE_V1_READY;" in plugin
    assert "pub const VCKSS_COMPONENT_VARIANCE_SPLIT_SAMPLE: u32 = 5;" in plugin
    assert "#define VCKSS_CORE_SPLIT_SE_V1_READY (UINT64_C(1) << 20)" in header
    assert "#define VCKSS_COMPONENT_VARIANCE_SPLIT_SAMPLE 5u" in header
    assert 'strcmp(text, "split_sample") == 0' in shim
    assert "__vckss_rust_comp_split_api" in shim
    assert "VCKSS_CORE_SPLIT_SE_V1_READY == UINT64_C(1048576)" in abi
    assert "VCKSS_COMPONENT_VARIANCE_SPLIT_SAMPLE == 5u" in abi
    assert "sizeof(VckssSplitPanelReportV1) == 728" in abi
    assert "sizeof(VckssSplitPanelTargetV1) == 104" in abi
    rust_api = read("fevc/fevc_rust.ado")
    assert "comp_split_api" in rust_api
    assert "return scalar component_split_api" in rust_api


def test_the_treatment_of_stayers_travels_in_the_request_and_the_report():
    # Request code 6 (every stayer one block) at every layer; no export of its own.
    plugin = read("rust/crates/vckss-plugin/src/ffi_engine.rs")
    assert "pub const VCKSS_COMPONENT_VARIANCE_SPLIT_SAMPLE_BLOCKS: u32 = 6;" in plugin
    assert "VCKSS_COMPONENT_VARIANCE_SPLIT_SAMPLE_BLOCKS => Some((true, false))," in plugin
    assert "#define VCKSS_COMPONENT_VARIANCE_SPLIT_SAMPLE_BLOCKS 6u" in read(
        "rust/stata_backend/include/vckss_rust.h"
    )
    shim = read("rust/stata_backend/cshim/stata_entry.c")
    assert 'strcmp(text, "split_sample_blocks") == 0' in shim
    assert '"__vckss_sp_blocks", split.stayer_blocks' in shim
    assert "(split && !controls && !blocks &&" in shim
    attach = read("fevc/fevc__rust_component_attach.ado")
    assert (
        'if "$VCKSS_SE_STAYERNOISE"=="bound" local request_model `request_model\'_blocks'
    ) in attach
    assert '("$VCKSS_SE_STAYERNOISE"=="bound")+2*("$VCKSS_SE_TWOMATCH"=="bound")' in attach
    # The report must name the treatment that was asked for.
    fetch = read("fevc/fevc__rust_component_fetch.ado")
    assert 'r(split_blocks)==("$VCKSS_SE_STAYERNOISE"=="bound")' in fetch
    route = read("fevc/fevc__component_model_route.ado")
    assert 'cond(`stayernoise_supplied\',lower(strtrim(`"`stayernoise\'"\')),"bound")' in route
    assert "if `stayernoise_supplied' & !`se_split' & !`split_auto' {" in route
    assert route.count("stayernoise() requires inference(split)") == 2
    assert route.count("stayernoise() must be bound or independent") == 2
    post = read("fevc/fevc__residual_se_post.ado")
    assert 'ereturn local stayernoise "$VCKSS_SE_STAYERNOISE"' in post
    display = read("fevc/fevc__display.ado")
    for treatment in ("bound", "independent"):
        assert f"(stayernoise({treatment}))." in display


def test_the_rule_for_two_matches_travels_in_the_request_and_the_report():
    # Request codes 7 and 8: 5 and 6 with every match of a two-match worker by itself.
    plugin = read("rust/crates/vckss-plugin/src/ffi_engine.rs")
    header = read("rust/stata_backend/include/vckss_rust.h")
    shim = read("rust/stata_backend/cshim/stata_entry.c")
    rust_api = read("fevc/fevc_rust.ado")
    for suffix, code, flags in (("SQUARES", 7, "(false, true)"), ("BLOCKS_SQUARES", 8, "(true, true)")):
        name = f"VCKSS_COMPONENT_VARIANCE_SPLIT_SAMPLE_{suffix}"
        assert f"pub const {name}: u32 = {code};" in plugin
        assert f"{name} => Some({flags})," in plugin
        assert f"#define {name} {code}u" in header
        assert f'strcmp(text, "split_sample_{suffix.lower()}") == 0' in shim
        assert f'"split_sample_{suffix.lower()}"' in rust_api
    attach = read("fevc/fevc__rust_component_attach.ado")
    assert 'if "$VCKSS_SE_TWOMATCH"=="bound" local request_model `request_model\'_squares' in attach
    # The report must name the rule that was asked for.
    assert '"__vckss_sp_squares", split.two_match_squares' in shim
    assert 'r(split_squares)==("$VCKSS_SE_TWOMATCH"=="bound")' in read("fevc/fevc__rust_component_fetch.ado")
    route = read("fevc/fevc__component_model_route.ado")
    assert 'cond(`twomatch_supplied\',lower(strtrim(`"`twomatch\'"\')),"bound")' in route
    assert "if `twomatch_supplied' & !`se_split' & !`split_auto' {" in route
    assert route.count("twomatch() requires inference(split)") == 2
    assert route.count("twomatch() must be bound or symmetric") == 2
    assert 'ereturn local twomatch "$VCKSS_SE_TWOMATCH"' in read("fevc/fevc__residual_se_post.ado")
    display = read("fevc/fevc__display.ado")
    for rule in ("bound", "symmetric"):
        assert f"(twomatch({rule}))." in display


def test_combinations_travel_as_weights_and_come_back_with_variances():
    """combinations(): the weights of the option reach the plugin in a matrix, and the results are
    checked against the weights and the point estimates before they are posted."""
    v5 = read("rust/crates/vckss-plugin/src/ffi_component_v5.rs")
    header = read("rust/stata_backend/include/vckss_rust.h")
    abi = read("rust/stata_backend/tests/abi_header_compat_test.c")
    for name, size in (("RequestV1", 128), ("V1", 2424)):
        assert f"const _: [(); {size}] = [(); size_of::<VckssSplitCombinations{name}>()];" in v5
        assert f"}} VckssSplitCombinations{name};" in header
        assert f"sizeof(VckssSplitCombinations{name}) == {size}" in abi
    for name in ("vckss_rust_engine_split_combinations_request_v1", "vckss_rust_engine_split_combinations_v1"):
        assert f'pub extern "C" fn {name}(' in v5 and f"int32_t {name}(" in header
        assert name in read("rust/stata_backend/cshim/stata_entry.c")
        assert name in read("rust/crates/vckss-plugin/tests/engine_ffi.rs")
    command = read("fevc/fevc.ado")
    assert "COMBinations(string)" in command and '`"`combinations\'"\'' in command
    assert command.count("VCKSS_SE_TWOMATCH VCKSS_SE_COMBINATIONS VCKSS_SE_QUANTITIES") == 2
    route = read("fevc/fevc__component_model_route.ado")
    assert route.count("combinations() requires inference(split)") == 2
    assert "INVALID_COMBINATIONS" in route and "COMBINATIONS_WITHOUT_SPLIT" in route
    attach = read("fevc/fevc__rust_component_attach.ado")
    assert 'cond(`rows\'>0,"weights(`weights\')","")' in attach and "quantities($VCKSS_SE_QUANTITIES)" in attach
    fetch = read("fevc/fevc__rust_component_fetch.ado")
    assert "if `named'!=`combined_rows' local ok = 0" in fetch
    names = "w_worker w_firm        ///\n            w_covariance estimate se lb ub replaced numerical_error"
    assert f"matrix colnames __fevc_split_combinations = {names}" in fetch
    post = read("fevc/fevc__residual_se_post.ado")
    assert "ereturn matrix combinations = __fevc_split_combinations" in post
    display = read("fevc/fevc__display.ado")
    assert display.count("_fevc_display_combinations") == 2
    assert display.count("_fevc_display_combination_notes") == 3


def test_sensitivity_diagnostics_stay_apart_from_the_results():
    """sensitivity: the request is a bit beside combinations(), the results have matrices of their own, and
    neither the table nor the intervals read them. Every text says what they are not."""
    v5 = read("rust/crates/vckss-plugin/src/ffi_component_v5.rs")
    abi = read("rust/stata_backend/tests/abi_header_compat_test.c")
    for name, size in (("SensitivityRowV1", 32), ("LengthV1", 40), ("SensitivityV1", 1952)):
        assert f"const _: [(); {size}] = [(); size_of::<VckssSplit{name}>()];" in v5
        assert f"sizeof(VckssSplit{name}) == {size}" in abi
    assert "sensitivity: if request.quantities & 4 != 0 {\n                LEAST_DONORS" in v5
    assert "pub const LEAST_DONORS: usize = 30;" in read(
        "rust/crates/vckss-core/src/split_panel/estimator/sensitivity.rs"
    )
    assert "LEAST = 30" in read("fevc/tools/split_inference/stayer_sensitivity.py")
    command = read("fevc/fevc.ado")
    assert "COMBinations(string) SENSitivity " in command and '`"`combinations\'"\' "`sensitivity\'"' in command
    route = read("fevc/fevc__component_model_route.ado")
    assert route.count("sensitivity requires inference(split)") == 2
    assert "local combination_quantities = `combination_quantities'+4" in route
    fetch = read("fevc/fevc__rust_component_fetch.ado")
    assert 'if `diagnostic_present\'!=(mod(real("0$VCKSS_SE_QUANTITIES"),8)>=4) local ok = 0' in fetch
    names = "reported diagnostic        ///\n            difference range_low range_high status replaced"
    assert f"matrix colnames __fevc_sensitivity_rows = {names}" in fetch
    post = read("fevc/fevc__residual_se_post.ado")
    for name, source in (("", "rows"), ("_totals", "totals"), ("_donors", "lengths")):
        assert f"ereturn matrix sensitivity{name} = __fevc_sensitivity_{source}" in post
    # They are read by one display program, which the table of the components does not call.
    display = read("fevc/fevc__display.ado")
    table = display[display.index("program define _fevc_display_intervals") :]
    assert "sensitivity" not in table[: table.index("\nend\n")]
    assert display.count("_fevc_display_sensitivity") == 3 and display.count("e(sensitivity)") == 2
    heading = "Sensitivity diagnostics (not bounds, and not used for any interval)"
    assert heading in display and "off in either direction" in display
    for path in ("fevc/fevc.sthlp", "fevc/docs/SPLIT_INFERENCE.md", "fevc/docs/INFERENCE.md"):
        assert "not bounds" in _words(path)


def test_receipts_report_the_split_source_before_the_repeat_flag():
    plugin = read("rust/crates/vckss-plugin/src/ffi_engine.rs")
    # The augmentation receipt reads the split flag first: it sits on top of
    # the repeat-measurement flag.
    receipt = plugin[plugin.index("fn vckss_rust_engine_component_inference_augmentation_receipt_v1(") :]
    receipt = receipt[: receipt.index("\n}\n")]
    assert receipt.index("component.core.split_sample") < receipt.index(
        "component.core.repeat_measurement"
    )
    result = plugin[plugin.index("fn component_inference_result_receipt(") :]
    result = result[: result.index("\n}\n")]
    assert result.index("result.split_panel.is_some()") < result.index("diagnostic.repeat.is_some()")
    v5 = read("rust/crates/vckss-plugin/src/ffi_component_v5.rs")
    assert "receipt.variance_fit = 5;" in v5
    assert v5.index("} else if result.split_panel.is_some() {") < v5.index(
        "} else if let Some(noise) = &result.residual_noise {"
    )
    # The attachment is prepared for either deletion unit. Observation units
    # are refused, with a reason the command reports, unless every mover
    # match of the retained sample is one observation.
    session = read("rust/crates/vckss-plugin/src/session_retained.rs")
    assert "prepare_split_sample_for_unit_with_interrupt(" in session
    assert "split-sample standard errors require match deletion" not in session
    core = read("rust/crates/vckss-core/src/component_inference.rs")
    reason = (
        "split-sample standard errors under deletion(observation) need every mover match"
        " to have one observation"
    )
    assert f'"{reason}"' in core
    assert "pub fn single_record_mover_matches(" in core
    # The shim's check of fit 5 holds for either deletion mode.
    shim = read("rust/stata_backend/cshim/stata_entry.c")
    fit5 = shim[shim.index("if (receipt5.variance_fit == 5u) {") :]
    fit5 = fit5[: fit5.index('"invalid split-sample diagnostics"')]
    assert "deletion_mode" not in fit5


def test_report_export_layout():
    v5 = read("rust/crates/vckss-plugin/src/ffi_component_v5.rs")
    assert 'pub extern "C" fn vckss_rust_engine_split_panel_report_v1(' in v5
    assert "const _: [(); 104] = [(); size_of::<VckssSplitPanelTargetV1>()];" in v5
    assert "const _: [(); 728] = [(); size_of::<VckssSplitPanelReportV1>()];" in v5
    header = read("rust/stata_backend/include/vckss_rust.h")
    assert "} VckssSplitPanelReportV1;" in header
    assert "int32_t vckss_rust_engine_split_panel_report_v1(" in header
    tests = read("rust/crates/vckss-plugin/tests/engine_ffi.rs")
    assert "fn split_sample_standard_errors_cross_the_plugin_boundary()" in tests
    # The solves of the pass travel in a struct of their own.
    assert 'pub extern "C" fn vckss_rust_engine_split_panel_solves_v1(' in v5
    assert "const _: [(); 48] = [(); size_of::<VckssSplitPanelSolvesV1>()];" in v5
    assert "} VckssSplitPanelSolvesV1;" in header
    assert "int32_t vckss_rust_engine_split_panel_solves_v1(" in header
    assert "vckss_rust_engine_split_panel_solves_v1(generation, &mut solves, 48)" in tests
    abi = read("rust/stata_backend/tests/abi_header_compat_test.c")
    assert "sizeof(VckssSplitPanelSolvesV1) == 48" in abi
    shim = read("rust/stata_backend/cshim/stata_entry.c")
    assert "vckss_rust_engine_split_panel_solves_v1(" in shim
    assert "split-sample solves did not reconcile" in shim
    assert "const double design[26] = {" in shim and "index < 26u" in shim
    assert "const double values[14] = {" in shim and "index < 14u" in shim
    # 4: stayers as blocks, their part of the variance and the inputs of the shares.
    # 5: the rule for two-match workers. 6: the solves for the bounds of flagged units and the
    # largest share of a control direction in one block. 7: the numerical error of the whole
    # estimate, that of the pair sum beside it, and the solves for the rest. 8: exact geometry on a
    # small panel. 9: the solves for the remainders of the leading directions beside controls.
    # 10: the directions of the matrix with the controls' fit and their confirmation.
    # 11: standard errors of linear combinations of the components. 12: of the correlation and the shares.
    # 13: the sensitivity diagnostics. 14: beside an exact point estimate, and a named exact_limit().
    # 15: the choices of the prediction sets.
    assert "VCKSS_CORE_SPLIT_SE_V1_READY) != 0 ? 15u : 0u" in shim
    transport = read("rust/stata_backend/tests/cshim_error_transport_test.c")
    assert "saved_component_split_api == 15" in transport
    fetch = read("fevc/fevc__rust_component_fetch.ado")
    assert "colsof(__fevc_split_design)==26" in fetch
    assert "forvalues column = 1/26 {" in fetch
    assert "matrix `split_panel' = J(4,14,.)" in read("fevc/fevc_rust.ado")
    assert "matrix `split_design' = J(1,26,.)" in read("fevc/fevc_rust.ado")
    # The rule of the exact point estimate, with a default of its own.
    engine = read("rust/crates/vckss-plugin/src/ffi_engine.rs")
    assert "const SPLIT_EXACT_LIMIT: usize = 2_000;" in engine
    assert "2,000 coefficients" in _words("fevc/fevc.sthlp")
    solves = re.compile(
        r"__fevc_split_design\[1,15\]\+__fevc_split_design\[1,20\]\+ ///\s*"
        r"__fevc_split_design\[1,22\]\+__fevc_split_design\[1,24\]"
    )
    for file in ("fevc/fevc__rust_component_fetch.ado", "fevc/fevc__residual_se_post.ado"):
        assert solves.search(read(file))
    display = read("fevc/fevc__display.ado")
    assert "if `design'[1,21]>0.10 & !missing(`design'[1,21]) {" in display
    assert "if `panel'[`row',8]>0.10*`shown' {" in display
    assert _column_names("split_panel")[7:] == [
        "numerical_error",
        "stayers",
        "share_variance",
        "share_replaced",
        "share_score",
        "pair_error",
        "choice_spread",
    ]
    assert _column_names("split_design")[15:] == [
        "exact_units",
        "deferred_solves",
        "deferred_residual",
        "accurate_residual",
        "flagged_solves",
        "control_share",
        "replicate_solves",
        "exact_geometry",
        "score_solves",
        "prediction_sets",
        "prediction_seed",
    ]
    assert "fn split_sample_standard_errors_carry_observation_units()" in tests


def test_shim_gives_fit_5_its_own_validation():
    shim = read("rust/stata_backend/cshim/stata_entry.c")
    assert "if (receipt5.variance_fit == 5u) {" in shim
    assert "vckss_rust_engine_split_panel_report_v1(" in shim
    assert "split-sample diagnostics did not reconcile" in shim
    assert "__vckss_sp_draws" in shim and "__vckss_sp_d_%u" in shim
    # Fits 3 and 4 keep their positivity-floor checks unchanged.
    assert "invalid leave-out residual diagnostics" in shim
    assert "invalid repeat-measurement diagnostics" in shim
    rust_api = read("fevc/fevc_rust.ado")
    assert "return matrix split_panel = " in rust_api
    assert "return matrix split_panel_design = " in rust_api


def test_component_result_zeroes_every_receipt_before_any_branch():
    # MSVC builds with /W4 /WX: a receipt filled only on some variance
    # sources and read on others is C4701 unless it is zeroed up front.
    import re

    shim = read("rust/stata_backend/cshim/stata_entry.c")
    start = shim.index("static int vckss_componentresult(")
    body = shim[start:shim.index("\n}\n", start)]
    head = body[: body.index("    if ((base_argc != 10")]
    receipts = re.findall(r"^    (Vckss\w+V\d+) (\w+);$", head, re.M)
    assert ("VckssSplitPanelSolvesV1", "split_solves") in receipts
    zeroed = set(re.findall(r"^    memset\(&(\w+), 0, sizeof\(\1\)\);$", head, re.M))
    unfilled = {name for _, name in receipts} - {"receipt", "receipt5", "units"}
    assert unfilled <= zeroed, sorted(unfilled - zeroed)


def test_split_gives_no_q1_interval_for_a_search_that_did_not_converge():
    # Only the split-sample call passes the inputs of the share; the default
    # route keeps the q = 1 interval of a capped search.
    post = read("fevc/fevc__residual_se_post.ado")
    assert (
        "if \"`inputs'\"!=\"\" & `q1_status'==0 & `leading'[`t',2]!=1 {" in post
    )
    assert "matrix `table'[`t',16] = `q1_status'" in post
    stata = read("fevc/tests/stata/test_split_inference.do")
    assert "assert __fevc_split_rule[1,7]==0 & __fevc_split_rule[1,16]==6" in stata
    assert "assert __fevc_split_rule[1,7]==1 & __fevc_split_rule[1,16]==0" in stata


def test_stata_front_end_routes_and_posts_split():
    route = read("fevc/fevc__component_model_route.ado")
    assert '"none", "auto", "split", "model", "highrank", "q1"' in route
    assert 'local se_split = ("`inference\'"=="split")' in route
    assert 'local se_auto = inlist("`inference\'","auto","split","model")' in route
    assert "if `se_split' local inferencemodel split_sample" in route
    # inference(auto) is the repeat-measurement method. Only under the test
    # switch FEVC_DEFAULT_INFERENCE=split_first does it take the same reasons
    # and, where none applies and the plugin carries them, the same model
    # name; the request travels apart from the method.
    assert 'local split_auto = ("`inference\'"=="auto" & `split_first\')' in route
    switch = route[route.index("local split_first = (") :]
    switch = switch[: switch.index(")\n") + 1]
    assert '"`default_environment\'"=="split_first"' in switch
    assert '"`default_global\'"=="split_first"' in switch
    assert route.count("local split_first") == 1
    assert "if `se_split' | (`split_auto' & \"`split_skip'\"==\"\") {" in route
    resolved = route[route.index("if `split_auto' & \"`split_skip'\"==\"\" & `residual_native' {") :]
    resolved = resolved[: resolved.index("}")]
    assert "local se_split = 1" in resolved and "local inferencemodel split_sample" in resolved
    assert 'global VCKSS_SE_REQUEST "`se_request\'"' in route
    assert "global VCKSS_SE_SPLIT = (`se_split' & `residual')" in route
    assert 'global VCKSS_SE_SPLIT_REASON "`split_skip\'"' in route
    for reason in (
        '"inferencemodel(repeat_measurement) was specified"',
        '"split-sample standard errors need an even inferencedraws() of at least 4"',
        '"split-sample standard errors need a newer native plugin; the installed one predates them"',
        '"split-sample standard errors need the native plugin, which is not available"',
        '"$VCKSS_SE_SPLIT_SUPPRESS_REASON"',
    ):
        assert f"local split_skip {reason}" in route
    # One pair of draws gives no estimate of the numerical error.
    assert "if `se_split' & (mod(`inferencedraws',2) | `inferencedraws'<4) {" in route
    assert route.count("inference(split) needs an even inferencedraws() of at least 4") == 2
    assert "(`se_split' & r(component_split_api)!=15)" in route
    # exact_limit() omitted is told from its default of 500, and a value that is given
    # reaches the plugin as 8 in the quantities of the request.
    command = read("fevc/fevc.ado")
    assert "EXACT_limit(integer -2147483647)" in command
    assert '("`exact_limit\'"!="-2147483647")' in route
    assert "if !`exact_limit_given' c_local exact_limit 500" in route
    assert "`combination_quantities'+8*`exact_limit_given'" in route
    v5 = read("rust/crates/vckss-plugin/src/ffi_component_v5.rs")
    assert "exact_limit_named = request.quantities & 8 != 0" in v5
    # The command knows the plugin's refusal of a plan with too much work by its first words.
    command = read("fevc/fevc.ado")
    refusal = "planning the split-sample standard errors"
    assert f'"{refusal}")' in command
    assert f'format!("{refusal} {{what}}")' in read(
        "rust/crates/vckss-core/src/split_panel/predictions.rs"
    )
    reason = "more planning work than allowed (long detours)"
    assert f"need {reason}" in command
    assert f"needs {reason}" in _words("fevc/docs/FAILURES_AND_RETURNS.md")
    # Every reason names the option. algorithm(exact) and algorithm(auto) carry them.
    assert "local split_dense = inlist(\"`split_algorithm'\",\"auto\",\"exact\")" in route
    for reason in (
        '"need the native backend"',
        '"need algorithm(jla), algorithm(exact) or algorithm(auto)"',
        '"with algorithm(`split_algorithm\') need preconditioner(auto) and batch(auto)"',
        '"do not support rng(stata)"',
        '"do not support engine(compressed)"',
        '"under deletion(observation) need nuisance(joint)"',
        '"do not support weights"',
        '"do not support targetweight()"',
        '"do not support deletionid()"',
        '"do not support project()"',
    ):
        assert f"local split_reason {reason}" in route
    # deletion(observation) reaches the plugin, which decides on the retained
    # sample whether every mover match is one observation.
    assert '"need deletion(match)"' not in route
    # The range of inferenceseed() binds in every mode with standard errors.
    seed_check = route[: route.index('"inferenceseed() must be an integer in [1,2147483629]."')]
    seed_check = seed_check[seed_check.rindex("\n    if ") :]
    assert seed_check.startswith('\n    if "`inference\'" != "none" &')
    assert "se_auto" not in seed_check and "se_split" not in seed_check
    assert "without its leading-direction search" not in route
    attach = read("fevc/fevc__rust_component_attach.ado")
    assert 'cond("`model\'"=="split_sample",5,2)' in attach
    fetch = read("fevc/fevc__rust_component_fetch.ado")
    assert 'cond("`model\'"=="split_sample",5,2)' in fetch
    assert "else if `variance_fit'==5 local ok" in fetch
    fit5 = fetch[fetch.index("else if `variance_fit'==5 local ok") :]
    fit5 = fit5[: fit5.index("else local ok")]
    assert '"`deletion\'"=="match"' not in fit5
    # The offset pass of a model with controls is planned for split-sample
    # standard errors on observation units as well.
    rust_api = read("fevc/fevc_rust.ado")
    assert 'inlist("$VCKSS_SE_MODEL","repeat_measurement","split_sample")' in rust_api
    split_request = rust_api[
        rust_api.index("if `split_model' & (") :
    ]
    split_request = split_request[: split_request.index("exit 198")]
    assert "deletion" not in split_request
    post = read("fevc/fevc__residual_se_post.ado")
    assert "program define _fevc_split_se_post, eclass" in post
    assert 'ereturn local inference_variance_fit "split_sample"' in post
    assert 'ereturn local status "FEVC_SPLIT_SAMPLE_SE"' in post
    assert "ereturn matrix split_panel = __fevc_split_panel" in post
    assert "ereturn matrix split_panel_design = __fevc_split_design" in post
    display = read("fevc/fevc__display.ado")
    assert "program define _fevc_display_split_notes" in display
    assert "Split-sample standard errors (KSS 2020) without a variance model." in display
    # The line that says why inference(auto) has the other method.
    assert "program define _fevc_display_split_reason" in display
    assert display.count("_fevc_display_split_reason") == 3
    assert '"split-sample standard errors, the default, "' in display
    assert "Repeat-measurement standard errors: `reason'.{p_end}" in display
    # Not a development option: no such label in the code that users see.
    for source in ("fevc__display.ado", "fevc__residual_se_post.ado", "fevc__component_model_route.ado"):
        text = read(f"fevc/{source}")
        assert "(development)" not in text and "in development" not in text
    # A variance estimate that is not positive: the line names what replaced it.
    assert "its variance estimate was not positive; its first term is shown." in display
    assert "its variance estimate was not positive; a larger bound is shown." in display
    # The line and estat inference read the same column, the input of the choice of the interval.
    assert "if `panel'[`row',7]>0 | `panel'[`row',11]>0 {" in display
    assert "capture local replaced`t' = (el(e(split_panel),`t',11)>0)" in display
    # The three lines are longer than 80 columns: paragraphs, so that they
    # break between words.
    assert display.count("di as txt \"{p 0 2 2}`row_label': its variance estimate was not positive; ") == 3
    assert "replaced by a larger bound" not in display
    # The column holds the error of the reported variance, not of the pair sum alone.
    assert "Num. err.: numerical standard error of the reported variance (projected" in display
    assert "numerical error of the pair sum" not in display
    estat = read("fevc/fevc_estat.ado")
    assert 'inlist("`e(inference_variance_fit)\'","repeat_measurement","split_sample")' in estat
    # estat split calls a development tool that fevc.pkg does not ship.
    assert "diagnostics, and inference\"" in estat and "and split" not in estat
    dispatch = estat[estat.index('else if "`subcommand\'" == "split" {') :]
    dispatch = dispatch[: dispatch.index("_fevc_estat_split `0'")]
    assert "capture which fevc_split" in dispatch and "exit 199" in dispatch
    assert "estat split is a development tool that is not part of the installed package" in dispatch
    assert "fevc_split" not in read("fevc/fevc.pkg")
    command = read("fevc/fevc.ado")
    assert 'ereturn local inference_request "$VCKSS_SE_REQUEST"' in command
    assert 'ereturn local inference_split_reason "$VCKSS_SE_SPLIT_REASON"' in command
    # The Mata backend has no split-sample pass: a request that the native
    # preflight moved there stops before the Mata preparation.
    guard = command[command.index("program define _fevc_split_backend_guard, eclass") :]
    guard = guard[: guard.index("\nend\n")]
    assert 'if "$VCKSS_SE_MODEL"!="split_sample" exit' in guard
    assert '"INFERENCE_SPLIT_BACKEND_UNAVAILABLE"' in guard and "exit 498" in guard
    impl = command[command.index("program define _vckss_impl, eclass") :]
    impl = impl[: impl.index("\nend\n")]
    assert impl.count("    _fevc_split_backend_guard\n") == 1
    assert impl.index("    _fevc_split_backend_guard\n") < impl.index(
        'local expected_mata_build "'
    )
    # Under deletion(observation) every mover match must have one observation.
    # The command checks the data before any native call, with the plugin's
    # reason, and the public entry point reports that reason after either
    # refusal.
    reason = (
        "split-sample standard errors under deletion(observation) need every mover match"
        " to have one observation"
    )
    assert f'global VCKSS_SPLIT_UNITS_REASON "{reason}"' in command
    assert f'"{reason}"' in read("rust/crates/vckss-core/src/component_inference.rs")
    units = command[command.index("program define _fevc_split_units_check, eclass") :]
    units = units[: units.index("\nend\n")]
    assert "quietly count if `touse' & `unit_count'>1 & `pair_first'==0" in units
    assert '_vckss_post_failure "INFERENCE_SPLIT_UNITS"' in units and "exit 498" in units
    assert "global VCKSS_SE_MODEL repeat_measurement" in units
    assert impl.count("    _fevc_split_units_check `deletion' `touse' `unit_count' `pair_first'\n") == 1
    assert impl.index("_fevc_split_units_check") > impl.index("fevc__observation_population")
    assert impl.index("_fevc_split_units_check") < impl.index("_fevc_split_backend_guard\n")
    assert command.count('strpos(`"`e(withholding_detail)\'"\',"$VCKSS_SPLIT_UNITS_REASON")') == 2
    assert '"INFERENCE_SPLIT_UNITS"' in read("fevc/fevc__failure_guidance.ado")
    help_text = read("fevc/fevc.sthlp")
    assert "{cmd:inference(split)}{col 40}split-sample standard errors\n" in help_text
    assert "{cmd:inference(model)}{col 40}repeat-measurement standard errors\n" in help_text
    assert "{it:Split-sample standard errors in detail.}" in help_text
    assert "(development)" not in help_text and "in development" not in help_text
    # The default is the repeat-measurement method of 0.6.1; split-sample
    # standard errors are asked for by name.
    help_words = _words("fevc/fevc.sthlp")
    assert (
        "The default, {cmd:inference(auto)}, computes "
        "{help fevc##model:repeat-measurement standard errors}, as in release 0.6.1"
    ) in help_words
    assert (
        "{help fevc##split:Split-sample standard errors} are new and optional: "
        "{cmd:inference(split)} asks for them"
    ) in help_words
    assert (ROOT / "fevc/tests/stata/test_split_inference.do").is_file()


def test_a_failed_plugin_load_leaves_no_probe_scalars():
    # The capability flags of a probe, comp_split_api among them, travel as
    # Stata scalars. A platform loader that fails must not leave those of an
    # earlier call behind; fevc_rust then exits with the loader's return code.
    # A platform without a loader and a loader that is not on the adopath
    # leave by the same exit.
    rust_api = read("fevc/fevc_rust.ado")
    load = rust_api[rust_api.index("local probe_scalars ") :]
    load = load[: load.index('if "`subcommand\'" == "probe" {')]
    assert "comp_split_api" in load
    assert "capture noisily quietly run `\"`plugin_loader'\"'" in load
    assert (
        load.index("local loader_rc = _rc")
        < load.index("capture scalar drop __vckss_rust_`name'")
        < load.index("exit `loader_rc'")
    )
    assert "local loader_rc = 198" in load and "local loader_rc = 601" in load
    assert load.count("exit ") == 1
    routing = read("fevc/tests/stata/test_backend_routing.do")
    assert 'file write `loader_file\' "exit 9999" _n' in routing
    assert "assert `missing_loader_rc'==601" in routing


def test_split_carries_the_leading_directions_and_the_rule_of_auto():
    session = read("rust/crates/vckss-plugin/src/session_retained.rs")
    split = session[session.index("if let Some((stayer_blocks, two_match_squares)) = split_sample {") :]
    split = split[: split.index("} else if repeat_measurement {")]
    # Match deletion only; the q1 reference asks for the leading directions.
    assert "ComponentReferenceDistribution::Q0" not in split
    v5 = read("rust/crates/vckss-plugin/src/ffi_component_v5.rs")
    assert "result.split_leading.as_ref()" in v5
    shim = read("rust/stata_backend/cshim/stata_entry.c")
    assert "static int vckss_check_leading(" in shim
    assert "static int vckss_save_leading(" in shim
    assert shim.count("vckss_check_leading(&leading,") == 2
    assert shim.count("vckss_save_leading(&leading)") == 2
    assert "(uint64_t)base->probes + 3u + noise.offset_pass_solves + leading_solves ||" in shim
    assert "split-sample leading solves did not reconcile" in shim
    route = read("fevc/fevc__component_model_route.ado")
    assert "local se_leading auto" in route
    assert 'inlist("`inferencemodel\'","repeat_measurement","split_sample")' in route
    attach = read("fevc/fevc__rust_component_attach.ado")
    assert 'inlist("`model\'","repeat_measurement","split_sample") & "$VCKSS_SE_LEADING"!=""' in attach
    fetch = read("fevc/fevc__rust_component_fetch.ado")
    assert "if `variance_fit'==5 & \"$VCKSS_SE_LEADING\"!=\"\" {" in fetch
    # The share and the test for a replaced variance rest on the estimate with
    # independent records of the stayers, whatever stayernoise() says.
    assert "matrix `inputs' = __fevc_split_panel[1..4,10..12]" in fetch
    assert _column_names("split_panel")[9:12] == ["share_variance", "share_replaced", "share_score"]
    assert "regime_decide `computed' `posted' `level' `inputs'" in fetch
    post = read("fevc/fevc__residual_se_post.ado")
    assert "args V b level inputs" in post
    # The variance of the sum keeps the normal interval, with controls as without.
    assert "if `q1_ok' & `t'<4 & (!`usable' | `share'>`share_threshold') local regime = 1" in post
    assert "if `inputs'[`t',2]>0 local usable = 0" in post
    split_post = post[post.index("program define _fevc_split_se_post, eclass") :]
    assert "_fevc_se_regime_post" in split_post
    assert '"FEVC_SPLIT_SAMPLE_Q1"' in split_post
    assert "no leading direction is computed" not in post
    help_text = read("fevc/fevc.sthlp")
    assert "No leading" not in help_text
    assert "random projections of the point estimate, on pseudo-noise draws and on a" in help_text
    test = read("fevc/tests/stata/test_split_inference.do")
    assert "program define _split_regime_check" in test
    assert "assert e(inference_q1_components)>=1" in test


# Documentation of inference(split): the help file, the returned-results
# reference, the docs index, the branch record and the method note. Names
# are read from the code where that is possible, so a status, a matrix
# column or a withholding code that the code gains without its
# documentation fails here.
def _words(path: str) -> str:
    return " ".join(read(path).split())


def _split_post() -> str:
    post = read("fevc/fevc__residual_se_post.ado")
    post = post[post.index("program define _fevc_split_se_post, eclass") :]
    return post[: post.index("\nend\n")]


def _column_names(matrix: str) -> list[str]:
    source = read("fevc/fevc_rust.ado")
    names = source[source.index(f"matrix colnames `{matrix}' = ") :]
    names = names[names.index("=") + 1 :]
    lines = []
    for line in names.split("\n"):
        lines.append(line.replace("///", " "))
        if "///" not in line:
            break
    return " ".join(lines).split()


def test_every_status_of_the_split_post_is_documented():
    pieces = _split_post().split('ereturn local status "')[1:]
    statuses = {piece[: piece.index('"')] for piece in pieces}
    own = {"FEVC_SPLIT_SAMPLE_SE", "FEVC_SPLIT_SAMPLE_SE_PARTIAL", "FEVC_SPLIT_SAMPLE_Q1"}
    # The fourth is the shared name for a run in which no variance is computed.
    assert statuses == own | {"FEVC_STRUCTURED_INFERENCE_UNAVAILABLE"}
    help_text = read("fevc/fevc.sthlp")
    returns = read("fevc/docs/FAILURES_AND_RETURNS.md")
    for status in own:
        assert f"{{cmd:{status}}}" in help_text
    split_returns = returns[returns.index("`inference(split)`, the split-sample standard errors") :]
    split_returns = split_returns[: split_returns.index("## Withholding statuses")]
    for status in statuses:
        assert f"`{status}`" in split_returns


def test_returns_of_the_split_post_are_documented():
    post = _split_post()
    assert 'ereturn local inference "split"' in post
    assert 'ereturn local inference_variance_fit "split_sample"' in post
    assert 'ereturn local inference_model "split_sample"' in post
    assert "ereturn scalar inference_split_replaced = " in post
    command = read("fevc/fevc.ado")
    auto = command[command.index('if !`command_rc\' & "$VCKSS_SE_AUTO"=="1" {') :]
    auto = auto[: auto.index("\n    }\n")]
    assert "ereturn scalar inference_auto = 1" in auto
    assert 'ereturn local inference_request "$VCKSS_SE_REQUEST"' in auto
    assert 'ereturn local inference_split_reason "$VCKSS_SE_SPLIT_REASON"' in auto
    # inference(split) and inference(model) share the flag that makes
    # e(inference_auto) 1, and all three requests are recorded.
    route = read("fevc/fevc__component_model_route.ado")
    assert 'local se_auto = inlist("`inference\'","auto","split","model")' in route
    assert 'if inlist("`inference\'","auto","split","model") local se_request `inference\'' in route
    # What the method rests on is stated as facts.
    assert 'ereturn local inference_support_status "no_variance_model_bound_for_unsplit_units"' in post
    qualification = post[post.index("ereturn local inference_qualification") :]
    qualification = qualification[: qualification.index("\n    ereturn local inference_variance_warning")]
    assert "docs/SPLIT_INFERENCE.md" in qualification
    assert "qualified native binaries with it have not been released" in qualification
    assert "development" not in qualification

    help_words = _words("fevc/fevc.sthlp")
    # The split reason belongs to the test switch's routing and is not a
    # result of the help file.
    assert "e(inference_split_reason)" not in help_words
    for sentence in (
        "{cmd:e(inference)} is {cmd:split}, {cmd:e(inference_variance_fit)} and "
        "{cmd:e(inference_model)} are {cmd:split_sample}",
        "{cmd:e(component_inference)} and the column {cmd:highrank_se} of "
        "{cmd:e(inference_intervals)} then hold the split-sample standard errors",
        "{cmd:e(inference_split_replaced)} counts the components",
        "{cmd:e(inference_request)} is {cmd:split} and {cmd:e(inference_auto)} is 1",
        "After {cmd:inference(auto)}, {cmd:inference(split)} and {cmd:inference(model)}, "
        "{cmd:e(inference_request)} holds {cmd:auto}, {cmd:split} or {cmd:model} and "
        "{cmd:e(inference_auto)} is 1",
        "{cmd:e(inference_support_status)} and {cmd:e(inference_qualification)} state what "
        "the method rests on",
    ):
        assert sentence in help_words
    returns_words = _words("fevc/docs/FAILURES_AND_RETURNS.md")
    for sentence in (
        "`e(inference)` is `split`",
        "`e(inference_model_selected)` are `split_sample`",
        "`e(inference_split_replaced)` counts the targets",
        "`e(inference_request)` is `split` and `e(inference_auto)` is 1",
        "errors in `e(component_inference)` and in the column `highrank_se` of "
        "`e(inference_intervals)`",
    ):
        assert sentence in returns_words
    # The intervals table names its standard-error column for the default.
    assert "matrix colnames `table' = estimate highrank_se " in read(
        "fevc/fevc__residual_se_post.ado"
    )


def test_columns_of_the_split_report_are_documented():
    panel = _column_names("split_panel")
    design = _column_names("split_design")
    assert len(panel) == 14 and len(design) == 26
    help_text = read("fevc/fevc.sthlp")
    returns = read("fevc/docs/FAILURES_AND_RETURNS.md")
    for name in panel:
        assert f"{{cmd:{name}}}" in help_text
    for name in panel + design:
        assert f"`{name}`" in returns
    for matrix in ("e(split_panel)", "e(split_panel_design)"):
        assert f"{{cmd:{matrix}}}" in help_text and f"`{matrix}`" in returns


def test_refusals_of_split_are_documented():
    route = read("fevc/fevc__component_model_route.ado")
    assert '_fevc_component_route_failure "INFERENCE_MODEL_WITH_SPLIT"' in route
    assert "if `se_split' & (mod(`inferencedraws',2) | `inferencedraws'<4) {" in route
    returns_words = _words("fevc/docs/FAILURES_AND_RETURNS.md")
    assert "`INFERENCE_MODEL_WITH_SPLIT` (return code 198)" in returns_words
    assert "an `inferencedraws()` that is odd or below 4" in returns_words
    help_words = _words("fevc/fevc.sthlp")
    for status in (
        "INVALID_STAYERNOISE",
        "STAYERNOISE_WITHOUT_SPLIT",
        "INVALID_TWOMATCH",
        "TWOMATCH_WITHOUT_SPLIT",
    ):
        assert f'_fevc_component_route_failure "{status}"' in route
        assert f"`{status}`" in returns_words
    assert "`e(stayernoise)`" in returns_words and "{cmd:e(stayernoise)}" in help_words
    assert "{opt stayernoise(bound|independent)}" in help_words
    assert "`e(twomatch)`" in returns_words and "{cmd:e(twomatch)}" in help_words
    assert "{opt twomatch(bound|symmetric)}" in help_words
    assert "cannot be combined with {cmd:inference(split)}" in help_words
    assert "{cmd:inferencedraws()} must be even and at least 4" in help_words
    assert "{cmd:rng(stata)} and {cmd:engine(compressed)} do not carry them either" in help_words
    record = _words("fevc/docs/SPLIT_INFERENCE.md")
    unsupported = record[record.index("**Not supported**") :]
    unsupported = unsupported[: unsupported.index("**Checks.**")]
    for item in ("`rng(stata)`", "`engine(compressed)`", "`algorithm(auto)`", "`inferencemodel()`"):
        assert item in unsupported


def test_split_posts_no_covariance_matrix_and_says_what_to_use():
    # No covariance of two components is estimated: the native report has the four variances alone.
    estimator = read("rust/crates/vckss-core/src/split_panel/estimator.rs")
    assert "joint_covariance" not in estimator and "pub joint: bool" not in estimator
    shim = read("rust/stata_backend/cshim/stata_entry.c")
    assert "(i % 5u != 0u && split.covariance[i] != 0.0)" in shim
    # Status 4 whatever the intervals, with the reason, and so nothing for ereturn post.
    fetch = read("fevc/fevc__rust_component_fetch.ado")
    assert "if `variance_fit'==5 matrix `receipt'[1,24] = 4" in fetch
    assert "local component_joint_posted = (`component_inference_receipt'[1,24]==0)" in read("fevc/fevc.ado")
    post = read("fevc/fevc__residual_se_post.ado")
    assert '"4 no covariance matrix: split-sample standard errors' in post
    # The default method keeps its matrix and the check that it adds up.
    assert "if abs(`covariance'[`row',4]-`mapped')>1e-12*`scale' local ok = 0" in fetch
    assert "if abs(`covariance'[4,4]-`mapped44')>1e-12*`scale' local ok = 0" in fetch
    help_words = _words("fevc/fevc.sthlp")
    assert "{marker split_V}" in help_words and "{help fevc##split_V:" in help_words
    for sentence in (
        "{cmd:inference(split)} posts no {cmd:e(V)}",
        "{cmd:nlcom} stop with return code 321 after it",
        "Use {help fevc##combinations:combinations()}: it gives the standard error of a contrast across components",
        "{cmd:e(inference_joint_status)} is 4",
    ):
        assert sentence in help_words
    display = read("fevc/fevc__display.ado")
    assert "e(V) is not posted; combinations() gives standard errors of combinations." in display
    assert "no covariance matrix has the four reported variances" not in display
    assert "`e(inference_joint_status)` is 4" in _words("fevc/docs/FAILURES_AND_RETURNS.md")


def test_help_counts_six_solves_per_draw_under_split():
    # 4*draws simulations in the shared receipt; six solves per draw.
    fetch = read("fevc/fevc__rust_component_fetch.ado")
    assert "`receipt'[1,22]==1.5*`simulations'+3+`split_offset'+" in fetch
    # Three more for the loads of the joint estimate, in every count of the pass's solves.
    assert "3*(`split_offset'>0)+`leading_solves'+`split_exact'+" in fetch
    # Stayers as blocks add one solve per control, counted by the pass.
    assert "`split_block_solves' &" in fetch
    assert "split.counts[4] + split.stayer_solves + split.flagged_solves +" in read(
        "rust/stata_backend/cshim/stata_entry.c"
    )
    # The leading directions need the same solves beside controls.
    either = 'if "$VCKSS_SE_STAYERNOISE"=="bound" | "$VCKSS_SE_LEADING"!="" {'
    assert re.search(
        re.escape(either) + r"\s*local componentprobes = `componentprobes'\+`generic_controls'",
        read("fevc/fevc_rust.ado"),
    )
    assert re.search(
        re.escape(either) + r"\s*local exact = `exact'\+e\(controls_count\)",
        read("fevc/fevc__residual_se_post.ado"),
    )
    shim = read("rust/stata_backend/cshim/stata_entry.c")
    assert "(noise.offset_pass_solves > 0u ? 3u : 0u) + leading_solves ||" in shim
    post = read("fevc/fevc__residual_se_post.ado")
    assert "ereturn scalar inference_offset_pass_solves = e(inference_offset_pass_solves)-3" in post
    plan = read("fevc/fevc_rust.ado")
    assert 'if "$VCKSS_SE_MODEL"=="split_sample" local componentprobes = `componentprobes\'+3' in plan
    help_words = _words("fevc/fevc.sthlp")
    assert "each draw costs four linear solves (six with split-sample standard errors)" in help_words
    assert "in every mode:" not in help_words
    assert "The split-sample pass uses six solves per draw" in help_words
    # First term, then a larger bound, as the estimator replaces a variance.
    assert "is replaced by its first term or, if that is not positive either, by a larger bound" in help_words
    assert "replaced by a larger bound, and the line" not in help_words


def test_refused_results_have_a_reason_in_words():
    # The adding-up check of the covariance matrix is relative to its largest entry, and results that
    # fail a check of the command post a status with a sentence, which the rerun line shows in
    # place of a return code.
    fetch = read("fevc/fevc__rust_component_fetch.ado")
    assert "local scale = max(`scale',abs(`covariance'[`row',`column']))" in fetch
    assert "local scale = max(1,abs(`covariance'[4,4]))" not in fetch
    refused = fetch[fetch.index("if !`ok' {") :]
    refused = refused[: refused.index("exit 498")]
    assert "fevc__post_failure \"INFERENCE_RESULT_REFUSED\" \"`refusal'\"" in refused
    command = read("fevc/fevc.ado")
    words = (
        "if `\"`se_failure'\"'==\"INFERENCE_RESULT_REFUSED\" "
        "local se_failure `\"`e(withholding_detail)'\"'"
    )
    assert command.count(words) == 2
    assert '"INFERENCE_RESULT_REFUSED"' in read("fevc/fevc__failure_guidance.ado")
    assert "`INFERENCE_RESULT_REFUSED`" in read("fevc/docs/FAILURES_AND_RETURNS.md")


def test_index_record_and_note_describe_the_native_option():
    index = _words("fevc/docs/README.md")
    assert "branch record of `inference(split)`" in index
    for link in ("split_panel/panel_split_note.pdf", "split_panel/panel_split_note.tex"):
        assert f"]({link})" in index
        assert (ROOT / "fevc/docs" / link).is_file()

    record = read("fevc/docs/SPLIT_INFERENCE.md")
    assert "not reachable from `fevc`" not in " ".join(record.split())
    assert "`estat split`" in record
    assert "fevc_split" in read("fevc/fevc_estat.ado")
    for manifest in ("fevc/fevc.pkg", "fevc.pkg"):
        assert "fevc_split" not in read(manifest) and "fevc_match" not in read(manifest)
    table = record[record.index("| Piece | Path |") :]
    table = table[: table.index("\n\n")]
    for path in (
        "fevc.ado",
        "fevc__component_model_route.ado",
        "fevc__rust_component_attach.ado",
        "fevc_rust.ado",
        "fevc__rust_component_fetch.ado",
        "fevc__rust_component_post.ado",
        "fevc__residual_se_post.ado",
        "fevc__display.ado",
        "fevc_estat.ado",
    ):
        assert f"`{path}`" in table
        assert "split" in read(f"fevc/{path}").lower()
    for path in (
        "rust/crates/vckss-plugin/src/ffi_engine.rs",
        "rust/crates/vckss-plugin/src/ffi_component_v5.rs",
        "rust/crates/vckss-plugin/src/session_retained.rs",
        "rust/stata_backend/include/vckss_rust.h",
        "rust/stata_backend/cshim/stata_entry.c",
    ):
        assert f"`{Path(path).name}`" in table or f"`{path}`" in table
        assert "split" in read(path).lower()
    # The two-period prototype has its own ABI file, not a piece of the option.
    assert "split_api.rs" not in table

    note = _words("fevc/docs/split_panel/panel_split_note.tex")
    assert "The note had four outside reviews" in note
    assert "revised after four reviews" in note
    assert "A fourth review" in note
    assert "implemented natively in \\fevc{} as the option \\texttt{inference(split)}" in note
    assert "exists only as a dense reference" not in note
    assert "three reviews" not in note and "reviewed three times" not in note


def test_stata_suite_runs_the_split_test_with_or_without_a_plugin():
    suite = read("fevc/tests/stata/run_all.do")
    call = 'do `"`pkgroot\'/tests/stata/test_split_inference.do"\' `"`pkgroot\'"\''
    assert suite.count(call) == 1
    # Before the block that runs only with a loadable plugin.
    assert suite.index(call) < suite.index("capture quietly fevc_rust probe")


def test_split_documentation_matches_fallbacks_missing_returns_and_solves():
    help_words = _words("fevc/fevc.sthlp")
    returns_words = _words("fevc/docs/FAILURES_AND_RETURNS.md")
    # A fallback posts what inference(none) posts: with project() that is
    # "none" and the projection status, not "not implemented".
    command = read("fevc/fevc.ado")
    assert 'ereturn local inference = cond(`projection_requested\',"none","not implemented")' in command
    assert (
        "{cmd:e(status)} and {cmd:e(inference)} are what {cmd:inference(none)} gives "
        "for the same call ({cmd:e(inference)} is {cmd:not implemented}, or {cmd:none} "
        "with {cmd:project()})"
    ) in help_words
    assert "or `none` with `project()`, where the status is `KSS_PROJECTION_INFERENCE`" in returns_words
    # The effective ranks belong to the post of the repeat-measurement route.
    post = read("fevc/fevc__residual_se_post.ado")
    names = (
        "inference_effective_rank",
        "inference_min_effective_rank",
        "inference_max_influence_share",
        "inference_low_rank_warning",
    )
    split_help = help_words[help_words.index("{bf:Results with split-sample standard errors.}") :]
    split_help = split_help[: split_help.index("{marker troubleshooting}")]
    split_returns = returns_words[returns_words.index("`inference(split)` posts the same matrices") :]
    split_returns = split_returns[: split_returns.index("Fixed-effect projections post")]
    for name in names:
        assert f"ereturn scalar {name} = " in post or f"ereturn matrix {name} = " in post
        assert f"ereturn scalar {name}" not in _split_post()
        assert f"ereturn matrix {name}" not in _split_post()
        assert f"{{cmd:e({name})}}" in split_help
        assert f"`e({name})`" in split_returns
    assert "Split-sample standard errors come with no effective ranks" in help_words
    # Removed and unknown model names stop in the action that runs first, so
    # only repeat_measurement reaches the refusal of inference(split).
    route = read("fevc/fevc__component_model_route.ado")
    assert route.index('"INVALID_INFERENCE_MODEL"') < route.index('"INFERENCE_MODEL_WITH_SPLIT"')
    assert 'if !inlist(`"`model\'"\',"","repeat_measurement") {' in route
    assert (
        "`INFERENCE_MODEL_WITH_SPLIT` (return code 198) for `inference(split)` with "
        "`inferencemodel(repeat_measurement)`"
    ) in returns_words
    # Four solves per exact row of the kernel, and the solves of the centering.
    assert "four more for each unit whose part it computes exactly, and up to seven" in help_words
    assert "the standard errors of every mode add one further pass" in help_words
