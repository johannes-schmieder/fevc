*! version 0.7.0 22dec2026
*! Test of many linear restrictions on the firm effects (Kline, Saggio and
*! Soelvsten 2020, Remark 6) with their split-sample variance, on the native
*! backend: equal firm effects across groups of workers, or within classes of
*! firms. See help fevc_test.

program define fevc_test, rclass sortpreserve
    version 15.0
    local cmdline `"fevc_test `0'"'
    syntax varname(numeric) [if] [in], Worker(varname) Firm(varname)      ///
        [EQUALGroups(varname) EQUALWithin(varname)                       ///
         CONTROLs(varlist numeric fv) PAIRrule(string)                   ///
         PROBES(integer 200) INFERENCEDraws(integer 64)                  ///
         SEED(integer 8675309) NATIVEThreads(string) GENerate(name)      ///
         PREDICTIONSETS(string) PREDICTIONSEED(integer 1)]
    local y `varlist'
    if ("`equalgroups'"!="")+("`equalwithin'"!="")!=1 {
        di as error "specify one of equalgroups() and equalwithin()"
        exit 198
    }
    if "`pairrule'"=="" local pairrule made
    if !inlist("`pairrule'","made","kss") {
        di as error "pairrule() must be made or kss"
        exit 198
    }
    if !inrange(`probes',4,100000) {
        di as error "probes() must be an integer from 4 through 100000"
        exit 198
    }
    if !inrange(`inferencedraws',2,4096) {
        di as error "inferencedraws() must be an integer from 2 through 4096"
        exit 198
    }
    if !inrange(`seed',1,2147483629) {
        di as error "seed() must be an integer from 1 through 2147483629"
        exit 198
    }
    // One choice without the option: with several the test has less power on thin networks
    // (docs/RESTRICTION_TEST.md). For the rule of inference(split), which
    // goes by the size of the network, the plugin takes zero.
    if `"`predictionsets'"'=="" local predictionsets 1
    else {
        capture confirm integer number `predictionsets'
        if _rc local predictionsets 0
        if !inrange(`predictionsets',1,16) {
            di as error "predictionsets() must be an integer from 1 through 16"
            exit 198
        }
    }
    if !inrange(`predictionseed',0,2147483647) {
        di as error "predictionseed() must be an integer from 0 through 2147483647"
        exit 198
    }
    if "`generate'"!="" confirm new variable `generate'
    quietly fevc__native_threads `"`nativethreads'"'
    local threads = r(selected)

    local classes = "`equalwithin'"!=""
    local code `equalgroups'`equalwithin'
    marksample touse
    markout `touse' `worker' `firm' `code', strok
    if "`controls'"!="" markout `touse' `controls'
    quietly count if `touse'
    if r(N)==0 error 2000

    tempvar w f g keep bad
    quietly {
        egen double `w' = group(`worker') if `touse'
        egen double `f' = group(`firm') if `touse'
        egen double `g' = group(`code') if `touse'
        local owner = cond(`classes',"`f'","`w'")
        bysort `touse' `owner' (`g'): generate byte `bad' = `g'[1]!=`g'[_N] if `touse'
        count if `bad'==1
    }
    if r(N) {
        if `classes' di as error "equalwithin(`code') must be constant within `firm'"
        else di as error "equalgroups(`code') must be constant within `worker'"
        exit 459
    }
    local columns
    if "`controls'"!="" {
        // A base or omitted level comes as a column of zeros, which adds nothing.
        fvrevar `controls' if `touse'
        local columns `r(varlist)'
    }
    local width : word count `columns'

    _fevc_test_plugin
    local plugin `r(plugin)'
    quietly generate byte `keep' = 0
    local kss = "`pairrule'"=="kss"
    // Without its own output: the plugin writes its code before the message.
    capture plugin call `plugin' `touse' `w' `f' `g' `y' `keep' `columns', ///
        restrictiontestv1 `classes' `inferencedraws' `probes' `seed' `threads' `kss' 0 `width' ///
        `predictionsets' `predictionseed'
    local rc = _rc
    if `rc'==1 exit 1
    if `rc' {
        _fevc_test_refused `plugin' `rc' `"`code'"'
        exit r(rc)
    }

    local names theta rank gain correction variance replaced estimate first_split    ///
        first_single first_contrast first_stayers bound separable dependence         ///
        pair_correction z p variance_error error_draws error_sampling error_entries  ///
        error_first theta_error largest_gain largest_share trace_error exact units   ///
        contrasts one_prediction records matches workers stayers firms firms_shared  ///
        firms_single groups pairs solves seconds_plan seconds_geometry seconds_evaluate ///
        exact_ratios withheld rounding control_share design_ratio design_error       ///
        design_draws unadjusted prediction_sets prediction_seed choice_spread        ///
        replaced_sets
    foreach name of local names {
        tempname `name'
        scalar ``name'' = scalar(__fevc_test_`name')
        scalar drop __fevc_test_`name'
    }
    quietly count if `keep'==1
    if missing(`theta') | missing(`variance') | r(N)!=`records' | `rank'<1 |          ///
        missing(`z')!=(`withheld'!=0) | missing(`choice_spread') |                    ///
        !inrange(`prediction_sets',1,16) | `prediction_seed'!=`predictionseed' |      ///
        (`predictionsets' & `prediction_sets'!=`predictionsets') |                    ///
        !inrange(`replaced_sets',0,`prediction_sets') | (`replaced'>0)!=(`replaced_sets'>0) {
        di as error "the native plugin returned an inconsistent test result"
        exit 498
    }
    local reason
    if `withheld' local reason "no estimate of the variance is positive"
    if `withheld'==2 local reason "the standard error is within the rounding error of the statistic"
    if `withheld'==3 local reason "the variance cannot be corrected for the fitted controls"
    tempname se se_unadjusted
    scalar `se' = sqrt(cond(`variance'>0,`variance',.))
    scalar `se_unadjusted' = sqrt(cond(`unadjusted'>0,`unadjusted',.))
    // The plugin's normal tail has seven digits.
    scalar `p' = normal(-`z')

    di as text _n "Test of many linear restrictions on the firm effects (KSS 2020, Remark 6)"
    if `classes' di as text "H0: firm effects are equal within the classes of " as result "`code'"
    else di as text "H0: the firm effects of the groups of " as result "`code'" ///
        as text " differ by constants only"
    if `width' di as text "Controls in both models: " as result `"`controls'"'
    di as text _n "Observations" _col(16) "=" as result %12.0fc `records'            ///
        as text _col(38) "Firms" _col(60) "=" as result %12.0fc `firms'
    di as text "Workers" _col(16) "=" as result %12.0fc `workers'+`stayers'           ///
        as text _col(38) cond(`classes',"Classes with a firm","  in two groups or more") ///
        _col(60) "=" as result %12.0fc cond(`classes',`groups',`firms_shared')
    di as text "Matches" _col(16) "=" as result %12.0fc `matches'+`stayers' _c
    if !`classes' di as text _col(38) "  in one group only" _col(60) "="              ///
        as result %12.0fc `firms_single'
    else di
    di as text "Restrictions" _col(16) "=" as result %12.0fc `rank'                    ///
        as text _col(38) "Units, one prediction" _col(60) "="                        ///
        as result %11.1f 100*`one_prediction'/`units' as text "%"
    di as text _n "{hline 13}{c TT}{hline 58}"
    di as text %12s abbrev("`y'",12) " {c |}  Statistic    Std. err.        z     P>z"
    di as text "{hline 13}{c +}{hline 58}"
    di as text %12s "theta" " {c |} " as result %10.0g `theta' "   " %10.0g `se'       ///
        "  " %7.2f `z' "   " %5.3f `p'
    di as text "{hline 13}{c BT}{hline 58}"
    di as text "Upper tail of the normal distribution."
    if `kss' di as text "Pairs of units: the rules of KSS's supplement."
    // With exact entries a very dense panel can still have a sample of its pairs.
    if `exact' & `variance_error'==0 di as text "Exact leave-out ratios: no numerical error."
    else di as text "Numerical standard error from random projections and draws: "     ///
        as result %4.2f 100*`theta_error'/`se' as text "% of the"                      ///
        _n "standard error in the statistic, " as result %4.2f                       ///
        50*`variance_error'/`variance' as text "% in the standard error."
    if `prediction_sets'>1 di as text "Variance averaged over "                      ///
        as result `prediction_sets' as text " choices of the prediction sets;"       ///
        _n "one choice alone moves the standard error by about "                      ///
        as result %3.1f 50*`choice_spread'/`variance' as text "%."
    if `withheld' di as text "Note: `reason';" _n "      no test is reported."
    if `withheld'==2 di as text "      The outcome is nearly a sum of worker and firm effects"      ///
        cond(`width'," and controls","") "."
    if `width' di as text "Largest share of one control direction in one worker: "       ///
        as result %4.3f `control_share'
    if `design_draws' {
        di as text "Note: this share is above 0.1. In simulations the variance estimate with"
        di as text "      fitted controls is " as result %4.2f `design_ratio' as text          ///
            " times that with known ones (std. err. " as result %4.2f `design_error' as text ")."
        if `design_ratio'<1 & `withheld'!=3 di as text                                    ///
            "      It is divided by this; the standard error without it is "               ///
            as result trim(string(`se_unadjusted',"%9.0g")) as text "."
        else if `withheld'!=3 di as text "      It is not adjusted."
    }
    if `prediction_sets'>1 & `replaced_sets' di as text "Note: the variance estimate of "  ///
        as result `replaced_sets' as text " of the " as result `prediction_sets'        ///
        as text " choices is not positive;" _n "      its first term"                  ///
        cond(`replaced'==2," or a bound","") ", which is larger, replaces it in the average."
    else if `replaced'==1 di as text "Note: the variance estimate is not positive;"    ///
        _n "      its first term, which is larger, replaces it."
    else if `replaced'==2 di as text "Note: the variance estimate and its first term are" ///
        _n "      not positive; a bound replaces them."
    if `rank'<10 di as text "Note: fewer than 10 restrictions; the normal"             ///
        " approximation needs many."
    if `largest_share'>.1 di as text "Note: one unit has a part in "                   ///
        as result %2.0f 100*`largest_share' as text "% of the quadratic part of the"   ///
        _n "      variance; the normal approximation needs many units."
    if `largest_gain'>.6 di as text "Note: one unit has " as result %4.2f              ///
        `largest_gain' as text " of the at most 1 it can have in the restrictions;"    ///
        _n "      the normal approximation needs small shares."

    if "`generate'"!="" {
        quietly generate byte `generate' = `keep'==1
        label variable `generate' "Sample of fevc_test"
    }
    tempname terms error
    matrix `terms' = (`first_contrast',`first_split',`first_single',`first_stayers', ///
        `separable',`dependence',`pair_correction',`estimate',`bound')
    matrix colnames `terms' = first_contrast first_split first_single first_stayers  ///
        separable dependence pair_correction estimate bound
    matrix rownames `terms' = variance
    matrix `error' = (`error_draws',`error_sampling',`error_entries',`error_first')
    matrix colnames `error' = draws pairs entries ratios
    matrix rownames `error' = variance
    return scalar theta = `theta'
    return scalar r = `rank'
    return scalar se = `se'
    return scalar z = `z'
    return scalar p = `p'
    return scalar variance = `variance'
    if `width' {
        return scalar control_share = `control_share'
        return scalar se_unadjusted = `se_unadjusted'
        return scalar design_ratio = `design_ratio'
        return scalar design_error = `design_error'
        return scalar design_draws = `design_draws'
    }
    return scalar gain = `gain'
    return scalar correction = `correction'
    return scalar replaced = `replaced'
    return scalar replaced_sets = `replaced_sets'
    return scalar theta_error = `theta_error'
    return scalar variance_error = `variance_error'
    return scalar rounding = `rounding'
    return scalar one_prediction = `one_prediction'/`units'
    return scalar largest_gain = `largest_gain'
    return scalar largest_share = `largest_share'
    return scalar trace_error = `trace_error'
    return scalar N = `records'
    return scalar N_units = `units'
    return scalar N_matches = `matches'+`stayers'
    return scalar N_workers = `workers'+`stayers'
    return scalar N_stayers = `stayers'
    return scalar N_firms = `firms'
    if `classes' return scalar N_classes = `groups'
    else {
        return scalar N_groups = `groups'
        return scalar firms_common = `firms_shared'
        return scalar firms_only = `firms_single'
    }
    return scalar exact = `exact'
    return scalar exact_ratios = `exact_ratios'
    return scalar probes = `probes'
    return scalar draws = `inferencedraws'
    return scalar seed = `seed'
    return scalar prediction_sets = `prediction_sets'
    return scalar prediction_seed = `prediction_seed'
    return scalar choice_spread = `choice_spread'
    return scalar native_threads = `threads'
    return scalar pairs = `pairs'
    return scalar solves = `solves'
    return scalar seconds = `seconds_plan'+`seconds_geometry'+`seconds_evaluate'
    return matrix variance_terms = `terms'
    return matrix variance_errors = `error'
    return local withheld "`reason'"
    return local pairrule "`pairrule'"
    return local controls `"`controls'"'
    return local code "`code'"
    return local hypothesis = cond(`classes',"equalwithin","equalgroups")
    return local firm "`firm'"
    return local worker "`worker'"
    return local depvar "`y'"
    return local cmdline `"`cmdline'"'
    return local cmd "fevc_test"
end

* The native plugin of this platform, if it carries the test.
program define _fevc_test_plugin, rclass
    version 15.0
    // Stata for the terminal reports the operating system of a Mac as Unix.
    if strpos("`c(machine_type)'","Mac")==1 {
        local file = cond(strpos("`c(machine_type)'","Apple Silicon")>0,             ///
            "fevc_rust_macos_arm64.plugin","fevc_rust_macos_x86_64.plugin")
    }
    else if c(os)=="Unix" local file fevc_rust_linux_x64.plugin
    else local file fevc_rust_windows_x64.plugin
    capture program fevc__test_native, plugin using("`file'")
    if _rc & _rc!=110 {
        di as error "fevc_test needs the native plugin of fevc, which could not be loaded (`file')"
        exit 199
    }
    local schema 0
    capture scalar drop __fevc_split_schema
    capture plugin call fevc__test_native, splitschemav1
    if !_rc {
        capture local schema = scalar(__fevc_split_schema)
        capture scalar drop __fevc_split_schema
    }
    if `schema'<11 {
        capture program drop fevc__test_native
        di as error "the installed native plugin of fevc predates fevc_test; update fevc and restart Stata"
        exit 199
    }
    return local plugin fevc__test_native
end

* What a refusal of the plugin means, and the return code.
program define _fevc_test_refused, rclass
    version 15.0
    args plugin rc code
    capture plugin call `plugin', lasterror
    capture local native = scalar(__vckss_rust_error_code)
    local detail `"$__vckss_rust_error_detail"'
    capture macro drop __vckss_rust_error_status
    capture macro drop __vckss_rust_error_detail
    capture scalar drop __vckss_rust_error_code
    if "`native'"=="" local native .
    // The message follows "STATUS [phase]: ".
    local at = strpos(`"`detail'"',"]: ")
    local message = cond(`at',substr(`"`detail'"',`at'+3,.),`"`detail'"')
    local out = cond(`rc'==198,498,`rc')
    if inlist(`native',30,31,75,82,84) {
        local out 459
        di as error `"`message'"'
        if `native'==30 di as error "The test needs workers who change firms, and firms that stay connected when one worker is left out."
        if `native'==31 di as error "The sample is not unique; restrict it with if or in."
        if `native'==82 di as error "Firms outside the leave-out connected set do not count."
        if inlist(`native',75,84) di as error "Leave out or combine controls()."
    }
    else if strpos(`"`message'"',"group takes one value only") {
        local out 459
        di as error "equalgroups(`code') takes one value only"
    }
    else if `native'==40 & strpos(`"`message'"',"planning the split-sample") {
        local out 498
        di as error `"`message'"'
        di as error "The network has long detours only, as a ring of firms does, and the variance estimate would take too much work."
    }
    else if `"`message'"'!="" di as error `"the native test failed: `message'"'
    else di as error "the native test failed with return code `rc'"
    return scalar rc = `out'
end
