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
fevc_split wage, worker(worker) firm(firm) time(year) noyearoffset groups(group) rmatrix(userR) ///
    exactbulk threads(4) generate(insample)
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
fevc_split wage, worker(worker) firm(firm) time(year) noyearoffset rule(mixed) exactbulk threads(4)
assert reldif(r(theta), exp_theta) < 1e-8
assert reldif(r(V_split), exp_V_mixed) < 1e-7

* Projection route: point within a few projection SEs, finite positive SE, matched point-only.
fevc_split wage, worker(worker) firm(firm) time(year) noyearoffset rule(mixed) projections(400) threads(4) seed(3)
local th = r(theta)
assert r(se) > 0 & r(se) < .
fevc_split wage, worker(worker) firm(firm) time(year) noyearoffset pointonly projections(400) threads(4) seed(3)
assert reldif(r(theta), `th') < 1e-12
assert abs(`th' - exp_theta) < 0.5 * sqrt(exp_V)

* Randomized bulk: identical point estimate, variance within its numerical error.
fevc_split wage, worker(worker) firm(firm) time(year) noyearoffset draws(2000) threads(4)
assert reldif(r(theta), exp_theta) < 1e-8
assert abs(r(V_split) - exp_V) <= 8 * 2 * r(bulk_mcse) + 1e-10
display as result "fevc_split parity: PASS"
