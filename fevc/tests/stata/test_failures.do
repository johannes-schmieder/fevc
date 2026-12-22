version 15.0

preserve
clear
input double(y worker firm match)
1 1 1 10
2 1 2 11
3 2 1 20
4 2 2 21
5 3 1 30
6 3 2 31
end

capture noisily fevc y, worker(worker) firm(firm)          ///
    unsupported_option nodisplay
assert _rc == 198
assert "`e(status)'" == "WITHHELD"
assert "`e(withholding_status)'" == "INVALID_INPUT"
assert strtrim(`"`e(withholding_detail)'"') != ""
assert strtrim(`"`e(withholding_reason)'"') != ""
assert strtrim(`"`e(withholding_suggestion)'"') != ""

replace match = 10 in 3
capture noisily fevc y, worker(worker) firm(firm) deletion(match) ///
    deletionid(match) algorithm(exact) nodisplay
assert _rc == 198
assert "`e(status)'" == "WITHHELD"
assert "`e(withholding_status)'" == "CROSS_COORDINATE_MATCH"
assert strtrim(`"`e(withholding_detail)'"') != ""
assert strtrim(`"`e(withholding_reason)'"') != ""
assert strtrim(`"`e(withholding_suggestion)'"') != ""

replace match = 20 in 3
replace y = . in 1
capture noisily fevc y, worker(worker) firm(firm) deletion(match) ///
    deletionid(match) algorithm(exact) nodisplay
assert _rc == 459
assert "`e(withholding_status)'" == "MATCH_INPUT_MISSING"
restore

preserve
clear
input double(y worker firm match frequency target)
1.0 1 1 11 1 1
1.1 1 1 11 1 1
1.2 1 2 12 1 1
1.3 1 2 12 1 1
1.4 2 1 21 1 1
1.5 2 1 21 1 1
1.6 2 2 22 1 1
1.7 2 2 22 1 1
end

replace frequency = 1.5 in 1
capture noisily fevc y [fw=frequency], worker(worker) firm(firm) ///
    deletion(observation) algorithm(exact) nodisplay
assert _rc == 198
assert "`e(withholding_status)'" == "INVALID_FREQUENCY"
replace frequency = . in 1
capture noisily fevc y [fw=frequency], worker(worker) firm(firm) ///
    deletion(observation) algorithm(exact) nodisplay
assert _rc == 198
assert "`e(withholding_status)'" == "INVALID_FREQUENCY"
replace frequency = 1 in 1

replace target = -1 in 1
capture noisily fevc y, worker(worker) firm(firm) ///
    deletion(observation) targetweight(target) algorithm(exact) nodisplay
assert _rc == 198
assert "`e(withholding_status)'" == "INVALID_TARGET_WEIGHT"
replace target = . in 1
capture noisily fevc y, worker(worker) firm(firm) ///
    deletion(observation) targetweight(target) algorithm(exact) nodisplay
assert _rc == 198
assert "`e(withholding_status)'" == "INVALID_TARGET_WEIGHT"
replace target = 0
capture noisily fevc y, worker(worker) firm(firm) ///
    deletion(observation) targetweight(target) algorithm(exact) nodisplay
assert _rc == 198
assert "`e(withholding_status)'" == "INVALID_TARGET_WEIGHT"
replace target = 1

capture noisily fevc y, worker(worker) firm(firm) ///
    deletion(observation) deletionid(match) algorithm(exact) nodisplay
assert _rc == 198
assert "`e(withholding_status)'" == "UNSUPPORTED_DELETION_ID"

capture noisily fevc y, worker(worker) firm(firm) deletion(match) ///
    deletionid(match) algorithm(exact) exact_limit(2) nodisplay
assert _rc == 198
assert "`e(withholding_status)'" == "EXACT_SIZE_LIMIT"

capture noisily fevc y, worker(worker) firm(firm) deletion(match) ///
    deletionid(match) algorithm(exact) blocksize_limit(1) nodisplay
assert _rc == 198
assert "`e(withholding_status)'" == "BLOCK_SIZE_LIMIT"

generate byte constant = 1
capture noisily fevc y constant, worker(worker) firm(firm) ///
    deletion(observation) algorithm(jla) probes(5) nodisplay
assert _rc == 498
assert "`e(withholding_status)'" == "SINGULAR_NUISANCE_BLOCK"

