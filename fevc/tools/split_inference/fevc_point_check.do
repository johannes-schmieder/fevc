* Two-period firm variance: fevc's exact point against the dense differenced identities.
* args: datadir pkgdir [plugindir].  Run after fevc_point_check.py DATADIR. With plugindir
* (the directory of fevc_split_dev.plugin) it also checks fevc_split's points.
version 15.1
args datadir pkgdir plugindir
adopath ++ "`pkgdir'"
set more off
import delimited using "`datadir'/point_panel.csv", clear asdouble
generate byte d2001 = year == 2001
do "`datadir'/point_expected.do"
local bad = 0
local base fevc wage d2001, worker(worker) firm(firm) algorithm(exact) inference(none) nodisplay
foreach spec in "deletion(observation)" "deletion(match)" "deletion(observation) centering(none)" ///
    "deletion(observation) nuisance(fixedoffset)" ///
    "deletion(match) nuisance(fixedoffset)" {
    quietly `base' `spec'
    tempname K
    matrix `K' = e(kss)
    local got = `K'[1, colnumb(`K', "firm_variance")]
    local want = cond(strpos("`spec'", "fixedoffset"), scalar(exp_fd_fixed), scalar(exp_fd_joint))
    local rel = abs(`got' - `want') / abs(`want')
    display "POINT `spec': fevc " %18.15f `got' "  dense " %18.15f `want' "  rel " %9.2e `rel' "  N " e(N)
    if `rel' > 1e-8 local bad = 1
}
if `bad' {
    display as error "POINT_CHECK_FAIL"
    exit 9
}
display "POINT_CHECK_PASS"

* fevc_split on the same panel.
if "`plugindir'" == "" exit
adopath ++ "`plugindir'"
local bad = 0
foreach spec in joint fixedoffset {
    quietly fevc_split wage, worker(worker) firm(firm) time(year) nuisance(`spec') projections(0) exactbulk interval(normal)
    local want = cond("`spec'" == "joint", scalar(exp_fd_joint), scalar(exp_fd_fixed))
    local rel = abs(r(theta) - `want') / abs(`want')
    display "SPLIT `spec': fevc_split " %18.15f r(theta) "  dense " %18.15f `want' "  rel " %9.2e `rel'
    if `rel' > 1e-8 local bad = 1
    local rel2 = abs(r(theta_joint) - scalar(exp_fd_joint)) / abs(scalar(exp_fd_joint)) + ///
        abs(r(theta_fixed) - scalar(exp_fd_fixed)) / abs(scalar(exp_fd_fixed))
    if `rel2' > 2e-8 local bad = 1
}
quietly fevc_split wage, worker(worker) firm(firm) time(year)
display "SPLIT default: theta " %12.8f r(theta) "  se " %10.6f r(se) "  interval " r(interval) ///
    "  share " %6.3f r(q1_share) "  q1 [" %9.5f r(q1_lb) ", " %9.5f r(q1_ub) "]  V_offset " %9.3g r(V_offset)
if abs(r(theta) - scalar(exp_fd_joint)) > 0.05 * r(se) local bad = 1
* estat split after fevc: same sample and year treatment as the fit.
foreach spec in "" "nuisance(fixedoffset)" {
    quietly fevc wage d2001, worker(worker) firm(firm) algorithm(exact) deletion(observation) inference(none) nodisplay `spec'
    quietly estat split, time(year) exact worker(worker) firm(firm) controls(d2001)
    local rel = abs(r(theta) - r(fevc_point)) / abs(r(fevc_point))
    display "ESTAT split `spec': split " %18.15f r(theta) "  fevc " %18.15f r(fevc_point) "  rel " %9.2e `rel' ///
        "  N " r(N_split) " / " r(N_fevc) "  " r(fevc_nuisance)
    if `rel' > 1e-8 | r(N_split) != r(N_fevc) local bad = 1
}
quietly fevc wage, worker(worker) firm(firm) algorithm(exact) deletion(observation) inference(none) nodisplay stayers(movers)
capture noisily estat split, time(year) worker(worker) firm(firm)
if _rc != 198 local bad = 1
if `bad' {
    display as error "SPLIT_POINT_CHECK_FAIL"
    exit 9
}
display "SPLIT_POINT_CHECK_PASS"
