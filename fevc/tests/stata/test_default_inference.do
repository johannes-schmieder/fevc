* The command's own default, inference(auto): repeat-measurement standard
* errors and one interval per component, exactly the numbers of
* inference(model), with no reason about split-sample standard errors, as in
* 0.6.1. inference(split) asks for split-sample standard errors strictly.
*
* The test switch FEVC_DEFAULT_INFERENCE=split_first turns on the routing of
* December 18, 2026, which is kept behind it so that the default can be
* switched in one place: inference(auto) then reports split-sample standard
* errors where the request carries them (natively, match deletion, no
* weights, targetweight(), deletionid() or project(), an even
* inferencedraws() of at least 4 and no inferencemodel()) and
* repeat-measurement standard errors otherwise, with the reason in
* e(inference_split_reason) and exactly the numbers of inference(model). An
* attempt with split-sample standard errors that stops is followed by one
* with repeat-measurement ones, and that by one without standard errors;
* inference(split) goes straight to the last. Most of this file checks that
* routing. The switch values none (point estimates) and model change only an
* omitted inference(). The checks name inference(auto), so they run under
* either of those; a process started with none or model in its environment
* cannot see the plain default, and the final line says whether it was
* checked.
version 15.0
clear all
set more off
set varabbrev off
args pkgroot
if `"`pkgroot'"'=="" local pkgroot `"`c(pwd)'/fevc"'
adopath ++ `"`pkgroot'"'
* A suite may have set the switch as a global; it gets it back.
local caller_setting "$FEVC_DEFAULT_INFERENCE"
local environment = lower(strtrim(`"`: environment FEVC_DEFAULT_INFERENCE'"'))

* What the installed plugin carries: the repeat-measurement method, and the
* split-sample standard errors that inference(auto) prefers under split_first.
local native 0
local native_split 0
capture quietly fevc_rust probe
if !_rc {
    if r(component_repeat_api)==1 & r(component_mixed_api)==1 local native 1
    if `native' & r(component_split_api)==15 local native_split 1
}

fevc, simulate_data(ex2) clear
generate double x1 = sin(_n*.37)+.2*firm_id/61
generate long fw = 1+mod(_n,2)
generate double tw = 1+mod(_n,3)/4
egen long job_id = group(worker_id firm_id)
generate double order = mod(_n*7919,1201)
local request worker(worker_id) firm(firm_id) nodisplay

* Two fits with the same numbers, element by element, the same status and the
* same method.
program define _same_save
    foreach name in b V kss results component_inference inference_intervals ///
        inference_leading inference_repeat split_panel component_inference_receipt {
        capture matrix drop same_`name'
        // A missing e() matrix would otherwise be copied as one missing value.
        capture confirm matrix e(`name')
        if !_rc matrix same_`name' = e(`name')
    }
    global DI_SAME_STATUS "`e(status)'"
    global DI_SAME_MODEL "`e(inference_model)'"
