*! version 0.3.0-dev  fevc_split: KSS split-sample inference for two-period differenced designs
* SPDX-License-Identifier: MIT
*
* Development prototype of the split-sample plan (KSS 2020, Section 5.2 and the supplement's
* missing-split adjustment). It runs the first-differenced two-period reference path: the
* person-year-weighted firm variance in the leave-one-out connected set with its split-sample
* standard error, and optionally the KSS Remark 6 test of equal firm schedules across two
* worker groups or of user restrictions on firm effects. It is separate from fevc: its point
* estimand is the differenced leave-one-out estimator, not fevc's levels estimator.
*
* Predictions (default predictions(kss)): for each mover, local least-squares fits of the firm
* effects on two disjoint sets of other movers, built from edge-disjoint shortest paths in the
* mobility network as in KSS's replication code (the first two paths from a residual-flow
* search, so a second prediction exists whenever Menger's condition holds). predictions(paths)
* uses the two witness paths with unit weights. A nonpositive variance estimate is replaced as
* in KSS's replication code (first term, then the conservative comparator) unless nofallback.
*
* The firm-variance SE uses 1,000 random projections and a 64-draw signed-stratum trace by
* default (numerical SE error about 2% at the median on the older Veneto networks);
* projections(0) exactbulk gives the exact-leverage, exact-trace route.
*
* Point and year change (nuisance()). The component point is fevc's two-period firm variance
* (person-year weights, the same leave-one-out connected set): nuisance(joint), the default,
* is fevc's default point with a year regressor (the year change estimated jointly over all
* retained workers; equal under deletion(match) and deletion(observation) and under every
* centering(), because two-period corrections cancel within a worker); nuisance(fixedoffset)
* is fevc's nuisance(fixedoffset) and KSS's residualized outcome; nuisance(none) is fevc
* without a year regressor. With exact leverages the points agree with fevc's exact points to
* rounding (tools/split_inference/fevc_point_check.do); fevc's default 200-probe point differs
* by its own numerical MCSE. The variance is the split-sample variance of the fixed-offset
* estimate plus, under joint and fixedoffset, the first-order variance of the estimated year
* change (as fevc's model-based SEs treat estimated controls); the joint and fixed-offset
* points differ by a term that is not in the variance (r(theta_joint), r(theta_fixed)).
*
* Interval (interval()). interval(auto), the default, reports KSS's (Section 6) q = 1 interval
* when the leading firm direction has lambda_1^2 / sum lambda^2 >= 1/10 and the normal
* interval otherwise; interval(q1) and interval(normal) force one. The q = 1 covariance of the
* leading score and the remainder uses the same split-sample products (KSS eq. 55); a
* one-prediction mover enters with its centered square, as in the supplement.
*
* Requires a native plugin with the splitinferencev3 command (schema 6).

program define fevc_split, rclass
    version 15.1
    syntax varname(numeric) [if] [in], Worker(varname) Firm(varname) Time(varname) ///
        [GROUPs(varname numeric) RMATrix(name) DRAWs(integer 64) SEED(integer 20261119) ///
         EXACTbulk THReads(integer 0) Level(cilevel) GENerate(name) NOCOMPonent POINTonly ///
         RULE(string) PROJections(integer -1) ENTRYprobes(integer 0) NOYEARoffset ///
         PREDictions(string) NOFALLback NUISance(string) INTerval(string)]

    local y `varlist'
    if `draws' < 2 {
        display as error "draws() must be at least 2"
        exit 198
    }
    if "`generate'" != "" confirm new variable `generate'
    if `threads' <= 0 local threads = c(processors)
    local bulk = cond("`exactbulk'" != "", 0, 1)
    local alpha = 1 - `level' / 100
    if "`rule'" == "" local rule published
    if !inlist("`rule'", "published", "mixed") {
        display as error "rule() must be published or mixed"
        exit 198
    }
    local rulecode = cond("`rule'" == "mixed", 1, 0)
    if "`predictions'" == "" local predictions kss
    if !inlist("`predictions'", "kss", "paths") {
        display as error "predictions() must be kss or paths"
        exit 198
    }
    if "`nuisance'" == "" local nuisance = cond("`noyearoffset'" != "", "none", "joint")
    if !inlist("`nuisance'", "joint", "fixedoffset", "none") | ("`noyearoffset'" != "" & "`nuisance'" != "none") {
        display as error "nuisance() must be joint, fixedoffset or none (noyearoffset means none)"
        exit 198
    }
    if "`interval'" == "" local interval auto
    if !inlist("`interval'", "auto", "q1", "normal") {
        display as error "interval() must be auto, q1 or normal"
        exit 198
    }
    * Bit 0: estimate the year change (the variance is that of the fixed-offset estimate);
    * bit 1: KSS predictions; bit 2: KSS's replacement of a nonpositive variance estimate;
    * bit 3: report the joint-year point; bit 4: first-order variance of the year change;
    * bit 5: q = 1 pieces and interval.
    local pflag = cond("`predictions'" == "kss", 2, 0)
    local yflag = cond("`nuisance'" != "none", 1 + 16, 0) + cond("`nuisance'" == "joint", 8, 0)
    local qflag = cond("`interval'" != "normal" & "`pointonly'" == "" & "`groups'`rmatrix'" == "", 32, 0)
    local flags = `yflag' + `pflag' + cond("`nofallback'" == "", 4, 0) + `qflag'
    * Default: 1,000 random projections for the firm-variance leverages and entries (exact
    * solves for the restriction tests); projections(0) asks for exact leverages.
    if `projections' == -1 local projections = cond("`groups'`rmatrix'" == "", 1000, 0)
    if `projections' < 0 | `entryprobes' < 0 {
        display as error "projections() and entryprobes() must be nonnegative"
        exit 198
    }
    if `projections' > 0 & ("`groups'`rmatrix'" != "") {
        display as error "projections() applies to the firm-variance component only"
        exit 198
    }

    fevc_split__load
    local plugin `r(plugin)'

    marksample touse
    markout `touse' `worker' `firm' `time'
    if "`groups'" != "" markout `touse' `groups'

    tempfile retained
    tempvar fid
    preserve
    quietly {
        keep if `touse'
        keep `y' `worker' `firm' `time' `groups'
        levelsof `time', local(periods)
        if `: word count `periods'' != 2 {
            noisily display as error "time() must take exactly two values in the sample"
            exit 459
        }
        local t1 : word 1 of `periods'
        local t2 : word 2 of `periods'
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
        if "`rmatrix'" != "" {
            capture confirm matrix `rmatrix'
            if _rc {
                noisily display as error "rmatrix(): matrix `rmatrix' not found"
                exit 111
            }
            if colsof(`rmatrix') != 3 {
                noisily display as error "rmatrix() needs three columns: restriction id, firm id, weight"
                exit 503
            }
            capture confirm numeric variable `firm'
            if _rc {
                noisily display as error "rmatrix() requires a numeric firm() variable"
                exit 109
            }
            tempname rm
            mata: fevc_split_map("`rmatrix'", "`rm'", "`firm'", "`fid'")
            local rrows = `__fevc_split_rrows'
        }
        if "`groups'" != "" {
            bysort `worker' (`groups'): gen byte __g = `groups'[1] != `groups'[_N]
            count if __g
            if r(N) {
                noisily display as error "groups() must be constant within worker"
                exit 459
            }
            drop __g
            levelsof `groups', local(glev)
            if `: word count `glev'' != 2 {
                noisily display as error "groups() must take exactly two values"
                exit 459
            }
            local g0 : word 1 of `glev'
            gen byte __grp = `groups' != `g0'
        }
        else gen byte __grp = 0
        sort `worker' `time'
        by `worker': gen long __f1 = `fid'[1]
        by `worker': gen long __f2 = `fid'[2]
        by `worker': gen double __dy = `y'[2] - `y'[1]
        by `worker': keep if _n == 1
        keep `worker' __f1 __f2 __dy __grp
        gen byte __touse = 1
        gen byte __keep = 0
    }
    local nworkers = _N

    if "`pointonly'" != "" & ("`groups'`rmatrix'" != "" | "`nocomponent'" != "") {
        display as error "pointonly may not be combined with tests or nocomponent"
        exit 198
    }
    local cmode = cond("`pointonly'" != "", 4, 1)
    if "`nocomponent'" == "" {
        fevc_split__call `plugin' `cmode' `bulk' `draws' `seed' `threads' `alpha' `nfirms' `rulecode' `projections' `entryprobes' `flags'
        quietly replace __keep = __keep_new
        drop __keep_new
        tempname comp
        fevc_split__collect `comp'
        local cnames : colnames `comp'
        foreach n of local cnames {
            local c_`n' = `comp'[1, colnumb(`comp', "`n'")]
        }
    }
    if "`groups'" != "" {
        fevc_split__call `plugin' 2 `bulk' `draws' `seed' `threads' `alpha' `nfirms' `rulecode' 0 0 `pflag'
        drop __keep_new
        tempname gtest
        fevc_split__collect `gtest'
    }
    if "`rmatrix'" != "" {
        fevc_split__call `plugin' 3 `bulk' `draws' `seed' `threads' `alpha' `nfirms' `rulecode' 0 0 `pflag' `rm' `rrows'
        drop __keep_new
        tempname utest
        fevc_split__collect `utest'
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

    display as text _n "Split-sample inference (KSS 2020), two-period differenced design"
    if "`pointonly'" != "" {
        display as text "Point estimate only (matched route without inference)"
        display as text "  movers " as result %12.0fc `c_movers' as text "   stayers " as result %12.0fc `c_stayers' ///
            as text "   firms " as result %10.0fc `c_firms'
        display as text "  variance of firm effects " as result %12.6g `c_theta'
        return scalar theta = `c_theta'
        return scalar year_offset = `c_year_offset'
        return scalar N_movers = `c_movers'
        return scalar N_stayers = `c_stayers'
        return scalar N_firms = `c_firms'
        return scalar seconds = `c_seconds'
        return scalar N_workers = `nworkers'
        exit
    }
    display as text "Bulk term: " cond(`bulk' == 0, "exact", "signed-stratum trace, `draws' draws per stratum") ///
        "; pair rule: `rule'; leverages: " cond(`projections' > 0, "`projections' random projections", "exact")
    display as text "Predictions: " cond("`predictions'" == "kss", "local least-squares fits on two disjoint sets of movers (KSS)", "two witness paths")
    if "`nocomponent'" == "" {
        display as text _n "Person-year-weighted variance of firm effects, leave-one-out connected set"
        display as text "  movers " as result %12.0fc `c_movers' as text "   stayers " as result %12.0fc `c_stayers' ///
            as text "   firms " as result %10.0fc `c_firms'
        local q1ok = `qflag' > 0 & `c_q1_status' == 0
        local useq1 = `q1ok' & ("`interval'" == "q1" | ("`interval'" == "auto" & `c_q1_selected' == 1))
        local rep_lb = cond(`useq1', `c_q1_lb', `c_lower')
        local rep_ub = cond(`useq1', `c_q1_ub', `c_upper')
        display as text "  year change: " cond("`nuisance'" == "joint", "estimated jointly (fevc default point)", ///
            cond("`nuisance'" == "fixedoffset", "fixed full-sample offset", "none"))
        display as text "  estimate " as result %12.6g `c_theta' _c
        if `c_withheld' == 0 {
            display as text "   SE " as result %10.6g `c_se' as text "   `level'% CI [" ///
                as result %10.6g `c_lower' as text ", " as result %10.6g `c_upper' as text "] normal"
        }
        else display as text "   SE withheld (" cond(`c_withheld' == 1, "nonpositive variance estimate", "numerically unresolved") ")"
        if `qflag' {
            display as text "  leading firm direction: lambda1^2 / sum lambda^2 = " as result %5.3f `c_q1_share' ///
                as text "   max w^2 = " as result %6.4f `c_q1_max_w2'
            if `q1ok' {
                display as text "  q = 1 interval (KSS Section 6): [" as result %10.6g `c_q1_lb' as text ", " ///
                    as result %10.6g `c_q1_ub' as text "]   curvature " as result %6.3g `c_q1_curvature' ///
                    as text "   critical value " as result %5.3f `c_q1_critical'
            }
            else display as text "  q = 1 interval unavailable (status " `c_q1_status' ")"
            display as text "  reported interval: " cond(`useq1', "q = 1", "normal") ///
                cond("`interval'" == "auto", " (q = 1 when the leading share is at least 0.1)", "")
        }
        if `c_fallback' == 1 display as text "  split estimate nonpositive (" as result %10.3g `c_variance_raw' as text "); SE from the first term (KSS replacement)"
        if `c_fallback' == 2 display as text "  split estimate nonpositive (" as result %10.3g `c_variance_raw' as text "); SE from the conservative comparator (KSS replacement)"
        display as text "  movers with one split prediction: " as result %6.2f 100 * `c_one_path_rows' / `c_movers' as text "%" ///
            as text "   exceptional pairs: " as result %12.0fc `c_exc_pairs'
        if `c_predictions' == 1 {
            display as text "  movers per prediction: " as result %6.1f `c_pred_size1' as text " / " as result %6.1f `c_pred_size2' ///
                as text "   paths per mover: " as result %4.2f `c_pred_paths'
        }
        return scalar theta = `c_theta'
        return scalar se = `c_se'
        return scalar lb = `rep_lb'
        return scalar ub = `rep_ub'
        return scalar normal_lb = `c_lower'
        return scalar normal_ub = `c_upper'
        return local interval = cond(`useq1', "q1", "normal")
        return scalar theta_joint = `c_theta_joint'
        return scalar theta_fixed = `c_theta_fixed'
        return scalar V_offset = `c_offset_variance'
        if `qflag' {
            foreach q in lambda second share tail tail_mcse residual steps b vb theta1 identity ///
                s11 s12 s22 s22_raw fallback curvature critical lb ub status selected solves seconds max_w2 {
                return scalar q1_`q' = `c_q1_`q''
            }
        }
        return scalar V_split = `c_variance'
        return scalar V_raw = `c_variance_raw'
        return scalar fallback = `c_fallback'
        return scalar year_offset = `c_year_offset'
        return scalar withheld = `c_withheld'
        return scalar N_movers = `c_movers'
        return scalar N_stayers = `c_stayers'
        return scalar N_firms = `c_firms'
        return scalar N_one_split = `c_one_path_rows'
        return scalar exc_pairs = `c_exc_pairs'
        return scalar comparator = `c_comparator'
        return scalar bulk_mcse = `c_bulk_mcse'
        return scalar seconds = `c_seconds'
        if `c_predictions' == 1 {
            return scalar pred_size1 = `c_pred_size1'
            return scalar pred_size2 = `c_pred_size2'
            return scalar pred_paths = `c_pred_paths'
            return scalar seconds_predict = `c_seconds_predict'
        }
        return matrix ledger = `comp'
    }
    foreach which in gtest utest {
        if "``which''" == "" continue
        local label = cond("`which'" == "gtest", "Equal firm schedules across groups(`groups')", "User restrictions rmatrix(`rmatrix')")
        tempname m
        matrix `m' = ``which''
        local stat = `m'[1, colnumb(`m', "theta")]
        local se = `m'[1, colnumb(`m', "se")]
        local z = `m'[1, colnumb(`m', "z")]
        local p = `m'[1, colnumb(`m', "p_upper")]
        local rank = `m'[1, colnumb(`m', "rank")]
        local wh = `m'[1, colnumb(`m', "withheld")]
        display as text _n "`label' (KSS Remark 6, upper tail)"
        display as text "  rank " as result %8.0f `rank' as text "   statistic " as result %12.6g `stat' _c
        if `wh' == 0 display as text "   SE " as result %10.6g `se' as text "   z " as result %8.3f `z' as text "   p " as result %8.4f `p'
        else display as text "   p-value withheld (" cond(`wh' == 1, "nonpositive variance estimate", "numerically unresolved") ")"
        local pre = cond("`which'" == "gtest", "group", "r")
        return scalar `pre'_stat = `stat'
        return scalar `pre'_se = `se'
        return scalar `pre'_z = `z'
        return scalar `pre'_p = `p'
        return scalar `pre'_rank = `rank'
        return scalar `pre'_withheld = `wh'
        return matrix `pre'_ledger = `m'
    }
    return scalar N_workers = `nworkers'
    return local bulk = cond(`bulk' == 0, "exact", "signed_strata")
    return local rule "`rule'"
    return local predictions "`predictions'"
    return local fallback_rule = cond("`nofallback'" == "", "kss", "withhold")
    return local nuisance "`nuisance'"
    return local interval_rule "`interval'"
    return local year_offset_rule = cond("`nuisance'" == "none", "none", "full-sample year coefficient; variance of the fixed-offset estimate with the year change to first order")
    return scalar projections = `projections'
    return scalar entryprobes = `entryprobes'
    return scalar draws = `draws'
end

program define fevc_split__load, rclass
    local candidates fevc_split_dev.plugin
    if c(os) == "MacOSX" {
        local candidates `candidates' fevc_rust_macos_arm64.plugin fevc_rust_macos_x86_64.plugin
    }
    else if c(os) == "Unix" local candidates `candidates' fevc_rust_linux_x64.plugin
    else local candidates `candidates' fevc_rust_windows_x64.plugin
    foreach file of local candidates {
        capture findfile `file'
        if _rc continue
        capture program fevc__split_plugin, plugin using("`file'")
        capture scalar drop __fevc_split_schema
        capture plugin call fevc__split_plugin, splitschemav1
        if _rc == 0 {
            capture confirm scalar __fevc_split_schema
            if _rc == 0 {
                if scalar(__fevc_split_schema) >= 6 {
                    return local plugin fevc__split_plugin
                    exit
                }
            }
        }
        capture program drop fevc__split_plugin
    }
    display as error "fevc_split requires a native plugin with split-sample support (schema 6)"
    display as error "build one from this branch (rust/stata_backend) and place it on the adopath as fevc_split_dev.plugin"
    exit 199
