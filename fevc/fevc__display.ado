*! Displays fevc estimates, inference, and numerical diagnostics from e().

program define fevc__display
    version 15.0
    syntax [, DECOMPOSITIONonly FULL INFERENCEdiagnosticsonly NUMERICALdiagnosticsonly]

    quietly fevc__stayer_population_post

    if "`numericaldiagnosticsonly'"!="" {
        _fevc_display_numerical
        exit
    }
    // estat inference: the details of the standard errors of the components.
    if "`inferencediagnosticsonly'" != "" {
        if "`e(inference_variance_fit)'"=="repeat_measurement" _fevc_display_inference_details
        else if "`e(inference_variance_fit)'"=="split_sample" _fevc_display_split_details
        else if "`e(inference_variance_fit)'"=="leaveout_residual" _fevc_display_residual_se
        else _fevc_display_structured
        exit
    }

    if "`decompositiononly'" != "" {
        if "`full'" != "" _fevc_display_full
        else _fevc_display_decomp
        exit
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
    local backend = lower(strtrim(`"`e(backend_selected)'"'))
    if "`backend'" == "" local backend "not selected"

    local retained_percent = 100*e(N_retained)/e(N_requested)
    di as txt _newline "KSS leave-out variance decomposition"
    di as txt "Sample: " as result %12.0fc e(N_retained)          ///
        as txt " of " as result %12.0fc e(N_requested)           ///
        as txt " requested rows retained ("                      ///
        as result %5.1f `retained_percent' as txt "%)"
    if e(N_physical) != e(N_retained) {
        di as txt "Physical observations: " as result %12.0fc e(N_physical)
    }
    di as txt "Dimensions: " as result %10.0fc e(worker_levels)  ///
        as txt " workers; " as result %10.0fc e(firm_levels)     ///
        as txt " firms; " as result %10.0fc e(deletion_units)    ///
        as txt " deletion units"
    di as txt "Target: " as result "`e(target_population)'"
    di as txt "Deletion: " as result "`e(deletion)'"            ///
        as txt "; nuisance=" as result "`e(nuisance)'"
    di as txt "Method: " as result "`e(algorithm)'"              ///
        as txt "; backend=" as result "`backend'"
    if "`e(algorithm)'" == "jla" {
        di as txt "Numerics: engine=" as result "`engine'"       ///
            as txt "; preconditioner=" as result "`preconditioner'"
        di as txt "JLA work: probes=" as result %9.0fc e(probes) ///
            as txt "; seed=" as result %12.0fc e(seed)
    }

    if e(N_retained) < e(N_requested) {
        di as txt "Note: sample construction removed " as result ///
            %12.0fc e(N_requested)-e(N_retained)                  ///
            as txt " requested rows; type " as result            ///
            "estat sample" as txt " for the stage accounting."
    }
    if e(backend_fallback) == 1 {
        di as txt "Note: backend(auto) fell back to " as result  ///
            "`backend'" as txt " at " as result                  ///
            "`e(backend_fallback_phase)'" as txt " ("            ///
            as result "`e(backend_fallback_reason)'" as txt ")."
    }
    if upper(strtrim(`"`e(fallback_status)'"')) == "CMG_TO_DIAGONAL" {
        di as txt "Note: CMG setup fell back to diagonal PCG; "  ///
            as result "`e(fallback_message)'"
    }
    if "`e(deletion)'" == "match" & "`e(stayers)'" == "both" & e(N_stayers) > 0 {
        di as txt "Note: movers use match blocks; stayers use observation deletion."
        di as txt "      Stayer correction is not match-robust."
    }

    _fevc_display_decomp
    _fevc_display_inference

    local se_details 0
    if "`e(inference_variance_fit)'"=="repeat_measurement" {
        _fevc_display_split_reason
        _fevc_display_interval_notes
        local se_details 1
    }
    else if "`e(inference_variance_fit)'"=="leaveout_residual" {
        _fevc_display_residual_se
    }
    else if "`e(inference_variance_fit)'"=="split_sample" {
        _fevc_display_split_notes
        _fevc_display_sensitivity
        local se_details 1
    }
    else if "`e(inference_variance_fit)'"!="" & e(inference_joint_posted)==0 {
        di as txt _newline "Inference: use the reported individual intervals; component e(V) is not posted."
    }
    else if inlist("`e(inference)'","highrank","q1") {
        di as txt _newline "Inference: component e(V) is posted. " ///
            "Numerical MCSE is computational only."
    }
    else if "`e(projection_effect)'" != "" {
        di as txt _newline "Projection covariance: " as result  ///
            "e(projection_V)" as txt "; component e(V) is not posted."
    }
    else if "$VCKSS_SE_AUTO"=="1" | (e(inference_auto)==1 & `"`e(inference_auto_reason)'"'!="") {
        local reason `"$VCKSS_SE_AUTO_REASON"'
        if `"`reason'"'=="" local reason `"`e(inference_auto_reason)'"'
        di as txt _newline "{p 0 2 2}Standard errors: not computed; `reason'.{p_end}"
        di as txt "e(V) is not posted. Numerical MCSE is computational, not sampling."
    }
    else if e(mcse_available)==1 {
        di as txt _newline "Inference: not requested; e(V) not posted; " ///
            "MCSE is numerical, not sampling."
    }
    else {
        di as txt _newline "Inference: not requested; e(V) is not posted."
    }
    if `se_details' {
        di as txt "Details: " as result "estat inference" as txt "; "  ///
            as result "estat decomposition, full" as txt "; "        ///
            as result "estat sample" as txt ";"
    }
    else {
        di as txt "Details: " as result "estat decomposition, full" ///
            as txt "; " as result "estat sample"
    }
    di as txt "         " as result "estat computation" as txt ///
        "; " as result "estat diagnostics"
end

program define _fevc_display_decomp
    version 15.0
    tempname decomposition
    matrix `decomposition' = e(decomposition)

    di as txt _newline "Additive worker-firm decomposition"
    di as txt "{hline 79}"
    di as txt %-22s "Component" %14s "Plug-in"                  ///
        %15s "Estimated bias" %14s "KSS corrected"             ///
        %14s "% of Var(Y)"
    di as txt "{hline 79}"
    forvalues row = 1/4 {
        if `row' == 1 local row_label "Worker variance"
        else if `row' == 2 local row_label "Firm variance"
        else if `row' == 3 local row_label "Sorting (2 x cov.)"
        else local row_label "Total worker-firm var."
        di as txt %-22s "`row_label'" as result                   ///
            %14.7g `decomposition'[`row',1]                       ///
            %15.7g `decomposition'[`row',2]                       ///
            %14.7g `decomposition'[`row',3]                       ///
            %14.2f 100*`decomposition'[`row',5]
    }
    di as txt "{hline 79}"
    di as txt "KSS corrected = plug-in - estimated bias; "       ///
        "sorting is 2 x covariance."
    di as txt "Target-weighted Var(Y): " as result               ///
        %13.7g e(target_outcome_variance)

    _fevc_display_mcse_line

end

program define _fevc_display_full
    version 15.0
    tempname levels decomposition shares
    matrix `levels' = (e(plugin)' , e(correction)' , e(kss)')
    matrix `decomposition' = e(decomposition)
    matrix `shares' = e(decomposition)
    matrix `shares' = 100*`shares'[1..4,4..7]

    di as txt _newline "Full variance-component accounting"
    di as txt _newline "Quadratic-form targets (raw covariance)"
    di as txt "{hline 78}"
    di as txt %-26s "Component" %17s "Plug-in"                  ///
        %17s "Estimated bias" %17s "KSS corrected"
    di as txt "{hline 78}"
    forvalues row = 1/4 {
        if `row' == 1 local row_label "Worker variance"
        else if `row' == 2 local row_label "Firm variance"
        else if `row' == 3 local row_label "Worker-firm covariance"
        else local row_label "Total worker-firm variance"
        di as txt %-26s "`row_label'" as result                  ///
            %17.7g `levels'[`row',1] %17.7g `levels'[`row',2]   ///
            %17.7g `levels'[`row',3]
    }
    di as txt "{hline 78}"

    di as txt _newline "Additive decomposition"
    di as txt "{hline 78}"
    di as txt %-26s "Component" %17s "Plug-in"                  ///
        %17s "Estimated bias" %17s "KSS corrected"
    di as txt "{hline 78}"
    forvalues row = 1/4 {
        if `row' == 1 local row_label "Worker variance"
        else if `row' == 2 local row_label "Firm variance"
        else if `row' == 3 local row_label "Sorting: 2 x covariance"
        else local row_label "Total worker-firm variance"
        di as txt %-26s "`row_label'" as result                  ///
            %17.7g `decomposition'[`row',1]                       ///
            %17.7g `decomposition'[`row',2]                       ///
            %17.7g `decomposition'[`row',3]
    }
    di as txt "{hline 78}"

    di as txt _newline "Shares (percent; missing when a denominator is nonpositive)"
    di as txt "{hline 78}"
    di as txt %-26s "" %26s "Target-weighted Var(Y)"            ///
        %26s "Worker-firm total"
    di as txt %-26s "Component" %13s "Plug-in" %13s "Corrected" ///
        %13s "Plug-in" %13s "Corrected"
    di as txt "{hline 78}"
    forvalues row = 1/4 {
        if `row' == 1 local row_label "Worker variance"
        else if `row' == 2 local row_label "Firm variance"
        else if `row' == 3 local row_label "Sorting: 2 x covariance"
        else local row_label "Total worker-firm variance"
        di as txt %-26s "`row_label'" as result                  ///
            %13.2f `shares'[`row',1] %13.2f `shares'[`row',2]   ///
            %13.2f `shares'[`row',3] %13.2f `shares'[`row',4]
    }
    di as txt "{hline 78}"

    di as txt _newline "Outcome variance and descriptive fit"
    di as txt "Target-weighted Var(Y): " as result               ///
        %13.7g e(target_outcome_variance)
    di as txt "KSS-corrected worker-firm total: " as result      ///
        %13.7g el(e(kss),1,4)
    di as txt "Frequency-weighted Var(Y): " as result            ///
        %13.7g e(regression_outcome_variance)
    di as txt "Full-model explained variance (includes controls): " ///
        as result %13.7g e(full_model_explained_variance)
    di as txt "Full-model explained share of Var(Y): " as result ///
        %9.2f 100*e(full_model_explained_share) as txt "%"
end

program define _fevc_display_inference
    version 15.0
    tempname projection_inference

    // Standard errors of the components: one table in every mode, one
    // interval per component (normal or q = 1).
    capture confirm matrix e(inference_intervals)
    local by_component = (_rc==0)
    if !`by_component' & inlist("`e(inference)'","highrank","q1","split") & ///
        !inlist("`e(inference_model)'","structured_common","structured_leverage") {
        capture confirm matrix e(component_inference)
        local by_component = (_rc==0)
    }
    if `by_component' _fevc_display_intervals
    if inlist("`e(inference_model)'", "structured_common", "structured_leverage") {
        _fevc_display_structured
    }
    if "`e(projection_effect)'" != "" {
        matrix `projection_inference' = e(projection_results)
        local projection_rows : rownames `projection_inference'
        di as txt _newline "KSS projection of " as result        ///
            "`e(projection_effect)'" as txt " effects ("         ///
            as result "`e(projection_weight)'" as txt " weights; " ///
            as result %4.1f e(level) as txt "% confidence level)"
        di as txt "Deletion: " as result "`e(inference_deletion)'"
        di as txt "{hline 78}"
        di as txt %-18s "Term" %12s "Estimate" %12s "KSS SE"   ///
            %10s "P>|z|" %13s "Lower" %13s "Upper"
        di as txt "{hline 78}"
        forvalues row = 1/`=rowsof(`projection_inference')' {
            local row_label : word `row' of `projection_rows'
            di as txt %-18s "`row_label'" as result              ///
                %12.6g `projection_inference'[`row',1]            ///
                %12.6g `projection_inference'[`row',2]            ///
                %10.4f `projection_inference'[`row',4]            ///
                %13.6g `projection_inference'[`row',5]            ///
                %13.6g `projection_inference'[`row',6]
        }
        di as txt "{hline 78}"
        di as txt "Constant: normalization-dependent. "          ///
            "Projection slopes: location-invariant."
    }