end
program define _same_check
    assert "`e(status)'"=="$DI_SAME_STATUS" & "`e(inference_model)'"=="$DI_SAME_MODEL"
    tempname A
    foreach name in b V kss results component_inference inference_intervals ///
        inference_leading inference_repeat split_panel component_inference_receipt {
        capture confirm matrix same_`name'
        local saved = (_rc==0)
        capture confirm matrix e(`name')
        assert `saved'==(_rc==0)
        if !`saved' continue
        matrix `A' = e(`name')
        assert rowsof(`A')==rowsof(same_`name') & colsof(`A')==colsof(same_`name')
        forvalues i = 1/`=rowsof(`A')' {
            forvalues j = 1/`=colsof(`A')' {
                assert `A'[`i',`j']==same_`name'[`i',`j']
            }
        }
    }
end

* --- the switch ----------------------------------------------------------------
* none: point estimates only, nothing of the pass.
global FEVC_DEFAULT_INFERENCE "none"
quietly fevc log_wage x1, `request'
assert "`e(status)'"=="KSS_POINT_ESTIMATES_ONLY"
capture confirm matrix e(V)
assert _rc
capture confirm matrix e(inference_intervals)
assert _rc
capture confirm scalar e(inference_auto)
assert _rc
assert "`e(inference_request)'"=="" & "`e(inference_split_reason)'"==""
* model: the plain command is inference(model). none in the environment wins.
quietly fevc log_wage x1, `request' inference(model)
assert "`e(inference_request)'"=="model" & "`e(inference_split_reason)'"==""
assert "`e(inference_model)'"=="repeat_measurement" & e(inference_auto)==1
_same_save
global FEVC_DEFAULT_INFERENCE "model"
quietly fevc log_wage x1, `request'
if "`environment'"=="none" assert "`e(status)'"=="KSS_POINT_ESTIMATES_ONLY"
else {
    _same_check
    assert "`e(inference_request)'"=="model" & e(inference_auto)==1
}
* A request by name does not read the switch.
quietly fevc log_wage x1, `request' inference(none)
assert "`e(status)'"=="KSS_POINT_ESTIMATES_ONLY"
capture confirm scalar e(inference_auto)
assert _rc
global FEVC_DEFAULT_INFERENCE ""

* --- one variance model ----------------------------------------------------------
* inference(highrank) and inference(q1) without inferencemodel() give exactly
* the numbers of the request that names the model, whatever the switch says;
* so does inference(model).
foreach backend in mata rust {
    if "`backend'"=="rust" & !`native' continue
    foreach inference in highrank q1 model {
        quietly fevc log_wage x1, `request' backend(`backend') ///
            deletion(observation) inference(`inference') ///
            inferencemodel(repeat_measurement)
        _same_save
        quietly fevc log_wage x1, `request' backend(`backend') ///
            deletion(observation) inference(`inference')
        _same_check
        assert "`e(inference_model)'"=="repeat_measurement"
        assert "`e(backend_selected)'"=="`backend'"
        if "`inference'"=="model" assert e(inference_auto)==1
        else {
            capture confirm scalar e(inference_auto)
            assert _rc
            assert "`e(inference_request)'"==""
        }
    }
}

* --- inference(auto) without split_first ---------------------------------------------
* The default of the package: inference(model), number for number, with the
* request recorded as auto and no reason about split-sample standard errors,
* on requests that split-sample standard errors carry and on one they do not.
foreach options in "" "deletion(observation)" "[fw=fw]" {
    local weight ""
    local rest "`options'"
    if substr("`options'",1,1)=="[" {
        local weight "`options'"
        local rest ""
    }
    quietly fevc log_wage x1 `weight', `request' `rest' inference(model)
    _same_save
    quietly fevc log_wage x1 `weight', `request' `rest' inference(auto)
    _same_check
    assert "`e(inference_request)'"=="auto" & e(inference_auto)==1
    assert "`e(inference_split_reason)'"=="" & "`e(inference_auto_reason)'"==""
    assert "`e(inference_model)'"=="repeat_measurement"
    assert "`e(inference_variance_fit)'"=="repeat_measurement"
    capture confirm matrix e(split_panel)
    assert _rc
}

* --- inference(auto) under split_first ----------------------------------------------
global FEVC_DEFAULT_INFERENCE "split_first"
* One interval per component, of either method.
program define _interval_check
    tempname table b
    matrix `table' = e(inference_intervals)
    matrix `b' = e(b)
    assert rowsof(`table')==4 & colsof(`table')==16
    forvalues j = 1/4 {
        assert inlist(`table'[`j',7],0,1) & `table'[`j',8]<`table'[`j',9]
        if `table'[`j',7]==0 assert `table'[`j',8]<`b'[1,`j'] & `b'[1,`j']<`table'[`j',9]
    }
    assert "`e(inference_leading_request)'"=="auto" & e(inference_share_threshold)==.1
    * The joint covariance is posted exactly when every interval is normal, and
    * never with split-sample standard errors.
    local posted = e(inference_q1_components)==0 & "`e(inference_model)'"!="split_sample"
    capture confirm matrix e(V)
    assert (_rc==0)==`posted'
    assert e(inference_joint_posted)==`posted'
end
* Split-sample standard errors: nothing to explain.
program define _auto_split_check
    assert "`e(inference_request)'"=="auto" & e(inference_auto)==1
    assert "`e(inference_auto_reason)'"=="" & "`e(inference_split_reason)'"==""
    assert "`e(inference_model)'"=="split_sample"
    assert "`e(inference_variance_fit)'"=="split_sample" & "`e(inference)'"=="split"
    assert "`e(backend_selected)'"=="rust"
    assert inlist("`e(status)'","FEVC_SPLIT_SAMPLE_SE","FEVC_SPLIT_SAMPLE_Q1")
    confirm matrix e(split_panel)
    _interval_check
end
* Repeat-measurement standard errors and the reason; argument: a part of it.
program define _auto_model_check
    args fragment
    assert "`e(inference_request)'"=="auto" & e(inference_auto)==1
    assert "`e(inference_auto_reason)'"==""
    assert strpos(`"`e(inference_split_reason)'"',`"`fragment'"')>0
    assert "`e(inference_model)'"=="repeat_measurement"
    assert "`e(inference_variance_fit)'"=="repeat_measurement" & "`e(inference)'"=="highrank"
    assert substr("`e(status)'",1,24)=="FEVC_REPEAT_MEASUREMENT_"
    capture confirm matrix e(split_panel)
    assert _rc
    _interval_check
end
* A request that split-sample standard errors do not carry: inference(auto)
* is inference(model), number for number, and says why. Arguments: a part of
* the reason, then the command up to its last option.
program define _auto_equals_model
    gettoken fragment 0 : 0
    quietly fevc `0' inference(model)
    assert "`e(inference_request)'"=="model" & "`e(inference_split_reason)'"==""
    _same_save
    quietly fevc `0' inference(auto)
    _auto_model_check `"`fragment'"'
    _same_check
end
* Whether a logged line is a text.
program define _note_shown
    args notes text
    tempname fh
    local found 0
    file open `fh' using `"`notes'"', read text
    file read `fh' line
    while r(eof)==0 {
        if `"`macval(line)'"'==`"`text'"' local found 1
        file read `fh' line
    }
    file close `fh'
    assert `found'
end
* No global of an attempt outlives the command.
program define _globals_clean
    foreach key in ATTACHED SUPPRESS SUPPRESS_REASON PHASE SPLIT_ATTACHED ///
        SPLIT_SUPPRESS SPLIT_SUPPRESS_REASON AUTO AUTO_REASON SPLIT REQUEST ///
        SPLIT_REASON {
        assert `"${VCKSS_SE_`key'}"'==""
    }
end

* A native match-deletion request, with and without the backend named.
foreach backend in "" "backend(rust)" {
    if "`backend'"!="" & !`native' continue
    quietly fevc log_wage x1, `request' `backend' inference(auto)
    if `native_split' {
        _auto_split_check
        * One control: its estimation enters the standard errors.
        assert e(inference_nuisance_omitted)==0
    }
    else {
        * No plugin, or one that predates them: the other method, on Mata or
        * natively.
        _auto_model_check "split-sample standard errors need"
        assert strpos("`e(inference_split_reason)'","not available") | ///
            strpos("`e(inference_split_reason)'","predates")
    }
    _globals_clean
}
* So does engine(generic) with either preconditioner and an automatic batch,
* whose component batch receipt declares no Gram width under either method.
if `native' {
    foreach inference in auto model {
        foreach solver in diagonal cmg {
            quietly fevc log_wage x1, `request' backend(rust) engine(generic) ///
                preconditioner(`solver') inference(`inference')
            if "`inference'"=="auto" & `native_split' _auto_split_check
            else assert "`e(inference_model)'"=="repeat_measurement"
            assert el(e(rust_component_batch_receipt),1,colnumb(e(rust_component_batch_receipt),"declared_gram"))==0
            assert el(e(rust_component_batch_receipt),1,colnumb(e(rust_component_batch_receipt),"gram"))==0
            quietly fevc_rust snapshot
            assert r(state)==0 & r(handle)==0
        }
    }
}
* Every kind of request that split-sample standard errors do not carry.
_auto_equals_model "do not support weights" log_wage x1 [fw=fw], `request'
_auto_equals_model "do not support targetweight()" log_wage x1, `request' targetweight(tw)
_auto_equals_model "do not support deletionid()" log_wage x1, `request' deletionid(job_id)
* Under deletion(observation) split-sample standard errors need every mover
* match to have one observation; the workers here have jobs of two years.
* With a plugin that carries them the check runs on the data, before any
* native call, and inference(auto) is inference(model) in the same attempt.
if `native_split' {
    _auto_equals_model "under deletion(observation) need every mover match to have one observation" ///
        log_wage x1, `request' deletion(observation)
}
else _auto_equals_model "split-sample standard errors need" log_wage x1, `request' deletion(observation)
* nuisance(fixedoffset) under deletion(observation) carries no standard
* errors of either method; the reason for the split-sample ones names it.
quietly fevc log_wage x1, `request' deletion(observation) nuisance(fixedoffset)
assert "`e(inference_request)'"=="auto" & "`e(status)'"=="KSS_POINT_ESTIMATES_ONLY"
assert "`e(inference_split_reason)'"=="split-sample standard errors under deletion(observation) need nuisance(joint)"
_auto_equals_model "need the native backend" log_wage x1, `request' backend(mata)
_auto_equals_model "do not support rng(stata)" log_wage x1, `request' rng(stata)
foreach draws in 2 9 {
    _auto_equals_model "need an even inferencedraws() of at least 4" log_wage x1, ///
        `request' inferencedraws(`draws')
}
* inferencemodel() names the variance model and so selects the method.
quietly fevc log_wage x1, `request' inference(model)
_same_save
quietly fevc log_wage x1, `request' inference(auto) inferencemodel(repeat_measurement)
_auto_model_check "inferencemodel(repeat_measurement) was specified"
assert "`e(inference_split_reason)'"=="inferencemodel(repeat_measurement) was specified"
_same_check
* With project() neither method is carried: point estimates and both reasons.
generate double firm_x = mod(firm_id,5)
quietly fevc log_wage, `request' project(firm_x) projecteffect(firm) inference(auto)
assert "`e(status)'"=="KSS_PROJECTION_INFERENCE" & e(inference_auto)==1
assert "`e(inference_request)'"=="auto" & "`e(inference_auto_reason)'"!=""
assert strpos("`e(inference_split_reason)'","split-sample standard errors")==1
capture confirm matrix e(inference_intervals)
assert _rc
_globals_clean

if `native' {
    * The plugin as the route sees it, replaced for one call each: no plugin,
    * and a plugin that predates split-sample standard errors. The request
    * still runs natively, with the repeat-measurement method.
    quietly fevc log_wage x1, `request' inference(model)
    _same_save
    capture program drop fevc__rust_public_call
    program define fevc__rust_public_call, rclass
        version 15.0
        gettoken command rest : 0
        if "`command'"=="probe" exit 601
        fevc_rust `command' `rest'
        return add
    end
    quietly fevc log_wage x1, `request' inference(auto)
    _auto_model_check "need the native plugin, which is not available"
    _same_check
    program drop fevc__rust_public_call
    * The same, and the attachment of the pass fails as well: the rerun
    * without standard errors still records why the other method was not used.
    program define fevc__rust_public_call, rclass
        version 15.0
        gettoken command rest : 0
        if "`command'"=="probe" exit 601
        if substr("`command'",1,16)=="augmentcomponent" {
            gettoken handle rest : rest, parse(" ,")
            fevc_rust `command' 2147483647 `rest'
            exit 498
        }
        fevc_rust `command' `rest'
        return add
    end
    capture noisily fevc log_wage x1, `request' inference(auto)
    assert _rc==0 & "`e(status)'"=="KSS_POINT_ESTIMATES_ONLY"
    assert "`e(inference_request)'"=="auto"
    assert "`e(inference_split_reason)'"=="split-sample standard errors need the native plugin, which is not available"
    assert "`e(inference_auto_reason)'"=="the calculation that carried them stopped (STALE_CONTEXT)"
    program drop fevc__rust_public_call
    quietly fevc_rust snapshot
    assert r(state)==0 & r(handle)==0
    _globals_clean
    program define fevc__rust_public_call, rclass
        version 15.0
        gettoken command rest : 0
        fevc_rust `command' `rest'
        return add
        if "`command'"=="probe" return scalar component_split_api = 0
    end
    quietly fevc log_wage x1, `request' inference(auto)
    _auto_model_check "need a newer native plugin; the installed one predates them"
    _same_check
    program drop fevc__rust_public_call
}

if `native_split' {
    * --- an attempt with split-sample standard errors that stops ------------
    * The attachment of the split-sample pass fails natively on an injected
    * stale handle; the attachment of the repeat-measurement pass goes
    * through unless DI_STOP_ALL is set. inference(auto) runs once more with
    * repeat-measurement standard errors and records the reason;
    * inference(split) runs once more without standard errors.
    quietly fevc log_wage x1, `request' inference(none)
    matrix point_b = e(b)
    quietly fevc log_wage x1, `request' inference(model)
    _same_save
    capture program drop fevc__rust_public_call
    program define fevc__rust_public_call, rclass
        version 15.0
        gettoken command rest : 0
        if substr("`command'",1,16)=="augmentcomponent" & ///
            (strpos(`"`rest'"',"model(split_sample") |"$DI_STOP_ALL"=="1") {
            gettoken handle rest : rest, parse(" ,")
            fevc_rust `command' 2147483647 `rest'
            exit 498
        }
        fevc_rust `command' `rest'
        return add
    end
    local caller_linesize = c(linesize)
    set linesize 120
    tempfile notes
    quietly log using `"`notes'"', text replace name(_default_notes)
    capture noisily fevc log_wage x1, `request' inference(auto)
    local rc = _rc
    quietly log close _default_notes
    assert `rc'==0
    _auto_model_check "the run with split-sample standard errors stopped"
    assert "`e(inference_split_reason)'"=="the run with split-sample standard errors stopped (STALE_CONTEXT)"
    _same_check
    _note_shown `"`notes'"' "Note: the run with split-sample standard errors stopped (STALE_CONTEXT)."
    _note_shown `"`notes'"' "      Estimating once more with repeat-measurement standard errors."
    _globals_clean
    quietly fevc_rust snapshot
    assert r(state)==0 & r(handle)==0
    * inference(split) is strict: point estimates, never the other method.
    quietly log using `"`notes'"', text replace name(_default_notes)
    capture noisily fevc log_wage x1, `request' inference(split)
    local rc = _rc
    quietly log close _default_notes
    assert `rc'==0 & "`e(status)'"=="KSS_POINT_ESTIMATES_ONLY"
    assert "`e(inference_request)'"=="split" & "`e(inference_split_reason)'"==""
    assert "`e(inference_auto_reason)'"=="the calculation that carried them stopped (STALE_CONTEXT)"
    assert "`e(inference_variance_fit)'"==""
    _note_shown `"`notes'"' "Note: the run with standard errors stopped (STALE_CONTEXT)."
    * Both methods stop: inference(auto) tries each once, then returns the
    * point estimates of inference(none) with both reasons.
    global DI_STOP_ALL 1
    quietly log using `"`notes'"', text replace name(_default_notes)
    capture noisily fevc log_wage x1, `request' inference(auto)
    local rc = _rc
    quietly log close _default_notes
    assert `rc'==0 & "`e(status)'"=="KSS_POINT_ESTIMATES_ONLY"
    assert "`e(inference_request)'"=="auto" & "`e(inference_variance_fit)'"==""
    assert "`e(inference_split_reason)'"=="the run with split-sample standard errors stopped (STALE_CONTEXT)"
    assert "`e(inference_auto_reason)'"=="the calculation that carried them stopped (STALE_CONTEXT)"
    matrix stopped_b = e(b)
    assert mreldif(stopped_b,point_b)==0
    _note_shown `"`notes'"' "Note: the run with split-sample standard errors stopped (STALE_CONTEXT)."
    _note_shown `"`notes'"' "      Estimating once more with repeat-measurement standard errors."
    _note_shown `"`notes'"' "Note: the run with standard errors stopped (STALE_CONTEXT)."
    * inference(model) has one rerun, without standard errors.
    quietly log using `"`notes'"', text replace name(_default_notes)
    capture noisily fevc log_wage x1, `request' inference(model)
    local rc = _rc
    quietly log close _default_notes
    assert `rc'==0 & "`e(status)'"=="KSS_POINT_ESTIMATES_ONLY"
    assert "`e(inference_request)'"=="model" & "`e(inference_split_reason)'"==""
    assert "`e(inference_auto_reason)'"=="the calculation that carried them stopped (STALE_CONTEXT)"
    macro drop DI_STOP_ALL
    program drop fevc__rust_public_call
    set linesize `caller_linesize'
    _globals_clean
    quietly fevc_rust snapshot
    assert r(state)==0 & r(handle)==0

    * The route chooses split-sample standard errors while backend(auto)
    * points at the plugin. The native preflight then declines this request
    * (probeorder() with stayers and an explicit diagonal preconditioner)
    * and selects Mata, which has no split-sample pass: the attempt stops
    * before the Mata preparation, and the next one reports the
    * repeat-measurement standard errors of inference(model) on Mata.
    local declined `request' probeorder(order) preconditioner(diagonal)
    quietly fevc log_wage x1, `declined' inference(model)
    assert e(backend_fallback)==1 & "`e(backend_selected)'"=="mata"
    _same_save
    quietly fevc log_wage x1, `declined' inference(auto)
    assert e(backend_fallback)==1 & "`e(backend_selected)'"=="mata"
    _auto_model_check "the run with split-sample standard errors stopped"
    assert "`e(inference_split_reason)'"=="the run with split-sample standard errors stopped (INFERENCE_SPLIT_BACKEND_UNAVAILABLE)"
    _same_check
    _globals_clean
    * Nothing of the stopped attempts is left: the next request is carried.
    quietly fevc log_wage x1, `request' inference(auto)
    _auto_split_check
}

* --- the plain command -------------------------------------------------------------
* Under split_first it is inference(auto) under split_first, number for
* number; without the switch it is inference(auto), which is inference(model).
local plain "switched_off"
if !inlist("`environment'","none","model") {
    quietly fevc log_wage x1, `request' inference(auto)
    _same_save
    local auto_reason "`e(inference_split_reason)'"
    quietly fevc log_wage x1, `request'
    _same_check
    assert "`e(inference_request)'"=="auto" & e(inference_auto)==1
    assert "`e(inference_split_reason)'"=="`auto_reason'"
    if `native_split' _auto_split_check
    global FEVC_DEFAULT_INFERENCE ""
    quietly fevc log_wage x1, `request' inference(model)
    _same_save
    quietly fevc log_wage x1, `request'
    _same_check
    assert "`e(inference_request)'"=="auto" & e(inference_auto)==1
    assert "`e(inference_split_reason)'"==""
    assert "`e(inference_variance_fit)'"=="repeat_measurement"
    global FEVC_DEFAULT_INFERENCE "split_first"
    local plain "checked"
}
* inference(none) by name is the point-only request whatever the default.
quietly fevc log_wage x1, `request' inference(none)
assert "`e(status)'"=="KSS_POINT_ESTIMATES_ONLY"
capture confirm matrix e(inference_intervals)
assert _rc
capture confirm scalar e(inference_auto)
assert _rc
macro drop DI_SAME_STATUS DI_SAME_MODEL

if `native_split' {
    * A two-year panel with one observation per worker and year: every mover
    * match has one observation, and inference(auto) reports split-sample
    * standard errors under deletion(observation) as well.
    preserve
    clear
    set seed 20261219
    set obs 1200
    generate long worker_id = ceil(_n/2)
    bysort worker_id: generate byte year = _n
    generate int firm_id = 1+mod(worker_id,30)
    replace firm_id = 1+mod(worker_id+1+mod(floor(worker_id/30),5),30) ///
        if worker_id<=400 & year==2
    generate double log_wage = .3*firm_id/30+rnormal()
    quietly fevc log_wage, worker(worker_id) firm(firm_id) nodisplay ///
        deletion(observation) inference(auto)
    _auto_split_check
    assert "`e(deletion)'"=="observation"
    _globals_clean
    restore
}
global FEVC_DEFAULT_INFERENCE "`caller_setting'"
display "PASS test_default_inference.do default=`plain' native=`native' split=`native_split'"
