*! version 0.1.0-dev  fevc_match: match-independent variance bounds, two-period levels design
* SPDX-License-Identifier: MIT
*
* Opt-in development prototype. Errors are assumed independent across full worker-firm matches
* and may be arbitrarily dependent within a match: a stayer's two wages form one match. The
* point estimates are the exact uncentered record-deletion KSS estimates with two unit-weight
* records per worker. Under match independence they are admissible for
*   - the firm variance and the worker-firm covariance on all retained records, and
*   - the worker variance, firm variance, covariance and their sum on movers' records.
* The all-worker worker variance is shown as a reference point only: a single-match worker
* (a stayer) cannot supply an unbiased quadratic worker-variance contribution.
*
* For each admissible component the command reports an ESTIMATED CONSERVATIVE SCALE sqrt(U),
*   U = 4 sum_g [ (Cy)_g'(y_g - b_g) ]^2,
* where b_g predicts match g without any of its wages: the whole-match leave-out fit for a
* mover's record (fitweight() blends it with a center by a fixed weight; shrink() lowers the
* fit weight for high-leverage movers by the design-only factor (1-p)/((1-p) + shrink p)) and a center built
* from other workers for a stayer's match (center(coworker|grand)). E[U] is at least the
* sampling variance. This is conservativeness in expectation; it is not by itself a
* confidence-interval coverage guarantee, and the intervals shown use the normal critical
* value with that scale.
*
* It does not change fevc or its model-based default. Requires a plugin with matchboundv1
* (split schema 5).

