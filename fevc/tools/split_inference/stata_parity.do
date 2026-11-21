* fevc_split end to end against the dense Python reference (development prototype).
* Usage: do fevc/tools/split_inference/stata_parity.do DATADIR PLUGINDIR REPODIR
*   DATADIR from: python fevc/tools/split_inference/stata_parity.py DATADIR
*   PLUGINDIR holds fevc_split_dev.plugin built from rust/stata_backend on this branch.
version 15.1
args datadir plugindir repodir
adopath ++ "`repodir'/fevc"
adopath ++ "`plugindir'"
clear
import delimited using "`datadir'/panel.csv", clear asdouble
do "`datadir'/expected.do"

* Exact bulk: every term matches the dense reference.
fevc_split wage, worker(worker) firm(firm) time(year) noyearoffset predictions(paths) nofallback groups(group) rmatrix(userR) ///
    projections(0) exactbulk threads(4) generate(insample)
assert reldif(r(theta), exp_theta) < 1e-8
assert reldif(r(V_split), exp_V) < 1e-7
assert r(N_movers) == exp_movers & r(N_firms) == exp_firms & r(N_one_split) == exp_one_split
assert reldif(r(group_stat), exp_g_stat) < 1e-8
assert reldif(r(group_se)^2, exp_g_V) < 1e-7 | (r(group_withheld) == 1 & exp_g_V <= 0)
assert r(group_rank) == exp_g_rank
assert reldif(r(r_stat), exp_r_stat) < 1e-8
assert reldif(r(r_se)^2, exp_r_V) < 1e-7 | (r(r_withheld) == 1 & exp_r_V <= 0)
assert r(r_rank) == exp_r_rank
quietly count if insample
assert r(N) > 0

* Mixed pair rule (exact leverages and bulk) against the dense reference.
fevc_split wage, worker(worker) firm(firm) time(year) noyearoffset predictions(paths) nofallback rule(mixed) projections(0) exactbulk threads(4)
assert reldif(r(theta), exp_theta) < 1e-8
assert reldif(r(V_split), exp_V_mixed) < 1e-7

* Projection route: point within a few projection SEs, finite positive SE, matched point-only.
fevc_split wage, worker(worker) firm(firm) time(year) noyearoffset predictions(paths) nofallback rule(mixed) projections(400) threads(4) seed(3)
local th = r(theta)
assert r(se) > 0 & r(se) < .
fevc_split wage, worker(worker) firm(firm) time(year) noyearoffset predictions(paths) nofallback pointonly projections(400) threads(4) seed(3)
assert reldif(r(theta), `th') < 1e-12
assert abs(`th' - exp_theta) < 0.5 * sqrt(exp_V)

* Randomized bulk: identical point estimate, variance within its numerical error.
fevc_split wage, worker(worker) firm(firm) time(year) noyearoffset predictions(paths) nofallback projections(0) draws(2000) threads(4)
assert reldif(r(theta), exp_theta) < 1e-8
assert abs(r(V_split) - exp_V) <= 8 * 2 * r(bulk_mcse) + 1e-10
* KSS predictions (default): same point estimate; the raw split estimate is reported, and a
* nonpositive one is replaced by the first term or withheld under nofallback.
fevc_split wage, worker(worker) firm(firm) time(year) noyearoffset projections(0) exactbulk threads(4)
assert "`r(predictions)'" == "kss" & "`r(fallback_rule)'" == "kss"
assert reldif(r(theta), exp_theta) < 1e-8
assert r(pred_size1) >= 1 & r(pred_size2) >= 1 & r(pred_paths) >= 1
local vraw = r(V_raw)
local se_kss = r(se)
if `vraw' > 0 {
    assert r(fallback) == 0 & reldif(r(V_split), `vraw') < 1e-14
}
else {
    assert inlist(r(fallback), 1, 2) & r(se) > 0 & r(se) < .
}
fevc_split wage, worker(worker) firm(firm) time(year) noyearoffset projections(0) exactbulk threads(4) nofallback
assert reldif(r(V_raw), `vraw') < 1e-12 & r(fallback) == 0
assert (r(withheld) == 1) == (`vraw' <= 0)
* Projection route on the same predictions: SE within 25% of the exact route.
fevc_split wage, worker(worker) firm(firm) time(year) noyearoffset projections(2000) draws(400) threads(4) seed(5)
assert reldif(r(theta), exp_theta) < 0.02
if `vraw' > 0 assert abs(r(se) / `se_kss' - 1) < 0.25
* Default route: 1,000 projections and 64 draws, reported in r().
fevc_split wage, worker(worker) firm(firm) time(year) noyearoffset threads(4)
assert r(projections) == 1000 & r(draws) == 64 & "`r(predictions)'" == "kss"
assert r(se) > 0 & r(se) < .
display as result "fevc_split parity: PASS"
