# SPDX-License-Identifier: MIT
"""Static interface checks for inference(split), the split-sample standard
errors of KSS (2020) without a variance model.

The method has its own variance-source code (5) and fit code (5) at every
layer: the plugin, the C header and shim, and the Stata front end. It shares
the native pass of repeat-measurement standard errors but is never reported
as code 4. These checks pin the identifiers that the layers must agree on.
They do not run Stata.
"""
from __future__ import annotations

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
    assert "sizeof(VckssSplitPanelReportV1) == 520" in abi
    assert "sizeof(VckssSplitPanelTargetV1) == 64" in abi
    rust_api = read("fevc/fevc_rust.ado")
    assert "comp_split_api" in rust_api
    assert "return scalar component_split_api" in rust_api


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
    session = read("rust/crates/vckss-plugin/src/session_retained.rs")
    assert "prepare_split_sample_with_interrupt(" in session
    assert "split-sample standard errors require match deletion" in session


def test_report_export_layout():
    v5 = read("rust/crates/vckss-plugin/src/ffi_component_v5.rs")
    assert 'pub extern "C" fn vckss_rust_engine_split_panel_report_v1(' in v5
    assert "const _: [(); 64] = [(); size_of::<VckssSplitPanelTargetV1>()];" in v5
    assert "const _: [(); 520] = [(); size_of::<VckssSplitPanelReportV1>()];" in v5
    header = read("rust/stata_backend/include/vckss_rust.h")
    assert "} VckssSplitPanelReportV1;" in header
    assert "int32_t vckss_rust_engine_split_panel_report_v1(" in header
    tests = read("rust/crates/vckss-plugin/tests/engine_ffi.rs")
    assert "fn split_sample_standard_errors_cross_the_plugin_boundary()" in tests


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


def test_stata_front_end_routes_and_posts_split():
    route = read("fevc/fevc__component_model_route.ado")
    assert '"none", "auto", "highrank", "q1", "split"' in route
    assert 'local se_split = ("`inference\'"=="split")' in route
    assert "local se_auto = (\"`inference'\"==\"auto\" | `se_split')" in route
    assert "if `se_split' local inferencemodel split_sample" in route
    assert "inference(split) needs an even inferencedraws()" in route
    assert "(`se_split' & r(component_split_api)!=2)" in route
    for reason in (
        "need the native backend",
        "need algorithm(jla)",
        "need deletion(match)",
        "do not support weights",
        "do not support targetweight()",
        "do not support deletionid()",
        "do not support project()",
    ):
        assert reason in route
    attach = read("fevc/fevc__rust_component_attach.ado")
    assert 'cond("`model\'"=="split_sample",5,2)' in attach
    fetch = read("fevc/fevc__rust_component_fetch.ado")
    assert 'cond("`model\'"=="split_sample",5,2)' in fetch
    assert "else if `variance_fit'==5 local ok" in fetch
    post = read("fevc/fevc__residual_se_post.ado")
    assert "program define _fevc_split_se_post, eclass" in post
    assert 'ereturn local inference_variance_fit "split_sample"' in post
    assert 'ereturn local status "FEVC_SPLIT_SAMPLE_SE"' in post
    assert "ereturn matrix split_panel = __fevc_split_panel" in post
    assert "ereturn matrix split_panel_design = __fevc_split_design" in post
    display = read("fevc/fevc__display.ado")
    assert "program define _fevc_display_split_notes" in display
    assert "Split-sample standard errors (KSS 2020) without a variance model." in display
    assert "a larger bound is shown" in display
    estat = read("fevc/fevc_estat.ado")
    assert 'inlist("`e(inference_variance_fit)\'","repeat_measurement","split_sample")' in estat
    command = read("fevc/fevc.ado")
    assert 'if "$VCKSS_SE_SPLIT"=="1" ereturn local inference_request "split"' in command
    help_text = read("fevc/fevc.sthlp")
    assert "{cmd:inference(split)}{col 40}split-sample standard errors (development)" in help_text
    assert "{it:Split-sample standard errors (development).}" in help_text
    assert (ROOT / "fevc/tests/stata/test_split_inference.do").is_file()


def test_split_carries_the_leading_directions_and_the_rule_of_auto():
    session = read("rust/crates/vckss-plugin/src/session_retained.rs")
    split = session[session.index("if split_sample {") :]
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
    assert "regime_decide `computed' `posted' `level' `replaced'" in fetch
    post = read("fevc/fevc__residual_se_post.ado")
    assert "args V b level replaced" in post
    assert "if `replaced'[`t',1]>0 local usable = 0" in post
    split_post = post[post.index("program define _fevc_split_se_post, eclass") :]
    assert "_fevc_se_regime_post" in split_post
    assert '"FEVC_SPLIT_SAMPLE_Q1"' in split_post
    assert "no leading direction is computed" not in post
    help_text = read("fevc/fevc.sthlp")
    assert "No leading" not in help_text
    assert "pseudo-noise draws, the pairs of units it samples and the projected kernel" in help_text
    test = read("fevc/tests/stata/test_split_inference.do")
    assert "program define _split_regime_check" in test
    assert "assert e(inference_q1_components)>=1" in test
