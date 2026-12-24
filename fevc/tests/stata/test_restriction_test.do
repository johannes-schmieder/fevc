* fevc_test: the test of many linear restrictions on the firm effects. With a
* plugin that carries it: the statistic, the rank, the terms and the counts
* against numbers of the dense reference (tools/split_inference/
* restriction_panel.py), with groups of workers and classes of firms and with
* and without controls; the variance on a panel where every prediction is the
* only one; string identifiers, if and in, the order of the data and the
* number of threads; projections against their reported error; the stored
* results and the marked sample, with e() left as it was; and every refusal
* with its return code. Without such a plugin: return code 199 and a message.
* Arguments: the package folder, and optionally a folder with a development
* plugin, which is then found first.
version 15.0
clear all
set more off
set varabbrev off
args pkgroot plugindir
if `"`pkgroot'"'=="" local pkgroot `"`c(pwd)'/fevc"'
adopath ++ `"`pkgroot'"'
if `"`plugindir'"'!="" adopath ++ `"`plugindir'"'

* 120 workers with two or three matches at eight firms and 30 at one firm.
set obs 150
generate int w = _n
generate byte third = w<=120 & mod(w,5)==0
expand cond(w<=120,2+mod(w,3)+third,3)
bysort w: generate byte t = _n
generate byte first = t<=1+mod(w,3)
generate byte f = 1+mod(w,8) if w>120 | first
replace f = 1+mod(w+1+mod(floor(w/8),3),8) if w<=120 & t==2+mod(w,3)
replace f = 1+mod(w+4,8) if w<=120 & t==3+mod(w,3)
generate byte g = mod(floor(w/2),2)
generate byte c = floor((f-1)/2)
sort w t
generate double y = .1*f+.05*mod(w,7)+.3*sin(17*_n)+.02*t
generate double x = cos(5*_n)
assert _N==474
local id worker(w) firm(f)

