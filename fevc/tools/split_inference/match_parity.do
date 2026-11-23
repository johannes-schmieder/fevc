* fevc_match end to end against the dense reference (development prototype).
* Usage: do fevc/tools/split_inference/match_parity.do DATADIR PLUGINDIR REPODIR
*   DATADIR from: python fevc/tools/split_inference/match_parity.py DATADIR
version 15.1
args datadir plugindir repodir
adopath ++ "`repodir'/fevc"
adopath ++ "`plugindir'"
clear
import delimited using "`datadir'/match_panel.csv", clear asdouble
do "`datadir'/match_expected.do"
local names firm_all sorting_all worker_movers firm_movers sorting_movers

* Whole-match leave-out fit, coworker center, no year offset.
fevc_match wage, worker(worker) firm(firm) time(year) noyearoffset threads(4) generate(insample)
assert r(N_movers) == exp_movers & r(N_stayers) == exp_stayers & r(N_firms) == exp_firms
foreach n of local names {
    assert reldif(r(`n'), exp_fit_`n') < 1e-8
    assert reldif(r(scale_`n'), exp_fit_scale_`n') < 1e-7
}
assert reldif(r(worker_all), exp_fit_worker_all) < 1e-8
assert reldif(r(sum_movers), exp_fit_sum) < 1e-8 & reldif(r(scale_sum_movers), exp_fit_scale_sum) < 1e-7
assert r(signal_error) < 1e-8
assert "`r(worker_all_status)'" == "reference point only: single-match workers"
assert "`r(independence)'" == "worker-firm match"
matrix T = r(table)
assert T[rownumb(T, "worker_all"), colnumb(T, "eligible")] == 0
assert reldif(T[rownumb(T, "worker_all"), colnumb(T, "within_match")], exp_fit_within) < 1e-10
assert T[rownumb(T, "worker_all"), colnumb(T, "scale")] == .
forvalues r = 1/6 {
    assert T[`r', colnumb(T, "eligible")] == 1 & T[`r', colnumb(T, "within_match")] == 0
}
matrix U = r(U)
assert reldif(U[1, 2], exp_fit_u12) < 1e-7
quietly count if insample
assert r(N) == _N

* Fixed blend toward the grand mean; two-match refinement; year offset (the default).
fevc_match wage, worker(worker) firm(firm) time(year) noyearoffset fitweight(0.75) center(grand) threads(4)
foreach n of local names {
    assert reldif(r(`n'), exp_blend_`n') < 1e-8 & reldif(r(scale_`n'), exp_blend_scale_`n') < 1e-7
}
fevc_match wage, worker(worker) firm(firm) time(year) noyearoffset eta(0.5) threads(4)
foreach n of local names {
    assert reldif(r(scale_`n'), exp_eta_scale_`n') < 1e-7
}
assert reldif(r(scale_sum_movers), exp_eta_scale_sum) < 1e-7
fevc_match wage, worker(worker) firm(firm) time(year) noyearoffset shrink(0.25) threads(4)
foreach n of local names {
    assert reldif(r(`n'), exp_shrink_`n') < 1e-8 & reldif(r(scale_`n'), exp_shrink_scale_`n') < 1e-7
}
assert reldif(r(scale_sum_movers), exp_shrink_scale_sum) < 1e-7 & r(shrink) == 0.25
fevc_match wage, worker(worker) firm(firm) time(year) threads(4)
assert reldif(r(year_offset), exp_offset_offset) < 1e-8
foreach n of local names {
    assert reldif(r(`n'), exp_offset_`n') < 1e-8 & reldif(r(scale_`n'), exp_offset_scale_`n') < 1e-7
}

* Point only: same points, no scale.
fevc_match wage, worker(worker) firm(firm) time(year) noyearoffset pointonly threads(4)
foreach n of local names {
    assert reldif(r(`n'), exp_fit_`n') < 1e-8
    assert r(scale_`n') == .
}

* The firm variance equals the differenced split-sample point on the same sample.
fevc_split wage, worker(worker) firm(firm) time(year) noyearoffset pointonly projections(0) threads(4)
assert reldif(r(theta), exp_fit_firm_all) < 1e-8
display as result "fevc_match parity: PASS"

* maxbound: the worker-level bound for firm variance and covariance (scales shrink or stay).
quietly fevc_match wage, worker(worker) firm(firm) time(year) noyearoffset
local fit = r(scale_firm_all)
quietly fevc_match wage, worker(worker) firm(firm) time(year) noyearoffset maxbound
assert r(scale_firm_all) == r(scale_max_firm_all) & r(scale_firm_all) < .
assert r(scale_max_worker_movers) == .
display as result "fevc_match maxbound: firm scale " %9.6f r(scale_firm_all) " (match level " %9.6f `fit' ")"