end

program define fevc_split__call
    args plugin mode bulk draws seed threads alpha nfirms rule proj entry flags rm rrows
    quietly gen byte __keep_new = 0
    if `mode' == 3 {
        plugin call `plugin' __touse __f1 __f2 __dy __grp __keep_new, ///
            splitinferencev3 `mode' `bulk' `draws' `seed' `threads' `alpha' `nfirms' `rule' `proj' `entry' `flags' `rm' `rrows'
    }
    else {
        plugin call `plugin' __touse __f1 __f2 __dy __grp __keep_new, ///
            splitinferencev3 `mode' `bulk' `draws' `seed' `threads' `alpha' `nfirms' `rule' `proj' `entry' `flags'
    }
end

program define fevc_split__collect
    args out
    local names withheld theta variance se lower upper z p_upper first bulk bulk_mcse h_term addback ///
        addback_sign comparator cancellation min_m trace_error movers stayers firms person_years ///
        exc_pairs missing_rows rank submitted_rows common_firms solves case1 case2 case3 case4 case5 ///
        case6 max_route mean_route max_load sum_sq_load seconds seconds_rows seconds_frame draws ///
        precision two_path_rows pcg_iterations one_path_rows year_offset variance_raw fallback ///
        pred_size1 pred_size2 pred_size_max pred_paths seconds_predict predictions reserved ///
        theta_joint theta_fixed offset_variance q1_lambda q1_second q1_share q1_tail q1_tail_mcse ///
        q1_residual q1_steps q1_b q1_vb q1_theta1 q1_identity q1_s11 q1_s12 q1_s22 q1_s22_raw ///
        q1_fallback q1_curvature q1_critical q1_lb q1_ub q1_status q1_selected q1_solves q1_seconds ///
        q1_max_w2 reserved84 reserved85 reserved86 reserved87 reserved88 reserved89 reserved90 ///
        reserved91 reserved92 reserved93 reserved94 reserved95
    local k : word count `names'
    matrix `out' = J(1, `k', .)
    local j = 0
    foreach n of local names {
        local ++j
        matrix `out'[1, `j'] = scalar(__fevc_split_`n')
        scalar drop __fevc_split_`n'
    }
    matrix colnames `out' = `names'
