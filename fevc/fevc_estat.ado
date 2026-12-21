*! Implements estat summaries for fevc results, including decomposition,
*! sample selection, computation, numerical diagnostics, and the details of
*! the standard errors of the components.

program define fevc_estat, rclass
    version 15.0
    if "`e(cmd)'" != "fevc" |                                ///
        inlist("`e(status)'", "WITHHELD", "ALPHA", "RELEASED") {
        error 301
    }

    gettoken subcommand 0 : 0, parse(" ,")
    local subcommand = lower(strtrim("`subcommand'"))
    if "`subcommand'" == "" {
        di as err "estat subcommand required"
        di as err "available subcommands are decomposition, sample, computation, diagnostics, and inference"
        exit 198
    }

    local length = strlen("`subcommand'")
    if `length' >= 3 & "`subcommand'" == substr("decomposition",1,`length') {
        _fevc_estat_decomposition `0'
    }
    else if `length' >= 3 & "`subcommand'" == substr("sample",1,`length') {
        _fevc_estat_sample `0'
    }
    else if `length' >= 3 & "`subcommand'" == substr("computation",1,`length') {
        _fevc_estat_computation `0'
    }
    else if `length' >= 3 & "`subcommand'" == substr("diagnostics",1,`length') {
        _fevc_estat_diagnostics `0'
    }
    else if `length' >= 3 & "`subcommand'" == substr("inference",1,`length') {
        _fevc_estat_inference `0'
    }
    else if "`subcommand'" == "split" {
        // fevc_split is a development tool that fevc.pkg does not ship.
        capture which fevc_split
        if _rc {
            di as err "estat split is a development tool that is not part of the installed package;"
            di as err "inference(split) reports split-sample standard errors"
            exit 199
        }
        _fevc_estat_split `0'
        return add
    }
    else {
        di as err "estat subcommand `subcommand' is not allowed after fevc"
        exit 198
    }
end

program define _fevc_estat_decomposition
    version 15.0
    syntax [, FULL]
    if "`full'" != "" fevc__display, decompositiononly full
    else fevc__display, decompositiononly
end