end

// The 4 x 16 layout of e(inference_intervals) (see fevc__residual_se_post),
// or the same layout from the normal intervals of e(component_inference)
// when no leading direction was computed. Leaves the request (auto,
// highrank or q1) in the caller's local request.
program define _fevc_interval_table
    version 15.0
    args table
    capture confirm matrix e(inference_intervals)
    if !_rc {
        matrix `table' = e(inference_intervals)
        c_local request "`e(inference_leading_request)'"
        exit
    }
    tempname normal
    matrix `normal' = e(component_inference)
    matrix `table' = J(4,16,.)
    forvalues t = 1/4 {
        forvalues j = 1/4 {
            matrix `table'[`t',`j'] = `normal'[`t',`j']
        }
        if !missing(`normal'[`t',2]) {
            matrix `table'[`t',7] = 0
            matrix `table'[`t',8] = `normal'[`t',3]
            matrix `table'[`t',9] = `normal'[`t',4]
        }
    }
    c_local request "`e(inference)'"
end

// A share as the tables print it: a percentage, >100% for a ratio of two
// estimates above one, . when there is none.
program define _fevc_share_text
    version 15.0
    args share
    local text "."
    if !missing(`share') {
        if `share'>1 local text ">100%"
        else if `share'<.0005 local text "<0.1%"
        else {
            local text : display %5.1f 100*`share'
            local text = strtrim("`text'")+"%"
        }
    }
    c_local share_text "`text'"
end

