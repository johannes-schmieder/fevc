*! Attaches a structured component-inference request to a native handle
*! with its simulation, batching, and memory settings.

program define fevc__rust_component_attach, rclass
    version 15.0
    args handle rows resident memorylimit model reference simulations batch ///
        inferenceseed level ranktol receiptout deletion gramprobes batchauto
    if "`batchauto'"=="" local batchauto = 0
    local expected_peak = `resident'+4096
    local critical_simulations = max(100000,100*`simulations')
    // Diffuse match modes need more iterations to certify near-tied roots.
    // This is a pre-RNG budget, not a relaxed residual gate or a retry.
    local spectrum_iterations = cond("`deletion'"=="observation" | "`reference'"=="q0",512,128)
    local spectrum_tolerance .002
    // Repeat-measurement standard errors with leading directions: the q1
    // reference requests the directions beside the high-rank covariance; the
    // search stops at a relative residual of 1e-3 or at its cap.
    if inlist("`model'","repeat_measurement","split_sample") & "$VCKSS_SE_LEADING"!="" {
        local reference q1
        local spectrum_iterations $VCKSS_SE_LEADING_CAP
        local spectrum_tolerance .001
    }
    local selector augmentcomponentv4
    // The leave-out residual source fits no Gram matrix. The transport still
    // takes a count, so send its smallest valid one; the receipt reports zero.
    if inlist("`model'","leaveout_residual","repeat_measurement","split_sample") local gramprobes = 512
    local attachment_batch = `batch'
    if `batchauto'==1 {
        local selector augmentcomponentv5
        local attachment_batch = 0
    }
    // Split-sample standard errors: every stayer one block, or independent
    // records; and every match of a two-match worker with its own square, or
    // the contrast of the two. The receipt returns the code of the request, 5
    // for the second choice of both, plus 1 for blocks and 2 for squares.
    local request_model `model'
    if "`model'"=="split_sample" {
        if "$VCKSS_SE_STAYERNOISE"=="bound" local request_model `request_model'_blocks
        if "$VCKSS_SE_TWOMATCH"=="bound" local request_model `request_model'_squares
    }
    capture noisily fevc__rust_public_call `selector' `handle', model(`request_model') ///
        reference(`reference') probes(`simulations') batch(`attachment_batch') ///
        spectrumprobes(128) spectrumiterations(`spectrum_iterations') seed(`inferenceseed') ///
        psdtolerance(1e-8) spectrumtolerance(`spectrum_tolerance') confidence(`=`level'/100') ///
        criticalsimulations(`critical_simulations') observationsperterm(5) ///
        foldseed(`inferenceseed') ranktolerance(`ranktol')             ///
        positivitymultiplier(1e-8) deletion(`deletion') gramprobes(`gramprobes')
    if _rc {
        local failure_rc = _rc
        capture noisily fevc__rust_abort, rc(`failure_rc') handle(`handle') ///
            phase(component_augmentation)
        exit `failure_rc'
    }
    local model_code = cond("`model'"=="structured_common",1, ///
        cond("`model'"=="leaveout_residual",3,cond("`model'"=="repeat_measurement",4, ///
        cond("`model'"=="split_sample",5,2))))
    if "`model'"=="split_sample" local model_code = 5+               ///
        ("$VCKSS_SE_STAYERNOISE"=="bound")+2*("$VCKSS_SE_TWOMATCH"=="bound")
    local reference_code = ("`reference'"=="q1")
    local ok = r(schema_version)==1 & r(rows)==`rows' &              ///
        r(variance_source)==`model_code' &                           ///
        r(reference_distribution)==`reference_code' &               ///
        r(augmentation_peak_forecast_bytes)==`expected_peak' &      ///
        r(component_persistent_bytes)==0 &                          ///
        r(total_prepared_resident_bytes)==`resident' &              ///
        ("$VCKSS_MEMORY_ADVISORY"=="1" | r(augmentation_peak_forecast_bytes)<=`memorylimit')
    if !`ok' {
        capture noisily fevc__rust_abort, rc(498) handle(`handle') ///
            phase(component_augmentation)
        exit 498
    }
    tempname receipt
    matrix `receipt' = (r(schema_version),r(rows),r(variance_source), ///
        r(reference_distribution),r(augmentation_peak_forecast_bytes), ///
        r(component_persistent_bytes),r(total_prepared_resident_bytes))
    matrix colnames `receipt' = schema rows model reference          ///
        augmentation_peak persistent prepared
    matrix `receiptout' = `receipt'
    // combinations(): the weights go to the attached request, one row each,
    // with the number that names the correlation, the shares, the
    // diagnostics of the option sensitivity, a given exact_limit() and given
    // choices of the prediction sets, whose number and seed go with it.
    if "`model'"=="split_sample" & ("$VCKSS_SE_COMBINATIONS"!="" | "$VCKSS_SE_QUANTITIES">"0") {
        tempname weights
        local rows 0
        local rest "$VCKSS_SE_COMBINATIONS"
        while "`rest'"!="" {
            gettoken one rest : rest, parse("\")
            if "`one'"=="\" continue
            local ++rows
            matrix `weights' = nullmat(`weights') \ J(1,3,.)
            forvalues column = 1/3 {
                matrix `weights'[`rows',`column'] = real("`: word `column' of `one''")
            }
        }
        local weights_option = cond(`rows'>0,"weights(`weights')","")
        capture noisily fevc__rust_public_call splitcombinations `handle', ///
            quantities($VCKSS_SE_QUANTITIES)                          ///
            prediction($VCKSS_SE_PREDICTION) `weights_option'
        if _rc {
            local failure_rc = _rc
            capture noisily fevc__rust_abort, rc(`failure_rc') handle(`handle') ///
                phase(component_augmentation)
            exit `failure_rc'
        }
    }
    return scalar peak = `expected_peak'
end
