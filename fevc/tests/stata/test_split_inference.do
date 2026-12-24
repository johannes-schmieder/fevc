* inference(split): split-sample standard errors (KSS 2020) without a
* variance model on the native pass, with one interval per component by the
* lead-share rule. With a plugin that carries them: standard errors on a
* two-way panel of movers and stayers, with and without i.year controls,
* point estimates equal to inference(none) and inference(model), the leading
* directions and the intervals, a panel of two firm groups joined by few
* movers where a component gets the q = 1 interval, estat inference, and the
* line that says what replaced a variance estimate that is not positive.
* Under the test switch FEVC_DEFAULT_INFERENCE=split_first, which this file
* sets, inference(auto) reports the same numbers, element by element,
* wherever they are carried. Every request inference(split) cannot carry
* (weights, backend(mata), targetweight(),
* deletionid(), rng(stata), engine(compressed), algorithm(exact) or
* algorithm(auto) with batch() or preconditioner()) and a plugin that predates them give the point
* estimates and a one-line reason that names the option, never another kind
* of standard error; for these requests inference(auto) is inference(model),
* element by element, with the reason in e(inference_split_reason). So does
* a request that the native preflight moves to Mata after the route chose
* them. An inferenceseed() outside its range stops every mode
* with standard errors, also where the request falls back to point estimates
* (project() under inference(auto)), and inference(split) needs an even
* inferencedraws() of at least 4. Under deletion(observation) it reports
* them on a two-year panel, where every mover match has one observation, in
* agreement with deletion(match) on the same records, and on a sample with a
* mover match of two observations it gives the point estimates and the
* reason without a failure message. estat split is a development tool: without
* fevc_split on the adopath it stops with a message of its own.
* Arguments: the package folder, and optionally a folder that holds a
* development plugin (fevc_rust_macos_arm64.plugin or its platform
* counterpart), which is then found before the package's own.
version 15.0
clear all
set more off
set varabbrev off
args pkgroot plugindir
if `"`pkgroot'"'=="" local pkgroot `"`c(pwd)'/fevc"'
adopath ++ `"`pkgroot'"'
if `"`plugindir'"'!="" adopath ++ `"`plugindir'"'
local caller_setting "$FEVC_DEFAULT_INFERENCE"
global FEVC_DEFAULT_INFERENCE "split_first"

local native 0
capture quietly fevc_rust probe
if !_rc {
    if r(component_split_api)==15 local native 1
}

* Movers: the ex2 panel (200 workers, three jobs of two years each). Stayers:
* 120 workers with four observations at one firm, two in each year.
fevc, simulate_data(ex2) clear
generate int year = period
local movers = _N
set seed 20261216
set obs `=`movers'+480'
replace worker_id = 1000+ceil((_n-`movers')/4) in `=`movers'+1'/l
replace year = mod(_n-`movers'-1,2)+1 in `=`movers'+1'/l
replace firm_id = mod(worker_id,61)+1 in `=`movers'+1'/l
replace log_wage = 2+.5*rnormal()+.1*firm_id/61+3*rnormal() in `=`movers'+1'/l
replace match_id = worker_id*10 in `=`movers'+1'/l
generate long fw = 1+mod(_n,2)
generate double tw = 1+mod(_n,3)/4
* The panels here are small enough for exact leave-out ratios behind the
* standard errors, which exact_limit(2) turns off: most of the file is of the
* projections, as on a larger panel, and the block on exact ratios is
* without it.
local exact_common worker(worker_id) firm(firm_id) inferenceseed(4711) nodisplay
local common `exact_common' exact_limit(2)

program define _split_point_only
    args fragment status
    if "`status'"=="" local status KSS_POINT_ESTIMATES_ONLY
    assert "`e(status)'"=="`status'"
    assert e(inference_auto)==1 & "`e(inference_request)'"=="split"
    assert "`e(inference_split_reason)'"==""
    assert strpos(`"`e(inference_auto_reason)'"',"`fragment'")>0
    assert strpos(`"`e(inference_auto_reason)'"',"combination of options")==0
    capture confirm matrix e(V)
    assert _rc
    capture confirm matrix e(component_inference)
    assert _rc
    capture confirm matrix e(split_panel)
    assert _rc
    assert "`e(inference_variance_fit)'"==""
end

* The numbers of a fit, kept for an element-by-element comparison with
* another request. Columns 10 to 14 of e(split_panel_design) are seconds.
program define _split_same_save
    foreach name in b V kss results component_inference inference_intervals ///
        inference_leading inference_repeat split_panel split_panel_design {
        capture matrix drop same_`name'
        capture confirm matrix e(`name')
        if !_rc matrix same_`name' = e(`name')
    }
    global SPLIT_SAME_STATUS "`e(status)'"
    global SPLIT_SAME_MODEL "`e(inference_model)'"
end
program define _split_same_check
    assert "`e(status)'"=="$SPLIT_SAME_STATUS" & "`e(inference_model)'"=="$SPLIT_SAME_MODEL"
    tempname A
    foreach name in b V kss results component_inference inference_intervals ///
        inference_leading inference_repeat split_panel split_panel_design {
        capture confirm matrix same_`name'
        local saved = (_rc==0)
        capture confirm matrix e(`name')
        assert `saved'==(_rc==0)
        if !`saved' continue
        matrix `A' = e(`name')
        assert rowsof(`A')==rowsof(same_`name') & colsof(`A')==colsof(same_`name')
        forvalues i = 1/`=rowsof(`A')' {
            forvalues j = 1/`=colsof(`A')' {
                if "`name'"=="split_panel_design" & inrange(`j',10,14) continue
                assert `A'[`i',`j']==same_`name'[`i',`j']
            }
        }
    }
end
* A request that split-sample standard errors do not carry: inference(auto)
* is inference(model), element by element, and e(inference_split_reason)
* holds the reason that inference(split) gives for its point estimates.
* Arguments: a part of the reason, then the command up to its last option.
program define _split_auto_is_model
    gettoken fragment 0 : 0
    quietly fevc `0' inference(model)
    assert "`e(inference_request)'"=="model" & "`e(inference_split_reason)'"==""
    assert "`e(inference_model)'"=="repeat_measurement"
    _split_same_save
    quietly fevc `0' inference(auto)
    assert "`e(inference_request)'"=="auto" & "`e(inference_auto_reason)'"==""
    assert strpos(`"`e(inference_split_reason)'"',`"split-sample standard errors `fragment'"')==1
    assert "`e(inference_variance_fit)'"=="repeat_measurement"
    _split_same_check
end