// The rule's threshold as a percentage, e.g. 10.
program define _fevc_threshold_text
    version 15.0
    local threshold = e(inference_share_threshold)
    if missing(`threshold') local threshold .1
    local text : display %9.0g 100*`threshold'
    c_local threshold_text = strtrim("`text'")
end

// One interval per component: the normal interval with its standard error,
// or the q = 1 interval, which has none; the same columns in every mode.
// 78 columns: label 17, four numbers of 11, interval 10, share 7.
program define _fevc_display_intervals
    version 15.0
    tempname table
    _fevc_interval_table `table'
    _fevc_threshold_text
    local level : display %9.0g e(level)
    local level = strtrim("`level'")
    if "`request'"=="highrank" {
        local title "(* normal interval requested by inference(highrank))"
    }
    else if "`request'"=="q1" {
        local title "(* q = 1 interval requested by inference(q1))"
    }
    else if "`request'"=="split" local title "(split-sample standard errors)"
    else local title "(q = 1 interval when the lead share exceeds `threshold_text'%)"
    di as txt _newline "Component inference `title'"
    di as txt "{hline 78}"
    di as txt %71s "" %7s "Lead"
    di as txt %-17s "Component" %11s "Estimate" %11s "Std. err." ///
        %22s "[`level'% conf. interval]" %10s "Interval" %7s "share"
    di as txt "{hline 78}"
    forvalues row = 1/4 {
        if `row' == 1 local row_label "Worker variance"
        else if `row' == 2 local row_label "Firm variance"
        else if `row' == 3 local row_label "Worker-firm cov."
        else local row_label "Total worker-firm"
        local regime = `table'[`row',7]
        local kind = cond(`regime'==1,"q = 1",cond(`regime'==0,"normal","none"))
        if ("`request'"=="highrank" & `regime'==0) | ///
            ("`request'"=="q1" & `regime'==1) local kind "`kind'*"
        // The rule does not apply to the variance of the sum. Under
        // inference(highrank) a share is shown only for a direction that the
        // search found and resolved.
        local share_text "."
        local lead_ok = !("`request'"=="highrank" & ///
            (`table'[`row',15]!=1 | `table'[`row',16]==7))
        if `row'<4 & `lead_ok' _fevc_share_text `=`table'[`row',10]'
        if `regime'==0 {
            di as txt %-17s "`row_label'" as result                 ///
                "  " %9.0g `table'[`row',1] "  " %9.0g `table'[`row',2] ///
                "  " %9.0g `table'[`row',8] "  " %9.0g `table'[`row',9] ///
                as txt %10s "`kind'" as result %7s "`share_text'"
        }
        else {
            di as txt %-17s "`row_label'" as result                 ///
                "  " %9.0g `table'[`row',1] as txt %11s ""             ///
                as result "  " %9.0g `table'[`row',8] "  " %9.0g `table'[`row',9] ///
                as txt %10s "`kind'" as result %7s "`share_text'"
        }
    }
    di as txt "{hline 78}"
    _fevc_display_combinations
end

// A linear combination of the components in letters, as W - 4C, from row
// `row' of the matrix `table', and the correlation and the shares by name.
// Left in the caller's local combination_label.
program define _fevc_combination_label
    version 15.0
    args table row
    local names : rownames `table'
    local name : word `row' of `names'
    local label ""
    if "`name'"=="correlation" local label "Correlation"
    else if "`name'"=="share_worker" local label "Share of W"
    else if "`name'"=="share_firm" local label "Share of F"
    else if "`name'"=="share_covariance" local label "Share of 2C"
    if "`label'"!="" {
        c_local combination_label "`label'"
        exit
    }
    forvalues column = 1/3 {
        local weight = `table'[`row',`column']
        if `weight'==0 continue
        local size = abs(`weight')
        local size = cond(`size'==1,"",strtrim(string(`size',"%9.0g")))
        if "`label'"=="" local label = cond(`weight'<0,"-","")
        else local label = "`label'"+cond(`weight'<0," - "," + ")
        local label = "`label'`size'"+substr("WFC",`column',1)
    }
    c_local combination_label "`label'"
end

// combinations(): rows under the table of the components, with the same
// columns. A label that does not fit is written out below the rows.
program define _fevc_display_combinations
    version 15.0
    capture confirm matrix e(combinations)
    if _rc exit
    tempname table
    matrix `table' = e(combinations)
    local long ""
    di as txt "Combinations of the components (W worker variance, F firm variance,"
    di as txt "C worker-firm covariance), each with a standard error of its own"
    forvalues row = 1/`=rowsof(`table')' {
        _fevc_combination_label `table' `row'
        if strlen("`combination_label'")>17 {
            local long `"`long' "(`row') = `combination_label'""'
            local combination_label "(`row')"
        }
        local kind = cond(missing(`table'[`row',5]),"none","normal")
        di as txt %-17s "`combination_label'" as result                 ///
            "  " %9.0g `table'[`row',4] "  " %9.0g `table'[`row',5]     ///
            "  " %9.0g `table'[`row',6] "  " %9.0g `table'[`row',7]     ///
            as txt %10s "`kind'"
    }
    di as txt "{hline 78}"
    foreach label of local long {
        di as txt "{p 0 2 2}`label'{p_end}"
    }
    local names : rownames `table'
    if strpos(" `names' "," correlation ") di as txt "Correlation: of worker and firm effects, C/sqrt(W F)."
    if strpos(" `names' "," share_worker ") di as txt "Shares: of W, F and 2C in their sum, the total worker-firm variance."
end

// The option sensitivity: diagnostics in a block of their own after the
// table, never in it. The heading says what is assumed and what they are not.
program define _fevc_display_sensitivity
    version 15.0
    capture confirm matrix e(sensitivity)
    if _rc exit
    tempname rows totals
    matrix `rows' = e(sensitivity)
    matrix `totals' = e(sensitivity_totals)
    di as txt _newline "Sensitivity diagnostics (not bounds, and not used for any interval)"
    di as txt "{p 0 0 2}Assumed: matches that cannot be predicted from two disjoint sets of " ///
        "others, among them every stayer's, have error variances like the movers' matches "   ///
        "that can. Where that is wrong the numbers can be off in either direction.{p_end}"
    di as txt "{hline 78}"
    di as txt %-20s "" %12s "Reported" %12s "Diagnostic" %10s "Diff. %" %24s "Range"
    di as txt "{hline 78}"
    forvalues row = 1/8 {
        if `row'==1 di as txt "Standard errors with such variances"
        if `row'==5 di as txt "Estimates, stayers' match means as noisy as movers' of equal length"
        if `row'==7 di as txt "Estimates, stayers' single records as noisy as movers'"
        local component = cond(`row'<=4,`row',cond(mod(`row',2)==1,1,4))
        local row_label : word `component' of "Worker variance" "Firm variance" "Worker-firm cov." "Total worker-firm"
        local range ""
        if !missing(`rows'[`row',4]) & `rows'[`row',4]!=`rows'[`row',5] {
            local low : display %9.0g `rows'[`row',4]
            local high : display %9.0g `rows'[`row',5]
            local range = strtrim("`low'")+" to "+strtrim("`high'")
        }
        di as txt %-20s "  `row_label'" as result "   " %9.0g `rows'[`row',1] ///
            "   " %9.0g `rows'[`row',2]                                        ///
            %10.1f cond(abs(`rows'[`row',3])<.05,0,`rows'[`row',3]) %24s "`range'"
    }
    di as txt "{hline 78}"
    // Counts, and why a number is missing or stands for another.
    local donors : display %15.0fc `totals'[1,1]
    local singles : display %15.0fc `totals'[1,4]
    local stayers : display %15.0fc `totals'[1,5]
    di as txt "{p 0 2 2}Variances from " strtrim("`donors'") " movers' matches or pairs of matches with " ///
        "two predictions, for " strtrim("`singles'") " with one prediction and "                 ///
        strtrim("`stayers'") " stayers.{p_end}"
    if `totals'[1,6]>0 & inlist(`rows'[5,6],0,4) {
        local share : display %5.1f 100*`totals'[1,6]/`totals'[1,5]
        di as txt "{p 0 2 2}" strtrim("`share'") " per cent of the stayers have a match of a length " ///
            "with fewer than 30 of these movers' matches, and take the nearest shorter length with " ///
            "30, or the variance of one record (e(sensitivity_donors)). Range: the records beyond that length add nothing to the "   ///
            "precision of the match mean, or as much as independent ones.{p_end}"
    }
    // These reasons are the same for every row of a group.
    foreach row in 1 5 7 {
        local why ""
        local status = `rows'[`row',6]
        if `status'==1 local why "there are fewer than 30 movers' matches with two predictions"
        if `status'==2 local why "an average variance of the movers' matches is not positive"
        if `status'==4 local why "no stayer has movers' matches of its own length; the range alone is shown"
        if `status'==5 local why "there are no stayers"
        if `status'==6 local why "the stayers' part of the kernel beside the controls is not at hand"
        if "`why'"=="" continue
        local what = cond(`row'==1,"Standard errors",                        ///
            cond(`row'==5,"Estimates by length","Estimates by record"))
        di as txt "{p 0 2 2}`what': none; `why'.{p_end}"
    }
    forvalues row = 1/4 {
        local row_label : word `row' of "Worker variance" "Firm variance" "Worker-firm cov." "Total worker-firm"
        if `rows'[`row',6]==3 di as txt "{p 0 2 2}`row_label': no standard error; " ///
            "neither the diagnostic variance nor its first term is positive.{p_end}"
        if `rows'[`row',7]==1 di as txt "{p 0 2 2}`row_label': the diagnostic "    ///
            "variance was not positive; its first term is shown.{p_end}"
    }
end

// What a user should know of the combinations: a variance estimate that was
// replaced, and a component with a q = 1 interval among those they load on.
program define _fevc_display_combination_notes
    version 15.0
    capture confirm matrix e(combinations)
    if _rc exit
    tempname table intervals
    matrix `table' = e(combinations)
    capture confirm matrix e(inference_intervals)
    local decided = (_rc==0)
    if `decided' matrix `intervals' = e(inference_intervals)
    local guide ""
    local refused 0
    forvalues row = 1/`=rowsof(`table')' {
        _fevc_combination_label `table' `row'
        if missing(`table'[`row',4]) {
            if "`combination_label'"=="Correlation" {
                di as txt "{p 0 2 2}Correlation: not formed; the estimate of the worker variance or of the firm variance is not positive.{p_end}"
            }
            else if !`refused' {
                di as txt "{p 0 2 2}Shares: not formed; the estimate of the total worker-firm variance is not positive.{p_end}"
                local refused 1
            }
            continue
        }
        if missing(`table'[`row',5]) {
            di as txt "{p 0 2 2}`combination_label': no standard error; its variance estimate is zero.{p_end}"
        }
        else if `table'[`row',8]>0 {
            local shown = cond(`table'[`row',8]==1,"its first term","a larger bound")
            di as txt "{p 0 2 2}`combination_label': its variance estimate was not positive; `shown' is shown.{p_end}"
        }
        local q1 0
        if `decided' {
            forvalues column = 1/3 {
                if `table'[`row',`column']!=0 & `intervals'[`column',7]==1 local q1 1
            }
        }
        if `q1' local guide `"`guide'`=cond(`"`guide'"'=="","",", ")'`combination_label'"'
    }
    if `"`guide'"'!="" {
        di as txt `"{p 0 2 2}`guide': a component in it has a q = 1 interval, so its estimate "' ///
            "may be far from normal; the normal interval is a guide only.{p_end}"
    }
end

// Under the test switch FEVC_DEFAULT_INFERENCE=split_first, inference(auto)
// reports split-sample standard errors where the request carries them
// (fevc__component_model_route). One line says why a fit has
// repeat-measurement ones in their place; a fit that was asked for them, or
// that has none, shows nothing.
// While the command runs the reason is in the route's global, afterwards in
// e(inference_split_reason).
program define _fevc_display_split_reason
    version 15.0
    if "`e(inference_variance_fit)'"!="repeat_measurement" exit
    local reason `"$VCKSS_SE_SPLIT_REASON"'
    if `"`reason'"'=="" local reason `"`e(inference_split_reason)'"'
    if `"`reason'"'=="" exit
    // A reason that starts with the method says once that it is the default.
    local subject "split-sample standard errors "
    if strpos(`"`reason'"',"`subject'")==1 {
        local reason = "split-sample standard errors, the default, " + ///
            substr(`"`reason'"',strlen("`subject'")+1,.)
    }
    di as txt `"{p 0 2 2}Repeat-measurement standard errors: `reason'.{p_end}"'
end

// At most a few lines under the table: what the share and the q = 1
// interval are, whether e(V) is posted and why not. The method, the
// assumptions and every diagnostic are in estat inference.
program define _fevc_display_interval_notes
    version 15.0
    tempname table
    capture confirm matrix e(inference_intervals)
    if _rc {
        capture confirm matrix e(component_inference)
        if _rc {
            if e(inference_joint_posted)==1 di as txt "e(V) is posted for the four components."
            else di as txt "e(V) is not posted; see estat inference."
            exit
        }
    }
    _fevc_interval_table `table'
    _fevc_threshold_text
    local threshold = e(inference_share_threshold)
    if missing(`threshold') local threshold .1
    local shares 0
    local q1 0
    local none 0
    local missing_se 0
    local weighty 0
    local unavailable 0
    local would 0
    local unrequested 0
    local noshare 0
    local unconfirmed 0
    forvalues row = 1/4 {
        local regime = `table'[`row',7]
        if `row'<4 & `table'[`row',16]==8 local unconfirmed 1
        local share = `table'[`row',10]
        local status = `table'[`row',16]
        // As in the table: under inference(highrank) only a resolved
        // direction has a share.
        local lead_ok = !("`request'"=="highrank" & ///
            (`table'[`row',15]!=1 | `status'==7))
        if `row'<4 & !`lead_ok' local noshare 1
        if !`lead_ok' local share = .
        if `row'<4 & !missing(`share') local shares 1
        if `regime'==1 local ++q1
        if missing(`regime') local ++none
        if missing(`table'[`row',2]) local missing_se 1
        if `regime'==1 & `table'[`row',14]>.1 & !missing(`table'[`row',14]) local weighty 1
        if "`request'"=="auto" & `row'<4 & `regime'==0 & `status'!=0 & ///
            !missing(`share') & `share'>`threshold' local unavailable 1
        // What the lead-share rule would have reported under inference(highrank).
        if "`request'"=="highrank" & `row'<4 & `status'==0 & `lead_ok' & ///
            (missing(`table'[`row',2]) | (!missing(`share') & `share'>`threshold')) {
            local ++would
        }
        if "`request'"=="q1" & `regime'==0 local unrequested 1
    }
    if `shares' {
        di as txt "Lead share: leading direction's share of the estimated sampling variance."
    }
    if `noshare' {
        di as txt "Lead share .: no converged leading direction (see estat inference)."
    }
    if `q1' {
        di as txt "q = 1: Andrews-Mikusheva interval (KSS 2020, Sec. 7.1); no standard error."
    }
    if "`request'"=="highrank" & `shares' {
        if `would'==0 {
            di as txt "The lead-share rule (above `threshold_text'%) gives the same intervals."
        }
        else {
            local components = cond(`would'==1,"1 component would get","`would' components would get")
            di as txt "Under the lead-share rule (above `threshold_text'%), `components' q = 1."
        }
    }
    if `unrequested' {
        di as txt "normal (no *): that component has no q = 1 interval; see estat inference."
    }
    if `none' {
        di as txt "none: no interval; the variance estimates are not positive."
    }
    if `unavailable' {
        di as txt "Warning: q = 1 needed but unavailable for a component; normal may under-cover."
    }
    if `weighty' {
        local units = cond("`e(inference_variance_fit)'"=="split_sample","matches or stayers","deletion units")
        di as txt "Warning: a q = 1 direction rests on few `units'; see estat inference."
    }
    if `unconfirmed' {
        di as txt "Warning: a leading direction is not confirmed; no q = 1 interval there."
    }
    // The variance of the sum has no leading direction of its own. Beside
    // controls it gets one where the effects take up most of a control.
    if "`e(inference_variance_fit)'"=="split_sample" & !missing(`table'[4,10]) & ///
        `table'[4,10]>`threshold' {
        _fevc_share_text `=`table'[4,10]'
        di as txt "{p 0 2 2}Warning: the sum depends on a weakly identified coefficient of a " ///
            "control (lead share " strtrim("`share_text'") "); its normal interval may be too short or skewed.{p_end}"
    }
    if "`e(centering)'"=="corrected" | "$VCKSS_CENTERING"=="corrected" {
        di as txt "Standard errors treat the centering(corrected) increment as fixed."
    }
    if "`e(inference_variance_fit)'"=="split_sample" {
        di as txt "e(V) is not posted; combinations() gives standard errors of combinations."
    }
    else if e(inference_joint_posted)==1 {
        di as txt "e(V) is posted: every component has a normal interval."
    }
    else if `q1' di as txt "e(V) is not posted: a component has a q = 1 interval."
    else if `missing_se' di as txt "e(V) is not posted: a variance estimate is not positive."
    else di as txt "e(V) is not posted: the estimated covariance is not admissible."
end

// estat inference: everything about the standard errors of the components
// that the main display leaves out, component by component, with the method
// and its assumptions. 78 columns: label 26, four components of 13.
program define _fevc_display_inference_details
    version 15.0
    tempname table lead rank
    _fevc_interval_table `table'
    _fevc_threshold_text
    local threshold = e(inference_share_threshold)
    if missing(`threshold') local threshold .1
    local has_lead 0
    capture confirm matrix e(inference_leading)
    if !_rc {
        matrix `lead' = e(inference_leading)
        local has_lead 1
    }
    local has_rank 0
    capture confirm matrix e(inference_effective_rank)
    if !_rc {
        matrix `rank' = e(inference_effective_rank)
        local has_rank 1
    }
    local level : display %9.0g e(level)
    local level = strtrim("`level'")
    local draws : display %12.0fc e(inference_draws)
    local units : display %15.0fc e(inference_independent_units)
    di as txt _newline "Standard errors of the components"
    local split = ("`e(inference_variance_fit)'"=="split_sample")
    local method = cond(`split',"split-sample","repeat-measurement")
    di as txt "Method: " as result "`method'" as txt "; "   ///
        as result strtrim("`draws'") as txt " pseudo-noise draws; " ///
        as result strtrim("`units'") as txt " deletion units; level " ///
        as result "`level'%"
    if "`request'"=="highrank" {
        di as txt "Request: " as result "inference(highrank)" as txt ///
            ": the normal interval of every component"
    }
    else if "`request'"=="q1" {
        di as txt "Request: " as result "inference(q1)" as txt   ///
            ": the q = 1 interval wherever it exists"
    }
    else {
        // auto, split or model.
        local option "`e(inference_request)'"
        if "`option'"=="" local option = cond(`split',"split","auto")
        di as txt "Request: " as result "inference(`option')" as txt ///
            ": q = 1 interval when the lead share exceeds `threshold_text'%"
        _fevc_display_split_reason
    }
    di as txt "{hline 78}"
    di as txt %-26s "" %13s "Worker" %13s "Firm" %13s "Worker-firm" %13s "Total"
    di as txt %-26s "" %13s "variance" %13s "variance" %13s "covariance" ///
        %13s "worker-firm"
    di as txt "{hline 78}"
    _fevc_detail_numbers "Estimate" `table' 1
    _fevc_detail_numbers "Std. err. (normal form)" `table' 2
    _fevc_detail_numbers "Normal interval, lower" `table' 3
    _fevc_detail_numbers "                 upper" `table' 4
    _fevc_detail_numbers "q = 1 interval, lower" `table' 5
    _fevc_detail_numbers "                upper" `table' 6
    _fevc_detail_numbers "q = 1 curvature" `table' 11
    _fevc_detail_numbers "q = 1 critical value" `table' 12
    forvalues t = 1/4 {
        local status = `table'[`t',16]
        local text`t' = cond(`status'==0,"computed",cond(`status'==1,"var. <= 0", ///
            cond(`status'==2,"singular",cond(`status'==3,"failed",       ///
            cond(`status'==7,"no direction",                            ///
            cond(`status'==8,"not leading",                             ///
            cond(missing(`status'),".","code `status'")))))))
    }
    _fevc_detail_row "q = 1 status" "`text1'" "`text2'" "`text3'" "`text4'"
    di as txt "{hline 78}"
    forvalues t = 1/4 {
        local replaced`t' 0
        if `split' {
            capture local replaced`t' = (el(e(split_panel),`t',11)>0)
        }
    }
    forvalues t = 1/4 {
        local regime = `table'[`t',7]
        local share = `table'[`t',10]
        local normal_ok = !missing(`table'[`t',2])
        local q1_ok = (`table'[`t',16]==0)
        local kind`t' = cond(`regime'==1,"q = 1",cond(`regime'==0,"normal","none"))
        if ("`request'"=="highrank" & `regime'==0) | ///
            ("`request'"=="q1" & `regime'==1) local kind`t' "`kind`t''*"
        // Why the component has the interval it has.
        if missing(`regime') local why`t' "none exists"
        else if inlist("`request'","highrank","q1") {
            local why`t' = cond(`regime'==1 | "`request'"=="highrank","requested","no q = 1")
        }
        else if `t'==4 local why`t' "sum: normal"
        else if `regime'==1 & !`normal_ok' local why`t' "var. <= 0"
        else if `regime'==1 & `split' & `replaced`t'' local why`t' "replaced"
        else if `regime'==1 local why`t' "share > `threshold_text'%"
        else if !missing(`share') & `share'>`threshold' & !`q1_ok' local why`t' "no q = 1"
        else local why`t' "share <= `threshold_text'%"
        // As in the main table: under inference(highrank) only a resolved
        // direction has a share.
        local share_text "."
        if !("`request'"=="highrank" & (`table'[`t',15]!=1 | `table'[`t',16]==7)) {
            _fevc_share_text `=`table'[`t',10]'
        }
        local share`t' "`share_text'"
        local converged`t' = cond(`table'[`t',15]==1,"yes",cond(missing(`table'[`t',15]),".","no"))
    }
    _fevc_detail_row "Reported interval" "`kind1'" "`kind2'" "`kind3'" "`kind4'"
    _fevc_detail_row "Reason" "`why1'" "`why2'" "`why3'" "`why4'"
    _fevc_detail_row "Lead share" "`share1'" "`share2'" "`share3'" "`share4'"
    if `has_lead' {
        _fevc_detail_numbers "Leading eigenvalue lambda1" `lead' 5
        _fevc_detail_numbers "Second eigenvalue lambda2" `lead' 6
    }
    _fevc_detail_numbers "KSS's Lindeberg max w_i1^2" `table' 14
    if `has_rank' _fevc_detail_numbers "Effective rank" `rank' 1
    _fevc_detail_row "Search converged" "`converged1'" "`converged2'" ///
        "`converged3'" "`converged4'"
    if `has_lead' _fevc_detail_numbers "Search solves" `lead' 3
    di as txt "{hline 78}"
    // Each paragraph is one display: SMCL wraps it at the line size.
    if "`request'"=="highrank" {
        di as txt "{p 0 2 2}* Requested. The lead-share rule gives the q = 1 "      ///
            "interval when the lead share exceeds `threshold_text'% or the "      ///
            "normal-form variance is not positive, and the normal interval "      ///
            "otherwise.{p_end}"
    }
    else if "`request'"=="q1" {
        di as txt "{p 0 2 2}* Requested. A component without a q = 1 interval "     ///
            "keeps the normal interval if it has one.{p_end}"
    }
    else {
        di as txt "{p 0 2 2}Reason: a component gets the q = 1 interval when "      ///
            "the lead share exceeds `threshold_text'% or the normal-form variance " ///
            "is not positive (var. <= 0), and the normal interval otherwise; the " ///
            "variance of the sum always keeps the normal interval.{p_end}"
        if `split' {
            di as txt "{p 0 2 2}With split-sample standard errors a variance "         ///
                "estimate that was replaced by its first term or, if that is not "     ///
                "positive, a larger bound (replaced) also calls for the q = 1 "        ///
                "interval.{p_end}"
        }
    }
    di as txt "{p 0 2 2}Lead share: the leading direction's share of the "         ///
        "estimated sampling variance, (4 lambda1^2 max(b^2 - V[b], 0) V[b] + "      ///
        "2 lambda1^2 V[b]^2) / V, with b the leading score, V[b] its variance and " ///
        "V the normal-form variance; a ratio of two estimates, it can exceed one.{p_end}"
    if `split' & ("`e(stayernoise)'"=="bound" | "`e(twomatch)'"=="bound") {
        di as txt "{p 0 2 2}The share and the test for a replaced estimate use the "  ///
            "variances under stayernoise(independent) and twomatch(symmetric), so "  ///
            "the options seldom change the kind of interval.{p_end}"
    }
    if `split' {
        di as txt "{p 0 2 2}A second search from another start, or an exact check on small panels, "  ///
            "confirms every leading direction; not leading: it did not, and the component keeps "  ///
            "the normal interval. Search solves counts both searches.{p_end}"
        if e(controls_count)>0 & !missing(e(controls_count)) {
            di as txt "{p 0 2 2}With controls the directions are those of the estimate with their "   ///
                "coefficients fitted. The variance of the sum then has a leading direction where the "  ///
                "worker and firm effects take up most of a control; its lead share says how much of "   ///
                "the variance rests on that coefficient.{p_end}"
        }
    }
    if !`split' _fevc_display_residual_se
    // Warnings about the components as reported.
    local weighty 0
    local unavailable 0
    local none 0
    local normal_low 0
    local low 0
    forvalues t = 1/4 {
        local regime = `table'[`t',7]
        if `regime'==1 & `table'[`t',14]>.1 & !missing(`table'[`t',14]) local weighty 1
        if "`request'"=="auto" & `t'<4 & `regime'==0 & `table'[`t',16]!=0 & ///
            !missing(`table'[`t',10]) & `table'[`t',10]>`threshold' local unavailable 1
        if missing(`regime') local none 1
        if `has_rank' & `t'<4 {
            if `rank'[`t',1]<10 {
                local low 1
                if `regime'==0 local normal_low 1
            }
        }
    }
    // The effective rank is that of the normal approximation: a low one
    // matters for a component that keeps the normal interval.
    if (`low' | e(inference_low_rank_warning)==1) & `normal_low' {
        di as txt "Warning: a low effective rank means few directions carry a component;"
        di as txt "         normal confidence intervals can then under-cover."
    }
    else if `low' {
        di as txt "{p 0 6 2}Note: every component with an effective rank below 10 has "  ///
            "the q = 1 interval.{p_end}"
    }
    if `weighty' & `split' {
        di as txt "{p 0 9 2}Warning: a leading direction rests on few matches or stayers " ///
            "(one mover's match, or one " cond("`e(stayernoise)'"=="bound","stayer","record of a stayer") ///
            ", has more than 0.1 of its squared weights); the q = 1 interval assumes that none "  ///
            "dominates it.{p_end}"
    }
    else if `weighty' {
        di as txt "{p 0 9 2}Warning: a leading direction rests on few deletion units "   ///
            "(a squared weight above 0.1); the q = 1 interval assumes that no unit "     ///
            "dominates it.{p_end}"
    }
    if `"`e(inference_leading_failure)'"'!="" {
        di as txt "{p 0 6 2}Note: the run with the leading-direction search stopped (" ///
            as result `"`e(inference_leading_failure)'"' as txt "); the command ran "   ///
            "once more without it, so no direction and no lead share are reported. "     ///
            "The normal intervals and e(V) do not depend on the search.{p_end}"
    }
    else if e(inference_leading_unresolved)>0 & !missing(e(inference_leading_unresolved)) {
        di as txt "{p 0 6 2}Note: " as result e(inference_leading_unresolved) as txt  ///
            " leading direction(s) were not resolved within the cap on linear "        ///
            "solves; the largest eigenvalues are then close, and no single "           ///
            "direction dominates.{p_end}"
    }
    if `unavailable' {
        di as txt "{p 0 9 2}Warning: a component calls for the q = 1 interval, but "     ///
            "that interval could not be formed; the normal interval shown for it "     ///
            "can under-cover.{p_end}"
    }
    if `none' {
        di as txt "Note: a component has neither interval: its variance estimates are not positive."
    }
    if `split' {
        di as txt "{p 0 2 2}e(V) is not posted: each variance is estimated on its own, and there is " ///
            "no estimate of the covariance of two components. For the standard error of a contrast "  ///
            "across components, of the correlation or of the shares use combinations().{p_end}"
    }
    else if e(inference_joint_posted)==1 {
        di as txt "e(V) is posted for the four components; " as result "test" ///
            as txt " and " as result "lincom" as txt " use it."
    }
    else di as txt "e(V) is not posted: some component lacks a normal interval."
    di as txt "{p 0 2 2}Stored: e(inference_intervals), e(inference_leading), "       ///
        "e(inference_effective_rank), e(component_inference).{p_end}"
end

// One row of estat inference: a label and four formatted cells.
program define _fevc_detail_row
    version 15.0
    args label c1 c2 c3 c4
    di as txt %-26s `"`label'"' as result %13s `"`c1'"' %13s `"`c2'"' ///
        %13s `"`c3'"' %13s `"`c4'"'
end

// One row of numbers: column `column' of the 4-row matrix `matrix'.
program define _fevc_detail_numbers
    version 15.0
    args label matrix column
    forvalues t = 1/4 {
        local cell`t' : display %9.0g `matrix'[`t',`column']
        local cell`t' = strtrim("`cell`t''")
    }
    _fevc_detail_row `"`label'"' "`cell1'" "`cell2'" "`cell3'" "`cell4'"
end

// Split-sample standard errors: what the table shows, in a line or two.
program define _fevc_display_split_notes
    version 15.0
    di as txt "Split-sample standard errors (KSS 2020) without a variance model."
    if "`e(stayernoise)'"=="bound" {
        di as txt "Stayers: any dependence among the records of one worker (stayernoise(bound))."
    }
    else if "`e(stayernoise)'"=="independent" {
        di as txt "Stayers: records of one worker assumed independent (stayernoise(independent))."
    }
    if "`e(twomatch)'"=="bound" {
        di as txt "Two-match workers: no condition on the errors' distribution (twomatch(bound))."
    }
    else if "`e(twomatch)'"=="symmetric" {
        di as txt "Two-match workers: symmetric errors without light tails (twomatch(symmetric))."
    }
    capture confirm matrix e(split_panel)
    if !_rc {
        tempname panel table
        matrix `panel' = e(split_panel)
        local intervals 0
        capture confirm matrix e(inference_intervals)
        if !_rc {
            matrix `table' = e(inference_intervals)
            local intervals 1
        }
        // Column 11 is what the choice of the interval rests on, as in estat
        // inference: the estimate under stayernoise(independent) and
        // twomatch(symmetric) was not positive. Column 7 says it of the
        // reported estimate: with stayers as blocks, of the movers' part.
        forvalues row = 1/4 {
            if `row' == 1 local row_label "Worker variance"
            else if `row' == 2 local row_label "Firm variance"
            else if `row' == 3 local row_label "Worker-firm cov."
            else local row_label "Total worker-firm"
            // A variance of zero says that there is none.
            if `panel'[`row',1]==0 & `panel'[`row',7]==0 {
                di as txt "{p 0 2 2}`row_label': no standard error; in this network or with these outcomes its variance estimate is zero.{p_end}"
            }
            if `panel'[`row',7]>0 | `panel'[`row',11]>0 {
                local q1 0
                if `intervals' local q1 = (`table'[`row',7]==1)
                if `panel'[`row',7]==0 {
                    local shown
                    if `q1' local shown "; the q = 1 interval is shown"
                    di as txt "{p 0 2 2}`row_label': its variance estimate is positive as reported, but not under stayernoise(independent) and twomatch(symmetric)`shown'.{p_end}"
                }
                else if `q1' di as txt "{p 0 2 2}`row_label': its variance estimate was not positive; the q = 1 interval is shown.{p_end}"
                else if `panel'[`row',7]==1 di as txt "{p 0 2 2}`row_label': its variance estimate was not positive; its first term is shown.{p_end}"
                else di as txt "{p 0 2 2}`row_label': its variance estimate was not positive; a larger bound is shown.{p_end}"
            }
        }
        // Numerical error of a standard error, half that of its square in
        // relative terms, where a user should know of it: above 5 per cent,
        // where another seed can move the coverage of a 95 per cent
        // interval by about one point. The error is that of the reported
        // variance, also where that is the first term or the bound.
        local noisy ""
        forvalues row = 1/4 {
            local shown = cond(`panel'[`row',7]==0,`panel'[`row',1],    ///
                cond(`panel'[`row',7]==1,`panel'[`row',2]+              ///
                `panel'[`row',3]+`panel'[`row',4]+`panel'[`row',9],     ///
                `panel'[`row',6]))
            if `panel'[`row',8]>0.10*`shown' {
                local name : word `row' of "worker variance" "firm variance" ///
                    "covariance" "sum"
                local share : display %3.0f 50*`panel'[`row',8]/`shown'
                local noisy `"`noisy'`=cond(`"`noisy'"'=="","",", ")'`name' `=strtrim("`share'")'"'
            }
        }
        capture confirm matrix e(combinations)
        if !_rc {
            tempname combined
            matrix `combined' = e(combinations)
            forvalues row = 1/`=rowsof(`combined')' {
                local shown = `combined'[`row',5]^2
                if missing(`shown') continue
                if `combined'[`row',9]>0.10*`shown' {
                    _fevc_combination_label `combined' `row'
                    local share : display %3.0f 50*`combined'[`row',9]/`shown'
                    local noisy `"`noisy'`=cond(`"`noisy'"'=="","",", ")'`combination_label' `=strtrim("`share'")'"'
                }
            }
        }
        if `"`noisy'"'!="" di as txt "{p 0 2 2}Numerical error, in per cent of " ///
            `"the normal-form standard error: `noisy'. Larger "'              ///
            "probes() and inferencedraws() reduce it.{p_end}"
    }
    _fevc_display_combination_notes
    // A match or a stayer that holds much of what identifies a control moves
    // the leave-out products of all movers together: the variance estimate is
    // then no bound. Panels of ordinary shape stay below a tenth.
    capture confirm matrix e(split_panel_design)
    if !_rc {
        tempname design
        matrix `design' = e(split_panel_design)
        if colsof(`design')>=21 {
            if `design'[1,21]>0.10 & !missing(`design'[1,21]) {
                local share : display %3.0f 100*`design'[1,21]
                di as txt "{p 0 2 2}Controls: one match or one stayer holds " ///
                    strtrim("`share'") " per cent of the variation behind a " ///
                    "coefficient of the controls; the split-sample standard errors can be too small.{p_end}"
            }
        }
    }
    capture confirm matrix e(inference_intervals)
    if !_rc {
        _fevc_display_interval_notes
        exit
    }
    di as txt "e(V) is not posted; combinations() gives standard errors of combinations."
end

// estat inference after split-sample standard errors: the parts of every
// variance estimate, the pair frame, and the method.
program define _fevc_display_split_details
    version 15.0
    capture confirm matrix e(split_panel)
    if _rc {
        di as txt _newline "Split-sample standard errors: no report was posted."
        exit
    }
    // The intervals, the leading directions and the rule, as for
    // repeat-measurement standard errors.
    capture confirm matrix e(inference_intervals)
    if !_rc _fevc_display_inference_details
    tempname panel design
    matrix `panel' = e(split_panel)
    matrix `design' = e(split_panel_design)
    di as txt _newline "Split-sample variance estimates (KSS 2020; " ///
        as result e(inference_draws) as txt " pseudo-noise draws)"
    di as txt "{hline 78}"
    di as txt %-17s "Component" %11s "Reported" %11s "Estimate" %11s "First term" ///
        %11s "Pair sum" %11s "Num. err." %6s "Repl."
    di as txt "{hline 78}"
    forvalues row = 1/4 {
        if `row' == 1 local row_label "Worker variance"
        else if `row' == 2 local row_label "Firm variance"
        else if `row' == 3 local row_label "Worker-firm cov."
        else local row_label "Total worker-firm"
        local replaced = `panel'[`row',7]
        // Its three parts and the stayers' squares.
        local first = `panel'[`row',2]+`panel'[`row',3]+`panel'[`row',4]+`panel'[`row',9]
        local reported = cond(`replaced'==0,`panel'[`row',1], ///
            cond(`replaced'==1,`first',`panel'[`row',6]))
        di as txt %-17s "`row_label'" as result                    ///
            "  " %9.0g `reported' "  " %9.0g `panel'[`row',1]      ///
            "  " %9.0g `first'                                     ///
            "  " %9.0g `panel'[`row',5] "  " %9.0g `panel'[`row',8]   ///
            %6.0f `replaced'
    }
    di as txt "{hline 78}"
    di as txt "Reported: the variance of the estimate (squared normal-form standard error)."
    di as txt "Num. err.: numerical standard error of the reported variance (projected"
    di as txt "       leave-out ratios, pseudo-noise draws, sampled pairs of units and"
    di as txt "       their projected entries)."
    di as txt "Repl.: 0 the estimate; 1 not positive, replaced by its first term;"
    di as txt "       2 replaced by the bound 4 sum (load times leave-out residual)^2."
    // The choices of the prediction sets, and what they leave in the standard
    // errors, in per cent of these: half of that in the variances.
    if e(prediction_sets)>1 & !missing(e(prediction_sets)) {
        local sets = e(prediction_sets)
        local spread ""
        local left ""
        forvalues row = 1/4 {
            local first = `panel'[`row',2]+`panel'[`row',3]+`panel'[`row',4]+`panel'[`row',9]
            local reported = cond(`panel'[`row',7]==0,`panel'[`row',1], ///
                cond(`panel'[`row',7]==1,`first',`panel'[`row',6]))
            local one "."
            local mean "."
            if `reported'>0 & !missing(`reported') {
                local one : display %5.1f 50*`panel'[`row',14]/`reported'
                local mean : display %5.1f 50*`panel'[`row',14]/`reported'/sqrt(`sets')
            }
            local spread "`spread'`=cond(`row'>1,", ","")'`=strtrim("`one'")'"
            local left "`left'`=cond(`row'>1,", ","")'`=strtrim("`mean'")'"
        }
        di as txt "{p 0 2 2}Prediction sets: every estimate is the mean over " ///
            as result "`sets'" as txt " choices (seed " as result %1.0f e(prediction_seed) ///
            as txt "). Standard deviation of the four standard errors over the choices, in per " ///
            "cent: " as result "`spread'" as txt "; left in the mean: " as result "`left'" ///
            as txt ".{p_end}"
    }
    else if e(prediction_sets)==1 {
        di as txt "{p 0 2 2}Prediction sets: one choice, which follows the identifiers of " ///
            "workers and firms; see the option predictionsets().{p_end}"
    }
    capture confirm matrix e(combinations)
    if !_rc {
        tempname combined
        matrix `combined' = e(combinations)
        local level : display %9.0g e(level)
        local level = strtrim("`level'")
        di as txt _newline "Combinations of the components: W worker variance, F firm variance,"
        di as txt "C worker-firm covariance; weights and results as in e(combinations)"
        di as txt "{hline 78}"
        di as txt %-23s "Combination" %11s "Estimate" %11s "Std. err."    ///
            %22s "[`level'% conf. interval]" %5s "Num." %6s "Repl."
        di as txt "{hline 78}"
        forvalues row = 1/`=rowsof(`combined')' {
            _fevc_combination_label `combined' `row'
            // The numerical error of the standard error, in per cent of it.
            local noise "."
            if !missing(`combined'[`row',5]) {
                local noise : display %4.1f 50*`combined'[`row',9]/`combined'[`row',5]^2
            }
            if strlen("`combination_label'")>23 local combination_label = ///
                substr("`combination_label'",1,20)+"..."
            di as txt %-23s "`combination_label'" as result             ///
                "  " %9.0g `combined'[`row',4] "  " %9.0g `combined'[`row',5]  ///
                "  " %9.0g `combined'[`row',6] "  " %9.0g `combined'[`row',7]  ///
                %5s strtrim("`noise'") %6.0f `combined'[`row',8]
        }
        di as txt "{hline 78}"
        di as txt "{p 0 2 2}Each standard error is estimated for the combination itself, as that "  ///
            "of the sum is. The intervals are "       ///
            "normal. Num.: numerical error of the standard error, in per cent of it.{p_end}"
        local names : rownames `combined'
        if strpos("`names'","correlation") | strpos("`names'","share_") {
            di as txt "{p 0 2 2}Correlation and shares: by the delta method, the combination whose " ///
                "weights are the derivatives at the estimates. Poor where the variances in the "     ///
                "denominator are small beside their standard errors.{p_end}"
        }
        _fevc_display_combination_notes
    }
    _fevc_display_sensitivity
    local units : display %15.0fc `design'[1,6]
    local stayers : display %15.0fc `design'[1,9]
    local pairs : display %15.0fc `design'[1,5]
    di as txt "Mover units: " as result strtrim("`units'") ///
        as txt "; stayers: " as result strtrim("`stayers'") ///
        as txt "; listed pairs of units: " as result strtrim("`pairs'")
    local seconds = `design'[1,10]+`design'[1,11]+`design'[1,12]+ ///
        `design'[1,13]+`design'[1,14]
    di as txt "Time in the split-sample pass: " as result %9.2f `seconds' as txt " seconds"
    di as txt _newline "Method and assumptions"
    local assumed "deletion units are assumed independent"
    if "`e(stayernoise)'"=="bound" {
        local assumed "matches are assumed independent, and the records of one worker at one firm may depend on each other"
    }
    if "`e(twomatch)'"=="symmetric" {
        local assumed "`assumed'; for the worker variance and the sum the errors of workers with two matches are assumed to have zero third moments and a fourth moment of at least three times the squared variance, as normal errors have"
    }
    di as txt "{p 0 2 2}The variance of each component is estimated without a "  ///
        "model of the error variances, as in KSS (2020); "                       ///
        "`assumed'. Each component receives the "                                ///
        "normal interval or the q = 1 interval by the lead-share rule; "          ///
        "a component whose variance estimate was replaced by its first term "     ///
        "or, if that is not positive, a larger bound receives the q = 1 "         ///
        "interval when it exists.{p_end}"
    capture confirm matrix e(inference_intervals)
    if _rc {
        di as txt "e(V) is not posted; combinations() gives standard errors of combinations."
    }
    di as txt "Full report: e(split_panel) and e(split_panel_design)."