program define _fevc_estat_sample
    version 15.0
    if strtrim(`"`0'"') != "" {
        di as err "estat sample does not allow options"
        exit 198
    }

    di as txt _newline "FEVC estimation sample"
    di as txt "{hline 61}"
    di as txt %-38s "Requested rows" as result %20.0fc e(N_requested)
    di as txt %-38s "Complete-case rows" as result %20.0fc e(N_complete)
    di as txt %-38s "Retained stored rows" as result             ///
        %20.0fc e(N_retained)
    di as txt %-38s "Retained physical observations" as result  ///
        %20.0fc e(N_physical)
    di as txt "{hline 61}"
    di as txt %-38s "Incomplete rows removed" as result          ///
        %20.0fc e(N_requested)-e(N_complete)
    if e(N_stayer_option_dropped)>0 & e(N_stayer_option_dropped)<. {
        di as txt %-38s "Rows excluded by stayers(movers)" as result ///
            %20.0fc e(N_stayer_option_dropped)
    }

    if "`e(deletion)'" == "match" & "`e(stayers)'" == "both" {
        di as txt _newline "Mover-graph selection (stayers are assessed afterward)"
    }
    else di as txt _newline "Selection stages"
    di as txt %-38s "Rows in selected initial component"        ///
        as result %20.0fc e(N_initial_component)
    local selection_input = cond("`e(deletion)'"=="match",       ///
        "Mover input rows", "Leave-out input rows")
    local selection_removed = cond("`e(deletion)'"=="match",    ///
        "Rows removed before mover graph",                       ///
        "Rows removed before leave-out pruning")
    di as txt %-38s "`selection_input'" as result                ///
        %20.0fc e(N_mover_input)
    if "`e(deletion)'" == "match" & "`e(stayers)'" == "both" {
        tempname sample_accounting
        matrix `sample_accounting' = e(stayer_hybrid_sample_accounting)
        di as txt %-38s "Retained mover stored rows" as result  ///
            %20.0fc `sample_accounting'[1,1]
    }
    di as txt %-38s "Initial-component rows removed" as result  ///
        %20.0fc e(N_initial_component_dropped)
    di as txt %-38s "`selection_removed'" as result             ///
        %20.0fc e(N_mover_dropped)
    di as txt %-38s "Rows removed by graph pruning" as result   ///
        %20.0fc e(N_graph_dropped)

    if "`e(deletion)'" == "match" & "`e(stayers)'" == "both" {
        // e(N_stayers) and e(N_stayer_rows) count original one-unit
        // histories; the included population is the stayer_hybrid record.
        di as txt _newline "Combined mover-stayer population"
        di as txt %-38s "Original stayer workers" as result      ///
            %20.0fc e(N_stayers)
        di as txt %-38s "Original stayer stored rows" as result ///
            %20.0fc e(N_stayer_rows)
        if !missing(e(stayer_hybrid_N_stayers)) {
            di as txt %-38s "Stayers with one physical row" as result ///
                %20.0fc e(stayer_hybrid_N_singleton_drop)
            di as txt %-38s "Stayers outside retained firms" as result ///
                %20.0fc e(stayer_hybrid_N_unattached)
            di as txt %-38s "Included stayer workers" as result  ///
                %20.0fc e(stayer_hybrid_N_stayers)
            di as txt %-38s "Included stayer stored rows" as result ///
                %20.0fc e(stayer_hybrid_N_stayer_rows)
        }
        di as txt "Deletion convention: " as result             ///
            "`e(stayer_hybrid_deletion)'"
        di as txt "Assumption: " as result                       ///
            "`e(stayer_hybrid_assumption)'"
    }

    di as txt _newline "Retained design"
    di as txt %-38s "Worker levels" as result %20.0fc e(worker_levels)
    di as txt %-38s "Firm levels" as result %20.0fc e(firm_levels)
    di as txt %-38s "Deletion units" as result %20.0fc e(deletion_units)
    di as txt %-38s "Target-weight sum" as result               ///
        %20.7g e(target_weight_sum)
    di as txt "Target population: " as result "`e(target_population)'"
    di as txt "Sample rule: " as result "`e(sample_selection)'"

    if "`e(deletion)'" == "match" {
        di as txt _newline "Mover-graph pruning certificate"
        di as txt %-38s "Initial deletion edges" as result       ///
            %20.0fc e(graph_edges)
        di as txt %-38s "Retained deletion edges" as result      ///
            %20.0fc e(graph_retained_edges)
        di as txt %-38s "Insufficient-history workers removed"   ///
            as result %20.0fc e(graph_insufficient_workers)
        di as txt %-38s "Articulation workers removed" as result ///
            %20.0fc e(graph_articulation_workers)
        di as txt %-38s "Bridge deletion units removed" as result ///
            %20.0fc e(graph_bridge_units_removed)
        di as txt %-38s "Final bridge deletion units" as result ///
            %20.0fc e(graph_final_bridge_units)
        di as txt "Connectedness: " as result "`e(connectedness_status)'"
    }
end