program define fevc_match, rclass
    version 15.1
    syntax varname(numeric) [if] [in], Worker(varname) Firm(varname) Time(varname) ///
        [THReads(integer 0) Level(cilevel) FITweight(real 1) SHRINK(real 0) CENTER(string) ETA(real 1) ///
         NOYEARoffset POINTonly GENerate(name) MAXbound]

    local y `varlist'
    if "`generate'" != "" confirm new variable `generate'
    if `threads' <= 0 local threads = c(processors)
    local alpha = 1 - `level' / 100
    if "`center'" == "" local center coworker
    if !inlist("`center'", "coworker", "grand") {
        display as error "center() must be coworker or grand"
        exit 198
    }
    if `fitweight' < 0 | `fitweight' > 1 | `eta' <= 0 | `shrink' < 0 {
        display as error "fitweight() must lie in [0, 1], eta() must be positive and shrink() nonnegative"
        exit 198
    }
    local ccode = cond("`center'" == "grand", 1, 0)
    local flags = cond("`noyearoffset'" == "", 1, 0) + cond("`pointonly'" != "", 2, 0)

    fevc_match__load
    local plugin `r(plugin)'

    marksample touse
    markout `touse' `worker' `firm' `time'
    tempfile retained
    tempvar fid
    preserve
    quietly {
        keep if `touse'
        keep `y' `worker' `firm' `time'
        levelsof `time', local(periods)
        if `: word count `periods'' != 2 {
            noisily display as error "time() must take exactly two values in the sample"
            exit 459
        }
        bysort `worker' `time': gen byte __dup = _N > 1
        count if __dup
        if r(N) {
            noisily display as error "workers must have one observation per period"
            exit 459
        }
        drop __dup
        bysort `worker': keep if _N == 2
        egen long `fid' = group(`firm')
        summarize `fid', meanonly
        local nfirms = r(max)
        sort `worker' `time'
        by `worker': gen long __f1 = `fid'[1]
        by `worker': gen long __f2 = `fid'[2]
        by `worker': gen double __y1 = `y'[1]
        by `worker': gen double __y2 = `y'[2]
        by `worker': keep if _n == 1
        keep `worker' __f1 __f2 __y1 __y2
        gen byte __touse = 1
        gen byte __keep = 0
    }
    local nworkers = _N
    plugin call `plugin' __touse __f1 __f2 __y1 __y2 __keep, ///
        matchboundv1 `threads' `alpha' `nfirms' `fitweight' `ccode' `eta' `shrink' `flags'
    tempname raw
    matrix `raw' = J(1, 72, .)
    forvalues k = 0/71 {
        matrix `raw'[1, `k' + 1] = scalar(__fevc_match_`k')
        scalar drop __fevc_match_`k'
    }
    if "`generate'" != "" {
        keep `worker' __keep
        rename __keep `generate'
        quietly save `retained'
    }
    restore
    if "`generate'" != "" {
        quietly merge m:1 `worker' using `retained', nogenerate keep(master match)
        quietly replace `generate' = 0 if missing(`generate')
    }

    local names firm_all sorting_all worker_movers firm_movers sorting_movers worker_all
    local crit = `raw'[1, 52]
    tempname table V
    matrix `table' = J(7, 6, .)
    matrix colnames `table' = estimate scale lb ub eligible within_match
    matrix rownames `table' = firm_all sorting_all worker_movers firm_movers sorting_movers sum_movers worker_all
    forvalues k = 1/6 {
        local row = cond(`k' == 6, 7, `k')
        matrix `table'[`row', 1] = `raw'[1, `k']
        matrix `table'[`row', 5] = `raw'[1, 18 + `k']
        matrix `table'[`row', 6] = `raw'[1, 12 + `k']
        if `k' <= 5 & "`pointonly'" == "" {
            * maxbound: the worker-level max bound where it is justified (firm variance, covariance).
            if "`maxbound'" != "" & `raw'[1, 63 + `k'] < . matrix `raw'[1, 6 + `k'] = sqrt(`raw'[1, 63 + `k'])
            matrix `table'[`row', 2] = `raw'[1, 6 + `k']
            matrix `table'[`row', 3] = `raw'[1, `k'] - `crit' * `raw'[1, 6 + `k']
            matrix `table'[`row', 4] = `raw'[1, `k'] + `crit' * `raw'[1, 6 + `k']
        }
    }
    matrix `table'[6, 1] = `raw'[1, 50]
    matrix `table'[6, 5] = 1
    matrix `table'[6, 6] = 0
    if "`pointonly'" == "" {
        matrix `table'[6, 2] = sqrt(`raw'[1, 51])
        matrix `table'[6, 3] = `raw'[1, 50] - `crit' * sqrt(`raw'[1, 51])
        matrix `table'[6, 4] = `raw'[1, 50] + `crit' * sqrt(`raw'[1, 51])
    }
    matrix `V' = J(5, 5, .)
    forvalues a = 1/5 {
        forvalues b = 1/5 {
            matrix `V'[`a', `b'] = `raw'[1, 24 + (`a' - 1) * 5 + `b']
        }
    }
    matrix rownames `V' = firm_all sorting_all worker_movers firm_movers sorting_movers
    matrix colnames `V' = firm_all sorting_all worker_movers firm_movers sorting_movers

    display as text _n "Match-independent variance bounds, two-period levels design (prototype)"
    display as text "Independence across worker-firm matches; arbitrary dependence within a match."
    display as text "  movers " as result %12.0fc `raw'[1, 53] as text "   stayers " as result %12.0fc `raw'[1, 54] ///
        as text "   firms " as result %10.0fc `raw'[1, 55]
    if "`pointonly'" == "" {
        display as text "Prediction, mover records: " cond(`fitweight' == 1 & `shrink' == 0, "whole-match leave-out fit", "leave-out fit blended with the `center' mean") ///
            cond(`eta' != 1 & `fitweight' == 1 & `shrink' == 0, " (two-match refinement, eta = `eta')", "")
        if `fitweight' != 1 | `shrink' != 0 display as text "  fit weight `fitweight' x (1-p)/((1-p) + `shrink' p), p the leave-out leverage (design only)"
        if "`maxbound'" != "" display as text "  maxbound: firm variance and covariance use the worker-level bound 4 max(l1^2, l2^2)(r1^2 + r2^2)/(1 + w^2) for movers"
        display as text "Prediction, stayer matches: `center' mean of other matches"
        display as text "Scale: estimated conservative scale sqrt(U); E[U] >= sampling variance."
        display as text "       This alone does not guarantee `level'% coverage of the intervals shown."
    }
    display as text _n "{hline 78}"
    display as text %-34s "Component (population)" %12s "Estimate" %12s "Cons. scale" %20s "[`level'% interval]"
    display as text "{hline 78}"
    local labels `""Firm variance (all records)" "Covariance (all records)" "Worker variance (movers)" "Firm variance (movers)" "Covariance (movers)" "Variance of the sum (movers)""'
    forvalues r = 1/6 {
        local lab : word `r' of `labels'
        display as text %-34s "`lab'" as result %12.6g `table'[`r', 1] _c
        if "`pointonly'" == "" display as result %12.6g `table'[`r', 2] "  " %9.6g `table'[`r', 3] " " %9.6g `table'[`r', 4]
        else display ""
    }
    display as text "{hline 78}"
    display as text %-34s "Worker variance (all records)" as result %12.6g `table'[7, 1] as text "   reference point only"
    if `table'[7, 5] == 0 {
        display as text "  Not admissible under match independence: a single-match worker (a stayer)"
        display as text "  cannot supply an unbiased quadratic worker-variance contribution."
        display as text "  Within-match coefficient: " as result %9.3g `table'[7, 6]
    }
    display as text "Certificates: bounded components have zero within-match coefficients;"
    display as text "              signal identity error " as result %8.2e `raw'[1, 57]

    return scalar N_workers = `nworkers'
    return scalar N_movers = `raw'[1, 53]
    return scalar N_stayers = `raw'[1, 54]
    return scalar N_firms = `raw'[1, 55]
    return scalar year_offset = `raw'[1, 56]
    return scalar signal_error = `raw'[1, 57]
    return scalar critical = `crit'
    return scalar seconds = `raw'[1, 62]
    return scalar seconds_diagonals = `raw'[1, 59]
    return scalar seconds_scores = `raw'[1, 60]
    return scalar seconds_bound = `raw'[1, 61]
    return scalar solves = `raw'[1, 63]
    return scalar fitweight = `fitweight'
    return scalar eta = `eta'
    return scalar shrink = `shrink'
    local r = 0
    foreach n in firm_all sorting_all worker_movers firm_movers sorting_movers {
        local ++r
        return scalar scale_max_`n' = sqrt(`raw'[1, 63 + `r'])
    }
    return local maxbound = cond("`maxbound'" != "", "worker-level max for firm variance and covariance", "match level")
    local r = 0
    foreach n in firm_all sorting_all worker_movers firm_movers sorting_movers sum_movers worker_all {
        local ++r
        return scalar `n' = `table'[`r', 1]
        if `r' <= 6 return scalar scale_`n' = `table'[`r', 2]
    }
    return local center "`center'"
    return local independence "worker-firm match"
    return local scale_label "estimated conservative scale: conservative in expectation, not a coverage guarantee"
    return local point "exact uncentered record-deletion KSS, two unit-weight records per worker"
    return local worker_all_status = cond(`table'[7, 5] == 0, "reference point only: single-match workers", "admissible: no single-match workers")
    return local year_offset_rule = cond("`noyearoffset'" == "", "fixed full-sample year coefficient", "none")
    return matrix table = `table'
    if "`pointonly'" == "" return matrix U = `V'
end

program define fevc_match__load, rclass
    local candidates fevc_split_dev.plugin
    if c(os) == "MacOSX" {
        local candidates `candidates' fevc_rust_macos_arm64.plugin fevc_rust_macos_x86_64.plugin
    }
    else if c(os) == "Unix" local candidates `candidates' fevc_rust_linux_x64.plugin
    else local candidates `candidates' fevc_rust_windows_x64.plugin
    foreach file of local candidates {
        capture findfile `file'
        if _rc continue
        capture program fevc__match_plugin, plugin using("`file'")
        capture scalar drop __fevc_split_schema
        capture plugin call fevc__match_plugin, splitschemav1
        if _rc == 0 {
            capture confirm scalar __fevc_split_schema
            if _rc == 0 {
                if scalar(__fevc_split_schema) >= 7 {
                    return local plugin fevc__match_plugin
                    exit
                }
            }
        }
        capture program drop fevc__match_plugin
    }
    display as error "fevc_match requires a native plugin with the match-bound entry (split schema 7)"
    display as error "build one from this branch (rust/stata_backend) and place it on the adopath as fevc_split_dev.plugin"
    exit 199
end