end

// What the standard errors assume and how they are formed: the method text
// of estat inference (repeat-measurement) and of the removed leave-out
// residual model.
program define _fevc_display_residual_se
    version 15.0
    local repeat = ("`e(inference_variance_fit)'"=="repeat_measurement")
    if `repeat' {
        di as txt _newline "Method and assumptions"
        di as txt "{p 0 2 2}Deletion units that share a worker-firm cell (a "         ///
            "stayer's observations; under observation deletion also a mover's match " ///
            "of two or more observations) are repeat measurements and get the "       ///
            "sample variance of their outcomes; the remaining units of movers use a " ///
            "fitted model (leverage, match size, estimated effects).{p_end}"
        local controls = cond(e(inference_nuisance_omitted)==0, ///
            " Estimated controls enter to first order.","")
        di as txt "{p 0 2 2}Assumes independent deletion units. "                     ///
            "The standard error is as good as that model for movers.`controls'{p_end}"
        di as txt "{p 0 2 2}q = 1: the Andrews-Mikusheva interval of KSS (2020, "     ///
            "Section 7.1) along the leading direction, the range of the estimate "    ///
            "over a confidence ellipse for the leading score and the remainder, with " ///
            "a critical value set by the curvature. It need not be symmetric around "  ///
            "the estimate and has no standard error. It assumes that no deletion "     ///
            "unit dominates the direction, so that KSS's Lindeberg statistic "         ///
            "max w_i1^2 is small.{p_end}"
        if "`e(centering)'"=="corrected" | "$VCKSS_CENTERING"=="corrected" {
            di as txt "{p 0 2 2}Standard errors describe the mean-centred estimate; "  ///
                "the corrected-centering increment is treated as fixed.{p_end}"
        }
        exit
    }
    tempname rank
    matrix `rank' = e(inference_effective_rank)
    local units : display %15.0fc e(inference_independent_units)
    di as txt _newline "Standard errors: leave-out residual (" ///
        as result e(inference_draws) as txt " pseudo-noise draws; " ///
        as result strtrim("`units'") as txt " deletion units)."
    if e(inference_joint_posted)==1 {
        di as txt "e(V) is posted for the four components. Numerical MCSE is computational only."
    }
    else {
        di as txt "e(V) is not posted; use the available individual intervals."
    }
    di as txt "Assumes independent deletion units and similar error variances among units"
    di as txt "that share a worker or a firm. Not robust to arbitrary heteroskedasticity."
    di as txt "Effective rank (worker, firm, covariance): " as result ///
        %6.1f `rank'[1,1] %6.1f `rank'[2,1] %6.1f `rank'[3,1]
    di as txt "Largest unit influence share: " as result %6.4f e(inference_max_influence_share)
    if e(inference_low_rank_warning)==1 {
        di as txt "Warning: a low effective rank means few directions carry a component;"
        di as txt "         normal confidence intervals can then under-cover."
    }