end

* Map a user matrix (restriction id, firm value, weight) to internal firm indices.
mata:
void fevc_split_map(string scalar user, string scalar out, string scalar firmvar,
                    string scalar fidvar)
{
    real matrix U, R
    real colvector F, I, ids
    real scalar k, j
    transmorphic A, B

    U = st_matrix(user)
    F = st_data(., firmvar)
    I = st_data(., fidvar)
    A = asarray_create("real")
    for (k = 1; k <= rows(F); k++) asarray(A, F[k], I[k])
    ids = uniqrows(U[., 1])
    B = asarray_create("real")
    for (j = 1; j <= rows(ids); j++) asarray(B, ids[j], j)
    R = J(rows(U), 3, .)
    for (k = 1; k <= rows(U); k++) {
        if (!asarray_contains(A, U[k, 2])) {
            errprintf("rmatrix() references firm id %g, which is not in the estimation sample\n", U[k, 2])
            exit(459)
        }
        if (missing(U[k, 3])) {
            errprintf("rmatrix() has a missing weight\n")
            exit(459)
        }
        R[k, .] = (asarray(B, U[k, 1]), asarray(A, U[k, 2]), U[k, 3])
    }
    st_matrix(out, R)
    st_local("__fevc_split_rrows", strofreal(rows(ids)))
}
end