capture noisily fevc_test y, `id' equalgroups(g)
if _rc==199 {
    di as result "PASS test_restriction_test.do native=0"
    exit
}
assert _rc==0

program define _near
    args found expected tolerance
    if "`tolerance'"=="" local tolerance 1e-9
    if reldif(`found',`expected')>=`tolerance' {
        di as error "found " %21.0g `found' ", expected " %21.0g `expected'
        exit 9
    }
end

* The dense reference on the same panel. The variance is not compared: the
* reference takes other predictions than the native search where several are
* as short.
assert r(r)==7 & r(N)==384 & r(N_workers)==120 & r(N_stayers)==0 & r(exact)==1
assert r(N_firms)==8 & r(firms_common)==8 & r(firms_only)==0 & r(N_groups)==2
_near r(theta) -.0375897773829869
_near r(gain) .187147322830578
_near r(correction) .0643251092159266
assert r(theta_error)==0 & r(variance_error)==0 & abs(r(trace_error))<1e-9
assert r(se)>0 & reldif(r(se)^2,r(variance))<1e-14
assert reldif(r(z),r(theta)/r(se))<1e-14 & reldif(r(p),normal(-r(z)))<1e-14
matrix V = r(variance_terms)
if r(replaced)==0 _near r(variance) V[1,8]
if r(replaced)==1 _near r(variance) V[1,1]+V[1,2]+V[1,3]+V[1,4]
_near V[1,8] V[1,1]+V[1,2]+V[1,3]+V[1,4]-2*(V[1,5]+V[1,6]+V[1,7]) 1e-7
assert "`r(hypothesis)'"=="equalgroups" & "`r(code)'"=="g" & "`r(pairrule)'"=="made"
assert "`r(withheld)'"=="" & "`r(cmd)'"=="fevc_test" & "`r(depvar)'"=="y"
local theta = r(theta)
local variance = r(variance)

* Controls in both models bring the stayers in, each as one block.
fevc_test y, `id' equalgroups(g) controls(x i.t) generate(smp)
assert r(r)==7 & r(N)==474 & r(N_workers)==150 & r(N_stayers)==30
_near r(theta) -.0377936085928949
_near r(gain) .186417573171308
assert "`r(controls)'"=="x i.t"
* Few workers have a fifth observation, and one of them holds more than a tenth
* of its dummy. The fitted coefficients do not lower the variance: it stays.
assert inrange(r(control_share),.1,.2) & r(design_ratio)>1 & r(design_error)<=.02
assert r(se)==r(se_unadjusted) & r(design_draws)>=16
quietly count if smp
assert r(N)==474
drop smp

fevc_test y, `id' equalwithin(c) pairrule(kss)
assert r(r)==4 & r(N_classes)==4 & "`r(hypothesis)'"=="equalwithin" & "`r(pairrule)'"=="kss"
_near r(theta) .148579928305605
_near r(largest_gain) .0557683264279 1e-8
fevc_test y, `id' equalwithin(c) controls(x i.t)
_near r(theta) .153242809986868
* No worker has much of a direction of this control: no simulation.
fevc_test y, `id' equalwithin(c) controls(x)
assert r(control_share)>0 & r(control_share)<.1
assert missing(r(design_ratio)) & r(design_draws)==0 & r(se)==r(se_unadjusted)

* The result does not depend on the order of the data, the threads, the type
* of the identifiers or, on a panel of this size, the seed.
* The predictions of a unit follow the order of the identifiers, which these
* strings keep.
generate str8 sw = "w"+string(w,"%03.0f")
generate str8 sg = cond(g,"b","a")
generate double order = mod(_n*101,479)
sort order
fevc_test y, worker(sw) firm(f) equalgroups(sg) seed(77)
assert reldif(r(theta),`theta')<1e-12 & reldif(r(variance),`variance')<1e-9
assert order[1]<=order[2] & order[_N-1]<=order[_N]
fevc_test y, `id' equalgroups(g) nativethreads(1)
assert reldif(r(theta),`theta')<1e-14 & reldif(r(variance),`variance')<1e-14
sort w t

* if and in, and observations with a missing group.
generate byte g2 = g if w!=2
fevc_test y, `id' equalgroups(g2)
scalar without = r(theta)
fevc_test y if w!=2, `id' equalgroups(g) generate(smp)
assert r(theta)==scalar(without) & reldif(r(theta),`theta')>1e-6
quietly count if smp & w==2
assert r(N)==0
drop smp

* Refusals.
capture noisily fevc_test y, `id'
assert _rc==198
capture noisily fevc_test y, `id' equalgroups(g) equalwithin(c)
assert _rc==198
capture noisily fevc_test y, `id' equalgroups(g) pairrule(none)
assert _rc==198
capture noisily fevc_test y, `id' equalgroups(g) probes(3)
assert _rc==198
capture noisily fevc_test y, `id' equalgroups(g) inferencedraws(1)
assert _rc==198
capture noisily fevc_test y, `id' equalgroups(g) seed(0)
assert _rc==198
capture noisily fevc_test y [fw=t], `id' equalgroups(g)
assert _rc==101
capture noisily fevc_test y, `id' equalgroups(g) generate(y)
assert _rc==110
capture noisily fevc_test y if y>1e9, `id' equalgroups(g)
assert _rc==2000
capture noisily fevc_test y, `id' equalgroups(t)
assert _rc==459
capture noisily fevc_test y, `id' equalwithin(g)
assert _rc==459
generate byte one = 1
capture noisily fevc_test y, `id' equalgroups(one)
assert _rc==459
capture noisily fevc_test y, `id' equalwithin(f)
assert _rc==459
capture noisily fevc_test y if g==0 | w==2, `id' equalgroups(g)
assert _rc==459
* Constant within firm and group: it takes the place of a restriction. With a
* little noise the rank is not determined.
generate double own = sin(3*f+7*g)
fevc_test y, `id' equalgroups(g) controls(own)
assert r(r)==6
generate double nearly = own+1e-5*x
capture noisily fevc_test y, `id' equalgroups(g) controls(nearly)
assert _rc==459
* A control for one match of a mover: the other matches do not predict it.
generate byte dummy = w==4 & t==1
capture noisily fevc_test y, `id' equalgroups(g) controls(dummy)
assert _rc==459
* A control that varies within one stayer only.
generate double alone = cond(w==130,t^2,0)
capture noisily fevc_test y, `id' equalgroups(g) controls(alone)
assert _rc==459

* One worker for every pair of three firms and group: every prediction is the
* only one, and both pair rules give the variance of the reference.
clear
set obs 6
generate byte w = _n
expand 2+mod(w,2)
bysort w: generate byte t = _n
generate byte last = t==2+mod(w,2)
generate byte k = mod(w-1,3)
generate byte f = cond(last,cond(k==0,2,3),cond(k==1,2,1))
generate byte g = w>3
sort w t
generate double y = .1*f+.3*sin(17*_n)
foreach rule in made kss {
    fevc_test y, worker(w) firm(f) equalgroups(g) pairrule(`rule')
    assert r(r)==2 & r(one_prediction)==1 & r(N_units)==6 & r(replaced)==0
    _near r(theta) -.0264543723204689
    _near r(variance) .0537826161322878
    _near r(largest_gain) .350649350649 1e-8
    matrix V = r(variance_terms)
    _near V[1,9] .0547790030190724
}
* No noise at all: what is left is rounding, and there is no test.
generate double flat = f
fevc_test flat, worker(w) firm(f) equalgroups(g)
assert abs(r(theta))<1e-14
assert missing(r(z)) & missing(r(p)) & r(se)<1000*r(rounding)
assert "`r(withheld)'"=="the standard error is within the rounding error of the statistic"
* The same at any level, and with a control.
quietly replace flat = f/3+1e7/7
fevc_test flat, worker(w) firm(f) equalgroups(g)
assert missing(r(z)) & missing(r(p)) & "`r(withheld)'"!=""
quietly replace flat = f/3+mod(_n,2)/7
generate byte odd = mod(_n,2)
fevc_test flat, worker(w) firm(f) equalgroups(g) controls(odd)
assert missing(r(z)) & missing(r(p)) & "`r(withheld)'"!=""
* A constant has no variance at all.
quietly replace flat = 1
fevc_test flat, worker(w) firm(f) equalgroups(g)
assert missing(r(z)) & "`r(withheld)'"=="no estimate of the variance is positive"
* And noise of a thousandth of the firm effects is enough for a test.
quietly replace flat = f+.001*y
fevc_test flat, worker(w) firm(f) equalgroups(g)
assert r(z)<. & r(p)<. & "`r(withheld)'"=="" & r(se)>1e6*r(rounding)

* Four movers from a hub to each of ten firms and a control for every firm,
* which rests on them alone: one worker has a quarter of a direction, and the
* estimate with fitted coefficients is far too small. It is divided by the
* design ratio, which does not move with the seed.
clear
set obs 40
generate byte w = _n
expand 2
bysort w: generate byte t = _n
generate byte k = 1+floor((w-1)/4)
generate byte f = cond(t==1,1,1+k)
generate byte one = 1
generate double y = .2*w+.3*sin(17*_n)
forvalues j = 1/10 {
    generate double z`j' = (k==`j' & t==2)*cond(mod(w-1,4)<2,1,-1)
}
* The ratio depends on the choice of the predictions: it is that of the average.
fevc_test y, worker(w) firm(f) equalwithin(one) controls(z1-z10) predictionsets(8)
assert r(prediction_sets)==8 & r(design_ratio)<.95 & r(design_error)<.05
scalar average = r(design_ratio)
* Every choice has its own replacement: the variance is above the estimate where
* the estimate of some choice is not positive, and is the estimate otherwise.
assert (r(replaced)>0)==(r(replaced_sets)>0) & inrange(r(replaced_sets),0,8)
matrix V = r(variance_terms)
if r(replaced_sets) assert r(se_unadjusted)^2>V[1,8]
else _near r(se_unadjusted)^2 V[1,8]
fevc_test y, worker(w) firm(f) equalwithin(one) controls(z1-z10)
assert r(r)==10 & abs(r(control_share)-.25)<1e-9
assert r(design_ratio)<.8 & r(design_ratio)>.3 & r(design_error)<.05
assert r(prediction_sets)==1 & average>r(design_ratio)+.05
assert inrange(r(design_draws),16,1024) & "`r(withheld)'"==""
_near r(se) r(se_unadjusted)/sqrt(r(design_ratio)) 1e-12
_near r(z) r(theta)/r(se) 1e-12
scalar ratio = r(design_ratio)
fevc_test y, worker(w) firm(f) equalwithin(one) controls(z1-z10) seed(5)
assert r(design_ratio)==ratio

* A ring of 2,100 firms with one mover between neighbours: the only prediction
* of a move is the rest of the ring, which is more than the plan allows.
clear
set obs 2100
generate int w = _n
expand 2
bysort w: generate byte t = _n
generate int f = 1+mod(w-1+(t==2),2100)
generate byte c = mod(f,20)
generate double y = sin(17*_n)
capture noisily fevc_test y, worker(w) firm(f) equalwithin(c)
assert _rc==498

* predictionsets() averages the variance over choices of the prediction sets;
* without it there is one. The statistic does not depend on them, the threads
* and the seed of the test do not change them, and one choice does not depend
* on the seed of the others.
fevc, simulate_data(ex2) clear
generate byte g = mod(worker_id,2)
local id worker(worker_id) firm(firm_id)
fevc_test log_wage, `id' equalgroups(g)
assert r(prediction_sets)==1 & r(choice_spread)==0 & r(replaced_sets)==(r(replaced)>0)
scalar one = r(variance)
fevc_test log_wage, `id' equalgroups(g) predictionsets(8)
assert r(exact)==1 & r(prediction_sets)==8 & r(prediction_seed)==1 & r(choice_spread)>0
scalar theta = r(theta)
scalar variance = r(variance)
fevc_test log_wage, `id' equalgroups(g) predictionsets(8) seed(3) nativethreads(1)
assert r(theta)==theta & r(variance)==variance
fevc_test log_wage, `id' equalgroups(g) predictionsets(8) predictionseed(2)
assert r(theta)==theta & r(variance)!=variance & r(prediction_seed)==2
assert variance!=one
fevc_test log_wage, `id' equalgroups(g) predictionsets(1) predictionseed(9)
assert r(variance)==one
foreach bad in predictionsets(0) predictionsets(17) predictionsets(1.5) predictionsets(x) predictionseed(-1) {
    capture fevc_test log_wage, `id' equalgroups(g) `bad'
    assert _rc==198
}

