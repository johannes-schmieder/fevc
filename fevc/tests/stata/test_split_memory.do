* A memory_gib() budget with memorycheck(error) under which the point estimate
* and the repeat-measurement standard errors fit and the split-sample pass does
* not (a movers-only panel with many pairs per mover). The plugin refuses the
* pass by its forecast. inference(split) reports point estimates and, under
* the test switch FEVC_DEFAULT_INFERENCE=split_first, inference(auto)
* repeat-measurement standard errors, each with a reason that names
* memory_gib(), and neither prints the failure block of the stopped attempt.
* Without the switch inference(auto) is inference(model), which fits.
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
    di as txt "SKIP test_split_memory.do: no loadable plugin"
    exit
}
if r(component_split_api)!=8 {
    di as txt "SKIP test_split_memory.do: plugin predates split-sample standard errors"
    exit
}
local caller_processors = c(processors)
set processors 2

clear
set seed 20261219
set obs 400
generate long worker_id = _n
expand 6
bysort worker_id: generate byte year = _n
generate int firm_id = 1+floor(runiform()*40)
generate double log_wage = .3*firm_id/40+rnormal()
local request log_wage, worker(worker_id) firm(firm_id) stayers(movers) nodisplay

* The budget: a fifth above the larger forecast of the two runs that fit.
quietly fevc `request' inference(none)
local point = e(memory_forecast_bytes)
quietly fevc `request' inference(model)
local model = e(memory_forecast_bytes)
local budget = 1.2*max(`point',`model')/1024^3
local limited memory_gib(`budget') memorycheck(error)

quietly fevc `request' inference(auto) `limited'
assert "`e(inference_variance_fit)'"=="repeat_measurement"
assert "`e(inference_split_reason)'"=="" & "`e(inference_auto_reason)'"==""

tempfile shown
global FEVC_DEFAULT_INFERENCE "split_first"
quietly log using `"`shown'"', text replace name(_split_memory)
fevc `request' inference(auto) `limited'
quietly log close _split_memory
macro drop FEVC_DEFAULT_INFERENCE
assert "`e(inference_variance_fit)'"=="repeat_measurement"
assert "`e(inference_split_reason)'"=="split-sample standard errors need more memory than memory_gib() allows"
assert "`e(inference_auto_reason)'"==""
mata: _l = cat(st_local("shown"))
mata: assert(!any(strpos(_l, "could not compute the requested decomposition")))
mata: assert(any(strpos(_l, "Note: split-sample standard errors need more memory than memory_gib() allows.")))

quietly log using `"`shown'"', text replace name(_split_memory)
fevc `request' inference(split) `limited'
quietly log close _split_memory
assert "`e(inference_variance_fit)'"==""
assert "`e(inference_auto_reason)'"=="the calculation that carried them needs more memory than memory_gib() allows"
mata: _l = cat(st_local("shown"))
mata: assert(!any(strpos(_l, "could not compute the requested decomposition")))
mata: assert(any(strpos(_l, "Note: the standard errors need more memory than memory_gib() allows.")))
mata: mata drop _l

set processors `caller_processors'
global FEVC_DEFAULT_INFERENCE "`caller_setting'"
di as result "PASS test_split_memory.do"