// An explicitly supplied zero regressor is a singular model column.  It is
// not an omitted factor base and must never be silently discarded.  Exercise
// both deletion conventions, both nuisance conventions, and every dispatcher
// route because the API-10 defect occurred before all backend rank gates.
generate byte explicit_zero = 0
foreach deletion_mode in observation match {
    local deletion_options "deletion(`deletion_mode')"
    if "`deletion_mode'" == "match" {
        local deletion_options "`deletion_options' deletionid(match)"
    }
    foreach nuisance_mode in joint fixedoffset {
        capture noisily fevc y explicit_zero, worker(worker) firm(firm) ///
            `deletion_options' nuisance(`nuisance_mode') ///
            algorithm(exact) nodisplay
        assert _rc == 498
        assert "`e(withholding_status)'" == "SINGULAR_INFORMATION"

        capture noisily fevc y explicit_zero, worker(worker) firm(firm) ///
            `deletion_options' nuisance(`nuisance_mode') ///
            algorithm(jla) probes(5) nodisplay
        assert _rc == 498
        assert "`e(withholding_status)'" == "SINGULAR_NUISANCE_BLOCK"

        capture noisily fevc y explicit_zero, worker(worker) firm(firm) ///
            `deletion_options' nuisance(`nuisance_mode') ///
            algorithm(auto) exact_limit(100) nodisplay
        assert _rc == 498
        assert "`e(withholding_status)'" == "SINGULAR_INFORMATION"

        capture noisily fevc y explicit_zero, worker(worker) firm(firm) ///
            `deletion_options' nuisance(`nuisance_mode') ///
            algorithm(auto) exact_limit(2) probes(5) nodisplay
        assert _rc == 498
        assert "`e(withholding_status)'" == "SINGULAR_NUISANCE_BLOCK"
    }
}

generate double negative_zero = -0
capture noisily fevc y negative_zero, worker(worker) firm(firm) ///
    deletion(match) deletionid(match) algorithm(jla) ///
    nuisance(fixedoffset) probes(5) nodisplay
assert _rc == 498
assert "`e(withholding_status)'" == "SINGULAR_NUISANCE_BLOCK"

generate byte frequency_two = 2
capture noisily fevc y explicit_zero [fw=frequency_two], ///
    worker(worker) firm(firm) deletion(observation) ///
    algorithm(jla) probes(5) nodisplay
assert _rc == 498
assert "`e(withholding_status)'" == "SINGULAR_NUISANCE_BLOCK"

// The same gate must survive an invertible change of a redundant basis that
// exposes an all-zero coordinate.
generate double basis_one = y^2
generate double basis_two = 2*basis_one
generate double transformed_zero = basis_two - 2*basis_one
capture noisily fevc y basis_one transformed_zero, worker(worker) ///
    firm(firm) deletion(observation) algorithm(exact) nodisplay
assert _rc == 498
assert "`e(withholding_status)'" == "SINGULAR_INFORMATION"
capture noisily fevc y basis_one transformed_zero, worker(worker) ///
    firm(firm) deletion(match) deletionid(match) algorithm(jla) ///
    nuisance(fixedoffset) probes(5) nodisplay
assert _rc == 498
assert "`e(withholding_status)'" == "SINGULAR_NUISANCE_BLOCK"

// Every JLA route that materializes literal-copy probe state has an explicit,
// typed allocation boundary before leverage or target probes can allocate.
capture noisily fevc y, worker(worker) firm(firm) ///
    deletion(observation) algorithm(jla) probes(5) ///
    physical_limit(7) nodisplay
assert _rc == 498
assert "`e(withholding_status)'" == "PHYSICAL_COPY_LIMIT"
capture noisily fevc y, worker(worker) firm(firm) ///
    deletion(match) deletionid(match) algorithm(jla) probes(5) ///
    engine(generic) physical_limit(7) nodisplay
assert _rc == 498
assert "`e(withholding_status)'" == "PHYSICAL_COPY_LIMIT"
capture noisily fevc y, worker(worker) firm(firm) ///
    deletion(match) deletionid(match) algorithm(auto) exact_limit(2) ///
    probes(5) engine(generic) physical_limit(7) nodisplay
assert _rc == 498
assert "`e(withholding_status)'" == "PHYSICAL_COPY_LIMIT"