end

program define _fevc_display_structured
    version 15.0
    if !inlist("`e(inference_model)'", "structured_common", "structured_leverage") {
        exit
    }

    if "`e(inference_variance_fit)'"=="exact_residual_moments" {
        di as txt _newline "Structured variance model: " as result "`e(inference_model)'"
        di as txt "Exact residual-moment fit; separate mover and stayer coefficients."
        di as txt "Independent units: " as result %12.0fc e(inference_mover_units) ///
            as txt " mover blocks and " as result %12.0fc e(inference_stayer_units) as txt " stayer observations."
        di as txt "Gram reciprocal condition: " as result %10.3g e(variance_gram_rcond) ///
            as txt "; variance floor share: " as result %7.4f e(variance_floor_share)
        di as txt "Fixed nuisance offsets: estimation uncertainty omitted."
        if e(inference_mean_omitted)==1 di as txt "Observed mean treated as fixed; mean-estimation uncertainty omitted."
        if e(inference_joint_posted)==0 di as txt "Joint Gaussian covariance withheld; use available individual intervals."
        di as txt "Structured variance assumptions and the target's q=0/q=1 conditions remain necessary."
        exit
    }
    tempname component_spectrum variance_summary q1_diagnostics
    matrix `component_spectrum' = e(component_spectrum)
    di as txt _newline "Explicit structured-model diagnostics"
    if e(inference_mean_omitted)==1 {
        di as txt "Observed mean treated as fixed; mean-estimation uncertainty omitted."
    }
    if "`e(inference_deletion_selected)'"=="match" {
        di as txt "`e(inference_method)'"
        di as txt "Independent mover blocks: " as result %12.0fc e(inference_mover_units) ///
            as txt "; effective by regression mass: " as result %12.2fc e(inference_effective_matches)
        if e(inference_stayer_units)>0 di as txt "Independent stayer observations: " as result %12.0fc e(inference_stayer_units)
        di as txt "Largest mass share: " as result %9.5f e(inference_largest_mass_share) ///
            as txt "; largest leverage: " as result %9.5f e(inference_largest_leverage) ///
            as txt "; minimum maker denominator: " as result %9.5f e(inference_smallest_maker)
        di as txt "`e(inference_offset_warning)'"
    }
    di as txt "{hline 78}"
    if "`e(inference)'" == "q1" {
        di as txt %-18s "Component" %12s "Lead share" %12s "Trace MCSE" ///
            %12s "Remainder" %12s "Max mode" %12s "Max infl."
        matrix `q1_diagnostics' = e(component_q1_diagnostics)
    }
    else {
        di as txt %-18s "Component" %15s "Lead share" %15s "Trace MCSE" ///
            %15s "Max mode" %15s "Max infl."
    }
    di as txt "{hline 78}"
    forvalues row = 1/4 {
        if `row' == 1 local row_label "Worker variance"
        else if `row' == 2 local row_label "Firm variance"
        else if `row' == 3 local row_label "Worker-firm cov."
        else local row_label "Total worker-firm"
        if "`e(inference)'" == "q1" {
            di as txt %-18s "`row_label'" as result             ///
                %12.5f `component_spectrum'[`row',7]            ///
                %12.3g `component_spectrum'[`row',8]            ///
                %12.5f `component_spectrum'[`row',9]            ///
                %12.5f `component_spectrum'[`row',10]           ///
                %12.5f `q1_diagnostics'[`row',14]
        }
        else {
            di as txt %-18s "`row_label'" as result             ///
                %15.5f `component_spectrum'[`row',7]            ///
                %15.3g `component_spectrum'[`row',8]            ///
                %15.5f `component_spectrum'[`row',10]           ///
                %15.5f `component_spectrum'[`row',15]
        }
    }
    di as txt "{hline 78}"
    if "`e(inference_variance_fit)'"=="residual_moments" {
        di as txt "Variance model: " as result "`e(inference_model)'" ///
            as txt "; residual-moment fit; Gram probes=" as result %9.0fc e(inference_gram_probes)
        di as txt "Gram reciprocal condition=" as result %10.3g e(variance_gram_rcond) ///
            as txt "; covariance-fit floor share=" as result %7.4f e(variance_floor_share)
    }
    else {
        matrix `variance_summary' = e(structured_variance_summary)
        local model_row = cond("`e(inference_model)'"=="structured_common",1,2)
        di as txt "Variance model: " as result "`e(inference_model)'" as txt  ///
        "; floor share=" as result %7.4f `variance_summary'[`model_row',7] ///
        as txt "; boundary share=" as result %7.4f                    ///
        `variance_summary'[`model_row',9]
    }
    if "`e(inference_variance_fit)'"!="" & e(inference_joint_available)==0 {
        di as txt "Joint covariance unavailable: individual intervals retain their own checks."
    }
    if "`e(inference)'"=="q1" & "`e(inference_variance_fit)'"!="" {
        di as txt "Use the reported q1 intervals; ordinary Gaussian Wald postestimation is not supplied."
    }
    di as txt "Warning: " as result "structured conditional variance assumptions" ///
        as txt "; not unrestricted-KSS variance-product inference."
    di as txt "Omitted variance drivers can invalidate SEs and intervals; " ///
        "component point estimates are unchanged."
    if "`e(inference)'" == "q1" {
        di as txt "q=1 removes one leading mode and requires a diffuse remainder."
        di as txt "The q1 reference is asymptotically at least nominal under its assumptions; " ///
            "this does not validate the fitted variance model."
        di as txt "A computed interval does not establish that this target is one-mode; " ///
            "multi-mode targets are outside the confirmed coverage claim."
    }
    else {
        di as txt "q=0 requires strong identification and diffuse kernel and " ///
            "influence contributions."
    }
    di as txt "Qualification: " as result "`e(inference_qualification)'"
    di as txt "No universal spectral cutoff or automatic q selection is imposed; " ///
        "successful computation does not establish the asymptotic condition."
