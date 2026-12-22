version 15.0
clear all
* Written for the point-only default: its checks are of point estimates.
* It sets the switch itself and gives the caller's setting back at its
* end and at every early exit.
local caller_inference_default "$FEVC_DEFAULT_INFERENCE"
global FEVC_DEFAULT_INFERENCE "none"
set more off
set varabbrev off
args package_dir
if `"`package_dir'"' == "" local package_dir "`c(pwd)'/fevc"
adopath ++ `"`package_dir'"'
set obs 480
gen long worker = ceil(_n/3)
gen byte period = mod(_n-1,3)
gen long firm = mod(worker-1+period*(1+floor((worker-1)/16)),16)+1
gen double y = worker/23 + firm/11 + mod(_n,13)/17
local original_rng `"`c(rngstate)'"'
foreach backend in rust mata {
    fevc y, worker(worker) firm(firm) stayers(movers) backend(`backend') ///
        engine(generic) preconditioner(diagonal) batch(auto) probes(40) nodisplay
    assert e(memory_budget_supplied)==0 & missing(e(memory_gib))
    assert `"`e(memory_check)'"'=="warn"
    assert e(memory_forecast_bytes)>0 & e(memory_forecast_bytes)<.
    matrix baseline = e(results)
    local baseline_batch = e(batch)
    foreach policy in warn error off {
        fevc y, worker(worker) firm(firm) stayers(movers) backend(`backend') ///
            engine(generic) preconditioner(diagonal) batch(auto) probes(40) ///
            memorycheck(`policy') nodisplay
        assert e(memory_budget_supplied)==0 & missing(e(memory_gib))
        assert e(batch)==`baseline_batch'
        matrix replay = e(results)
        mata: assert(max(abs(st_matrix("baseline")-st_matrix("replay"))) < 1e-10)
    }
    foreach policy in warn off {
        fevc y, worker(worker) firm(firm) stayers(movers) backend(`backend') ///
            engine(generic) preconditioner(diagonal) batch(8) probes(40) ///
            memory_gib(.000001) memorycheck(`policy') nodisplay
        assert e(memory_budget_supplied)==1 & e(batch)==8
        assert e(memory_forecast_bytes)>e(memory_gib)*1024^3
    }
    fevc y, worker(worker) firm(firm) stayers(movers) backend(`backend') ///
        engine(generic) preconditioner(cmg) batch(8) probes(40) ///
        memory_gib(.000001) memorycheck(off) nodisplay
    assert e(batch)==8 & "`e(preconditioner_selected)'"=="CMG"
    capture fevc y, worker(worker) firm(firm) stayers(movers) backend(`backend') ///
        engine(generic) preconditioner(diagonal) batch(8) probes(40) ///
        memory_gib(.000001) memorycheck(error) nodisplay
    assert _rc!=0
    assert `"`c(rngstate)'"' == `"`original_rng'"'
    fevc y, worker(worker) firm(firm) stayers(movers) backend(`backend') ///
        algorithm(exact) nodisplay
    assert e(memory_budget_supplied)==0 & e(memory_forecast_bytes)>0
    capture fevc y, worker(worker) firm(firm) stayers(movers) backend(`backend') ///
        algorithm(exact) memory_gib(.000001) memorycheck(error) nodisplay
    assert _rc!=0
}
gen long observation_key = _n
foreach policy in warn off {
    fevc y, worker(worker) firm(firm) stayers(movers) backend(rust) ///
        rng(counter_v1) algorithm(jla) engine(auto) preconditioner(auto) ///
        probeorder(observation_key) batch(auto) probes(40) ///
        memory_gib(.0001) memorycheck(`policy') nodisplay
    assert "`e(cmg_backend)'"=="CMG_FULL_V2"
    assert e(memory_forecast_bytes)>e(memory_gib)*1024^3
    assert e(memory_admission_forecast_bytes)>=e(memory_forecast_bytes)
}
foreach invalid in 0 -1 . garbage {
    capture fevc y, worker(worker) firm(firm) memory_gib(`invalid') nodisplay
    assert _rc==198
}
assert "$VCKSS_MEMORY_ACTIVE"=="" & "$VCKSS_MEMORY_PRESENT"==""
assert `"`c(rngstate)'"' == `"`original_rng'"'
quietly fevc_rust snapshot
assert r(state)==0 & r(handle)==0
* --- Under the default inference ---------------------------------------
* An explicit batch(8) with a tiny memory_gib() under memorycheck(warn)
* and memorycheck(off) on the native backend. Under the default the same
* calls carry standard errors. inference(auto), named so that the switch
* above does not apply, must return the point estimates and either standard
* errors or the reason it has none. inference(split) must return
* split-sample standard errors: the pass keeps its solver calls within the
* capacity that the budget leaves the solver. A plugin without them gives
* the reason.
capture quietly fevc_rust probe
local native_split = _rc==0
if `native_split' local native_split = r(component_split_api)==14
foreach inference in auto split {
    foreach policy in warn off {
        capture noisily fevc y, worker(worker) firm(firm) stayers(movers) backend(rust) ///
            engine(generic) preconditioner(diagonal) batch(8) probes(40) ///
            memory_gib(.000001) memorycheck(`policy') inference(`inference') nodisplay
        assert _rc==0
        confirm matrix e(kss)
        if `native_split' & "`inference'"=="split" {
            confirm matrix e(component_inference)
            assert "`e(inference_model)'"=="split_sample"
            assert "`e(inference_auto_reason)'"=="" & "`e(inference_split_reason)'"==""
        }
        else if "`e(inference_variance_fit)'"!="" confirm matrix e(component_inference)
        else assert `"`e(inference_auto_reason)'"'!=""
    }
}
global FEVC_DEFAULT_INFERENCE "`caller_inference_default'"
di "FEVC MEMORY POLICY PASS"