* A larger panel, with projections. Two seeds differ by about the error that
* the command reports, and e() stays.
fevc, simulate_data(ex1) clear
generate byte g = mod(worker_id,2)
generate double sparse = log_wage
fevc sparse, worker(worker_id) firm(firm_id) inference(none) nodisplay
matrix before = e(b)
local id worker(worker_id) firm(firm_id)
fevc_test sparse, `id' equalgroups(g)
assert r(exact)==0 & r(r)==r(firms_common)-1 & r(probes)==200 & r(draws)==64
assert r(theta_error)>0 & r(theta_error)<.2*r(se)
assert r(variance_error)>0 & r(variance_error)<.2*r(variance)
assert abs(r(z))<4 & r(largest_share)<.1 & r(seconds)>0
matrix E = r(variance_errors)
_near r(variance_error) sqrt(E[1,1]^2+E[1,2]^2+E[1,3]^2+E[1,4]^2)
foreach s in theta theta_error variance variance_error r {
    scalar a_`s' = r(`s')
}
fevc_test sparse, `id' equalgroups(g) seed(4711)
assert r(r)==a_r & r(theta)!=a_theta
assert abs(r(theta)-a_theta)<6*a_theta_error
assert abs(r(variance)-a_variance)<6*a_variance_error
fevc_test sparse, `id' equalgroups(g) nativethreads(1)
assert r(theta)==a_theta & r(variance)==a_variance
* A control for one match of a mover: with projections as on a small panel, a
* deletion that the control makes impossible is refused with every seed. With
* a second match in the control it is possible, and the few units of which the
* control takes much have exact ratios.
fevc_test sparse, `id' equalgroups(g) generate(smp)
egen byte tag = tag(worker_id firm_id) if smp
bysort worker_id (firm_id): egen byte matches = total(tag)
egen long match = group(worker_id firm_id) if smp & matches>=2
quietly summarize match
local last = r(max)
generate byte one = match==1
generate byte two = match==1 | match==`last'
foreach seed in 1 2 3 4 {
    capture noisily fevc_test sparse, `id' equalgroups(g) controls(one) seed(`seed')
    assert _rc==459
    fevc_test sparse, `id' equalgroups(g) controls(two) seed(`seed')
    assert r(exact)==0 & r(exact_ratios)<=4 & r(theta)<.
}
drop smp tag matches match one two
matrix after = e(b)
assert "`e(cmd)'"=="fevc" & mreldif(before,after)==0
* Far from the hypothesis.
quietly replace sparse = sparse+g*mod(firm_id,7)
fevc_test sparse, `id' equalgroups(g)
assert r(z)>5 & r(p)<1e-6

di as result "PASS test_restriction_test.do native=1"
