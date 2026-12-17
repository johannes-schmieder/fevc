* inference(split) (development): split-sample standard errors (KSS 2020)
* without a variance model on the native pass. With a plugin that carries
* them: standard errors on a two-way panel of movers and stayers, with and
* without i.year controls, point estimates equal to inference(none) and
* inference(auto), and estat inference. Every request it cannot carry
* (weights, deletion(observation), backend(mata), targetweight(),
* deletionid()) and a plugin that predates them give the point estimates and
* a one-line reason, never another kind of standard error.
* Arguments: the package folder, and optionally a folder that holds a
* development plugin (fevc_rust_macos_arm64.plugin or its platform
* counterpart), which is then found before the package's own.
version 15.0
clear all
set more off
set varabbrev off
args pkgroot plugindir
if `"`pkgroot'"'=="" local pkgroot `"`c(pwd)'/fevc"'
adopath ++ `"`pkgroot'"'
if `"`plugindir'"'!="" adopath ++ `"`plugindir'"'
local caller_setting "$FEVC_DEFAULT_INFERENCE"
global FEVC_DEFAULT_INFERENCE ""

local native 0
capture quietly fevc_rust probe
if !_rc {
    if r(component_split_api)==1 local native 1
}

* Movers: the ex2 panel (200 workers, three jobs of two years each). Stayers:
* 120 workers with four observations at one firm, two in each year.
fevc, simulate_data(ex2) clear
generate int year = period
local movers = _N
set seed 20261216
set obs `=`movers'+480'
replace worker_id = 1000+ceil((_n-`movers')/4) in `=`movers'+1'/l
replace year = mod(_n-`movers'-1,2)+1 in `=`movers'+1'/l
replace firm_id = mod(worker_id,61)+1 in `=`movers'+1'/l
replace log_wage = 2+.5*rnormal()+.1*firm_id/61+3*rnormal() in `=`movers'+1'/l
replace match_id = worker_id*10 in `=`movers'+1'/l
generate long fw = 1+mod(_n,2)
generate double tw = 1+mod(_n,3)/4
local common worker(worker_id) firm(firm_id) inferenceseed(4711) nodisplay

program define _split_point_only
    args fragment
    assert "`e(status)'"=="KSS_POINT_ESTIMATES_ONLY"
    assert e(inference_auto)==1 & "`e(inference_request)'"=="split"
    assert strpos(`"`e(inference_auto_reason)'"',"`fragment'")>0
    capture confirm matrix e(V)
    assert _rc
    capture confirm matrix e(component_inference)
    assert _rc
    capture confirm matrix e(split_panel)
    assert _rc
    assert "`e(inference_variance_fit)'"==""
end

program define _split_check
    args point
    assert "`e(status)'"=="FEVC_SPLIT_SAMPLE_SE"
    assert "`e(inference)'"=="split" & "`e(inference_variance_fit)'"=="split_sample"
    assert "`e(inference_model)'"=="split_sample" & "`e(backend_selected)'"=="rust"
    assert "`e(deletion)'"=="match"
    tempname b ci V panel design
    matrix `b' = e(b)
    display "split versus none: " mreldif(`b',`point')
    assert mreldif(`b',`point')<1e-10
    matrix `ci' = e(component_inference)
    matrix `V' = e(V)
    matrix `panel' = e(split_panel)
    matrix `design' = e(split_panel_design)
    assert rowsof(`V')==4 & colsof(`V')==4
    assert rowsof(`panel')==4 & colsof(`panel')==8
    assert rowsof(`design')==1 & colsof(`design')==14
    forvalues t = 1/4 {
        assert `ci'[`t',2]>0 & !missing(`ci'[`t',2])
        assert reldif(`ci'[`t',2]^2,`V'[`t',`t'])<1e-12
        assert inlist(`panel'[`t',7],0,1,2)
        assert `panel'[`t',8]>=0
        assert `ci'[`t',3]<`ci'[`t',1] & `ci'[`t',1]<`ci'[`t',4]
    }
    assert e(inference_joint_posted)==1
    assert e(inference_draws)==8 & e(inference_simulations)==32
    assert e(inference_offset_pass_solves)>=0
    * Mover units and stayers of the pair frame.
    assert `design'[1,6]>0 & `design'[1,9]>0
    assert e(inference_stayer_units)>0
    quietly fevc_rust snapshot
    assert r(state)==0 & r(handle)==0
end

if `native' {
    foreach controls in "" "i.year" {
        quietly fevc log_wage `controls', `common' inference(none)
        tempname point
        matrix `point' = e(b)
        quietly fevc log_wage `controls', `common' inference(auto)
        tempname b auto
        matrix `b' = e(b)
        display "auto versus none: " mreldif(`b',`point')
        assert mreldif(`b',`point')<1e-10
        matrix `auto' = e(b)
        quietly fevc log_wage `controls', `common' inference(split)
        _split_check `point'
        * inference(auto) and inference(split) run the same point route.
        matrix `b' = e(b)
        assert mreldif(`b',`auto')==0
        if "`controls'"!="" assert e(controls_count)>0
        * The table, the line under it, and estat inference.
        fevc__display
        estat inference
        * The same request twice gives the same numbers.
        tempname first again
        matrix `first' = e(V)
        quietly fevc log_wage `controls', `common' inference(split)
        matrix `again' = e(V)
        assert mreldif(`again',`first')==0
    }
    * An explicit native route and stayers(movers).
    quietly fevc log_wage, `common' inference(none) stayers(movers)
    matrix point_movers = e(b)
    quietly fevc log_wage, `common' inference(split) stayers(movers) ///
        backend(rust) algorithm(jla) inferencedraws(16)
    assert "`e(status)'"=="FEVC_SPLIT_SAMPLE_SE"
    matrix split_movers = e(b)
    assert mreldif(split_movers,point_movers)<1e-10 & e(inference_draws)==16
    assert el(e(split_panel_design),1,9)==0
}
else {
    * A plugin that predates them, or none at all.
    quietly fevc log_wage, `common' inference(split)
    assert "`e(status)'"=="KSS_POINT_ESTIMATES_ONLY"
    assert e(inference_auto)==1 & "`e(inference_request)'"=="split"
    assert strpos(`"`e(inference_auto_reason)'"',"predates")>0 | ///
        strpos(`"`e(inference_auto_reason)'"',"not available")>0
}

* Requests it cannot carry: point estimates and the reason.
quietly fevc log_wage [fw=fw], `common' inference(split)
_split_point_only "weights"
quietly fevc log_wage, `common' inference(split) deletion(observation)
_split_point_only "deletion(match)"
quietly fevc log_wage, `common' inference(split) backend(mata)
_split_point_only "native backend"
quietly fevc log_wage, `common' inference(split) targetweight(tw)
_split_point_only "targetweight()"
quietly fevc log_wage, `common' inference(split) deletionid(match_id)
_split_point_only "deletionid()"
fevc__display
estat inference
* The draws come in pairs; inferencemodel() names the default's model.
capture fevc log_wage, `common' inference(split) inferencedraws(9)
assert _rc==198
capture fevc log_wage, `common' inference(split) inferencemodel(repeat_measurement)
assert _rc==198

global FEVC_DEFAULT_INFERENCE "`caller_setting'"
display "PASS test_split_inference.do native=`native'"