end

// Numerical MCSE in full, for estat diagnostics: mode, method, status, the
// four values, the developer's conditional values and what the MCSE leaves
// out. It is computational precision, not a sampling standard error.
program define _fevc_display_numerical
    version 15.0
    tempname mcse
    if "`e(mcse_status)'"=="unavailable_capability" {
        di as txt _newline "Approximate numerical MCSE unavailable: installed plugin lacks numerical V2."
    }
    if inlist("`e(mcse_mode)'","all","conditional") {
        if "`e(mcse_mode)'"=="all" di as txt _newline "Approximate numerical MCSE (all main point probes)"
        else di as txt _newline "Numerical MCSE (developer: conditional on leverage sketch)"
        di as txt "  MCSE method: " as result "`e(mcse_method)'" ///
            as txt "; status: " as result "`e(mcse_status)'"  ///
            as txt "; available: " as result e(mcse_available)
        if "`e(algorithm)'"=="jla" {
            local probes : display %12.0fc e(probes)
            di as txt "  Projections: " as result strtrim("`probes'") ///
                as txt "; centering: " as result "`e(mcse_centering)'"
        }
        if e(mcse_available)==1 {
            matrix `mcse' = e(mcse)
            di as txt "  worker=" as result %10.5g `mcse'[1,1] ///
                as txt "; firm=" as result %10.5g `mcse'[1,2] ///
                as txt "; covariance=" as result %10.5g `mcse'[1,3] ///
                as txt "; total=" as result %10.5g `mcse'[1,4]
        }
        else di as txt "  Unavailable: " as result "`e(mcse_status)'"
        // The developer's narrower calculation holds the leverage directions
        // fixed; under mcse(all) it is reported beside the main values.
        if "`e(mcse_mode)'"=="all" & e(mcse_conditional_available)==1 {
            capture confirm matrix e(mcse_conditional)
            if !_rc {
                matrix `mcse' = e(mcse_conditional)
                if colsof(`mcse')==4 {
                    di as txt "  Conditional on the leverage sketch (developer):"
                    di as txt "  worker=" as result %10.5g `mcse'[1,1] ///
                        as txt "; firm=" as result %10.5g `mcse'[1,2] ///
                        as txt "; covariance=" as result %10.5g `mcse'[1,3] ///
                        as txt "; total=" as result %10.5g `mcse'[1,4]
                }
            }
        }
        di as txt "  Main point estimates only; excludes projection/inference calculations."
        di as txt "  Excludes finite-probe bias, solver/floating-point error and sampling"
        di as txt "  uncertainty. More projections (probes()) reduce it."
    }
    else if "`e(mcse_mode)'"=="off" {
        di as txt _newline "Numerical MCSE: off (mcse(off)); method: none; available: 0."
    }