// The API no longer admits the near-unit tolerance used by the API-10
// counterexample; the largest authorized solver tolerance is 1e-4.
capture noisily fevc y, worker(worker) firm(firm) ///
    deletion(observation) algorithm(jla) probes(5) tolerance(.09) nodisplay
assert _rc == 198
assert "`e(withholding_status)'" == "INVALID_TUNING"
restore

// Reviewer N's two-K(2,2) component witness has equal exact component masses
// but order-dependent rounded sums above 2^53.  API 13 rejects the literal
// total before graph ranking in both identifier labelings.
preserve
clear
set obs 8
generate long worker = cond(_n<=4, 1+floor((_n-1)/2), ///
    3+floor((_n-5)/2))
generate long firm = cond(_n<=4, 1+mod(_n-1,2), ///
    3+mod(_n-5,2))
generate double y = _n
generate double frequency = 2^52-20
replace frequency = 2^52-19 in 3/6
generate long worker_relabel = worker
replace worker_relabel = 3-worker in 1/4
replace worker_relabel = 7-worker in 5/8

capture noisily fevc y [fw=frequency], worker(worker) firm(firm) ///
    deletion(match) algorithm(exact) nodisplay
assert _rc == 498
assert "`e(withholding_status)'" == "PHYSICAL_TOTAL_LIMIT"
capture noisily fevc y [fw=frequency], worker(worker_relabel) ///
    firm(firm) deletion(match) algorithm(exact) nodisplay
assert _rc == 498
assert "`e(withholding_status)'" == "PHYSICAL_TOTAL_LIMIT"
restore

// Ties across coordinates are valid because the active fixed-seed contract
// uses the observed dense IDs. They no longer trigger an ordering failure.
preserve
clear
input double(y worker firm)
1 1 1
1 1 1
1 1 2
1 1 2
1 2 1
1 2 1
1 2 2
1 2 2
end
fevc y, worker(worker) firm(firm) deletion(observation) ///
    algorithm(exact) nodisplay
assert "`e(status)'" == "KSS_POINT_ESTIMATES_ONLY"
quietly fevc y, worker(worker) firm(firm) ///
    deletion(observation) algorithm(jla) probes(5) seed(1) nodisplay
assert "`e(status)'" == "KSS_POINT_ESTIMATES_ONLY"
assert e(solver_max_residual) <= 1e-9
restore

// Fixed-offset JLA must certify the full nuisance fit independently of its
// approximate FE residualization.  This nonconstant control lies exactly in
// the firm-FE span on a six-cycle; target mass distinguishes equal outcomes
// so the probe-order gate does not mask the rank gate.
preserve
clear
input double(worker firm match base target)
1 1 1 1 1
1 2 2 2 2
2 2 3 2 3
2 3 4 0 4
3 3 5 0 5
3 1 6 1 6
end
generate double z = 1e-10*base
generate double y = z
capture noisily fevc y z, worker(worker) firm(firm) ///
    deletion(match) deletionid(match) targetweight(target) ///
    algorithm(exact) nuisance(fixedoffset) nodisplay
assert _rc == 498
assert "`e(status)'" == "WITHHELD"
capture noisily fevc y z, worker(worker) firm(firm) ///
    deletion(match) deletionid(match) targetweight(target) ///
    algorithm(jla) nuisance(fixedoffset) probes(20) seed(7) nodisplay
assert _rc == 498
assert "`e(status)'" == "WITHHELD"
assert inlist("`e(withholding_status)'", "SINGULAR_NUISANCE_BLOCK", ///
    "UNVERIFIED_DELETION_RANK", "CONTROL_SCHUR_RESIDUAL_FAILED")
capture noisily fevc y z, worker(worker) firm(firm) ///
    deletion(observation) targetweight(target) algorithm(jla) ///
    nuisance(fixedoffset) probes(20) seed(7) nodisplay
assert _rc == 498
assert "`e(status)'" == "WITHHELD"
assert inlist("`e(withholding_status)'", "SINGULAR_NUISANCE_BLOCK", ///
    "UNVERIFIED_DELETION_RANK", "CONTROL_SCHUR_RESIDUAL_FAILED")