* The leading directions and the intervals, by the lead-share rule.
program define _split_regime_check
    tempname table lead ci
    matrix `table' = e(inference_intervals)
    matrix `lead' = e(inference_leading)
    matrix `ci' = e(component_inference)
    assert rowsof(`table')==4 & colsof(`table')==16
    assert rowsof(`lead')==4 & colsof(`lead')==28
    assert "`e(inference_leading_request)'"=="auto"
    local q1 0
    forvalues t = 1/4 {
        local regime = `table'[`t',7]
        assert inlist(`regime',0,1)
        assert inlist(`lead'[`t',1],0,1,2,3,8) & inlist(`lead'[`t',2],0,1)
        assert `lead'[`t',3]>=1
        assert `table'[`t',8]<=`table'[`t',9]
        if `regime'==0 {
            assert `table'[`t',8]==`table'[`t',3] & `table'[`t',9]==`table'[`t',4]
            assert `table'[`t',3]<`table'[`t',1] & `table'[`t',1]<`table'[`t',4]
        }
        else {
            assert `lead'[`t',1]==0
            assert `table'[`t',8]==`table'[`t',5] & `table'[`t',9]==`table'[`t',6]
            local ++q1
        }
        * The sum always has the normal interval.
        if `t'==4 assert `regime'==0
        assert reldif(`table'[`t',1],`ci'[`t',1])<1e-12
    }
    assert e(inference_q1_components)==`q1'
    * No covariance of two components is estimated, whatever the intervals.
    assert e(inference_joint_posted)==0 & e(inference_joint_available)==0 & e(inference_joint_status)==4
    assert strpos("`e(inference_joint_status_codes)'","4 no covariance matrix")==1
    foreach name in V V_primitive {
        capture confirm matrix e(`name')
        assert _rc
    }
    assert "`e(status)'"==cond(`q1'>0,"FEVC_SPLIT_SAMPLE_Q1","FEVC_SPLIT_SAMPLE_SE")
    assert e(inference_leading_steps)>=4
end

program define _split_check
    args point
    assert "`e(inference)'"=="split" & "`e(inference_variance_fit)'"=="split_sample"
    assert "`e(inference_model)'"=="split_sample" & "`e(backend_selected)'"=="rust"
    assert "`e(deletion)'"=="match"
    * What the method rests on, as facts.
    assert "`e(inference_support_status)'"=="no_variance_model_bound_for_unsplit_units"
    assert strpos("`e(inference_qualification)'","docs/SPLIT_INFERENCE.md")>0
    assert strpos("`e(inference_qualification)'","have not been released")>0
    assert strpos(lower("`e(inference_support_status)'`e(inference_qualification)'"),"development")==0
    tempname b ci panel design
    matrix `b' = e(b)
    display "split versus none: " mreldif(`b',`point')
    assert mreldif(`b',`point')<1e-10
    matrix `ci' = e(component_inference)
    matrix `panel' = e(split_panel)
    matrix `design' = e(split_panel_design)
    assert rowsof(`panel')==4 & colsof(`panel')==14
    assert "`e(stayernoise)'"=="bound"
    assert rowsof(`design')==1 & colsof(`design')==26
    * Three solves for each of eight groups of projections left out, for the
    * numerical error of the first term.
    assert `design'[1,22]==24 & `design'[1,23]==0
    * One solve for the remainder of every leading direction beside controls that
    * are fitted jointly.
    assert `design'[1,24]==cond(e(controls_count)>0 & "`e(nuisance)'"=="joint",4,0)
    * Solves for the bounds of flagged units, and the largest share of a control
    * direction in one match or stayer: none without controls.
    assert inlist(`design'[1,20],0,3) & inrange(`design'[1,21],0,1)
    if e(controls_count)==0 assert `design'[1,20]==0 & `design'[1,21]==0
    else assert `design'[1,21]>0
    forvalues t = 1/4 {
        assert `ci'[`t',2]>0 & !missing(`ci'[`t',2])
        assert inlist(`panel'[`t',7],0,1,2)
        * The error of the whole estimate holds that of the pair sum, unless the
        * estimate was replaced, and always more.
        assert `panel'[`t',8]>0 & `panel'[`t',13]>=0
        if `panel'[`t',7]==0 assert `panel'[`t',8]>`panel'[`t',13]
        assert `ci'[`t',3]<`ci'[`t',1] & `ci'[`t',1]<`ci'[`t',4]
    }
    _split_regime_check
    assert e(inference_draws)==8 & e(inference_simulations)==32
    assert e(inference_offset_pass_solves)>=0
    * Mover units and stayers of the pair frame.
    assert `design'[1,6]>0 & `design'[1,9]>0
    * Solves for exact rows of the kernel: four for each unit (two units for
    * each of at most 16 edges, and the eight with the largest part in the
    * noise of the draws), three for the centering and four more for that
    * of the remainders of the leading directions.
    assert inrange(`design'[1,15],4*8+7,4*40+7)
    display "solves for exact rows of the kernel: " `design'[1,15]
    * Units with exact rows: four solves each. On this small panel the
    * solver certifies every column by its own check, so no column is
    * accepted on the model operator's residual alone.
    assert inrange(`design'[1,16],8,40) & 4*`design'[1,16]<=`design'[1,15]
    assert `design'[1,17]==0 & `design'[1,18]==0 & `design'[1,19]==0
    display "units with exact rows of the kernel: " `design'[1,16]
    assert e(inference_stayer_units)>0
    quietly fevc_rust snapshot
    assert r(state)==0 & r(handle)==0
end

* The display of a fit whose sum carries a replacement code in column 7 of
* e(split_panel) (1 its first term, 2 the larger bound) and another in column
* 11, that of the estimate behind the lead share, and whether a line
* of the display shows a text or, with a third argument, is that text. The
* sum always keeps the normal interval.
program define _split_replaced_display, eclass
    args code share notes
    tempname panel
    matrix `panel' = e(split_panel)
    matrix `panel'[4,7] = `code'
    matrix `panel'[4,11] = `share'
    ereturn matrix split_panel = `panel'
    quietly log using `"`notes'"', text replace name(_split_notes)
    capture noisily fevc__display
    local rc = _rc
    quietly log close _split_notes
    exit `rc'
end
program define _split_note_shown
    args notes text whole
    tempname fh
    local found 0
    file open `fh' using `"`notes'"', read text
    file read `fh' line
    while r(eof)==0 {
        if "`whole'"=="" & strpos(`"`macval(line)'"',`"`text'"') local found 1
        if "`whole'"!="" & `"`macval(line)'"'==`"`text'"' local found 1
        file read `fh' line
    }
    file close `fh'
    assert `found'
end

program define _split_note_absent
    args notes text
    tempname fh
    file open `fh' using `"`notes'"', read text
    file read `fh' line
    while r(eof)==0 {
        assert strpos(`"`macval(line)'"',`"`text'"')==0
        file read `fh' line
    }
    file close `fh'
end

* The population and the units under match deletion, as the results name them.
program define _split_units_named
    args population units
    foreach name in population population_requested population_selected {
        assert "`e(inference_`name')'"=="`population'"
    }
    assert "`e(inference_deletion)'"=="match deletion; `units'"
    assert "`e(inference_kss_scope)'"=="the KSS (2020) split-sample variance estimator; `units'"
end

if `native' {
    foreach controls in "" "i.year" {
        quietly fevc log_wage `controls', `common' inference(none)
        tempname point
        matrix `point' = e(b)
        quietly fevc log_wage `controls', `common' inference(model)
        tempname b model
        matrix `b' = e(b)
        display "model versus none: " mreldif(`b',`point')
        assert mreldif(`b',`point')<1e-10
        matrix `model' = e(b)
        * The default method names the population of its standard errors too.
        assert e(inference_stayer_units)>0
        foreach name in population population_requested population_selected {
            assert "`e(inference_`name')'"=="movers and stayers"
        }
        quietly fevc log_wage `controls', `common' inference(model) stayers(movers)
        assert e(inference_stayer_units)==0
        foreach name in population population_requested population_selected {
            assert "`e(inference_`name')'"=="movers"
        }
        quietly fevc log_wage `controls', `common' inference(split)
        _split_check `point'
        assert "`e(inference_request)'"=="split"
        * inference(model) and inference(split) run the same point route.
        matrix `b' = e(b)
        assert mreldif(`b',`model')==0
        if "`controls'"!="" assert e(controls_count)>0
        * inference(auto) carries these standard errors: the same numbers.
        _split_same_save
        quietly fevc log_wage `controls', `common' inference(auto)
        assert "`e(inference_request)'"=="auto" & "`e(inference)'"=="split"
        assert "`e(inference_split_reason)'"=="" & "`e(inference_auto_reason)'"==""
        _split_same_check
        quietly fevc log_wage `controls', `common' inference(split)
        * The table, the line under it, and estat inference.
        fevc__display
        estat inference
        * The same request twice gives the same numbers.
        tempname first again
        matrix `first' = e(inference_intervals)
        quietly fevc log_wage `controls', `common' inference(split)
        matrix `again' = e(inference_intervals)
        assert mreldif(`again',`first')==0
        * Few projections: units get exact kernel entries, four solves for
        * each, which the receipts of the command must account for. The
        * offset pass of a model with controls keeps its two per projection.
        quietly fevc log_wage `controls', `common' inference(split) probes(20)
        assert "`e(inference)'"=="split" & e(inference_computed_targets)==4
        tempname design
        matrix `design' = e(split_panel_design)
        display "probes(20): solves for exact rows of the kernel " `design'[1,15]
        assert `design'[1,15]>4*8+7 & `design'[1,15]<=4*40+7
        assert e(inference_offset_pass_solves)==cond("`controls'"=="",0,2*20)
        fevc__display
        estat inference
        * stayernoise(): the default named, and independent records. The two
        * share the point estimates and the kind of every interval. Under
        * independent there are no stayers' squares and, with
        * twomatch(symmetric), the shares are formed from the reported
        * variances; the share's inputs agree up to the noise of the
        * pseudo-noise draws.
        quietly fevc log_wage `controls', `common' inference(split)
        _split_same_save
        quietly fevc log_wage `controls', `common' inference(split) stayernoise(bound)
        assert "`e(stayernoise)'"=="bound"
        _split_same_check
        * What the results say of the units and the population.
        assert e(inference_stayer_units)>0
        _split_units_named "movers and stayers" "one unit per mover match and one block per stayer"
        assert "`e(inference_frequency)'"=="one unit per mover match and one block per stayer"
        tempname blocks records table_blocks table_records
        matrix `blocks' = e(split_panel)
        matrix `table_blocks' = e(inference_intervals)
        quietly fevc log_wage `controls', `common' inference(split) stayernoise(independent) ///
            twomatch(symmetric)
        assert "`e(stayernoise)'"=="independent" & "`e(inference)'"=="split"
        assert "`e(twomatch)'"=="symmetric"
        assert strpos("`e(inference_independence)'","independence across deletion units")==1
        _split_units_named "movers and stayers" "one unit per mover match and per stayer observation"
        assert "`e(inference_frequency)'"=="one unit per mover match and per stayer observation"
        matrix `b' = e(b)
        assert mreldif(`b',`model')==0
        matrix `records' = e(split_panel)
        matrix `table_records' = e(inference_intervals)
        forvalues t = 1/4 {
            assert `records'[`t',9]==0 & `records'[`t',11]==`records'[`t',7]
            assert reldif(`records'[`t',10],el(e(component_inference),`t',2)^2)<1e-12
            assert `table_records'[`t',7]==`table_blocks'[`t',7]
            assert reldif(`records'[`t',10],`blocks'[`t',10])<.05
            if `t'!=2 assert `blocks'[`t',9]>0
        }
        * Here the bound raises the variances of the components with the
        * worker effect.
        assert `table_blocks'[1,2]>`table_records'[1,2] & `table_blocks'[4,2]>`table_records'[4,2]
        tempfile footer
        quietly log using `"`footer'"', text replace name(_split_footer)
        fevc__display
        estat inference
        quietly log close _split_footer
        _split_note_shown `"`footer'"' "Stayers: records of one worker assumed independent (stayernoise(independent))." whole
        _split_note_shown `"`footer'"' "Num. err.: numerical standard error of the reported variance (projected" whole
        * Without stayers.
        quietly fevc log_wage `controls', `common' inference(split) stayers(movers)
        assert "`e(inference)'"=="split" & e(inference_stayer_units)==0
        _split_units_named "movers" "one unit per mover match"
    }
    * Exact leave-out ratios and kernel entries, the default on a small panel:
    * the point estimate is that of inference(none) and moves with seed(), the
    * standard errors do not, and none of a standard error is numerical error.
    * They are close to those from many projections. exact_limit() gives the
    * coefficients up to which this holds.
    foreach controls in "" "i.year" {
        foreach nuisance in joint fixedoffset {
            if "`controls'"=="" & "`nuisance'"=="fixedoffset" continue
            local request `exact_common' nuisance(`nuisance')
            quietly fevc log_wage `controls', `request' inference(none)
            tempname point b exact design panel again
            matrix `b' = e(b)
            local size = e(worker_levels)+e(firm_levels)-1+e(controls_count)
            quietly fevc log_wage `controls', `request' inference(split) exact_limit(2)
            matrix `point' = e(b)
            assert mreldif(`b',`point')<1e-10
            quietly fevc log_wage `controls', `request' inference(split)
            assert "`e(inference)'"=="split" & e(inference_computed_targets)==4
            matrix `b' = e(b)
            assert mreldif(`b',`point')==0
            matrix `exact' = e(component_inference)
            matrix `exact' = `exact'[1..4,2]
            matrix `design' = e(split_panel_design)
            matrix `panel' = e(split_panel)
            assert `design'[1,23]==1 & `design'[1,22]==0 & `design'[1,16]==0
            assert e(inference_offset_pass_solves)==0
            forvalues t = 1/4 {
                assert `panel'[`t',8]==0 & `panel'[`t',13]==0
            }
            fevc__display
            estat inference
            quietly fevc log_wage `controls', worker(worker_id) firm(firm_id)    ///
                nodisplay nuisance(`nuisance') inference(split) seed(99)          ///
                inferenceseed(5) probes(50)
            matrix `b' = e(b)
            assert mreldif(`b',`point')>0
            matrix `again' = e(component_inference)
            matrix `again' = `again'[1..4,2]
            assert mreldif(`again',`exact')==0
            quietly fevc log_wage `controls', `request' inference(split)     ///
                exact_limit(2) probes(4000) inferencedraws(64)
            matrix `again' = e(component_inference)
            forvalues t = 1/4 {
                display "projections over exact, target `t': " `again'[`t',2]/`exact'[`t',1]
                assert reldif(`again'[`t',2],`exact'[`t',1])<.05
            }
            foreach below in 0 1 {
                quietly fevc log_wage `controls', `request' inference(split) ///
                    exact_limit(`=`size'-`below'')
                assert el(e(split_panel_design),1,23)==1-`below'
            }
        }
    }
    quietly fevc log_wage, `common' inference(split)
    tempfile footer
    quietly log using `"`footer'"', text replace name(_split_footer)
    fevc__display
    estat inference
    quietly log close _split_footer
    _split_note_shown `"`footer'"' "Stayers: any dependence among the records of one worker (stayernoise(bound))." whole
    _split_note_shown `"`footer'"' "matches are assumed independent"
    * algorithm(exact), and algorithm(auto) where it becomes exact: the point
    * estimate is that of inference(none), its table without a digit of
    * difference, and the standard errors are those of algorithm(jla) from
    * exact leave-out ratios. No number moves with a seed or with probes().
    * The combinations are formed at the reported estimate, and so are the
    * intervals: the recentred leading square and the remainder of the pass add
    * up to its own estimate, which is the reported one but for the estimator
    * of the controls under nuisance(joint).
    preserve
    clear
    set seed 20261222
    set obs 600
    generate long worker_id = ceil(_n/4)
    bysort worker_id: generate byte year = _n
    generate int firm_id = ceil(8*runiform())
    generate double log_wage = .05*mod(firm_id,7)+.1*mod(worker_id,7)+.4*rnormal()
    tempname exact projected
    foreach algorithm in jla exact {
        quietly fevc log_wage, worker(worker_id) firm(firm_id) nodisplay inference(split) ///
            algorithm(`algorithm') combinations(1 -1 0)
        matrix `exact' = e(component_inference)
        matrix `exact' = `exact'[1..4,2]\el(e(combinations),1,5)
        if "`algorithm'"=="jla" matrix `projected' = `exact'
    }
    assert mreldif(`exact',`projected')==0 & `exact'[5,1]>0
    clear
    set seed 20261222
    set obs 110
    generate long worker_id = _n
    generate byte mover = worker_id<=70
    expand 4
    bysort worker_id: generate byte year = _n
    generate int firm_id = 1+mod(worker_id,12)
    replace firm_id = 1+mod(worker_id+1+mod(floor(worker_id/12),5),12) if mover & year>2
    generate double x = rnormal()
    generate double log_wage = .05*firm_id+.1*mod(worker_id,7)+.3*x+.4*rnormal()
    foreach stayers in both movers {
        foreach controls in "" "x i.year" {
            foreach nuisance in joint fixedoffset {
                if "`controls'"=="" & "`nuisance'"=="fixedoffset" continue
                local request worker(worker_id) firm(firm_id) nodisplay stayers(`stayers') nuisance(`nuisance')
                quietly fevc log_wage `controls', `request' algorithm(exact) inference(none)
                tempname b0 r0 k0 b r projected parts errors table lead combined pieces
                matrix `b0' = e(b)
                matrix `r0' = e(results)
                matrix `k0' = e(decomposition)
                foreach treatment in "" "stayernoise(independent) twomatch(symmetric)" {
                    local asked inference(split) `treatment' combinations(1 -1 0 \ correlation) sensitivity
                    * Of the movers alone the sample has no year within a match
                    * that the projections' rank certificate can use.
                    capture quietly fevc log_wage `controls', `request' algorithm(jla) `asked'
                    local projections = !_rc
                    assert `projections' | ("`stayers'"=="movers" & "`controls'"!="")
                    if `projections' {
                        assert "`e(inference)'"=="split"
                        matrix `projected' = e(component_inference)
                        matrix `projected' = `projected'[1..4,2]
                        matrix `parts' = e(split_panel)
                    }
                    foreach algorithm in exact auto {
                        quietly fevc log_wage `controls', `request' algorithm(`algorithm') `asked'
                        assert "`e(inference)'"=="split" & "`e(inference_auto_reason)'"==""
                        assert "`e(algorithm)'"=="exact" & "`e(result_family)'"=="exact"
                        assert "`e(mcse_method)'"=="exact" & e(probes)==0
                        matrix `b' = e(b)
                        matrix `r' = e(results)
                        assert mreldif(`b',`b0')==0 & mreldif(`r',`r0')==0
                        matrix `r' = e(decomposition)
                        assert mreldif(`r',`k0')==0
                        assert el(e(split_panel_design),1,23)==1
                        matrix `errors' = e(component_inference)
                        matrix `r' = `errors'[1..4,1]'
                        assert mreldif(`r',`b0')<1e-14
                        matrix `errors' = `errors'[1..4,2]
                        * The same numbers as algorithm(jla), not close ones:
                        * the pass is the same.
                        if `projections' {
                            matrix `r' = e(split_panel)
                            assert mreldif(`errors',`projected')==0 & mreldif(`r',`parts')==0
                        }
                        matrix `table' = e(inference_intervals)
                        matrix `lead' = e(inference_leading)
                        _split_regime_check
                        forvalues t = 1/4 {
                            scalar `pieces' = `lead'[`t',5]*(`lead'[`t',11]^2-`lead'[`t',12])+`lead'[`t',15]
                            assert abs(`pieces'-`lead'[`t',10])<1e-12
                            if "`controls'"=="" | "`nuisance'"=="fixedoffset" assert abs(`pieces'-`b0'[1,`t'])<1e-9
                            assert abs(`table'[`t',5]-`lead'[`t',26]-`b0'[1,`t']+`lead'[`t',10])<1e-12
                        }
                        matrix `combined' = e(combinations)
                        assert `combined'[1,4]==`b0'[1,1]-`b0'[1,2]
                        assert reldif(`combined'[2,4],`b0'[1,3]/sqrt(`b0'[1,1]*`b0'[1,2]))<1e-14
                        matrix `r' = e(sensitivity)
                        assert `r'[5,1]==`b0'[1,1] & `r'[6,1]==`b0'[1,4]
                        assert e(inference_joint_posted)==0
                        fevc__display
                        estat inference
                    }
                    quietly fevc log_wage `controls', `request' algorithm(exact) `asked' seed(99) probes(20) inferenceseed(5)
                    matrix `b' = e(b)
                    matrix `r' = e(component_inference)
                    matrix `r' = `r'[1..4,2]
                    assert mreldif(`b',`b0')==0 & mreldif(`r',`errors')==0
                }
            }
        }
    }
    * A calendar year in place of the year from one changes no number, with exact
    * ratios and with projections. Without centring the estimate under
    * nuisance(fixedoffset) depends on the level of the outcomes net of the
    * controls, which is not tested.
    tempname A
    generate int calendar = 2009+year
    foreach design in "mean joint" "none joint" "corrected joint" "mean fixedoffset" "corrected fixedoffset" {
        tokenize `design'
        foreach treatment in "" "exact_limit(2)" "stayernoise(independent) twomatch(symmetric)" {
            local asked worker(worker_id) firm(firm_id) nodisplay algorithm(jla) inference(split) ///
                centering(`1') nuisance(`2') `treatment' combinations(1 -1 0 \ correlation) sensitivity
            foreach origin in year calendar {
                quietly fevc log_wage x `origin', `asked'
                assert "`e(inference)'"=="split" & el(e(split_panel_design),1,23)==("`treatment'"!="exact_limit(2)")
                * Estimates, standard errors, intervals and kinds of interval,
                * and then the lead shares and the diagnostics. The lower bound of the
                * worker variance is a thousandth of its standard error here, and its
                * change relative to itself larger for this.
                foreach name in b component_inference ends split_panel combinations inference_intervals sensitivity {
                    if "`name'"=="ends" {
                        matrix `A' = e(inference_intervals)
                        matrix `A' = `A'[1..4,1..9]
                    }
                    else matrix `A' = e(`name')
                    local tolerance = cond("`treatment'"=="exact_limit(2)",1e-6, ///
                        cond(inlist("`name'","split_panel","combinations","b"),1e-8,1e-7))
                    if "`origin'"=="year" matrix same_`name' = `A'
                    else {
                        * The largest change of an entry relative to itself.
                        mata: st_local("missing",strofreal((st_matrix("`A'"):>=.)==(st_matrix("same_`name'"):>=.)))
                        mata: st_local("gap",strofreal(max(editmissing( ///
                            abs(st_matrix("`A'"):/st_matrix("same_`name'"):-1),0)),"%21.0g"))
                        assert `missing'==1 & `gap'<`tolerance'
                    }
                }
            }
        }
    }
    drop calendar
    * Above exact_limit() algorithm(auto) is algorithm(jla).
    quietly fevc log_wage, worker(worker_id) firm(firm_id) nodisplay inference(split) exact_limit(100)
    assert "`e(algorithm)'"=="jla" & el(e(split_panel_design),1,23)==0
    _split_same_save
    quietly fevc log_wage, worker(worker_id) firm(firm_id) nodisplay inference(split) exact_limit(100) algorithm(auto)
    assert "`e(algorithm)'"=="jla"
    _split_same_check
    * With the test switch inference(auto) carries them too.
    quietly fevc log_wage, worker(worker_id) firm(firm_id) nodisplay inference(split) algorithm(exact)
    _split_same_save
    quietly fevc log_wage, worker(worker_id) firm(firm_id) nodisplay inference(auto) algorithm(exact)
    assert "`e(inference)'"=="split" & "`e(inference_split_reason)'"==""
    _split_same_check
    * Observation deletion, with one observation in every mover match.
    keep if inlist(year,1,3)
    quietly fevc log_wage x, worker(worker_id) firm(firm_id) nodisplay deletion(observation) algorithm(exact) inference(none)
    matrix `b0' = e(b)
    quietly fevc log_wage x, worker(worker_id) firm(firm_id) nodisplay deletion(observation) algorithm(jla) inference(split)
    matrix `errors' = e(component_inference)
    matrix `errors' = `errors'[1..4,2]
    quietly fevc log_wage x, worker(worker_id) firm(firm_id) nodisplay deletion(observation) algorithm(exact) inference(split)
    matrix `b' = e(b)
    matrix `r' = e(component_inference)
    matrix `r' = `r'[1..4,2]
    assert "`e(inference)'"=="split" & mreldif(`b',`b0')==0 & mreldif(`r',`errors')==0
    * More than 10,000 deletion units, nearly all of them stayers' records: the
    * ratios are projected, the point estimate stays the exact one, and the
    * numerical error is reported.
    clear
    set obs 370
    generate long worker_id = _n
    generate byte mover = worker_id<=70
    expand cond(mover,4,40)
    bysort worker_id: generate int year = _n
    generate int firm_id = 1+mod(worker_id,12)
    replace firm_id = 1+mod(worker_id+1+mod(floor(worker_id/12),5),12) if mover & year>2
    generate double log_wage = .05*firm_id+.1*mod(worker_id,7)+.4*rnormal()
    quietly fevc log_wage, worker(worker_id) firm(firm_id) nodisplay algorithm(exact) inference(none)
    matrix `b0' = e(b)
    quietly fevc log_wage, worker(worker_id) firm(firm_id) nodisplay algorithm(exact) inference(split)
    matrix `b' = e(b)
    assert "`e(inference)'"=="split" & mreldif(`b',`b0')==0
    assert el(e(split_panel_design),1,23)==0 & el(e(split_panel),1,8)>0
    * Between 500 and 2,000 coefficients an omitted exact_limit() leaves the
    * ratios exact, and exact_limit(500), the default of the point estimate,
    * turns them off like any other limit below the size of the panel.
    clear
    set obs 1120
    generate long worker_id = ceil(_n/2)
    bysort worker_id: generate byte year = _n
    generate int firm_id = 1+mod(worker_id+cond(year==2,1+mod(floor(worker_id/20),6),0),20)
    generate double log_wage = .05*firm_id+.1*mod(worker_id,7)+.4*rnormal()
    quietly fevc log_wage, worker(worker_id) firm(firm_id) nodisplay inference(split)
    assert e(parameters)>500 & el(e(split_panel_design),1,23)==1
    quietly fevc log_wage, worker(worker_id) firm(firm_id) nodisplay inference(split) exact_limit(500)
    assert el(e(split_panel_design),1,23)==0
    quietly fevc log_wage, worker(worker_id) firm(firm_id) nodisplay inference(split) algorithm(auto)
    assert "`e(algorithm)'"=="jla" & el(e(split_panel_design),1,23)==1
    restore
    * With the test switch the option applies to inference(auto).
    quietly fevc log_wage, `common' inference(auto) stayernoise(independent) twomatch(symmetric)
    assert "`e(inference)'"=="split" & "`e(stayernoise)'"=="independent"
    assert "`e(twomatch)'"=="symmetric"
    * twomatch() on a two-year panel, where every mover has two matches and
    * every stayer two observations: the default named, and the rule for
    * symmetric errors. The two share the point estimates, the firm variance
    * and the covariance, the pair sum and the bound of every component, what
    * the lead shares are formed from and the kind of every interval. The
    * worker variance and the sum differ in their first term.
    preserve
    clear
    set seed 20261221
    set obs 2000
    generate long worker_id = ceil(_n/2)
    bysort worker_id: generate byte year = _n
    generate byte mover = worker_id<=600
    generate int firm_id = 1+mod(worker_id,40)
    replace firm_id = 1+mod(worker_id+1+mod(floor(worker_id/40),7),40) if mover & year==2
    generate double x = rnormal()
    generate double log_wage = .02*firm_id+.1*mod(worker_id,17)+.3*x+.5*rnormal()
    foreach controls in "" "x" {
        foreach stayernoise in bound independent {
            quietly fevc log_wage `controls', `common' inference(split) stayernoise(`stayernoise')
            assert "`e(twomatch)'"=="bound" & "`e(stayernoise)'"=="`stayernoise'"
            assert strpos("`e(inference_method)'","each match of a two-match worker")>0
            _split_same_save
            quietly fevc log_wage `controls', `common' inference(split) stayernoise(`stayernoise') twomatch(bound)
            _split_same_check
            tempname point single table_single both table_both
            matrix `point' = e(b)
            matrix `single' = e(split_panel)
            matrix `table_single' = e(inference_intervals)
            quietly fevc log_wage `controls', `common' inference(split) stayernoise(`stayernoise') twomatch(symmetric)
            assert "`e(twomatch)'"=="symmetric"
            assert strpos("`e(inference_variance_warning)'","zero third moments")>0
            matrix `b' = e(b)
            assert mreldif(`b',`point')==0
            matrix `both' = e(split_panel)
            matrix `table_both' = e(inference_intervals)
            forvalues t = 1/4 {
                foreach column in 2 3 5 6 9 11 13 {
                    assert `single'[`t',`column']==`both'[`t',`column']
                }
                assert reldif(`single'[`t',10],`both'[`t',10])<1e-10
                assert `table_single'[`t',7]==`table_both'[`t',7]
                if inlist(`t',2,3) {
                    assert `single'[`t',1]==`both'[`t',1] & `single'[`t',4]==`both'[`t',4]
                }
                else assert `single'[`t',4]>`both'[`t',4] & `table_single'[`t',2]>`table_both'[`t',2]
            }
        }
    }
    tempfile footer
    quietly log using `"`footer'"', text replace name(_split_footer)
    fevc__display
    estat inference
    quietly log close _split_footer
    _split_note_shown `"`footer'"' "Two-match workers: symmetric errors without light tails (twomatch(symmetric))." whole
    _split_note_shown `"`footer'"' "zero third moments"
    quietly fevc log_wage, `common' inference(split)
    quietly log using `"`footer'"', text replace name(_split_footer)
    fevc__display
    quietly log close _split_footer
    _split_note_shown `"`footer'"' "Two-match workers: no condition on the errors' distribution (twomatch(bound))." whole
    restore
    * A dense network, on which every component has a normal interval. There is no
    * e(V) here either: test, lincom and nlcom stop with Stata's own message, and
    * combinations() gives the standard errors.
    preserve
    clear
    set seed 4407
    set obs 1200
    generate long worker_id = ceil(_n/4)
    bysort worker_id: generate byte year = _n
    generate long firm_id = ceil(12*runiform())
    bysort firm_id (worker_id year): generate double psi = .3*rnormal() if _n==1
    by firm_id: replace psi = psi[1]
    bysort worker_id (year): generate double alpha = .3*rnormal() if _n==1
    by worker_id: replace alpha = alpha[1]
    generate double wage = alpha+psi+.05*year+.1*rnormal()
    foreach controls in "" "i.year" {
        quietly fevc wage `controls', worker(worker_id) firm(firm_id) inference(split) nodisplay
        assert "`e(status)'"=="FEVC_SPLIT_SAMPLE_SE" & e(inference_q1_components)==0
        tempname ci
        _split_regime_check
        assert "`e(properties)'"=="b"
        foreach command in "lincom worker_variance-firm_variance" "test worker_variance" ///
            "nlcom _b[worker_variance]/_b[firm_variance]" {
            capture noisily `command'
            assert _rc==321
        }
        * combinations(): every other result stays as it is. The rows that
        * are components have their standard errors to the last bit, and
        * every estimate is the combination of those in e(b).
        capture confirm matrix e(combinations)
        assert _rc
        foreach treatment in "" "stayernoise(independent) twomatch(symmetric)" "exact_limit(2)" {
            quietly fevc wage `controls', worker(worker_id) firm(firm_id) inference(split) nodisplay `treatment'
            tempname C b panel
            matrix `ci' = e(component_inference)
            matrix `b' = e(b)
            matrix `panel' = e(split_panel)
            _split_same_save
            quietly fevc wage `controls', worker(worker_id) firm(firm_id) inference(split) nodisplay ///
                `treatment' combinations(1 1 2 \ 1 0 0 \ 0 -0.5 0 \ 1 -1 0)
            _split_same_check
            matrix `C' = e(combinations)
            assert rowsof(`C')==4 & colsof(`C')==9
            assert "`: colnames `C''"=="w_worker w_firm w_covariance estimate se lb ub replaced numerical_error"
            assert `C'[1,5]==`ci'[4,2] & `C'[2,5]==`ci'[1,2]
            assert `C'[1,9]==`panel'[4,8] & `C'[2,9]==`panel'[1,8]
            assert abs(`C'[3,5]-0.5*`ci'[2,2])<1e-12*`ci'[2,2] & ///
                abs(`C'[3,9]-0.25*`panel'[2,8])<=1e-12*`panel'[2,8]
            assert `C'[3,2]==-0.5 & `C'[4,1]==1 & `C'[4,2]==-1 & `C'[4,3]==0
            forvalues row = 1/4 {
                assert reldif(`C'[`row',4],`C'[`row',1]*`b'[1,1]+`C'[`row',2]*`b'[1,2]+ ///
                    `C'[`row',3]*`b'[1,3])<1e-12
                assert reldif(`C'[`row',6],`C'[`row',4]-invnormal(.975)*`C'[`row',5])<1e-12
                assert reldif(`C'[`row',7],`C'[`row',4]+invnormal(.975)*`C'[`row',5])<1e-12
                assert inlist(`C'[`row',8],0,1,2)
                * Exact leave-out ratios leave no numerical error.
                if "`treatment'"=="exact_limit(2)" assert `C'[`row',9]>0
                else assert `C'[`row',9]==0
            }
            assert `C'[4,5]>0 & !missing(`C'[4,5])
        }
    }
    * Their rows in the display, in a replay and in estat inference; a
    * component in them with a q = 1 interval is on the two joined groups below.
    tempfile rows
    quietly fevc wage, worker(worker_id) firm(firm_id) inference(split) level(90) ///
        combinations(1 -1 0 \ 0 1 -2 \ .25 -1.75 0.125)
    matrix `C' = e(combinations)
    assert reldif(`C'[1,7],`C'[1,4]+invnormal(.95)*`C'[1,5])<1e-12
    quietly log using `"`rows'"', text replace name(_split_rows)
    fevc
    estat inference
    quietly log close _split_rows
    foreach line in "W - F  " "F - 2C  " "(3)  " {
        _split_note_shown `"`rows'"' "`line'"
    }
    _split_note_shown `"`rows'"' "(3) = .25W - 1.75F + .125C" whole
    _split_note_shown `"`rows'"' ".25W - 1.75F + .125C  "
    _split_note_shown `"`rows'"' "Each standard error is estimated for the combination itself"
    _split_note_absent `"`rows'"' "a guide only"
    * Both displays say that there is no e(V) and name combinations().
    _split_note_shown `"`rows'"' "e(V) is not posted; combinations() gives standard errors of combinations." whole
    _split_note_shown `"`rows'"' "e(V) is not posted: each variance is estimated on its own, and there is"
    _split_note_absent `"`rows'"' "test and lincom use it."
    * The correlation and the shares after a combination, in any order in the
    * option: their values at e(b), and the standard errors of the combinations
    * whose weights are the gradients that e(combinations) lists.
    quietly fevc wage, worker(worker_id) firm(firm_id) inference(split) ///
        combinations(shares \ 1 -1 0 \ correlation)
    matrix `C' = e(combinations)
    tempname b G
    matrix `b' = e(b)
    local names : rownames `C'
    assert "`names'"=="combination_1 correlation share_worker share_firm share_covariance"
    assert reldif(`C'[2,4],`b'[1,3]/sqrt(`b'[1,1]*`b'[1,2]))<1e-12
    assert reldif(`C'[3,4],`b'[1,1]/`b'[1,4])<1e-12 & reldif(`C'[4,4],`b'[1,2]/`b'[1,4])<1e-12
    assert reldif(`C'[3,4]+`C'[4,4]+`C'[5,4],1)<1e-12
    * The gradient of a function that no change of scale moves.
    forvalues row = 2/5 {
        local size = abs(`C'[`row',1]*`b'[1,1])+abs(`C'[`row',2]*`b'[1,2])+abs(`C'[`row',3]*`b'[1,3])
        assert abs(`C'[`row',1]*`b'[1,1]+`C'[`row',2]*`b'[1,2]+`C'[`row',3]*`b'[1,3])<1e-12*`size'
    }
    local weights ""
    forvalues row = 2/5 {
        forvalues column = 1/3 {
            local weights "`weights' `=strtrim(string(`C'[`row',`column'],"%24.17g"))'"
        }
        if `row'<5 local weights "`weights' \"
    }
    quietly log using `"`rows'"', text replace name(_split_rows)
    fevc
    estat inference
    quietly log close _split_rows
    foreach line in "Correlation  " "Share of W  " "Share of F  " "Share of 2C  " {
        _split_note_shown `"`rows'"' "`line'"
    }
    _split_note_shown `"`rows'"' "Correlation: of worker and firm effects, C/sqrt(W F)."
    _split_note_shown `"`rows'"' "the delta method"
    quietly fevc wage, worker(worker_id) firm(firm_id) inference(split) combinations(`weights')
    matrix `G' = e(combinations)
    forvalues row = 1/4 {
        assert abs(`G'[`row',5]/`C'[`row'+1,5]-1)<1e-10 & `G'[`row',8]==`C'[`row'+1,8]
    }
    * Without firm effects the estimate of the firm variance can be negative:
    * there is then no correlation, and the display says why. The shares and
    * every other result stay.
    set seed 88
    generate double flat = .
    local refused 0
    forvalues try = 1/20 {
        quietly replace flat = worker_id/100+rnormal()
        quietly fevc flat, worker(worker_id) firm(firm_id) inference(none)
        matrix `b' = e(b)
        if `b'[1,2]<0 {
            local refused 1
            continue, break
        }
    }
    assert `refused'
    quietly log using `"`rows'"', text replace name(_split_rows)
    fevc flat, worker(worker_id) firm(firm_id) inference(split) combinations(correlation \ shares)
    estat inference
    quietly log close _split_rows
    assert "`e(inference_model)'"=="split_sample"
    matrix `C' = e(combinations)
    assert missing(`C'[1,4]) & missing(`C'[1,5]) & missing(`C'[1,8]) & missing(`C'[1,1])
    assert !missing(`C'[2,4],`C'[2,5],`C'[3,4],`C'[3,5],`C'[4,4],`C'[4,5])
    _split_note_shown `"`rows'"' "Correlation: not formed; the estimate of the worker variance or"
    _split_note_absent `"`rows'"' "Shares: not formed"
    restore
    * sensitivity: every other result stays as it is, and the diagnostics have
    * matrices of their own. The movers' matches have two observations and
    * the stayers' four: no stayer has donors of its own length, and the
    * version by length has a range alone.
    foreach controls in "" "i.year" {
        foreach treatment in "" "stayernoise(independent) twomatch(symmetric)" {
            quietly fevc log_wage `controls', `common' inference(split) `treatment'
            foreach name in sensitivity sensitivity_donors sensitivity_totals {
                capture confirm matrix e(`name')
                assert _rc
            }
            tempname b ci S D T
            matrix `b' = e(b)
            matrix `ci' = e(component_inference)
            _split_same_save
            quietly fevc log_wage `controls', `common' inference(split) `treatment' sensitivity
            _split_same_check
            capture confirm matrix e(combinations)
            assert _rc
            matrix `S' = e(sensitivity)
            matrix `D' = e(sensitivity_donors)
            matrix `T' = e(sensitivity_totals)
            assert "`: rownames `S''"=="se_worker se_firm se_covariance se_sum length_worker length_sum record_worker record_sum"
            assert "`: colnames `S''"=="reported diagnostic difference range_low range_high status replaced"
            assert "`: rownames `D''"=="records_1 records_2 records_4"
            assert "`: colnames `D''"=="records donors stayers source variance"
            assert "`: colnames `T''"=="donors unit_variance record_variance singles stayers extrapolated"
            assert `D'[1,2]==0 & `D'[2,2]>=30 & `D'[3,2]==0 & `D'[3,3]==`T'[1,5]
            assert `D'[3,4]==2 & `D'[3,5]>0 & `D'[1,4]==0 & `D'[1,5]==`T'[1,3]
            assert `T'[1,6]==`T'[1,5] & `T'[1,5]==el(e(split_panel_design),1,9)
            forvalues t = 1/4 {
                assert reldif(`S'[`t',1],`ci'[`t',2])<1e-14 & `S'[`t',2]>0 & `S'[`t',6]==0
                assert missing(`S'[`t',4]) & missing(`S'[`t',5])
                assert reldif(`S'[`t',3],100*(`S'[`t',2]/`S'[`t',1]-1))<1e-10
            }
            foreach row in 5 6 {
                assert `S'[`row',6]==4 & missing(`S'[`row',2]) & missing(`S'[`row',3])
                assert `S'[`row',4]<`S'[`row',5]
                assert `S'[`row',1]==`b'[1,cond(`row'==5,1,4)]
                local own = `row'+2
                assert `S'[`own',6]==0 & `S'[`own',4]==`S'[`own',2] & `S'[`own',5]==`S'[`own',2]
                assert abs((`S'[`own',2]-`S'[`own',1])-(`S'[7,2]-`S'[7,1]))<1e-5
            }
            if "`controls'"!="" continue
            * By hand without controls: the estimate plus the sum over the
            * stayers of w (s^2 - m), and by length w (s^2/n - v).
            preserve
            quietly keep if e(sample)
            local records = _N
            bysort worker_id (firm_id): generate byte stays = firm_id[1]==firm_id[_N]
            quietly keep if stays
            collapse (sd) s=log_wage (count) n=log_wage, by(worker_id)
            assert n==4 & _N==`T'[1,5]
            generate double w = n/`records'*(1-n/`records')
            generate double record = w*(s^2-`T'[1,3])
            generate double low = w*(s^2/n-`D'[3,5])
            generate double high = w*(s^2/n-`D'[3,5]*2/n)
            collapse (sum) record low high
            assert abs(`S'[7,2]-`S'[7,1]-record)<1e-9 & abs(`S'[8,2]-`S'[8,1]-record)<1e-9
            assert abs(`S'[5,4]-`S'[5,1]-low)<1e-9 & abs(`S'[6,5]-`S'[6,1]-high)<1e-9
            restore
        }
    }
    * The block after the table, in a replay and in estat inference: what is
    * assumed and what the numbers are not, and the range without a number.
    tempfile block
    quietly log using `"`block'"', text replace name(_split_block)
    fevc
    quietly log close _split_block
    foreach line in "Sensitivity diagnostics (not bounds, and not used for any interval)" ///
        "Standard errors with such variances"                                  ///
        "Estimates, stayers' match means as noisy as movers' of equal length"   ///
        "Estimates, stayers' single records as noisy as movers'" {
        _split_note_shown `"`block'"' "`line'" whole
    }
    _split_note_shown `"`block'"' "the numbers can be off in either direction."
    _split_note_shown `"`block'"' "Estimates by length: none; no stayer has movers' matches of its own length;"
    _split_note_shown `"`block'"' "100.0 per cent of the stayers have a match of a length with fewer than 30 of"
    quietly log using `"`block'"', text replace name(_split_block)
    estat inference
    quietly log close _split_block
    _split_note_shown `"`block'"' "Sensitivity diagnostics (not bounds, and not used for any interval)" whole
    * Without stayers there is no point estimate to correct, and with few
    * movers no average: the display says why.
    quietly log using `"`block'"', text replace name(_split_block)
    fevc log_wage, worker(worker_id) firm(firm_id) inference(split) stayers(movers) sensitivity
    quietly log close _split_block
    matrix `S' = e(sensitivity)
    assert `S'[5,6]==5 & `S'[8,6]==5 & missing(`S'[5,4]) & `S'[1,6]==0
    _split_note_shown `"`block'"' "Estimates by length: none; there are no stayers." whole
    * Combinations and diagnostics in one request.
    quietly fevc log_wage, `common' inference(split) sensitivity combinations(shares \ 1 -1 0)
    assert rowsof(e(combinations))==4 & rowsof(e(sensitivity))==8
    preserve
    quietly fevc, simulate_data(ex4) clear
    quietly keep if worker_id<=12
    quietly log using `"`block'"', text replace name(_split_block)
    fevc log_wage, worker(worker_id) firm(firm_id) inference(split) sensitivity
    quietly log close _split_block
    display `"few movers: `e(status)' `e(inference_auto_reason)'"'
    assert "`e(inference)'"=="split"
    matrix `S' = e(sensitivity)
    matrix `T' = e(sensitivity_totals)
    assert `T'[1,1]<30 & `S'[1,6]==1 & missing(`S'[1,2])
    _split_note_shown `"`block'"' "Standard errors: none; there are fewer than 30 movers' matches with two"
    restore

    * An explicit native route and stayers(movers).
    quietly fevc log_wage, `common' inference(none) stayers(movers)
    matrix point_movers = e(b)
    quietly fevc log_wage, `common' inference(split) stayers(movers) ///
        backend(rust) algorithm(jla) inferencedraws(16)
    assert inlist("`e(status)'","FEVC_SPLIT_SAMPLE_SE","FEVC_SPLIT_SAMPLE_Q1")
    _split_regime_check
    matrix split_movers = e(b)
    assert mreldif(split_movers,point_movers)<1e-10 & e(inference_draws)==16
    assert el(e(split_panel_design),1,9)==0

    * Two groups of 12 firms joined by four movers: the firm variance and the
    * covariance rest on the few links, and at least one component gets the
    * q = 1 interval.
    preserve
    clear
    set seed 917
    set obs 2400
    generate long worker_id = ceil(_n/4)
    bysort worker_id: generate byte year = _n
    generate byte group = worker_id>300
    generate int base = 1+mod(worker_id*7,12)+12*group
    generate int other = 1+mod(worker_id*7+1+mod(worker_id,5),12)+12*group
    generate long firm_id = cond(year<=2,base,other)
    * The four links between the groups.
    replace firm_id = 13+mod(worker_id,12) if inlist(worker_id,1,2,3,4) & year>2
    bysort firm_id: generate double firm_fe = 2*rnormal() if _n==1
    by firm_id: replace firm_fe = firm_fe[1]
    replace firm_fe = firm_fe+3*(firm_id>12)
    bysort worker_id: generate double worker_fe = rnormal() if _n==1
    by worker_id: replace worker_fe = worker_fe[1]
    generate double log_wage = worker_fe+firm_fe+rnormal()
    quietly fevc log_wage, worker(worker_id) firm(firm_id) inferenceseed(4711) ///
        inference(split) nodisplay
    _split_regime_check
    assert e(inference_q1_components)>=1
    fevc__display
    estat inference
    * A combination has a normal interval beside a component with a q = 1
    * interval, and one line names all of those and says that it is a guide
    * only; one of the other components alone is not named.
    tempname kind
    matrix `kind' = e(inference_intervals)
    local with ""
    forvalues t = 1/3 {
        if `kind'[`t',7]==1 local with = "`with'"+cond("`with'"=="","",", ")+"2"+substr("WFC",`t',1)
    }
    quietly fevc log_wage, worker(worker_id) firm(firm_id) inferenceseed(4711) ///
        inference(split) nodisplay combinations(2 0 0 \ 0 2 0 \ 0 0 2)
    assert mreldif(e(inference_intervals),`kind')==0
    matrix `kind' = e(combinations)
    assert !missing(`kind'[1,5],`kind'[2,5],`kind'[3,5],`kind'[1,6],`kind'[2,6],`kind'[3,6])
    tempfile guide
    quietly log using `"`guide'"', text replace name(_split_guide)
    fevc__display
    quietly log close _split_guide
    display "combinations with a q = 1 component: `with'"
    _split_note_shown `"`guide'"' "`with': a component in it has a q = 1 interval, so its"
    assert strpos("`with'","2")==1
    * A variance estimate that is not positive: the line under the table
    * says what replaced it, its first term or the larger bound. It is
    * longer than 80 columns and breaks there between words.
    local caller_linesize = c(linesize)
    set linesize 120
    tempfile notes
    _split_replaced_display 1 1 `"`notes'"'
    _split_note_shown `"`notes'"' "Total worker-firm: its variance estimate was not positive; its first term is shown."
    _split_replaced_display 2 1 `"`notes'"'
    _split_note_shown `"`notes'"' "Total worker-firm: its variance estimate was not positive; a larger bound is shown."
    * What the choice of the interval rests on can be replaced alone, and the
    * line says so; without either there is none.
    set linesize 200
    _split_replaced_display 0 1 `"`notes'"'
    _split_note_shown `"`notes'"' "Total worker-firm: its variance estimate is positive as reported, but not under stayernoise(independent) and twomatch(symmetric)."
    _split_replaced_display 0 0 `"`notes'"'
    _split_note_absent `"`notes'"' "Total worker-firm: its variance estimate"
    set linesize 80
    _split_replaced_display 1 0 `"`notes'"'
    _split_note_shown `"`notes'"' "Total worker-firm: its variance estimate was not positive; its first term is" whole
    _split_note_shown `"`notes'"' "  shown." whole
    set linesize `caller_linesize'
    restore

    * deletion(observation) on a two-year panel with one observation per
    * worker and year, so that every mover match has one observation.
    * Workers 1 to 600 change firm, 601 to 1000 stay. With stayer ids above
    * mover ids, each stayer's records in year order and continuous outcomes
    * both deletion modes list the units alike, and their split-sample
    * standard errors agree to rounding.
    preserve
    clear
    set seed 20261218
    set obs 2000
    generate long worker_id = ceil(_n/2)
    bysort worker_id: generate byte year = _n
    generate byte mover = worker_id<=600
    generate int firm_id = 1+mod(worker_id,40)
    replace firm_id = 1+mod(worker_id+1+mod(floor(worker_id/40),7),40) if mover & year==2
    bysort firm_id: generate double firm_fe = .4*rnormal() if _n==1
    by firm_id: replace firm_fe = firm_fe[1]
    bysort worker_id (year): generate double worker_fe = .6*rnormal() if _n==1
    by worker_id: replace worker_fe = worker_fe[1]
    generate double x = rnormal()
    generate double log_wage = worker_fe+firm_fe+.3*x+.05*(year==2)+.5*rnormal()
    sort worker_id year
    foreach controls in "" "x" {
        quietly fevc log_wage `controls', `common' deletion(observation) inference(none)
        tempname point
        matrix `point' = e(b)
        quietly fevc log_wage `controls', `common' deletion(observation) inference(split)
        assert inlist("`e(status)'","FEVC_SPLIT_SAMPLE_SE","FEVC_SPLIT_SAMPLE_Q1")
        assert "`e(inference)'"=="split" & "`e(inference_variance_fit)'"=="split_sample"
        assert "`e(deletion)'"=="observation" & "`e(backend_selected)'"=="rust"
        assert "`e(inference_auto_reason)'"==""
        tempname b design observation match
        matrix `b' = e(b)
        display "observation deletion, split versus none: " mreldif(`b',`point')
        assert mreldif(`b',`point')<1e-10
        _split_regime_check
        * The movers' 1,200 records and the 400 stayers with their 800.
        matrix `design' = e(split_panel_design)
        assert `design'[1,6]==1200 & `design'[1,9]==400
        assert e(inference_mover_units)==1200 & e(inference_stayer_units)==800
        assert e(inference_independent_units)==2000
        assert e(inference_offset_pass_solves)==cond("`controls'"=="",0,2*200)
        assert strpos("`e(inference_deletion)'","observation deletion")==1
        assert strpos("`e(inference_deletion)'","but every stayer is one block")>0 & "`e(inference_population)'"=="both"
        quietly fevc_rust snapshot
        assert r(state)==0 & r(handle)==0
        * inference(auto) carries them too: the same numbers.
        _split_same_save
        quietly fevc log_wage `controls', `common' deletion(observation) inference(auto)
        assert "`e(inference_request)'"=="auto" & "`e(inference)'"=="split"
        assert "`e(inference_split_reason)'"==""
        _split_same_check
        generate byte sample_observation = e(sample)
        matrix `observation' = e(component_inference)
        fevc__display
        estat inference
        * deletion(match) on the same records: here every match is one
        * observation, so both modes keep the same sample and the same units.
        quietly fevc log_wage `controls', `common' deletion(match) inference(split)
        assert inlist("`e(status)'","FEVC_SPLIT_SAMPLE_SE","FEVC_SPLIT_SAMPLE_Q1")
        assert "`e(deletion)'"=="match"
        generate byte sample_match = e(sample)
        assert sample_match==sample_observation
        matrix `match' = e(component_inference)
        forvalues t = 1/4 {
            local gap = reldif(`observation'[`t',2],`match'[`t',2])
            display "target `t': standard errors " %12.8g `observation'[`t',2] ///
                " and " %12.8g `match'[`t',2] ", relative gap " %9.2e `gap'
            assert `gap'<1e-10
        }
        drop sample_observation sample_match
    }
    restore

    * A mover match of two observations (the panel above: three jobs of two
    * years each). inference(split) gives the point estimates of
    * inference(none) and the reason, found before any native call: no
    * failure message and no rerun note. inference(auto) is inference(model).
    local units "under deletion(observation) need every mover match to have one observation"
    foreach controls in "" "i.year" {
        quietly fevc log_wage `controls', `common' inference(none) deletion(observation)
        tempname point b
        matrix `point' = e(b)
        tempfile refusal
        quietly log using `"`refusal'"', text replace name(_split_refusal)
        fevc log_wage `controls', `common' inference(split) deletion(observation)
        quietly log close _split_refusal
        _split_point_only "`units'"
        assert `"`e(inference_auto_reason)'"'=="split-sample standard errors `units'"
        matrix `b' = e(b)
        assert mreldif(`b',`point')==0
        _split_note_absent `"`refusal'"' "fevc could not compute"
        _split_note_absent `"`refusal'"' "Note: the run with standard errors stopped"
        _split_auto_is_model "`units'" log_wage `controls', `common' deletion(observation)
    }
}
else {
    * A plugin that predates them, or none at all.
    quietly fevc log_wage, `common' inference(split)
    assert "`e(status)'"=="KSS_POINT_ESTIMATES_ONLY"
    assert e(inference_auto)==1 & "`e(inference_request)'"=="split"
    assert strpos(`"`e(inference_auto_reason)'"',"predates")>0 | ///
        strpos(`"`e(inference_auto_reason)'"',"not available")>0
    * inference(auto) then reports the other method, for the same reason.
    quietly fevc log_wage, `common' inference(auto)
    assert "`e(inference_variance_fit)'"=="repeat_measurement"
    assert "`e(inference_request)'"=="auto" & "`e(inference_auto_reason)'"==""
    assert strpos(`"`e(inference_split_reason)'"',"predates")>0 | ///
        strpos(`"`e(inference_split_reason)'"',"not available")>0
}

* Requests it cannot carry: point estimates and the reason. inference(auto)
* reports the repeat-measurement standard errors of inference(model) for
* the same reason.
quietly fevc log_wage [fw=fw], `common' inference(split)
_split_point_only "weights"
_split_auto_is_model "do not support weights" log_wage [fw=fw], `common'
quietly fevc log_wage, `common' inference(split) deletion(observation) nuisance(fixedoffset)
_split_point_only "under deletion(observation) need nuisance(joint)"
quietly fevc log_wage, `common' inference(auto) deletion(observation) nuisance(fixedoffset)
assert "`e(inference_split_reason)'"=="split-sample standard errors under deletion(observation) need nuisance(joint)"
quietly fevc log_wage, `common' inference(split) backend(mata)
_split_point_only "native backend"
_split_auto_is_model "need the native backend" log_wage, `common' backend(mata)
quietly fevc log_wage, `common' inference(split) targetweight(tw)
_split_point_only "targetweight()"
_split_auto_is_model "do not support targetweight()" log_wage, `common' targetweight(tw)
quietly fevc log_wage, `common' inference(split) deletionid(match_id)
_split_point_only "deletionid()"
_split_auto_is_model "do not support deletionid()" log_wage, `common' deletionid(match_id)
quietly fevc log_wage, `common' inference(split) deletionid(match_id)
fevc__display
estat inference
* algorithm(exact) and algorithm(auto) choose the preconditioner and the batch
* width themselves. The Mata runtime, which takes the first request, has none.
quietly fevc log_wage, `exact_common' inference(split) algorithm(exact) batch(8)
_split_point_only "with algorithm(exact) need preconditioner(auto) and batch(auto)"
quietly fevc log_wage, `exact_common' inference(split) algorithm(auto) preconditioner(diagonal)
_split_point_only "with algorithm(auto) need preconditioner(auto) and batch(auto)"
quietly fevc log_wage, `exact_common' inference(split) algorithm(exact) backend(mata)
_split_point_only "need the native backend"
if !`native' {
    quietly fevc log_wage, `exact_common' inference(split) algorithm(exact)
    _split_point_only "native plugin"
}
quietly fevc log_wage, `common' inference(split) rng(stata)
_split_point_only "do not support rng(stata)"
fevc__display
estat inference
_split_auto_is_model "do not support rng(stata)" log_wage, `common' rng(stata)
* The fit of inference(auto) says why it has the other method: one line under
* the table, repeated by estat inference.
local caller_linesize = c(linesize)
set linesize 120
tempfile reason
quietly log using `"`reason'"', text replace name(_split_reason)
fevc__display
estat inference
quietly log close _split_reason
_split_note_shown `"`reason'"' "Repeat-measurement standard errors: split-sample standard errors, the default, do not support rng(stata)." whole
_split_note_shown `"`reason'"' "Request: inference(auto): q = 1 interval when the lead share exceeds 10%" whole
set linesize `caller_linesize'
if `native' {
    * The native preflight declines this request (probeorder() with stayers
    * and an explicit diagonal preconditioner) and selects Mata after the
    * route chose split-sample standard errors. The Mata backend has no
    * split-sample pass, and its standard-error stage would compute another
    * variance: the attempt stops, and inference(split) returns the point
    * estimates.
    generate double order = mod(_n*7919,1201)
    quietly fevc log_wage, `common' inference(none) probeorder(order) preconditioner(diagonal)
    assert e(backend_fallback)==1 & "`e(backend_selected)'"=="mata"
    local declined_status "`e(status)'"
    capture noisily fevc log_wage, `common' inference(split) probeorder(order) preconditioner(diagonal)
    assert _rc==0
    _split_point_only "INFERENCE_SPLIT_BACKEND_UNAVAILABLE" `declined_status'
    assert "`e(backend_selected)'"=="mata"
}
* The compressed engine takes movers only and posts its own point status.
quietly fevc log_wage, `common' inference(split) engine(compressed) stayers(movers)
_split_point_only "do not support engine(compressed)" KSS_SCALE_EXPERIMENTAL_POINT_ESTIMATES

* The draws come in pairs, and one pair gives no estimate of the numerical
* error of a variance estimate; inferencemodel() names the default's model.
foreach draws in 2 9 {
    capture fevc log_wage, `common' inference(split) inferencedraws(`draws')
    assert _rc==198 & "`e(withholding_status)'"=="INVALID_INFERENCE_TUNING"
    assert strpos(`"`e(withholding_detail)'"',"an even inferencedraws() of at least 4")>0
}
quietly fevc log_wage, `common' inference(split) inferencedraws(4)
if `native' assert "`e(inference)'"=="split" & e(inference_draws)==4
else assert "`e(status)'"=="KSS_POINT_ESTIMATES_ONLY"
capture fevc log_wage, `common' inference(split) inferencemodel(repeat_measurement)
assert _rc==198

* stayernoise() and twomatch() take two values each and belong to split-sample
* standard errors: every other request refuses them in one line.
* inference(auto) takes them only under the test switch.
capture fevc log_wage, `common' inference(split) stayernoise(none)
assert _rc==198 & "`e(withholding_status)'"=="INVALID_STAYERNOISE"
capture fevc log_wage, `common' inference(split) twomatch(independent)
assert _rc==198 & "`e(withholding_status)'"=="INVALID_TWOMATCH"
global FEVC_DEFAULT_INFERENCE ""
foreach mode in auto model highrank q1 none {
    capture fevc log_wage, `common' inference(`mode') stayernoise(independent)
    assert _rc==198 & "`e(withholding_status)'"=="STAYERNOISE_WITHOUT_SPLIT"
    assert strpos(`"`e(withholding_detail)'"',"stayernoise() requires inference(split)")>0
    capture fevc log_wage, `common' inference(`mode') twomatch(bound)
    assert _rc==198 & "`e(withholding_status)'"=="TWOMATCH_WITHOUT_SPLIT"
    assert strpos(`"`e(withholding_detail)'"',"twomatch() requires inference(split)")>0
    capture fevc log_wage, `common' inference(`mode') combinations(1 -1 0)
    assert _rc==198 & "`e(withholding_status)'"=="COMBINATIONS_WITHOUT_SPLIT"
    assert strpos(`"`e(withholding_detail)'"',"combinations() requires inference(split)")>0
    capture fevc log_wage, `common' inference(`mode') sensitivity
    assert _rc==198 & "`e(withholding_status)'"=="SENSITIVITY_WITHOUT_SPLIT"
    assert strpos(`"`e(withholding_detail)'"',"sensitivity requires inference(split)")>0
    foreach option in "predictionsets(1)" "predictionseed(3)" {
        capture fevc log_wage, `common' inference(`mode') `option'
        assert _rc==198 & "`e(withholding_status)'"=="PREDICTIONSETS_WITHOUT_SPLIT"
    }
}
* predictionsets() takes an integer from 1 to 16, predictionseed() a seed.
foreach bad in 0 17 1.5 x "2 3" {
    capture fevc log_wage, `common' inference(split) predictionsets(`bad')
    assert _rc==198 & "`e(withholding_status)'"=="INVALID_PREDICTIONSETS"
}
foreach bad in -1 1.5 x {
    capture fevc log_wage, `common' inference(split) predictionseed(`bad')
    assert _rc==198 & "`e(withholding_status)'"=="INVALID_PREDICTIONSEED"
}
if `native' {
    * The choices of the prediction sets: eight without the option where the
    * leave-out ratios are exact. They change the variances and no other number;
    * one choice has no spread and does not depend on the seed of the others;
    * neither the threads nor the seeds of the estimate move the average.
    tempname one eight sets
    quietly fevc log_wage, `exact_common' inference(split)
    assert e(prediction_sets)==8 & e(prediction_seed)==1
    matrix `eight' = e(split_panel)
    matrix `sets' = e(b)
    assert el(e(split_panel_design),1,25)==8 & el(e(split_panel_design),1,26)==1
    forvalues t = 1/4 {
        assert `eight'[`t',14]>0
    }
    tempfile choices
    quietly log using `"`choices'"', text replace name(_split_choices)
    estat inference
    quietly log close _split_choices
    _split_note_shown `"`choices'"' "Prediction sets: every estimate is the mean over 8 choices"
    quietly fevc log_wage, `exact_common' inference(split) predictionsets(8) seed(99) nativethreads(1)
    matrix `one' = e(split_panel)
    assert mreldif(`eight',`one')==0
    quietly fevc log_wage, `exact_common' inference(split) predictionseed(2)
    matrix `one' = e(b)
    assert e(prediction_sets)==8 & e(prediction_seed)==2 & mreldif(`sets',`one')==0
    assert el(e(split_panel),2,1)!=`eight'[2,1]
    quietly fevc log_wage, `exact_common' inference(split) predictionsets(1)
    matrix `one' = e(b)
    assert e(prediction_sets)==1 & mreldif(`sets',`one')==0
    matrix `one' = e(split_panel)
    forvalues t = 1/4 {
        assert `one'[`t',14]==0 & `one'[`t',1]!=`eight'[`t',1]
    }
    quietly log using `"`choices'"', text replace name(_split_choices)
    estat inference
    quietly log close _split_choices
    _split_note_shown `"`choices'"' "Prediction sets: one choice, which follows the identifiers"
    quietly fevc log_wage, `exact_common' inference(split) predictionsets(1) predictionseed(7)
    matrix `eight' = e(split_panel)
    assert mreldif(`one',`eight')==0
    * With projections, beside further combinations and the sensitivity block.
    quietly fevc log_wage, `common' inference(split) predictionsets(3) sensitivity combinations(1 1 2)
    assert e(prediction_sets)==3 & el(e(split_panel_design),1,23)==0
    assert reldif(el(e(combinations),1,5)^2,el(e(component_inference),4,2)^2)<1e-10
}
* combinations() takes at most four rows of three numbers, none all zero, and
* the words correlation and shares.
foreach weights in "1 -1" "1 2 3 4" "0 0 0" "1 x 0" "1 . 0" "1,-1,0" "\" ///
    "corr" "correlation 1 0 0" "shares \ 1 0" ///
    "1 0 0 \ 0 1" "1 0 0\0 1 0\0 0 1\1 1 0\1 1 1" {
    capture fevc log_wage, `common' inference(split) combinations(`weights')
    assert _rc==198 & "`e(withholding_status)'"=="INVALID_COMBINATIONS"
}
quietly fevc log_wage, `common' inference(model)
assert "`e(stayernoise)'"=="" & "`e(twomatch)'"==""
global FEVC_DEFAULT_INFERENCE "split_first"
* A request that split cannot carry gives point estimates and its reason, with
* the option as without it, and names no treatment.
quietly fevc log_wage, `common' inference(split) stayernoise(independent) twomatch(symmetric) backend(mata)
_split_point_only "native backend"
assert "`e(stayernoise)'"=="" & "`e(twomatch)'"==""
quietly fevc log_wage, `common' inference(split) combinations(1 -1 0) sensitivity backend(mata)
_split_point_only "native backend"
capture confirm matrix e(combinations)
assert _rc
capture confirm matrix e(sensitivity)
assert _rc
assert "$VCKSS_SE_COMBINATIONS$VCKSS_SE_QUANTITIES"==""

* An inferenceseed() outside its range stops every mode with standard errors
* with the range error, the default included. In the modes that fall back to
* point estimates the ends of the range run, and so does the default without
* the option. A process started with FEVC_DEFAULT_INFERENCE=none in its
* environment cannot see the default.
local default_seen = lower(strtrim(`"`: environment FEVC_DEFAULT_INFERENCE'"'))!="none"
local plain worker(worker_id) firm(firm_id) nodisplay
foreach mode in default auto split model highrank q1 {
    if "`mode'"=="default" & !`default_seen' continue
    local request = cond("`mode'"=="default","","inference(`mode')")
    foreach seed in 0 -5 2147483630 {
        capture fevc log_wage, `plain' `request' inferenceseed(`seed')
        assert _rc==198 & "`e(withholding_status)'"=="INVALID_INFERENCE_TUNING"
        assert strpos(`"`e(withholding_detail)'"',"inferenceseed() must be an integer in [1,2147483629]")>0
    }
    if inlist("`mode'","highrank","q1") continue
    foreach seed in 1 2147483629 {
        quietly fevc log_wage, `plain' `request' inferenceseed(`seed')
        assert e(inference_auto)==1
    }
}
if `default_seen' {
    quietly fevc log_wage, `plain'
    assert e(inference_auto)==1
}
* With project() the default returns the projection and point estimates of
* the components. It still asks for standard errors, so the seed is checked
* as in every request that falls back; inference(none) does not read it.
generate double firm_x = mod(firm_id,5)
local projection `plain' project(firm_x) projecteffect(firm)
if `default_seen' {
    capture fevc log_wage, `projection' inferenceseed(0)
    assert _rc==198 & "`e(withholding_status)'"=="INVALID_INFERENCE_TUNING"
    assert strpos(`"`e(withholding_detail)'"',"inferenceseed() must be an integer")>0
    quietly fevc log_wage, `projection' inferenceseed(1)
    assert "`e(status)'"=="KSS_PROJECTION_INFERENCE" & e(inference_auto)==1
}
quietly fevc log_wage, `projection' inference(none) inferenceseed(0)
assert "`e(status)'"=="KSS_PROJECTION_INFERENCE"

* estat split calls fevc_split, a development tool that fevc.pkg does not
* ship. With the tool on the adopath the subcommand parses its own options.
* Without it, as after an installation of the package, it stops with rc 199
* and a message of its own before it parses any. rc 199 alone is also what
* Stata gives for a command it does not find, so the message is read. For
* this check the adopath is Stata's own folder alone: no other folder, the
* working directory included, can then supply fevc_split.ado, and fevc_estat
* is in memory.
quietly fevc log_wage, `common' inference(split)
capture which fevc_split
if !_rc {
    capture estat split, time(no_such_variable)
    assert _rc==111
}
local caller_adopath `"$S_ADO"'
local caller_linesize = c(linesize)
global S_ADO "BASE"
set linesize 120
capture which fevc_split
assert _rc
tempfile refusal
foreach request in "estat split" "estat split, time(no_such_variable)" {
    quietly log using `"`refusal'"', text replace name(_split_refusal)
    capture noisily `request'
    local rc = _rc
    quietly log close _split_refusal
    assert `rc'==199
    _split_note_shown `"`refusal'"' "estat split is a development tool that is not part of the installed package;"
    _split_note_shown `"`refusal'"' "inference(split) reports split-sample standard errors"
}
set linesize `caller_linesize'
global S_ADO `"`caller_adopath'"'

* The interval rule on a fixed leading table, without a plugin. Under
* split-sample standard errors (the call with the inputs of the share) a
* search that stopped at its cap without converging gives no q = 1 interval:
* the component keeps the normal interval and has q1_status 6. The share is
* formed from the inputs, not from the reported variance, which is so large
* here that the share would fall below the threshold. The default route
* (the call without inputs) keeps the q = 1 interval of such a search.
tempname split_V split_b split_inputs
matrix __fevc_se_leading = J(4,28,0)
forvalues t = 1/4 {
    matrix __fevc_se_leading[`t',2] = `t'!=1
    matrix __fevc_se_leading[`t',3] = 2
    matrix __fevc_se_leading[`t',5] = 1
    matrix __fevc_se_leading[`t',11] = 3
    matrix __fevc_se_leading[`t',14] = 1
    matrix __fevc_se_leading[`t',26] = -1
    matrix __fevc_se_leading[`t',27] = 4
}
matrix `split_V' = I(4)
matrix `split_b' = J(1,4,1)
matrix `split_inputs' = (J(4,1,1),J(4,1,0),J(4,1,1))
local caller_leading "$VCKSS_SE_LEADING"
global VCKSS_SE_LEADING auto
foreach route in split default {
    matrix __fevc_se_leading_kept = __fevc_se_leading
    if "`route'"=="split" {
        matrix `split_V' = 1000*I(4)
        fevc__residual_se_post regime_decide `split_V' `split_b' 95 `split_inputs'
        assert reldif(__fevc_se_intervals[2,2],sqrt(1000))<1e-12
        assert reldif(__fevc_se_intervals[2,10],34)<1e-12
        matrix `split_V' = I(4)
    }
    else fevc__residual_se_post regime_decide `split_V' `split_b' 95
    matrix __fevc_split_rule = __fevc_se_intervals
    assert __fevc_split_rule[2,7]==1 & __fevc_split_rule[2,16]==0
    assert __fevc_split_rule[3,7]==1 & __fevc_split_rule[3,16]==0
    if "`route'"=="split" {
        assert __fevc_split_rule[1,7]==0 & __fevc_split_rule[1,16]==6
        assert missing(__fevc_split_rule[1,5]) & missing(__fevc_split_rule[1,6])
        assert __fevc_split_rule[1,8]==__fevc_split_rule[1,3]
    }
    else {
        assert __fevc_split_rule[1,7]==1 & __fevc_split_rule[1,16]==0
        assert __fevc_split_rule[1,8]==__fevc_split_rule[1,5]
    }
    assert __fevc_split_rule[4,7]==0 & __fevc_split_rule[4,8]==__fevc_split_rule[4,3]
    fevc__residual_se_post regime_clear
    matrix __fevc_se_leading = __fevc_se_leading_kept
}
* The variance of the sum keeps the normal interval whatever its lead share,
* here 34, and also where its variance estimate was replaced.
foreach replaced in 0 1 {
    matrix __fevc_se_leading_kept = __fevc_se_leading
    matrix `split_inputs' = (J(4,1,1),J(4,1,`replaced'),J(4,1,1))
    fevc__residual_se_post regime_decide `split_V' `split_b' 95 `split_inputs'
    assert __fevc_se_intervals[4,10]>1 & __fevc_se_intervals[4,7]==0
    assert __fevc_se_intervals[4,8]==__fevc_se_intervals[4,3]
    assert __fevc_se_intervals[3,7]==1
    fevc__residual_se_post regime_clear
    matrix __fevc_se_leading = __fevc_se_leading_kept
}
matrix drop __fevc_se_leading __fevc_se_leading_kept __fevc_split_rule
global VCKSS_SE_LEADING "`caller_leading'"

* A direction that is not the leading one. Twelve movers between six firms, the
* second six the mirror image of the first: the search for the worker variance
* stops at an eigenvalue 0.81 of the largest. The second search finds a larger
* one, so the component has q1_status 8 and keeps the normal interval.
if `native' {
    preserve
    clear
    input long worker_id firm1 firm2
    1 1 3
    2 4 6
    3 3 1
    4 6 4
    5 3 2
    6 6 5
    7 2 1
    8 5 4
    9 3 4
    10 6 1
    11 2 5
    12 5 2
    end
    quietly reshape long firm, i(worker_id) j(year)
    set seed 3
    generate double log_wage = rnormal()
    quietly fevc log_wage, worker(worker_id) firm(firm) inference(split) nodisplay
    assert "`e(inference)'"=="split"
    tempname table lead
    matrix `table' = e(inference_intervals)
    matrix `lead' = e(inference_leading)
    assert `lead'[1,1]==8 & `lead'[1,2]==1 & `table'[1,16]==8
    assert `table'[1,7]==0 & missing(`table'[1,5]) & missing(`table'[1,6])
    assert `table'[1,8]==`table'[1,3] & `lead'[3,1]==0
    tempname steps
    scalar `steps' = `lead'[1,3]+`lead'[2,3]+`lead'[3,3]+`lead'[4,3]
    assert e(inference_leading_steps)==`steps'
    * The searches run beside each other, and the second one has made steps by then that nothing
    * takes. The receipts reconcile, with 16 threads and one, and the numbers agree.
    foreach preconditioner in auto cmg {
        foreach threads in 16 1 {
            quietly fevc log_wage, worker(worker_id) firm(firm) inference(split) ///
                preconditioner(`preconditioner') nativethreads(`threads') nodisplay
            assert "`e(inference)'"=="split" & `"`e(inference_auto_reason)'"'==""
            if `threads'==16 matrix `table' = e(inference_intervals)
            else assert mreldif(e(inference_intervals),`table')==0
        }
    }
    restore
}

* A weakly connected network: a ring of firms with one mover between
* neighbours. The variances of the worker and the firm variance are thousands
* of times that of the sum, in which they cancel, and the matrix of the four
* adds up to the rounding of its largest entries. The command took this for a
* failure and reported point estimates with a return code.
if `native' {
    preserve
    clear
    set seed 1
    quietly set obs 400
    generate long worker_id = _n
    quietly expand 2
    bysort worker_id: generate byte year = _n
    generate long firm_id = 1+mod(worker_id-1+(year==2),400)
    generate double log_wage = rnormal()+rnormal()*(year==2)
    foreach geometry in "" "exact_limit(2)" {
        quietly fevc log_wage, worker(worker_id) firm(firm_id) inference(split) ///
            nodisplay `geometry'
        assert "`e(inference)'"=="split" & `"`e(inference_auto_reason)'"'==""
        assert e(inference_computed_targets)==4
    }
    * Results that do fail the check: point estimates, and the reason in words
    * in place of a return code. The program stands in for the one that
    * fetches the results.
    capture program drop fevc__rust_component_fetch
    program define fevc__rust_component_fetch
        quietly fevc__post_failure "INFERENCE_RESULT_REFUSED" "the results do not add up"
        exit 498
    end
    tempfile notes
    set linesize 120
    quietly log using `"`notes'"', text replace name(_split_notes)
    capture noisily fevc log_wage, worker(worker_id) firm(firm_id) inference(split)
    local rc = _rc
    quietly log close _split_notes
    set linesize `caller_linesize'
    program drop fevc__rust_component_fetch
    assert `rc'==0 & "`e(status)'"!="WITHHELD"
    assert `"`e(inference_auto_reason)'"'== ///
        "the calculation that carried them stopped (the results do not add up)"
    _split_note_shown `"`notes'"' "Note: the run with standard errors stopped (the results do not add up)."
    _split_note_absent `"`notes'"' "return code 498"
    quietly fevc_rust snapshot
    assert r(state)==0 & r(handle)==0
    restore
    * Stayers with very many records: the sums over them round by more than the
    * solver allowed, and the default options stopped.
    preserve
    clear
    set seed 20261222
    quietly set obs 110
    generate long worker_id = _n
    generate byte mover = worker_id<=70
    quietly expand cond(mover,4,1000)
    bysort worker_id: generate int year = _n
    generate long firm_id = 1+mod(worker_id,12)
    quietly replace firm_id = 1+mod(worker_id+1+mod(floor(worker_id/12),5),12) if mover & year>2
    generate double log_wage = .05*firm_id+.1*mod(worker_id,7)+.4*rnormal()
    foreach treatment in "" "stayernoise(independent)" "algorithm(exact)" {
        quietly fevc log_wage, worker(worker_id) firm(firm_id) inference(split) ///
            nodisplay `treatment'
        assert "`e(inference)'"=="split" & `"`e(inference_auto_reason)'"'==""
        assert e(inference_computed_targets)==4
    }
    restore
    * Components without a variance estimate. Where all workers are at the same
    * two firms the covariance is zero by design. Where all movers' wages stay
    * the same nothing is left to rest the variance estimate of the firm variance
    * and of the covariance on. The others keep their standard errors, and every
    * estimate is that of a run without. The second panel stopped with a return code
    * without standard errors as well: the numerical error of these two
    * components is zero up to rounding, whose sign the check of it did not allow
    * for.
    foreach panel in balanced still {
        preserve
        clear
        set seed 1
        quietly set obs 100
        generate long worker_id = cond("`panel'"=="balanced" | _n<=60,ceil(_n/2),100+ceil((_n-60)/20))
        generate byte firm_id = cond(worker_id<=100,1+mod(_n,2),worker_id-100)
        generate double log_wage = rnormal()
        if "`panel'"=="still" quietly replace log_wage = mod(worker_id-1,2)-.5+ ///
            cond(worker_id>100,2*(worker_id-101)-1-mod(worker_id-1,2)+mod(_n,2),0)
        local withheld = cond("`panel'"=="balanced","3","2 3")
        tempname b point ci table variances combined
        foreach other in none model {
            quietly fevc log_wage, worker(worker_id) firm(firm_id) backend(rust) algorithm(jla) ///
                inference(`other') nodisplay
            if "`other'"=="none" matrix `b' = e(b)
            matrix `point' = e(b)
            assert mreldif(`point',`b')<1e-10 & "`e(status)'"!="WITHHELD"
        }
        * The compressed engine returns the estimates of both panels. It takes
        * movers alone, a fixed batch width and the diagonal preconditioner, and
        * refuses every other request on any panel.
        quietly fevc log_wage, worker(worker_id) firm(firm_id) backend(rust) algorithm(jla) ///
            inference(none) nodisplay engine(compressed) stayers(movers) preconditioner(diagonal) batch(3)
        matrix `point' = e(b)
        assert "`e(backend_selected)'"=="rust" & !missing(`point'[1,1])
        * With exact ratios, and with projected ones, whose noise the kernel of the
        * covariance holds on the first panel: it is no variance of the estimate.
        foreach ratios in "" "exact_limit(2)" {
            set linesize 120
            quietly log using `"`notes'"', text replace name(_split_notes)
            fevc log_wage, worker(worker_id) firm(firm_id) backend(rust) algorithm(jla) ///
                inference(split) combinations(0 0 1 \ 1 -1 0) sensitivity `ratios'
            quietly log close _split_notes
            set linesize `caller_linesize'
            assert "`e(inference)'"=="split" & `"`e(inference_auto_reason)'"'==""
            matrix `point' = e(b)
            assert mreldif(`point',`b')<1e-10 & e(inference_joint_posted)==0
            assert e(inference_computed_targets)==4-`: word count `withheld''
            assert el(e(split_panel_design),1,23)==("`ratios'"=="")
            matrix `ci' = e(component_inference)
            matrix `table' = e(inference_intervals)
            matrix `variances' = e(split_panel)
            matrix `combined' = e(combinations)
            forvalues t = 1/4 {
                local none : list t in withheld
                assert missing(`ci'[`t',2])==`none' & missing(`table'[`t',7])==`none'
                assert (`variances'[`t',1]==0 & `table'[`t',16]==1)==`none'
            }
            assert !missing(`combined'[1,4]) & missing(`combined'[1,5]) & `combined'[2,5]>0
            local reason "no standard error; in this network or with these outcomes"
            _split_note_shown `"`notes'"' "Worker-firm cov.: `reason'"
            if "`panel'"=="still" _split_note_shown `"`notes'"' "Firm variance: `reason'"
            else _split_note_absent `"`notes'"' "Firm variance: `reason'"
            estat inference
        }
        restore
    }
    * The largest squared weight of an independent unit in the leading direction
    * (max_weight_sq): thirty movers between two firms and two stayers with twenty
    * observations, each with 0.30 of the squared weights for the worker variance.
    * It was that of one observation, 0.015, also where a stayer is one block. With
    * more than 0.1 in a match and the q = 1 interval a line names the matches.
    preserve
    clear
    set seed 3
    quietly set obs 100
    generate long worker_id = cond(_n<=60,ceil(_n/2),100+ceil((_n-60)/20))
    generate byte firm_id = cond(worker_id<=100,1+mod(_n,2),worker_id-100)
    generate double log_wage = rnormal()
    foreach treatment in bound independent {
        quietly fevc log_wage, worker(worker_id) firm(firm_id) inference(split) stayernoise(`treatment') nodisplay
        matrix `table' = e(inference_intervals)
        assert abs(`table'[1,14]-cond("`treatment'"=="bound",.3,.015))<1e-3
        assert abs(`table'[2,14]-1/60)<1e-3 & el(e(inference_leading),1,9)==`table'[1,14]
    }
    * Two groups of three firms that three workers join.
    clear
    quietly set obs 166
    generate long worker_id = ceil(_n/2)
    generate byte firm_id = 1+mod(worker_id+mod(_n,2),3)+3*(worker_id>40)
    quietly replace firm_id = worker_id-80+3*mod(_n,2) if worker_id>80
    generate double log_wage = rnormal()+3*(firm_id>3)
    set linesize 120
    quietly log using `"`notes'"', text replace name(_split_notes)
    fevc log_wage, worker(worker_id) firm(firm_id) inference(split)
    estat inference
    quietly log close _split_notes
    set linesize `caller_linesize'
    matrix `table' = e(inference_intervals)
    local weighty 0
    forvalues t = 1/4 {
        if `table'[`t',7]==1 & `table'[`t',14]>.1 local weighty 1
    }
    assert `weighty'==1
    _split_note_shown `"`notes'"' "Warning: a q = 1 direction rests on few matches or stayers; see estat inference."
    _split_note_shown `"`notes'"' "few matches or stayers (one mover's match, or one stayer, has more than 0.1 of"
    restore
}

macro drop SPLIT_SAME_STATUS SPLIT_SAME_MODEL
global FEVC_DEFAULT_INFERENCE "`caller_setting'"
display "PASS test_split_inference.do native=`native'"
