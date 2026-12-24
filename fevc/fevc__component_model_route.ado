*! Validates component-inference and projection requests and checks backend
*! capabilities. Normalized options and route flags are returned in caller locals.

program define fevc__component_model_route, rclass
    version 15.0
    // fevc 0.6.0 computes the standard errors of the components by one
    // method, the repeat-measurement model. Requests for the variance models
    // it replaced, and for their tuning options, stop before every other
    // check with a message that names the change; fevc.ado runs this action
    // first. The projection code still takes simulations and bins as
    // positional constants, returned here.
    if `"`1'"'=="removed" {
        args action inferencemodel inferencesimulations inferencebins ///
            inferencegramprobes
        local model = lower(strtrim(`"`inferencemodel'"'))
        if inlist(`"`model'"',"leaveout_residual","target_lowess",       ///
            "structured_common","structured_leverage") {
            local text "inferencemodel(`model') was removed in fevc 0.6.0; inference(model) reports repeat-measurement standard errors (help fevc, Standard errors)"
            quietly _fevc_component_route_failure "INFERENCE_MODEL_REMOVED" "`text'"
            di as error "`text'"
            exit 198
        }
        if !inlist(`"`model'"',"","repeat_measurement") {
            quietly _fevc_component_route_failure "INVALID_INFERENCE_MODEL" ///
                "inferencemodel() accepts only repeat_measurement, the variance model of inference(model)."
            di as error "inferencemodel() accepts only repeat_measurement"
            exit 198
        }
        foreach option in inferencesimulations inferencebins inferencegramprobes {
            if strtrim(`"``option''"')!="" {
                local text "`option'() applied only to the variance models removed in fevc 0.6.0"
                quietly _fevc_component_route_failure "INFERENCE_OPTION_REMOVED" "`text'"
                di as error "`text'"
                exit 198
            }
        }
        c_local inferencesimulations 1000
        c_local inferencebins 1000
        exit
    }
    args inference inferencemodel project projecteffect projectweight ///
        inferencesimulations inferencebins inferenceseed backend rng  ///
        algorithm engine preconditioner batch stayers deletionid     ///
        targetweight deletion nuisance weighted inferencegramprobes ///
        inferencedraws stayernoise twomatch combinations sensitivity     ///
        exact_limit predictionsets predictionseed
    if "`inferencedraws'"=="" local inferencedraws = 8
    // exact_limit() omitted arrives as the smallest integer that the syntax
    // takes. The point estimate then has the limit 500, and the exact
    // leave-out ratios behind split-sample standard errors one of their own;
    // a value that is given holds for both (8 in combination_quantities).
    local exact_limit_given = ("`exact_limit'"!="-2147483647")
    if !`exact_limit_given' c_local exact_limit 500
    // inferencemodel() is empty or repeat_measurement here, and
    // inferencegramprobes() was not supplied (the removed action above). The
    // Gram count is a positional constant of the projection code.
    local inferencegramprobes = 2048

    // Standard errors are requested by default. inference(none) turns them
    // off; after a failed attempt the caller suppresses them for its retry.
    // FEVC_DEFAULT_INFERENCE, in the environment or as a global macro, is a
    // test switch; nothing else reads it. none and model change what an
    // omitted inference() means: none keeps the point-only default of earlier
    // suites, model names the repeat-measurement method; none wins over
    // model. split_first changes what inference(auto) means, named or
    // omitted (below).
    local default_environment = lower(strtrim(`"`: environment FEVC_DEFAULT_INFERENCE'"'))
    local default_global = lower(strtrim("$FEVC_DEFAULT_INFERENCE"))
    local inference_supplied = (strtrim(`"`inference'"') != "")
    if !`inference_supplied' {
        local inference auto
        if "`default_environment'"=="model" | "`default_global'"=="model" local inference model
        if "`default_environment'"=="none" | "`default_global'"=="none" local inference none
    }
    // inference(auto), the default, reports repeat-measurement standard
    // errors, the numbers of inference(model), as in 0.6.1. split_first is
    // the routing of December 18, 2026, kept so that the default can be
    // switched in this one place and stays tested: split-sample standard
    // errors where the request carries them, repeat-measurement ones
    // otherwise. Off in the package (docs/DECISIONS.md, 2026-12-20);
    // FEVC_DEFAULT_INFERENCE=split_first turns it on.
    local split_first = ("`default_environment'"=="split_first" | ///
        "`default_global'"=="split_first")
    local inference = lower(strtrim(`"`inference'"'))
    if !inlist("`inference'", "none", "auto", "split", "model", "highrank", "q1") {
        quietly _fevc_component_route_failure "INVALID_INFERENCE"          ///
            "inference() must be none, auto, split, model, highrank, or q1."
        di as error "inference() must be none, auto, split, model, highrank, or q1"
        exit 198
    }
    if !inrange(`inferencedraws',2,4096) {
        quietly _fevc_component_route_failure "INVALID_INFERENCE_TUNING"   ///
            "inferencedraws() must be an integer in [2,4096]."
        di as error "inferencedraws() must be an integer in [2,4096]"
        exit 198
    }
    // auto, split or model: the three requests that return point estimates
    // with a reason where standard errors cannot be carried. Recorded in
    // e(inference_request).
    local se_request ""
    if inlist("`inference'","auto","split","model") local se_request `inference'
    // inference(split): split-sample standard errors (KSS 2020) without a
    // variance model, on the native pass of the repeat-measurement method.
    // The draws are used in pairs, and the numerical error of a variance
    // estimate is measured across the pairs: one pair gives none.
    local se_split = ("`inference'"=="split")
    if `se_split' & (mod(`inferencedraws',2) | `inferencedraws'<4) {
        quietly _fevc_component_route_failure "INVALID_INFERENCE_TUNING"   ///
            "inference(split) needs an even inferencedraws() of at least 4."
        di as error "inference(split) needs an even inferencedraws() of at least 4"
        exit 198
    }
    if `se_split' & strtrim(`"`inferencemodel'"')!="" {
        quietly _fevc_component_route_failure "INFERENCE_MODEL_WITH_SPLIT" ///
            "inferencemodel() cannot be combined with inference(split)."
        di as error "inferencemodel() cannot be combined with inference(split)"
        exit 198
    }
    // Under split_first inference(auto) asks for split-sample standard
    // errors where this request carries them and for repeat-measurement ones
    // where it does not; split_skip then holds the reason in one line. The
    // first three reasons are known here. The public entry point sets
    // VCKSS_SE_SPLIT_SUPPRESS for the rerun that follows an attempt with
    // split-sample standard errors that stopped.
    local split_auto = ("`inference'"=="auto" & `split_first')
    // stayernoise(): what split-sample standard errors assume about the
    // records of one stayer. bound, the default, allows any dependence among
    // them; independent takes every record as a unit of its own. No other
    // standard error has the choice.
    local stayernoise_supplied = (strtrim(`"`stayernoise'"')!="")
    local stayernoise = cond(`stayernoise_supplied',lower(strtrim(`"`stayernoise'"')),"bound")
    if !inlist(`"`stayernoise'"',"bound","independent") {
        quietly _fevc_component_route_failure "INVALID_STAYERNOISE"        ///
            "stayernoise() must be bound or independent."
        di as error "stayernoise() must be bound or independent"
        exit 198
    }
    if `stayernoise_supplied' & !`se_split' & !`split_auto' {
        quietly _fevc_component_route_failure "STAYERNOISE_WITHOUT_SPLIT"  ///
            "stayernoise() requires inference(split)."
        di as error "stayernoise() requires inference(split)"
        exit 198
    }
    // twomatch(): how split-sample standard errors treat a worker with
    // exactly two matches. bound, the default, needs no condition on the
    // errors; symmetric needs zero third moments and a fourth moment of at
    // least three times the squared variance.
    local twomatch_supplied = (strtrim(`"`twomatch'"')!="")
    local twomatch = cond(`twomatch_supplied',lower(strtrim(`"`twomatch'"')),"bound")
    if !inlist(`"`twomatch'"',"bound","symmetric") {
        quietly _fevc_component_route_failure "INVALID_TWOMATCH"           ///
            "twomatch() must be bound or symmetric."
        di as error "twomatch() must be bound or symmetric"
        exit 198
    }
    if `twomatch_supplied' & !`se_split' & !`split_auto' {
        quietly _fevc_component_route_failure "TWOMATCH_WITHOUT_SPLIT"     ///
            "twomatch() requires inference(split)."
        di as error "twomatch() requires inference(split)"
        exit 198
    }
    // combinations(): linear combinations of the components that get a
    // split-sample standard error of their own. Rows of three weights, on
    // the first three components of e(b), are separated by backslashes; the
    // weights are kept as typed. In place of a row the words correlation and
    // shares ask for the correlation of the worker and firm effects (1 in
    // combination_quantities) and for the shares of the three terms of the
    // sum (2).
    local combination_rows ""
    local combination_quantities 0
    if strtrim(`"`combinations'"')!="" {
        local correlation 0
        local shares 0
        local rest `"`combinations'"'
        local count 0
        local ok 1
        while `"`rest'"'!="" & `ok' {
            gettoken one rest : rest, parse("\")
            if `"`one'"'=="\" | strtrim(`"`one'"')=="" continue
            local row ""
            local nonzero 0
            local words 0
            foreach weight in `one' {
                if inlist(lower(`"`weight'"'),"correlation","shares") {
                    local `=lower("`weight'")' 1
                    local words 1
                    continue
                }
                capture confirm number `weight'
                if _rc | missing(real("`weight'")) local ok 0
                else {
                    if real("`weight'")!=0 local nonzero 1
                    local row "`row' `weight'"
                }
            }
            if `words' & "`row'"=="" continue
            local ++count
            if `words' | `: word count `row''!=3 | !`nonzero' local ok 0
            local combination_rows = "`combination_rows'"+cond(`count'==1,"","\")+strtrim("`row'")
        }
        local combination_quantities = `correlation'+2*`shares'
        if !`ok' | `count'>4 | `count'+`combination_quantities'==0 {
            quietly _fevc_component_route_failure "INVALID_COMBINATIONS"   ///
                "combinations() takes at most four rows of three weights (worker variance, firm variance, covariance) and the words correlation and shares, separated by backslashes."
            di as error "combinations() takes at most four rows of three weights (worker variance,"
            di as error "firm variance, covariance) and the words correlation and shares, as in"
            di as error "combinations(correlation \ shares \ 1 -1 0)"
            exit 198
        }
        if !`se_split' & !`split_auto' {
            quietly _fevc_component_route_failure "COMBINATIONS_WITHOUT_SPLIT" ///
                "combinations() requires inference(split)."
            di as error "combinations() requires inference(split)"
            exit 198
        }
    }
    // sensitivity: diagnostics beside the split-sample results for the units
    // that cannot be predicted from two disjoint sets of others (4 in
    // combination_quantities, which goes to the attached request).
    if "`sensitivity'"!="" {
        if !`se_split' & !`split_auto' {
            quietly _fevc_component_route_failure "SENSITIVITY_WITHOUT_SPLIT" ///
                "sensitivity requires inference(split)."
            di as error "sensitivity requires inference(split)"
            exit 198
        }
        local combination_quantities = `combination_quantities'+4
    }
    local combination_quantities = `combination_quantities'+8*`exact_limit_given'
    // predictionsets(): the number of choices of the prediction sets over
    // which the split-sample variance estimates are averaged, 0 for the
    // package's rule; predictionseed(): the seed of the choices after the
    // first. Both go to the attached request when either is given (16 in
    // combination_quantities).
    local prediction "0 0"
    if strtrim(`"`predictionsets'`predictionseed'"')!="" {
        if !`se_split' & !`split_auto' {
            quietly _fevc_component_route_failure "PREDICTIONSETS_WITHOUT_SPLIT" ///
                "predictionsets() and predictionseed() require inference(split)."
            di as error "predictionsets() and predictionseed() require inference(split)"
            exit 198
        }
        if strtrim(`"`predictionsets'"')=="" local predictionsets 0
        else {
            capture confirm integer number `predictionsets'
            if _rc local predictionsets 0
            if !inrange(`predictionsets',1,16) {
                quietly _fevc_component_route_failure "INVALID_PREDICTIONSETS" ///
                    "predictionsets() must be an integer from 1 to 16."
                di as error "predictionsets() must be an integer from 1 to 16"
                exit 198
            }
        }
        if strtrim(`"`predictionseed'"')=="" local predictionseed 1
        else {
            capture confirm integer number `predictionseed'
            if _rc local predictionseed -1
            if !inrange(`predictionseed',0,2147483647) {
                quietly _fevc_component_route_failure "INVALID_PREDICTIONSEED" ///
                    "predictionseed() must be an integer from 0 to 2147483647."
                di as error "predictionseed() must be an integer from 0 to 2147483647"
                exit 198
            }
        }
        local prediction = string(`predictionsets',"%12.0f")+" "+string(`predictionseed',"%12.0f")
        local prediction : list clean prediction
        local combination_quantities = `combination_quantities'+16
    }
    local split_skip ""
    if `split_auto' {
        if strtrim(`"`inferencemodel'"')!="" {
            local split_skip "inferencemodel(repeat_measurement) was specified"
        }
        else if mod(`inferencedraws',2) | `inferencedraws'<4 {
            local split_skip "split-sample standard errors need an even inferencedraws() of at least 4"
        }
        else if "$VCKSS_SE_SPLIT_SUPPRESS"=="1" {
            local split_skip "$VCKSS_SE_SPLIT_SUPPRESS_REASON"
        }
    }
    // inference(model) asks for repeat-measurement standard errors, the
    // method of inference(auto). Either method comes with one interval per
    // component (normal or q = 1, chosen from the leading direction). The
    // three requests return point estimates with a one-line reason where no
    // method they may use can be carried, or where the pass stops:
    // inference(auto) under split_first after both methods, otherwise after
    // its own, never with another kind of standard error. inference(highrank)
    // and inference(q1) ask for repeat-measurement standard errors strictly. None of the modes
    // changes the backend, algorithm, or solver route the user selected. On
    // the native backend the attachment does select the resolved automatic
    // executor in place of the point-only full-CMG one, and the generic
    // engine for a mover-only request without controls; both compute the
    // same estimates.
    local se_auto = inlist("`inference'","auto","split","model")
    local se_auto_reason ""
    local se_suppressed = (`se_auto' & "$VCKSS_SE_SUPPRESS"=="1")
    local supplied = (strtrim(`"`inferencemodel'"') != "")
    // The leading direction of every component is found in every mode, so
    // that its share of the estimated sampling variance is always reported.
    // inference(auto) then reports, component by component, the normal
    // interval or the q = 1 interval; inference(q1) reports the q = 1 interval
    // wherever it exists; inference(highrank) reports the normal interval of
    // every component. The pass itself is the high-rank one, and the routes
    // request the search alike for the three modes. Under inference(highrank)
    // the search serves the lead shares only: if the run that carried it
    // stopped, the public entry point runs once more without it
    // (VCKSS_SE_SEARCH_SUPPRESS), which is the high-rank pass of 0.6.0.
    local se_search_suppressed = ("`inference'"=="highrank" & ///
        "$VCKSS_SE_SEARCH_SUPPRESS"=="1")
    local se_leading ""
    if inlist("`inference'","auto","highrank","q1") {
        if !`se_search_suppressed' local se_leading `inference'
        local inference highrank
    }
    // inference(split) and inference(model) find the leading directions and
    // apply the rule of inference(auto).
    if `se_split' | "`inference'"=="model" {
        local se_leading auto
        local inference highrank
    }
    local project_supplied = (strtrim(`"`project'"') != "")
    local projecteffect_supplied = (strtrim(`"`projecteffect'"') != "")
    local projectweight_supplied = (strtrim(`"`projectweight'"') != "")
    if !`projectweight_supplied' local projectweight frequency
    local projectweight = lower(strtrim(`"`projectweight'"'))
    if !inlist("`projectweight'", "frequency", "target") {
        quietly _fevc_component_route_failure "INVALID_PROJECTION_WEIGHT"  ///
            "projectweight() must be frequency or target."
        di as error "projectweight() must be frequency or target"
        exit 198
    }
    if `project_supplied' {
        local projecteffect = lower(strtrim(`"`projecteffect'"'))
        if !inlist("`projecteffect'", "worker", "firm") {
            quietly _fevc_component_route_failure "INVALID_PROJECTION_EFFECT" ///
                "projecteffect() must be worker or firm when project() is supplied."
            di as error "project() requires projecteffect(worker) or projecteffect(firm)"
            exit 198
        }
    }
    else if `projecteffect_supplied' | `projectweight_supplied' {
        quietly _fevc_component_route_failure "PROJECTION_OPTIONS_INCOMPLETE" ///
            "projecteffect() and projectweight() require project()."
        di as error "projecteffect() and projectweight() require project()"
        exit 198
    }
    local inference_requested = ("`inference'" != "none" | `project_supplied')
    // The command's syntax supplies a seed inside the range when the user
    // gives none, so a seed outside it is the user's and stops every mode
    // with standard errors, the default and inference(split) included.
    if "`inference'" != "none" &                                    ///
        (`inferenceseed' < 1 | `inferenceseed' > 2147483629) {
        quietly _fevc_component_route_failure "INVALID_INFERENCE_TUNING"   ///
            "inferenceseed() must be an integer in [1,2147483629]."
        di as error "inferenceseed() must be an integer in [1,2147483629]"
        exit 198
    }
    // Block projections are a separate estimand with their own covariance;
    // the default leaves the components to point estimates beside them.
    if "`inference'" != "none" & !`se_auto' & `project_supplied' {
        quietly _fevc_component_route_failure "COMPONENT_PROJECTION_COMBINATION_UNSUPPORTED" ///
            "Standard errors of the components and project() cannot be combined in one call; run them in separate calls."
        di as error "standard errors of the components and project() cannot be combined in one call;"
        di as error "run them in separate calls"
        exit 498
    }

    local backend_supplied = (strtrim(`"`backend'"') != "")
    local rng_supplied = (strtrim(`"`rng'"') != "")
    local algorithm_supplied = (strtrim(`"`algorithm'"') != "")
    local engine_supplied = (strtrim(`"`engine'"') != "")
    local preconditioner_supplied = (strtrim(`"`preconditioner'"') != "")
    local batch_supplied = (strtrim(`"`batch'"') != "")
    local stayers_supplied = (strtrim(`"`stayers'"') != "")
    local deletionid_supplied = (strtrim(`"`deletionid'"') != "")
    local targetweight_supplied = (strtrim(`"`targetweight'"') != "")
    if !`backend_supplied' local backend_requested auto
    else local backend_requested = lower(strtrim(`"`backend'"'))
    if !`rng_supplied' local rng_requested auto
    else local rng_requested = lower(strtrim(`"`rng'"'))

    if `supplied' & "`inference'"=="none" {
        quietly _fevc_component_route_failure "INFERENCE_MODEL_WITHOUT_INFERENCE" ///
            "inferencemodel() requires inference(auto), inference(model), inference(highrank) or inference(q1)."
        exit 198
    }
    // A request without component standard errors keeps the internal
    // target_lowess sentinel of the exact projection runtime.
    local inferencemodel = cond("`inference'"=="none","target_lowess","repeat_measurement")
    if `se_split' local inferencemodel split_sample
    // Repeat-measurement standard errors are a variant of the leave-out
    // residual pass: same units, solves and routes. Units that share a
    // worker-firm cell receive the sample variance of their outcomes (an
    // eligible stayer's observations; under observation deletion also a
    // mover's match of two or more observations), the remaining units a
    // two-step fitted model.
    local repeat = "`inference'"!="none"
    local residual = `repeat'
    // Leave-out residual standard errors. Units are the deletion units of
    // either deletion mode; controls enter through a fixed-offset geometry
    // under either nuisance mode. Observation deletion on the native route
    // keeps controls in the operator and needs unit frequencies.
    local residual_deletion = lower(strtrim("`deletion'"))
    local residual_units_ok =                                             ///
        inlist(lower(strtrim("`stayers'")),"","movers","both") &         ///
        (inlist("`residual_deletion'","","match") |                       ///
            ("`residual_deletion'"=="observation" &                       ///
                inlist(lower(strtrim("`nuisance'")),"","joint")))
    local residual_native = `residual' & !`project_supplied' &            ///
        inlist("`backend_requested'","auto","rust") &                    ///
        inlist("`rng_requested'","auto","counter_v1") &                  ///
        inlist(lower(strtrim("`algorithm'")),"","jla") &                 ///
        inlist(lower(strtrim("`engine'")),"","auto","generic") &         ///
        inlist(lower(strtrim("`preconditioner'")),"","auto","diagonal","cmg") & ///
        `residual_units_ok' &                                             ///
        !("`residual_deletion'"=="observation" & strtrim(`"`weighted'"')!="")
    local residual_mata = `residual' & !`project_supplied' &              ///
        ("`backend_requested'"=="mata" |                                 ///
            ("`backend_requested'"=="auto" & "`rng_requested'"=="stata")) & ///
        inlist("`rng_requested'","auto","stata") &                       ///
        inlist(lower(strtrim("`algorithm'")),"","jla","exact") &         ///
        `residual_units_ok'
    local residual_reason ""
    if `residual' & !`residual_native' & !`residual_mata' {
        local residual_reason "this combination of options does not carry them (see help fevc, Standard errors)"
    }
    // Split-sample standard errors exist on the native route without
    // weights, deletionid() or project() only; under deletion(observation)
    // they also need nuisance(joint) and every mover match to have one
    // observation, which _vckss_impl checks on the data before any native
    // call (and the plugin again on the retained sample). The reason
    // names the option that rules them out. algorithm(exact), and
    // algorithm(auto) where it becomes exact, carry them from a run of the
    // generic engine beside the exact point estimate; both choose the
    // preconditioner and the batch width themselves. The last reason is left
    // for values of other options that the command rejects afterwards.
    // inference(split) then has no standard errors; inference(auto) under
    // split_first keeps the repeat-measurement ones on whichever route
    // carries them.
    local split_dense = 0
    if `se_split' | (`split_auto' & "`split_skip'"=="") {
        local split_algorithm = lower(strtrim("`algorithm'"))
        local split_dense = inlist("`split_algorithm'","auto","exact")
        if `split_dense' local residual_native =                          ///
            `residual' & !`project_supplied' &                            ///
            inlist(lower(strtrim("`engine'")),"","auto","generic") &     ///
            `residual_units_ok'
        local split_reason ""
        if !inlist("`backend_requested'","auto","rust") local split_reason "need the native backend"
        else if !inlist("`split_algorithm'","","jla","auto","exact") local split_reason "need algorithm(jla), algorithm(exact) or algorithm(auto)"
        else if `split_dense' & (!inlist(lower(strtrim("`preconditioner'")),"","auto") | ///
            !inlist(lower(strtrim("`batch'")),"","auto")) local split_reason "with algorithm(`split_algorithm') need preconditioner(auto) and batch(auto)"
        else if "`rng_requested'"=="stata" local split_reason "do not support rng(stata)"
        else if lower(strtrim("`engine'"))=="compressed" local split_reason "do not support engine(compressed)"
        else if "`residual_deletion'"=="observation" &                    ///
            !inlist(lower(strtrim("`nuisance'")),"","joint") local split_reason "under deletion(observation) need nuisance(joint)"
        else if strtrim(`"`weighted'"')!="" local split_reason "do not support weights"
        else if `targetweight_supplied' local split_reason "do not support targetweight()"
        else if `deletionid_supplied' local split_reason "do not support deletionid()"
        else if `project_supplied' local split_reason "do not support project()"
        else if !`residual_native' local split_reason "are not carried by this combination of options (see help fevc, Standard errors)"
        if `se_split' {
            local residual_mata = 0
            if "`split_reason'"!="" {
                local residual_native = 0
                local residual_reason "split-sample standard errors `split_reason'"
            }
        }
        else if "`split_reason'"!="" {
            local split_skip "split-sample standard errors `split_reason'"
            if `split_dense' local residual_native = 0
        }
    }
    if `residual_native' {
        // A plugin that loads but predates the capability cannot carry them.
        // With backend(auto) and no plugin, the Mata runtime will.
        capture quietly fevc__rust_public_call probe
        local residual_rc = _rc
        if !`residual_rc' {
            // Read now: the version call below replaces r().
            local split_api = (r(component_split_api)==15)
            if r(component_residual_api)!=1 | r(component_mixed_api)!=1 | ///
                (`repeat' & r(component_repeat_api)!=1) |                ///
                (`se_split' & r(component_split_api)!=15) {
                local residual_native = 0
                local residual_reason "the installed native plugin predates them; reinstall the matching plugin"
            }
            else {
                capture quietly fevc__rust_public_call componentversion
                if _rc | r(interface_version)!=4 {
                    local residual_native = 0
                    local residual_reason "the installed native plugin predates them; reinstall the matching plugin"
                }
            }
            // inference(auto) under split_first: a plugin without them may
            // still carry the repeat-measurement method.
            if `split_auto' & "`split_skip'"=="" & (!`residual_native' | !`split_api') {
                local split_skip "split-sample standard errors need a newer native plugin; the installed one predates them"
            }
        }
        else {
            // Without a plugin backend(auto) carries the repeat-measurement
            // method on the Mata runtime; split-sample standard errors have
            // none.
            if `split_auto' & "`split_skip'"=="" {
                local split_skip "split-sample standard errors need the native plugin, which is not available"
            }
            if "`backend_requested'"=="rust" | `se_split' {
                local residual_native = 0
                local residual_reason "the native plugin is not available"
            }
        }
    }
    // inference(auto) under split_first is resolved: split-sample standard
    // errors when nothing above ruled them out. From here on se_split says
    // that this attempt carries them, whichever request asked.
    if `split_auto' & "`split_skip'"=="" & `residual_native' {
        local se_split = 1
        local inferencemodel split_sample
    }
    // Only the split-sample method goes beside an exact point estimate.
    if `split_dense' & !`se_split' local residual_native = 0
    // The rerun after a failed attempt with standard errors carries none.
    // It comes last, so that the reasons above are recorded in it as well.
    if `se_suppressed' {
        local residual_native = 0
        local residual_mata = 0
        local residual_reason "$VCKSS_SE_SUPPRESS_REASON"
    }
    if `residual' & !`residual_native' & !`residual_mata' {
        if `se_auto' {
            // Point estimates only, exactly as with inference(none).
            local se_auto_reason "`residual_reason'"
            local inference none
            local inferencemodel target_lowess
            local supplied = 0
            local residual = 0
            local inference_requested = `project_supplied'
        }
        else {
            quietly _fevc_component_route_failure "REPEAT_MEASUREMENT_TUPLE_REQUIRED" ///
                "Repeat-measurement standard errors need Rust/Counter-V1 or Mata with algorithm(jla) (or Mata algorithm(exact)) and, for observation deletion, joint nuisance (natively also no frequency weights); `residual_reason'."
            di as error "repeat-measurement standard errors are not available for this request"
            exit 498
        }
    }
    // The request is a scalable component request on the native route and
    // shares the exact mixed-unit posting on the Mata routes. One native
    // probe is one pseudo-noise solve: a fit and three kernel images per
    // draw. No Gram matrix is fitted.
    local scalable = `residual'
    local exact_structured = `residual'
    if `residual' {
        local inferencesimulations = 4*`inferencedraws'
        local inferencegramprobes = 0
        c_local inferencesimulations `inferencesimulations'
    }
    // The display and e() report whether default standard errors were
    // attached and, if not, why. They must never cost the point estimate: the
    // public entry point reruns the command without them if this attempt
    // fails, which it recognizes by VCKSS_SE_ATTACHED. Before that, an
    // attempt in which inference(auto) under split_first carried
    // split-sample standard errors (VCKSS_SE_SPLIT_ATTACHED) is rerun with
    // the repeat-measurement method.
    // VCKSS_SE_SPLIT says that the method of this attempt is the
    // split-sample one; the request travels in VCKSS_SE_REQUEST, and the
    // reason inference(auto) did not use split-sample standard errors in
    // VCKSS_SE_SPLIT_REASON.
    global VCKSS_SE_AUTO `se_auto'
    global VCKSS_SE_REQUEST "`se_request'"
    global VCKSS_SE_SPLIT = (`se_split' & `residual')
    global VCKSS_SE_SPLIT_REASON "`split_skip'"
    global VCKSS_SE_AUTO_REASON "`se_auto_reason'"
    global VCKSS_SE_ATTACHED = (`se_auto' & `residual')
    global VCKSS_SE_SPLIT_ATTACHED = (`split_auto' & `se_split' & `residual')
    // Read by the Mata runtimes and the posting helper; empty unless this
    // request carries repeat-measurement standard errors.
    global VCKSS_SE_MODEL = cond(`residual',"`inferencemodel'","")
    // Read where the request is attached, where its report is checked and
    // where it is posted, for split-sample standard errors only.
    global VCKSS_SE_STAYERNOISE "`stayernoise'"
    global VCKSS_SE_TWOMATCH "`twomatch'"
    global VCKSS_SE_COMBINATIONS "`combination_rows'"
    global VCKSS_SE_QUANTITIES `combination_quantities'
    global VCKSS_SE_PREDICTION "`prediction'"
    // auto, highrank or q1 when the leading directions are computed; the
    // search is capped at this many linear solves per component.
    global VCKSS_SE_LEADING = cond(`residual' &                         ///
        inlist("`inferencemodel'","repeat_measurement","split_sample"),  ///
        "`se_leading'","")
    global VCKSS_SE_LEADING_CAP 40
    // The entry point reruns a stopped highrank run without the search; the
    // posting helper then records that no direction is available.
    global VCKSS_SE_SEARCH_ATTACHED = (`residual' & "$VCKSS_SE_LEADING"=="highrank")
    global VCKSS_SE_SEARCH_FAILED = (`residual' & `se_search_suppressed')
    fevc__residual_se_post regime_clear
    c_local inferencemodel "`inferencemodel'"
    c_local inferencedraws `inferencedraws'
    c_local se_auto `se_auto'
    c_local se_auto_reason "`se_auto_reason'"
    c_local residual_se_requested `residual'
    c_local inferencegramprobes `inferencegramprobes'
    c_local inferencemodel_supplied `supplied'
    c_local scalable_component_requested `scalable'
    c_local exact_structured_requested `exact_structured'
    c_local inference_supplied `inference_supplied'
    c_local inference "`inference'"
    c_local project_supplied `project_supplied'
    c_local projecteffect_supplied `projecteffect_supplied'
    c_local projectweight_supplied `projectweight_supplied'
    c_local projecteffect "`projecteffect'"
    c_local projectweight "`projectweight'"
    c_local inference_requested `inference_requested'
    c_local backend_supplied `backend_supplied'
    c_local rng_supplied `rng_supplied'
    c_local algorithm_supplied `algorithm_supplied'
    c_local engine_supplied `engine_supplied'
    c_local preconditioner_supplied `preconditioner_supplied'
    c_local batch_supplied `batch_supplied'
    c_local stayers_supplied `stayers_supplied'
    c_local deletionid_supplied `deletionid_supplied'
    c_local targetweight_supplied `targetweight_supplied'
    c_local backend_requested "`backend_requested'"
    c_local rng_requested "`rng_requested'"
end

// The caller owns e() and the private failure-posting routine in fevc.ado.
program define _fevc_component_route_failure
    version 15.0
    args status detail
    global VCKSS_INFERENCE_ERROR "`status'"
    global VCKSS_INFERENCE_DETAIL `"`detail'"'
end