program define _fevc_estat_computation
    version 15.0
    if strtrim(`"`0'"') != "" {
        di as err "estat computation does not allow options"
        exit 198
    }

    local engine = lower(strtrim(`"`e(engine_selected)'"'))
    if "`engine'" == "" | upper("`engine'") == "NOT_APPLICABLE" {
        local engine "not applicable"
    }
    local preconditioner = lower(strtrim(`"`e(preconditioner_selected)'"'))
    if "`preconditioner'" == "" |                         ///
        upper("`preconditioner'") == "NOT_APPLICABLE" {
        local preconditioner "not applicable"
    }

    di as txt _newline "FEVC computation"
    di as txt "Algorithm: " as result "`e(algorithm)'"
    di as txt "Backend: requested=" as result "`e(backend_requested)'" ///
        as txt "; selected=" as result "`e(backend_selected)'"
    di as txt "Backend routing: " as result "`e(backend_routing_reason)'"
    di as txt "RNG: requested=" as result "`e(rng_requested)'"  ///
        as txt "; selected=" as result "`e(rng_selected)'"

    if "`e(algorithm)'" == "jla" {
        di as txt "Engine: requested=" as result "`e(engine_requested)'" ///
            as txt "; selected=" as result "`engine'"
        di as txt "Preconditioner: requested=" as result        ///
            "`e(preconditioner_requested)'" as txt "; selected=" ///
            as result "`preconditioner'"
        di as txt "Routing: " as result "`e(routing_reason)'"
        di as txt "JLA work: probes=" as result %9.0fc e(probes) ///
            as txt "; batch=" as result %9.0fc e(batch)          ///
            as txt "; seed=" as result %12.0fc e(seed)
        di as txt "PCG: tolerance=" as result %10.3g e(tolerance) ///
            as txt "; maximum iterations=" as result            ///
            %10.0fc e(maxiter)
    }
    else {
        di as txt "Identified coefficients: " as result         ///
            %12.0fc e(parameters)
    }

    if e(backend_fallback) == 1 {
        di as txt "Backend fallback: " as result                 ///
            "`e(backend_fallback_reason)'" as txt " at "         ///
            as result "`e(backend_fallback_phase)'"
    }
    else di as txt "Backend fallback: " as result "none"

    local fallback = upper(strtrim(`"`e(fallback_status)'"'))
    if !inlist("`fallback'", "", "NOT_NEEDED", "NOT_APPLICABLE") {
        di as txt "Solver fallback: " as result "`e(fallback_status)'"
        di as txt "  `e(fallback_message)'"
    }
    di as txt "Active processors reported by Stata: " as result ///
        %9.0fc e(active_processors)
    di as txt "Resource envelope: " as result %8.3g e(memory_gib) ///
        as txt " GiB"
end

program define _fevc_estat_diagnostics
    version 15.0
    if strtrim(`"`0'"') != "" {
        di as err "estat diagnostics does not allow options"
        exit 198
    }

    di as txt _newline "FEVC numerical diagnostics"
    di as txt %-39s "Maximum leverage" as result                ///
        %20.7g e(max_leverage)
    if e(information_rcond) < . {
        di as txt %-39s "Information reciprocal condition"      ///
            as result %20.7g e(information_rcond)
    }
    if e(inverse_relres) < . {
        di as txt %-39s "Inverse relative residual" as result   ///
            %20.7g e(inverse_relres)
    }
    if "`e(algorithm)'" == "jla" {
        di as txt %-39s "Maximum solver iterations" as result   ///
            %20.0fc e(solver_iterations)
        di as txt %-39s "Maximum complete-system residual"      ///
            as result %20.7g e(solver_max_residual)
        if e(correction_reciprocal_residual) < . {
            di as txt %-39s "Correction reciprocal residual"    ///
                as result %20.7g e(correction_reciprocal_residual)
        }
        if e(target_identity_residual) < . {
            di as txt %-39s "Target identity residual" as result ///
                %20.7g e(target_identity_residual)
        }
    }
    di as txt %-39s "Weighted residual sum of squares" as result ///
        %20.7g e(weighted_rss)
    di as txt %-39s "Target-weighted outcome variance" as result ///
        %20.7g e(target_outcome_variance)
    di as txt %-39s "Regression-weighted outcome variance"       ///
        as result %20.7g e(regression_outcome_variance)
    di as txt %-39s "Residual variance" as result               ///
        %20.7g e(residual_variance)

    if e(memory_forecast_bytes) > 0 & e(memory_forecast_bytes) < . {
        di as txt %-39s "Forecast peak memory (GiB)" as result   ///
            %20.4f e(memory_forecast_bytes)/1073741824
    }
    if e(fit_seconds) < . {
        di as txt _newline "Stage timings (seconds)"
        di as txt %-39s "Sample selection" as result            ///
            %20.4f e(sample_selection_seconds)
        di as txt %-39s "Fit" as result %20.4f e(fit_seconds)
        di as txt %-39s "Leverage" as result                    ///
            %20.4f e(leverage_seconds)
        di as txt %-39s "Target calculation" as result          ///
            %20.4f e(target_seconds)
        di as txt %-39s "Correction" as result                  ///
            %20.4f e(correction_seconds)
        di as txt %-39s "Validation" as result                  ///
            %20.4f e(validation_seconds)
    }

    fevc__display, numericaldiagnosticsonly
    if inlist("`e(inference_model)'", "structured_common", "structured_leverage") | ///
        "`e(inference_variance_fit)'"=="leaveout_residual" {
        fevc__display, inferencediagnosticsonly
    }
    if inlist("`e(inference_variance_fit)'","repeat_measurement","split_sample") {
        di as txt _newline "Standard errors of the components: type " ///
            as result "estat inference" as txt "."
    }
    di as txt _newline "Type " as result "ereturn list" as txt ///
        " for the complete machine-readable diagnostic record."