end

// Two significant digits, keeping trailing zeros: .00020, .018, 1.2, 12.
program define _fevc_sig2
    version 15.0
    args value
    local text "."
    if !missing(`value') {
        if `value'==0 local text "0"
        else {
            local digits = min(15,max(0,1-floor(log10(abs(`value')))))
            local text : display %21.`digits'f `value'
            local text = strtrim("`text'")
            if substr("`text'",1,2)=="0." local text = substr("`text'",2,.)
            if substr("`text'",1,3)=="-0." local text = "-"+substr("`text'",3,.)
        }
    }
    c_local sig_text "`text'"
end

// The numerical MCSE under the decomposition table, in one line (two when
// it does not fit in 79 columns): its four values and, when the components
// have standard errors, its largest share of one. The share uses the
// normal-form standard error for a component reported with the q = 1
// interval. Above 10% the line warns and suggests more projections.
program define _fevc_display_mcse_line
    version 15.0
    if "`e(mcse_status)'"=="unavailable_capability" {
        di as txt "Numerical MCSE unavailable: the installed plugin lacks numerical V2."
        exit
    }
    if !inlist("`e(mcse_mode)'","all","conditional") exit
    if "`e(mcse_method)'"=="exact" | "`e(algorithm)'"=="exact" {
        di as txt "Exact leverages: no numerical MCSE from projections."
        exit
    }
    if e(mcse_available)!=1 {
        di as txt "Numerical MCSE unavailable (" as result "`e(mcse_status)'" ///
            as txt "); see " as result "estat diagnostics" as txt "."
        exit
    }
    tempname mcse se
    matrix `mcse' = e(mcse)
    local have_se 0
    capture confirm matrix e(inference_intervals)
    if !_rc {
        matrix `se' = e(inference_intervals)
        local have_se 1
    }
    else if "`e(inference_variance_fit)'"!="" {
        capture confirm matrix e(component_inference)
        if !_rc {
            matrix `se' = e(component_inference)
            local have_se 1
        }
    }
    local names worker firm cov sum
    local largest = .
    local flagged ""
    forvalues j = 1/4 {
        local name : word `j' of `names'
        _fevc_sig2 `=`mcse'[1,`j']'
        local part`j' "`name' `sig_text'"
        if `have_se' {
            local error = `se'[`j',2]
            if `error'>0 & !missing(`error') {
                local ratio = `mcse'[1,`j']/`error'
                if missing(`largest') | `ratio'>`largest' local largest = `ratio'
                if `ratio'>.1 {
                    if "`flagged'"=="" local flagged "`name'"
                    else local flagged "`flagged', `name'"
                }
            }
        }
    }
    local probes : display %12.0fc e(probes)
    local probes = strtrim("`probes'")
    local line "Numerical MCSE (`probes' projections):"
    if "`e(mcse_mode)'"=="conditional" {
        local line "Conditional numerical MCSE (`probes' projections):"
    }
    local tail ""
    if !missing(`largest') {
        local percent = max(1,ceil(100*`largest'))
        local tail "at most `percent'% of a standard error."
        local part4 "`part4';"
    }
    forvalues j = 1/4 {
        local separator = cond(`j'==1,1,2)
        if strlen("`line'")+`separator'+strlen("`part`j''")<=79 {
            if `j'==1 local line "`line' `part`j''"
            else local line "`line'  `part`j''"
        }
        else {
            di as txt "`line'"
            local line "  `part`j''"
        }
    }
    if "`tail'"!="" {
        if strlen("`line'")+1+strlen("`tail'")<=79 local line "`line' `tail'"
        else {
            di as txt "`line'"
            local line "  `tail'"
        }
    }
    di as txt "`line'"
    if "`flagged'"!="" {
        local more = max(2000,10*e(probes))
        local more : display %12.0f `more'
        local more = strtrim("`more'")
        di as txt "{p 0 9 2}Warning: numerical MCSE over 10% of the standard error " ///
            "for `flagged'; more projections reduce it: rerun with "            ///
            as result "probes(`more')" as txt " or more.{p_end}"
    }
end
