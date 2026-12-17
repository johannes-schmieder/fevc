* inference(split) (development): split-sample standard errors (KSS 2020)
* without a variance model on the native pass, with one interval per
* component by the rule of inference(auto). With a plugin that carries
* them: standard errors on a two-way panel of movers and stayers, with and
* without i.year controls, point estimates equal to inference(none) and
* inference(auto), the leading directions and the intervals, a panel of two
* firm groups joined by few movers where a component gets the q = 1
* interval, and estat inference. Every request it cannot carry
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
    if r(component_split_api)==2 local native 1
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

* The leading directions and the intervals, posted as after inference(auto).
program define _split_regime_check
    tempname table lead ci
    matrix `table' = e(inference_intervals)
    matrix `lead' = e(inference_leading)
    matrix `ci' = e(component_inference)
    assert rowsof(`table')==4 & colsof(`table')==16
    assert rowsof(`lead')==4 & colsof(`lead')==28
    assert "`e(inference_leading_request)'"=="auto"
    local q1 0
    forvalues t = 1/4 {
        local regime = `table'[`t',7]
        assert inlist(`regime',0,1)
        assert inlist(`lead'[`t',1],0,1,2,3) & inlist(`lead'[`t',2],0,1)
        assert `lead'[`t',3]>=1
        assert `table'[`t',8]<=`table'[`t',9]
        if `regime'==0 {
            assert `table'[`t',8]==`table'[`t',3] & `table'[`t',9]==`table'[`t',4]
            assert `table'[`t',3]<`table'[`t',1] & `table'[`t',1]<`table'[`t',4]
        }
        else {
            assert `t'<4 & `lead'[`t',1]==0
            assert `table'[`t',8]==`table'[`t',5] & `table'[`t',9]==`table'[`t',6]
            local ++q1
        }
        assert reldif(`table'[`t',1],`ci'[`t',1])<1e-12
    }
    assert e(inference_q1_components)==`q1'
    assert e(inference_joint_posted)==(`q1'==0)
    capture confirm matrix e(V)
    assert (_rc==0)==(`q1'==0)
    assert "`e(status)'"==cond(`q1'>0,"FEVC_SPLIT_SAMPLE_Q1","FEVC_SPLIT_SAMPLE_SE")
    assert e(inference_leading_steps)>=4
end

program define _split_check
    args point
    assert "`e(inference)'"=="split" & "`e(inference_variance_fit)'"=="split_sample"
    assert "`e(inference_model)'"=="split_sample" & "`e(backend_selected)'"=="rust"
    assert "`e(deletion)'"=="match"
    tempname b ci V panel design
    matrix `b' = e(b)
    display "split versus none: " mreldif(`b',`point')
    assert mreldif(`b',`point')<1e-10
    matrix `ci' = e(component_inference)
    matrix `panel' = e(split_panel)
    matrix `design' = e(split_panel_design)
    assert rowsof(`panel')==4 & colsof(`panel')==8
    assert rowsof(`design')==1 & colsof(`design')==15
    forvalues t = 1/4 {
        assert `ci'[`t',2]>0 & !missing(`ci'[`t',2])
        assert inlist(`panel'[`t',7],0,1,2)
        assert `panel'[`t',8]>=0
        assert `ci'[`t',3]<`ci'[`t',1] & `ci'[`t',1]<`ci'[`t',4]
    }
    _split_regime_check
    capture confirm matrix e(V)
    if !_rc {
        matrix `V' = e(V)
        assert rowsof(`V')==4 & colsof(`V')==4
        forvalues t = 1/4 {
            assert reldif(`ci'[`t',2]^2,`V'[`t',`t'])<1e-12
        }
    }
    assert e(inference_draws)==8 & e(inference_simulations)==32
    assert e(inference_offset_pass_solves)>=0
    * Mover units and stayers of the pair frame.
    assert `design'[1,6]>0 & `design'[1,9]>0
    * Solves for exact rows of the kernel: four for each unit (two units for
    * each of at most 16 edges, and the eight with the largest part in the
    * noise of the draws), three for the centering and four more for that
    * of the remainders of the leading directions.
    assert inrange(`design'[1,15],4*8+7,4*40+7) & mod(`design'[1,15],4)==3
    display "solves for exact rows of the kernel: " `design'[1,15]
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
        matrix `first' = e(inference_intervals)
        quietly fevc log_wage `controls', `common' inference(split)
        matrix `again' = e(inference_intervals)
        assert mreldif(`again',`first')==0
        * Few projections: units get exact kernel entries, four solves for
        * each, which the receipts of the command must account for. The
        * offset pass of a model with controls keeps its two per projection.
        quietly fevc log_wage `controls', `common' inference(split) probes(20)
        assert "`e(inference)'"=="split" & e(inference_computed_targets)==4
        tempname design
        matrix `design' = e(split_panel_design)
        display "probes(20): solves for exact rows of the kernel " `design'[1,15]
        assert `design'[1,15]>4*8+7 & `design'[1,15]<=4*40+7
        assert e(inference_offset_pass_solves)==cond("`controls'"=="",0,2*20)
        fevc__display
        estat inference
    }
    * An explicit native route and stayers(movers).
    quietly fevc log_wage, `common' inference(none) stayers(movers)
    matrix point_movers = e(b)
    quietly fevc log_wage, `common' inference(split) stayers(movers) ///
        backend(rust) algorithm(jla) inferencedraws(16)
    assert inlist("`e(status)'","FEVC_SPLIT_SAMPLE_SE","FEVC_SPLIT_SAMPLE_Q1")
    _split_regime_check
    matrix split_movers = e(b)
    assert mreldif(split_movers,point_movers)<1e-10 & e(inference_draws)==16
    assert el(e(split_panel_design),1,9)==0

    * Two groups of 12 firms joined by four movers: the firm variance and the
    * covariance rest on the few links, and at least one component gets the
    * q = 1 interval.
    preserve
    clear
    set seed 917
    set obs 2400
    generate long worker_id = ceil(_n/4)
    bysort worker_id: generate byte year = _n
    generate byte group = worker_id>300
    generate int base = 1+mod(worker_id*7,12)+12*group
    generate int other = 1+mod(worker_id*7+1+mod(worker_id,5),12)+12*group
    generate long firm_id = cond(year<=2,base,other)
    * The four links between the groups.
    replace firm_id = 13+mod(worker_id,12) if inlist(worker_id,1,2,3,4) & year>2
    bysort firm_id: generate double firm_fe = 2*rnormal() if _n==1
    by firm_id: replace firm_fe = firm_fe[1]
    replace firm_fe = firm_fe+3*(firm_id>12)
    bysort worker_id: generate double worker_fe = rnormal() if _n==1
    by worker_id: replace worker_fe = worker_fe[1]
    generate double log_wage = worker_fe+firm_fe+rnormal()
    quietly fevc log_wage, worker(worker_id) firm(firm_id) inferenceseed(4711) ///
        inference(split) nodisplay
    _split_regime_check
    assert e(inference_q1_components)>=1
    fevc__display
    estat inference
    restore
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