end

// The standard errors of the components in detail: for every component
// both intervals, the regime and why, the leading direction and the search,
// then the method and its assumptions.
program define _fevc_estat_inference
    version 15.0
    if strtrim(`"`0'"') != "" {
        di as err "estat inference does not allow options"
        exit 198
    }
    if inlist("`e(inference_variance_fit)'","repeat_measurement","split_sample") {
        fevc__display, inferencediagnosticsonly
        exit
    }
    di as txt _newline "Standard errors of the components: not computed for this fit."
    if e(inference_auto)==1 & `"`e(inference_auto_reason)'"'!="" & ///
        inlist("`e(inference_request)'","split","model") {
        di as txt "{p 0 2 2}inference(`e(inference_request)') returned point estimates only: " ///
            `"`e(inference_auto_reason)'"' ".{p_end}"
    }
    else if e(inference_auto)==1 & `"`e(inference_auto_reason)'"'!="" {
        // inference(auto) under the test switch split_first tried
        // split-sample standard errors first; both reasons are shown, in
        // that order. Otherwise there is one.
        local reason `"`e(inference_auto_reason)'"'
        if `"`e(inference_split_reason)'"'!="" {
            local reason `"`e(inference_split_reason)'; repeat-measurement standard errors: `reason'"'
        }
        di as txt `"{p 0 2 2}The default returned point estimates only: `reason'.{p_end}"'
    }
    else if "`e(projection_effect)'"!="" {
        di as txt "{p 0 2 2}With project() the components have point estimates " ///
            "only; the projection results are in e(projection_results).{p_end}"
    }
    else {
        di as txt "{p 0 2 2}They were not requested (inference(none)); the "     ///
            "default, inference(auto), computes them.{p_end}"
    }
end

