* Replay: fevc typed alone after an estimate redisplays the table and the notes
* under it from e() and leaves every e() result unchanged; without fevc
* estimates it is error 301, as for estat. Cases: point estimates only,
* inference(model), the default (repeat-measurement standard errors),
* inference(split) with split-sample standard errors (where the plugin
* carries them), inference(auto) under the test switch split_first with
* repeat-measurement ones and a reason, and inference(split) that returned
* point estimates with a reason.
version 15.0
clear all
set more off
set varabbrev off
args pkgroot
if `"`pkgroot'"'=="" local pkgroot `"`c(pwd)'/fevc"'
adopath ++ `"`pkgroot'"'
local caller_setting "$FEVC_DEFAULT_INFERENCE"
local caller_linesize = c(linesize)
set linesize 120

mata:
// Every e() macro, scalar and matrix, as one string per result.
string colvector _replay_snapshot()
{
    string colvector names, out
    real scalar i
    out = J(0,1,"")
    names = sort(st_dir("e()","macro","*"),1)
    for (i=1; i<=rows(names); i++) out = out \ ("m " + names[i] + "=" + st_global("e(" + names[i] + ")"))
    names = sort(st_dir("e()","numscalar","*"),1)
    for (i=1; i<=rows(names); i++) out = out \ ("s " + names[i] + "=" + strofreal(st_numscalar("e(" + names[i] + ")"),"%21.0x"))
    names = sort(st_dir("e()","matrix","*"),1)
    for (i=1; i<=rows(names); i++) out = out \ ("M " + names[i] + "=" + invtokens(strofreal(vec(st_matrix("e(" + names[i] + ")"))',"%21.0x")))
    return(out)
}
void _replay_same(string colvector a, string colvector b)
{
    real scalar i
    if (rows(a)!=rows(b)) {
        printf("e() had %f results before the replay and %f after\n", rows(a), rows(b))
        exit(9)
    }
    for (i=1; i<=rows(a); i++) if (a[i]!=b[i]) {
        printf("e() changed by the replay: %s\n", substr(a[i],1,80))
        exit(9)
    }
}
// The lines of file b from the header of the display on, without blanks, in
// order within those of file a.
void _replay_within(string scalar a, string scalar b)
{
    string colvector la, lb
    real scalar i, j
    la = strtrim(cat(a)); lb = strtrim(cat(b))
    la = select(la, la:!=""); lb = select(lb, lb:!="")
    // From the header of the display; the log's own header comes before it.
    i = selectindex(lb:=="KSS leave-out variance decomposition")
    assert(rows(i)==1)
    lb = lb[|i[1] \ rows(lb)|]
    assert(rows(lb) > 10)
    j = 1
    for (i=1; i<=rows(la) & j<=rows(lb); i++) if (la[i]==lb[j]) j++
    if (j <= rows(lb)) {
        printf("replay line not in the original output: %s\n", lb[j])
        exit(9)
    }
}
end

program define _replay_check
    args original
    tempfile replayed
    mata: _replay_before = _replay_snapshot()
    quietly log using `"`replayed'"', text replace name(_replay)
    fevc
    quietly log close _replay
    mata: _replay_same(_replay_before, _replay_snapshot())
    mata: _replay_within(st_local("original"), st_local("replayed"))
end

* Original call logged, then replayed. Arguments: the command after fevc.
program define _replay_case
    tempfile original
    quietly log using `"`original'"', text replace name(_replay_original)
    fevc `0'
    quietly log close _replay_original
    _replay_check `"`original'"'
end

local native_split 0
capture quietly fevc_rust probe
if !_rc {
    if r(component_split_api)==11 & r(component_repeat_api)==1 & ///
        r(component_mixed_api)==1 local native_split 1
}

* No estimates: error 301, nothing posted.
ereturn clear
capture noisily fevc
assert _rc==301
assert "`e(cmd)'"==""

fevc, simulate_data(ex2) clear
local request log_wage, worker(worker_id) firm(firm_id)
_replay_case `request' inference(none)
assert "`e(inference_variance_fit)'"==""
_replay_case `request' inference(model)
assert "`e(inference_variance_fit)'"=="repeat_measurement"
macro drop FEVC_DEFAULT_INFERENCE
* The default: repeat-measurement standard errors, no reason.
_replay_case `request'
assert "`e(inference_variance_fit)'"=="repeat_measurement"
assert `"`e(inference_split_reason)'"'==""
* Split-sample standard errors where the plugin carries them.
if `native_split' {
    _replay_case `request' inference(split)
    assert "`e(inference_variance_fit)'"=="split_sample"
}
* inference(auto) under split_first with repeat-measurement standard errors
* and the reason.
global FEVC_DEFAULT_INFERENCE "split_first"
_replay_case `request' inference(auto) rng(stata)
assert "`e(inference_variance_fit)'"=="repeat_measurement"
assert `"`e(inference_split_reason)'"'!=""
macro drop FEVC_DEFAULT_INFERENCE
* inference(split) where it cannot be carried: point estimates and the reason.
_replay_case `request' inference(split) rng(stata)
assert "`e(inference_variance_fit)'"==""
assert `"`e(inference_auto_reason)'"'!=""

* A failed call leaves no estimates to replay.
capture fevc log_wage, worker(worker_id)
assert _rc
capture noisily fevc
assert _rc==301

global FEVC_DEFAULT_INFERENCE "`caller_setting'"
set linesize `caller_linesize'
di as result "PASS test_replay.do"