local delta = 1e-5
replace z = cond(firm==1,2+2*`delta'/3, ///
    cond(firm==2,2-2*`delta'/3,0))
replace y = z
capture noisily fevc y z, worker(worker) firm(firm) ///
    deletion(match) deletionid(match) targetweight(target) ///
    algorithm(exact) nuisance(fixedoffset) nodisplay
assert _rc == 498
assert "`e(status)'" == "WITHHELD"
capture noisily fevc y z, worker(worker) firm(firm) ///
    deletion(match) deletionid(match) targetweight(target) ///
    algorithm(jla) nuisance(fixedoffset) probes(20) seed(7) ///
    tolerance(1e-4) nodisplay
assert _rc == 498
assert "`e(status)'" == "WITHHELD"
assert inlist("`e(withholding_status)'", "SINGULAR_NUISANCE_BLOCK", ///
    "UNVERIFIED_DELETION_RANK", "CONTROL_SCHUR_RESIDUAL_FAILED")
capture noisily fevc y z, worker(worker) firm(firm) ///
    deletion(observation) targetweight(target) algorithm(jla) ///
    nuisance(fixedoffset) probes(20) seed(7) tolerance(1e-4) nodisplay
assert _rc == 498
assert "`e(status)'" == "WITHHELD"
assert inlist("`e(withholding_status)'", "SINGULAR_NUISANCE_BLOCK", ///
    "UNVERIFIED_DELETION_RANK", "CONTROL_SCHUR_RESIDUAL_FAILED")
restore

preserve
clear
set obs 24
generate long worker = floor((_n-1)/4)
generate byte time = mod(_n-1,4)
generate byte firm = .
generate long match = .
local firms 0 0 1 1 0 2 2 1 1 2 3 3 2 3 0 0 3 1 1 2 3 3 2 0
local matches 10 10 11 11 20 21 21 22 30 31 32 32 40 41 42 42 50 51 51 52 60 60 61 62
forvalues row = 1/24 {
    local value : word `row' of `firms'
    quietly replace firm = `value' in `row'
    local value : word `row' of `matches'
    quietly replace match = `value' in `row'
}
generate double y = worker + firm + time/10 + _n/10000
generate byte block_only_control = match == 10
capture noisily fevc y block_only_control, worker(worker) firm(firm) ///
    deletion(match) deletionid(match) algorithm(exact) nodisplay
assert _rc == 498
assert "`e(withholding_status)'" == "NONESTIMABLE_DELETION"

capture noisily fevc y block_only_control, worker(worker) firm(firm) ///
    deletion(match) deletionid(match) algorithm(jla) probes(2) ///
    seed(1) nodisplay
assert _rc == 498
assert "`e(withholding_status)'" == "UNVERIFIED_DELETION_RANK"
restore

// Large cell-constant control components caused cancellation in the old
// cross-product-minus-cell-means scatter. Deleting match 11 makes the control
// exactly collinear with the FE intercept, so both backends must withhold.
preserve
clear
input double(y worker firm match z)
1 1 1 11 0
1 1 1 11 0
1 1 1 11 5120
1 1 2 12 25165824
1 1 2 12 25165824
1 1 3 13 25165824
1 2 1 21 25165824
1 2 2 22 25165824
1 2 3 23 25165824
end
replace y = _n

// The advice names algorithm(exact) after a failure of the projections and
// not after its own.
capture noisily fevc y z, worker(worker) firm(firm) ///
    deletion(match) deletionid(match) algorithm(exact) nodisplay
assert _rc == 498
assert "`e(withholding_status)'" == "NONESTIMABLE_DELETION"
assert strpos(`"`e(withholding_suggestion)'"', "algorithm(exact)") == 0
assert strpos(`"`e(withholding_suggestion)'"', "Inspect collinear") > 0

capture noisily fevc y z, worker(worker) firm(firm) ///
    deletion(match) deletionid(match) algorithm(jla) probes(2) ///
    seed(1) nodisplay
assert _rc == 498
assert "`e(withholding_status)'" == "UNVERIFIED_DELETION_RANK"
assert strpos(`"`e(withholding_suggestion)'"', "try algorithm(exact)") > 0
restore

// An ill-conditioned control basis made both old numerical rank gates accept
// deletion of match 1 even though the deleted joint design has rank four of
// five.  Direct deleted-scatter/information factorizations must reject it.
preserve
clear
input double(y worker firm match z1 z2)
1 1 1 1  11502.278164839073 -31359.35955592377
2 1 1 1 -11502.278164839073  31359.35955592377
3 1 2 2  -482.9683774669384  1317.946194040493
4 1 2 2   482.9683774669384 -1317.946194040493
5 1 2 3  -482.9683774669384  1317.946194040493
6 1 2 3   482.9683774669384 -1317.946194040493
7 1 2 4  -482.9683774669384  1317.946194040493
8 1 2 4   482.9683774669384 -1317.946194040493
9 2 1 5 0 0
10 2 1 5 0 0
11 2 2 6 0 0
12 2 2 6 0 0
end

capture noisily fevc y z1 z2, worker(worker) firm(firm) ///
    deletion(match) deletionid(match) algorithm(exact) nodisplay
assert _rc == 498
assert inlist("`e(withholding_status)'", "NONESTIMABLE_DELETION", ///
    "AMBIGUOUS_CONTROL_BASIS")

capture noisily fevc y z1 z2, worker(worker) firm(firm) ///
    deletion(match) deletionid(match) algorithm(jla) probes(20) ///
    seed(1) nodisplay
assert _rc == 498
assert inlist("`e(withholding_status)'", "UNVERIFIED_DELETION_RANK", ///
    "AMBIGUOUS_CONTROL_BASIS", "SINGULAR_NUISANCE_BLOCK")
restore

preserve
clear
input double(y worker firm)
. 1 1
. 1 2
. 2 1
. 2 2
end
capture noisily fevc y, worker(worker) firm(firm) ///
    deletion(observation) algorithm(exact) nodisplay
assert _rc == 2000
assert "`e(withholding_status)'" == "NO_USABLE_OBSERVATIONS"
restore

* Two failures of the standard-error passes have advice of their own, chosen
* by the phase in the native detail; the same status from another phase
* keeps the general advice.
quietly fevc__failure_guidance "JLA_CONSTRAINT_FAILED" ///
    "JLA_CONSTRAINT_FAILED [repeat_measurement_variance]: the mean leave-out variance product of the fitted units is not positive"
assert strpos(`"`r(reason)'"', "repeat-measurement variance model cannot be fitted") > 0
assert strpos(`"`r(suggestion)'"', "inference(split)") > 0
assert strpos(`"`r(suggestion)'"', "inference(none)") > 0
quietly fevc__failure_guidance "JLA_CONSTRAINT_FAILED" ///
    "JLA_CONSTRAINT_FAILED [generic_jla_constraint]: another cause"
assert strpos(`"`r(suggestion)'"', "maxiter()") > 0
quietly fevc__failure_guidance "BLOCK_INVERSE_FAILED" ///
    "BLOCK_INVERSE_FAILED [generic_jla_match_adjustment]: the collapsed-match finite-projection maker is nonpositive"
assert strpos(`"`r(reason)'"', "projection estimate of a match's leave-out adjustment is not positive") > 0
assert strpos(`"`r(suggestion)'"', "probes()") > 0
assert strpos(`"`r(suggestion)'"', "algorithm(exact)") > 0
quietly fevc__failure_guidance "BLOCK_INVERSE_FAILED"
assert strpos(`"`r(suggestion)'"', "Inspect collinear") > 0

* After a failure of algorithm(exact), or of the standard errors beside it,
* no advice names it.
quietly fevc__failure_guidance "BLOCK_INVERSE_FAILED" ///
    "BLOCK_INVERSE_FAILED [generic_jla_match_adjustment]: the collapsed-match finite-projection maker is nonpositive" exact
assert strpos(`"`r(suggestion)'"', "more probes()") > 0
assert strpos(`"`r(suggestion)'"', "algorithm(exact)") == 0
foreach status in SINGULAR_INFORMATION NONESTIMABLE_DELETION UNVERIFIED_DELETION_RANK BLOCK_INVERSE_FAILED {
    quietly fevc__failure_guidance "`status'" "`status' [phase]: a cause" exact
    assert strpos(`"`r(suggestion)'"', "Inspect collinear") > 0
    assert strpos(`"`r(suggestion)'"', "algorithm(exact)") == 0
    quietly fevc__failure_guidance "`status'" "`status' [phase]: a cause" jla
    assert strpos(`"`r(suggestion)'"', "try algorithm(exact)") > 0
}

di as result "PASS test_failures.do"