* estat split (development, opt-in): the KSS split-sample standard error and interval of the
* firm variance for a two-period fit, on the sample and settings of the fit, from fevc_split.
* Supported: two periods given by time(), no weights, controls absent or one indicator of the
* second period (the year change; nuisance(joint) or nuisance(fixedoffset) as fitted), all
* records (stayers(both)), deletion(match) or deletion(observation) (equal here), any
* centering() (it cancels within a worker). Everything else is refused with the reason. The
* model-based results in e() are not changed; results are returned in r().
program define _fevc_estat_split, rclass
    version 15.1
    syntax , Time(varname) [Worker(varname) Firm(varname) CONTrols(varlist numeric) ///
        THReads(integer 0) INTerval(string) PROJections(integer -1) ///
        DRAWs(integer 64) SEED(integer 20261119) EXACT Level(cilevel)]
    * Some fevc routes leave e(cmdline) empty; then worker(), firm() and controls() are given.
    local cmdline `"`e(cmdline)'"'
    if `"`cmdline'"' != "" {
        gettoken cmd rest : cmdline
        _fevc_estat_split_parse `rest'
        local y `r(depvar)'
        local controls `r(controls)'
        local worker `r(worker)'
        local firm `r(firm)'
        if `"`r(weight)'"' != "" | "`r(targetweight)'`r(deletionid)'" != "" {
            di as err "estat split: weights, targetweight() and deletionid() are not supported"
            exit 198
        }
    }
    else {
        if "`worker'" == "" | "`firm'" == "" {
            di as err "estat split: e(cmdline) is empty; specify worker(), firm() and any controls()"
            exit 198
        }
        local y `e(depvar)'
        if e(controls_count) < . & `: word count `controls'' != e(controls_count) {
            di as err "estat split: controls() must list the `=e(controls_count)' controls of the fit"
            exit 198
        }
        if e(targetweight_option_supplied) == 1 | e(deletionid_option_supplied) == 1 {
            di as err "estat split: targetweight() and deletionid() are not supported"
            exit 198
        }
    }
    if "`e(stayers)'" != "both" {
        di as err "estat split: the fit must include eligible stayers (stayers(both)); stayers(movers) changes the population"
        exit 198
    }
    tempvar touse
    quietly generate byte `touse' = e(sample)
    quietly levelsof `time' if `touse', local(periods)
    if `: word count `periods'' != 2 {
        di as err "estat split: time() must take exactly two values in the estimation sample"
        exit 459
    }
    local t2 : word 2 of `periods'
    local nuis none
    local nc : word count `controls'
    if `nc' > 1 {
        di as err "estat split: controls other than one year indicator are not supported"
        exit 198
    }
    if `nc' == 1 {
        tempvar check
        quietly generate byte `check' = (`controls' == (`time' == `t2')) if `touse'
        quietly count if `touse' & `check' != 1
        if r(N) {
            di as err "estat split: the control `controls' is not the indicator of the second period"
            exit 198
        }
        local nuis = cond("`e(nuisance)'" == "fixedoffset", "fixedoffset", "joint")
    }
    tempname K
    matrix `K' = e(kss)
    local fevc_point = `K'[1, colnumb(`K', "firm_variance")]
    local fevc_n = e(N)
    local opts worker(`worker') firm(`firm') time(`time') nuisance(`nuis') threads(`threads') ///
        draws(`draws') seed(`seed') level(`level')
    if "`interval'" != "" local opts `opts' interval(`interval')
    if "`exact'" != "" local opts `opts' projections(0) exactbulk
    else if `projections' >= 0 local opts `opts' projections(`projections')
    preserve
    quietly keep if `touse'
    fevc_split `y', `opts'
    local n_split = 2 * (r(N_movers) + r(N_stayers))
    local gap = (r(theta) - `fevc_point') / r(se)
    return add
    restore
    di as txt "fevc point (" cond("`e(algorithm)'" == "exact", "exact leverages", "`e(probes)' projections") "): " ///
        as res %12.6g `fevc_point' as txt "   difference / split SE: " as res %8.3f `gap' 
    if `n_split' != `fevc_n' {
        di as txt "note: fevc_split retained " as res `n_split' as txt " records; the fit used " as res `fevc_n'
    }
    return scalar fevc_point = `fevc_point'
    return scalar N_fevc = `fevc_n'
    return scalar N_split = `n_split'
    return local fevc_nuisance "`nuis'"
end

program define _fevc_estat_split_parse, rclass
    syntax varlist(numeric fv min=1) [if] [in] [fw], WORKER(varname) FIRM(varname) ///
        [TARGETWeight(varname) DELETIONID(varname) *]
    gettoken depvar controls : varlist
    return local depvar `depvar'
    return local controls `controls'
    return local worker `worker'
    return local firm `firm'
    return local weight `"`weight'`exp'"'
    return local targetweight `targetweight'
    return local deletionid `deletionid'
end
