* An explicit preconditioner(cmg) with standard errors and the default
* mcse(all): the native solve takes the CMG route without the full-CMG
* executor, and the command must not ask it for a full-CMG receipt. Before
* the fix the request stopped with "the solved generation did not use
* CMG_FULL_V2" and was rerun without standard errors. The standard errors
* and estimates agree with those of preconditioner(auto) to solver accuracy.
version 15.0
clear all
set more off
set varabbrev off
args pkgroot
if `"`pkgroot'"'=="" local pkgroot `"`c(pwd)'/fevc"'
adopath ++ `"`pkgroot'"'
local caller_setting "$FEVC_DEFAULT_INFERENCE"

capture quietly fevc_rust probe
if _rc {
    di as txt "SKIP test_explicit_cmg_inference.do: no loadable plugin"
    exit
}
local native_split = (r(component_split_api)==3)
if r(component_repeat_api)!=1 | r(component_mixed_api)!=1 {
    di as txt "SKIP test_explicit_cmg_inference.do: plugin predates repeat-measurement standard errors"
    exit
}

fevc, simulate_data(ex2) clear
local request log_wage, worker(worker_id) firm(firm_id) nodisplay
tempname b_auto ci_auto b_cmg ci_cmg
local requests model
if `native_split' local requests model split
foreach inference of local requests {
    quietly fevc `request' inference(`inference')
    matrix `b_auto' = e(b)
    matrix `ci_auto' = e(component_inference)
    local status "`e(status)'"
    capture noisily fevc `request' inference(`inference') preconditioner(cmg)
    assert _rc==0
    assert "`e(status)'"=="`status'"
    assert "`e(preconditioner_selected)'"=="CMG" & "`e(backend_selected)'"=="rust"
    assert "`e(inference_auto_reason)'"==""
    if "`inference'"=="model" assert "`e(inference_variance_fit)'"=="repeat_measurement"
    else assert "`e(inference_variance_fit)'"=="split_sample"
    matrix `b_cmg' = e(b)
    matrix `ci_cmg' = e(component_inference)
    assert mreldif(`b_cmg',`b_auto') < 1e-6
    forvalues j = 1/4 {
        assert reldif(`ci_cmg'[`j',2],`ci_auto'[`j',2]) < 1e-4
    }
}
* The default: no stop and no rerun.
macro drop FEVC_DEFAULT_INFERENCE
quietly fevc `request' preconditioner(cmg)
assert "`e(inference_auto_reason)'"==""
if `native_split' {
    assert "`e(inference_variance_fit)'"=="split_sample"
    assert "`e(inference_split_reason)'"==""
}
else assert "`e(inference_variance_fit)'"=="repeat_measurement"
* Point estimates only keep the full-CMG executor and its receipt.
quietly fevc `request' inference(none) preconditioner(cmg)
confirm matrix e(full_cmg_receipt)

global FEVC_DEFAULT_INFERENCE "`caller_setting'"
di as result "PASS test_explicit_cmg_inference.do"
