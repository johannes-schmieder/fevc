version 15.0
clear all
set more off
set varabbrev off

args package_dir
if `"`package_dir'"' == "" {
    di as error "package source directory argument required"
    exit 198
}
adopath ++ `"`package_dir'"'
// These routes are those of the point-only default, as in run_all.do. Under
// inference(auto) the component route probes the native helper while it
// resolves the standard errors, before the request checks below that must
// stop without a probe.
local caller_setting "$FEVC_DEFAULT_INFERENCE"
global FEVC_DEFAULT_INFERENCE "none"

// A trap proves that fail-closed public routing never reaches the developer
// wrapper, and therefore cannot prepare a native Rust context.
global VCKSS_ROUTING_NATIVE_CALLED 0
global VCKSS_ROUTING_PREPARE_CALLED 0
global VCKSS_ROUTING_PROXY_MODE unavailable
capture program drop fevc_rust
program define fevc_rust, rclass
    global VCKSS_ROUTING_NATIVE_CALLED 1
    gettoken subcommand rest : 0, parse(" ,")
    if "`subcommand'"=="memorycapabilities" {
        return scalar memory_api = 1
        exit 0
    }
    if "`subcommand'"=="componentversion" {
        return scalar interface_version = 4
        exit 0
    }
    local subcommand = lower(strtrim("`subcommand'"))
    if "`subcommand'" == "probe" {
        // Unrelated fault modes must advertise centering and exact transports so
        // they still reach the specific capability under test.
        return scalar centering_api = 1
        if "$VCKSS_ROUTING_PROXY_MODE"!="stale_component_missing" {
            return scalar component_centering_api = ///
                cond("$VCKSS_ROUTING_PROXY_MODE"=="stale_component_zero",0,1)
        }
        if "$VCKSS_ROUTING_PROXY_MODE"!="stale_projection_missing" {
            return scalar projection_centering_api = ///
                cond("$VCKSS_ROUTING_PROXY_MODE"=="stale_projection_zero",0,1)
        }
        return scalar exact_api = 1
        return scalar exact_resolved_api = 2
        return scalar exact_legacy_api = 1
        if inlist("$VCKSS_ROUTING_PROXY_MODE", ///
            "stale_projection_missing","stale_projection_zero", ///
            "stale_component_missing","stale_component_zero") {
            return scalar abi_compiled = 1
            return scalar abi_runtime = 1
            return scalar core_ready_flags = 65535
            return scalar support_flags = 38
            return scalar deterministic_parallelism = 1
            return scalar execution_api = 3
            // Component standard errors are admitted, so that only the
            // component centering flag is stale.
            if inlist("$VCKSS_ROUTING_PROXY_MODE", ///
                "stale_component_missing","stale_component_zero") {
                return scalar component_residual_api = 1
                return scalar component_mixed_api = 1
                return scalar component_repeat_api = 1
            }
            exit 0
        }
        if "$VCKSS_ROUTING_PROXY_MODE"=="stale_deletion_units" {
            return scalar abi_compiled = 1
            return scalar abi_runtime = 1
            return scalar core_ready_flags = 32767
            return scalar support_flags = 38
            return scalar deterministic_parallelism = 1
            return scalar execution_api = 3
            exit 0
        }
        if inlist("$VCKSS_ROUTING_PROXY_MODE","stale_exact","stale_auto_exact") {
            return scalar abi_compiled = 1
            return scalar abi_runtime = 1
            return scalar core_ready_flags = 32767
            return scalar support_flags = 38
            return scalar deterministic_parallelism = 1
            return scalar execution_api = 3
            if "$VCKSS_ROUTING_PROXY_MODE"=="stale_exact" return scalar exact_legacy_api = 0
            if "$VCKSS_ROUTING_PROXY_MODE"=="stale_auto_exact" return scalar exact_resolved_api = 0
            exit 0
        }
    }
    if "`subcommand'" == "prepare" {
        global VCKSS_ROUTING_PREPARE_CALLED 1
    }
    if "$VCKSS_ROUTING_PROXY_MODE" == "unqualified" &       ///
        "`subcommand'" == "probe" {
        return scalar abi_compiled = 1
        return scalar abi_runtime = 1
        return scalar core_ready_flags = 237
        return scalar support_flags = 0
        return scalar deterministic_parallelism = 1
        exit 0
    }
    if inlist("$VCKSS_ROUTING_PROXY_MODE","cap_missing",      ///
        "cap_corrupt") & "`subcommand'" == "probe" {
        return scalar abi_compiled = 1
        return scalar abi_runtime = 1
        // Reach the request-capability fault, not stale-runtime rejection.
        // The dedicated stale_runtime proxy below deliberately keeps 255.
        return scalar core_ready_flags = 8191
        return scalar support_flags = 38
        return scalar deterministic_parallelism = 1
        return scalar execution_api = 1
        exit 0
    }
    if "$VCKSS_ROUTING_PROXY_MODE" == "stale_transport" & "`subcommand'" == "probe" {
        return scalar abi_compiled = 1
        return scalar abi_runtime = 1
        return scalar core_ready_flags = 8191
        return scalar support_flags = 38
        return scalar deterministic_parallelism = 1
        return scalar execution_api = 0
        exit 0
    }
    if inlist("$VCKSS_ROUTING_PROXY_MODE","stale_resolved_bit", ///
        "stale_resolved_api") & "`subcommand'" == "probe" {
        return scalar abi_compiled = 1
        return scalar abi_runtime = 1
        return scalar core_ready_flags = cond(                    ///
            "$VCKSS_ROUTING_PROXY_MODE"=="stale_resolved_bit",16383,32767)
        return scalar support_flags = 38
        return scalar deterministic_parallelism = 1
        return scalar execution_api = cond(                       ///
            "$VCKSS_ROUTING_PROXY_MODE"=="stale_resolved_api",2,3)
        exit 0
    }
    if "$VCKSS_ROUTING_PROXY_MODE" == "stale_runtime" &       ///
        "`subcommand'" == "probe" {
        return scalar abi_compiled = 1
        return scalar abi_runtime = 1
        return scalar core_ready_flags = 255
        return scalar support_flags = 38
        return scalar deterministic_parallelism = 1
        exit 0
    }
    if "$VCKSS_ROUTING_PROXY_MODE" == "cap_missing" &        ///
        "`subcommand'" == "requestcapability" {
        di as error "requestcapability unavailable"
        exit 198
    }
    if "$VCKSS_ROUTING_PROXY_MODE" == "cap_corrupt" &        ///
        "`subcommand'" == "requestcapability" {
        return scalar struct_size = 64
        return scalar abi_version = 1
        return scalar request_schema = 1
        return scalar supported = 1
        return scalar reason_code = 0
        return scalar profile_code = 1
        return scalar algorithm_code = 1
        return scalar deletion_mode_code = 1
        return scalar nuisance_mode_code = 1
        return scalar solver_route_code = 1
        return scalar rng_contract_code = 0
        return scalar controls_count = 2
        return scalar frequency_use_code = 0
        return scalar request_signature_hi = 0
        return scalar request_signature_lo = 0
        return local reason "SUPPORTED"
        return local profile "EXACT_V1"
        exit 0
    }
    if inlist("$VCKSS_ROUTING_PROXY_MODE","cap_missing",      ///
        "cap_corrupt") & "`subcommand'" == "clear" {
        exit 0
    }
    di as error "public backend routing unexpectedly called fevc_rust"
    exit 9
end

set obs 24
generate long obsid = _n
generate long worker = floor((_n-1)/4)
generate byte time = mod(_n-1,4)
generate double c1 = time - 1.5
generate double c2 = time == 2
generate byte firm = .
generate long match = .
generate double noise = .

local firms 0 0 1 1 0 2 2 1 1 2 3 3 2 3 0 0 3 1 1 2 3 3 2 0
local matches 10 10 11 11 20 21 21 22 30 31 32 32 40 41 42 42 50 51 51 52 60 60 61 62
local noises .2 -.1 .1 -.2 -.2 .3 -.1 .1 .1 -.2 .2 -.1 -.1 .2 -.2 .1 .3 -.2 .1 -.2 -.2 .1 .2 -.1
forvalues row = 1/24 {
    local value : word `row' of `firms'
    quietly replace firm = `value' in `row'
    local value : word `row' of `matches'
    quietly replace match = `value' in `row'
    local value : word `row' of `noises'
    quietly replace noise = `value' in `row'
}
generate double y = 1.5 + .3*worker - .2*firm + .4*c1 - .15*c2 + noise
sort obsid
set rng kiss32
set seed 20260821

local caller_rng `"`c(rng)'"'
local caller_rngstream = c(rngstream)
local caller_rngstate `"`c(rngstate)'"'
local caller_sortedby : sortedby
quietly _datasignature
local caller_signature `"`r(datasignature)'"'

tempname default_results default_plugin default_correction default_kss
tempname mata_results auto_results

// A full-CMG-shaped automatic request still falls back before preparation
// when the native runtime is missing. The ordinary Mata preparation must be
// restored; the private implicit-match preparation bit cannot leak past the
// preflight decision.
global VCKSS_ROUTING_NATIVE_CALLED 0
global VCKSS_ROUTING_PREPARE_CALLED 0
quietly fevc y, worker(worker) firm(firm) deletion(match)       ///
    nuisance(joint) stayers(movers) probeorder(obsid)            ///
    backend(auto) rng(auto) algorithm(jla) engine(auto)          ///
    preconditioner(auto) batch(auto) probes(4) seed(81227)       ///
    memory_gib(1) nodisplay
assert `"`e(backend_requested)'"' == "auto"
assert `"`e(backend_selected)'"' == "mata"
assert e(backend_fallback) == 1
assert `"`e(backend_fallback_reason)'"' == "RUST_BACKEND_UNAVAILABLE"
assert `"`e(backend_fallback_phase)'"' == "preflight"
assert `"`e(rng_requested)'"' == "auto"
assert `"`e(rng_selected)'"' == "stata"
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "1"
assert "$VCKSS_ROUTING_PREPARE_CALLED" == "0"
assert `"`c(rngstate)'"' == `"`caller_rngstate'"'
quietly _datasignature
assert `"`r(datasignature)'"' == `"`caller_signature'"'
local full_cmg_fallback_sortedby : sortedby
assert `"`full_cmg_fallback_sortedby'"' == `"`caller_sortedby'"'

// Omitted backend()/rng() prefer Rust, but an unavailable plugin falls back
// before native preparation and estimator RNG.
quietly fevc y c1 c2, worker(worker) firm(firm)          ///
    deletion(match) deletionid(match) algorithm(exact) nodisplay
matrix `default_results' = e(results)
matrix `default_plugin' = e(plugin)
matrix `default_correction' = e(correction)
matrix `default_kss' = e(kss)
assert `"`e(backend_requested)'"' == "auto"
assert `"`e(backend_selected)'"' == "mata"
assert `"`e(backend_routing_reason)'"' ==                      ///
    "Rust preflight unavailable; fell back to Mata before preparation and estimator RNG"
assert e(backend_option_supplied) == 0
assert e(backend_fallback) == 1
assert `"`e(backend_fallback_reason)'"' == "RUST_BACKEND_UNAVAILABLE"
assert `"`e(backend_fallback_phase)'"' == "preflight"
assert `"`e(rng_requested)'"' == "auto"
assert `"`e(rng_selected)'"' == "stata"
assert e(rng_option_supplied) == 0
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "1"
assert "$VCKSS_ROUTING_PREPARE_CALLED" == "0"
assert `"`c(rng)'"' == `"`caller_rng'"'
assert c(rngstream) == `caller_rngstream'
assert `"`c(rngstate)'"' == `"`caller_rngstate'"'
quietly _datasignature
assert `"`r(datasignature)'"' == `"`caller_signature'"'
local restored_sortedby : sortedby
assert `"`restored_sortedby'"' == `"`caller_sortedby'"'

generate byte default_sample = e(sample)
quietly _datasignature
local routed_signature `"`r(datasignature)'"'
mata: VCKSS_BACKEND_ROUTING_BEFORE = vckss_rng__capture_full()
mata: assert(VCKSS_BACKEND_ROUTING_BEFORE.status == "OK")

// Omitted algorithm() mirrors the MATLAB package's randomized default.
global VCKSS_ROUTING_NATIVE_CALLED 0
quietly fevc y, worker(worker) firm(firm) deletion(match) ///
    deletionid(match) nodisplay
assert `"`e(algorithm)'"' == "jla"
assert e(probes) == 200
assert `"`e(backend_requested)'"' == "auto"
assert `"`e(backend_selected)'"' == "mata"
assert e(backend_fallback) == 1
assert `"`e(rng_requested)'"' == "auto"
assert `"`e(rng_selected)'"' == "stata"
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "1"
global VCKSS_ROUTING_NATIVE_CALLED 0

// Explicit Mata follows the same numerical and sample path.
quietly fevc y c1 c2, worker(worker) firm(firm)          ///
    deletion(match) deletionid(match) algorithm(exact)         ///
    backend(mata) nodisplay
matrix `mata_results' = e(results)
assert mreldif(`default_results',`mata_results') == 0
assert mreldif(`default_plugin',e(plugin)) == 0
assert mreldif(`default_correction',e(correction)) == 0
assert mreldif(`default_kss',e(kss)) == 0
quietly count if default_sample != e(sample)
assert r(N) == 0
assert `"`e(backend_requested)'"' == "mata"
assert `"`e(backend_selected)'"' == "mata"
assert `"`e(backend_routing_reason)'"' == "backend(mata) explicitly selected"
assert e(backend_option_supplied) == 1
assert e(backend_fallback) == 0
assert `"`e(rng_requested)'"' == "auto"
assert `"`e(rng_selected)'"' == "stata"
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "0"

// Explicit auto has the same preflight-only fallback policy.
global VCKSS_ROUTING_NATIVE_CALLED 0
quietly fevc y c1 c2, worker(worker) firm(firm)          ///
    deletion(match) deletionid(match) algorithm(exact)         ///
    backend(auto) nodisplay
matrix `auto_results' = e(results)
assert mreldif(`default_results',`auto_results') == 0
quietly count if default_sample != e(sample)
assert r(N) == 0
assert `"`e(backend_requested)'"' == "auto"
assert `"`e(backend_selected)'"' == "mata"
assert `"`e(backend_routing_reason)'"' ==                      ///
    "Rust preflight unavailable; fell back to Mata before preparation and estimator RNG"
assert e(backend_option_supplied) == 1
assert e(backend_fallback) == 1
assert `"`e(rng_requested)'"' == "auto"
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "1"
assert "$VCKSS_ROUTING_PREPARE_CALLED" == "0"

// Exact Rust accepts omitted RNG and reaches the native availability gate;
// no RNG contract is selected or consumed.
capture quietly fevc y c1 c2, worker(worker) firm(firm)  ///
    deletion(match) deletionid(match) algorithm(exact)         ///
    backend(rust) nodisplay
local rust_rc = _rc
assert `rust_rc' == 498
assert `"`e(status)'"' == "WITHHELD"
assert `"`e(withholding_status)'"' == "RUST_BACKEND_UNAVAILABLE"
assert `"`e(backend_requested)'"' == "rust"
assert `"`e(backend_selected)'"' == ""
assert `"`e(backend_routing_reason)'"' ==                  ///
    "explicit Rust exact route could not load or probe the native backend"
assert e(backend_option_supplied) == 1
assert `"`e(rng_requested)'"' == "auto"
assert `"`e(rng_selected)'"' == ""
assert e(rng_option_supplied) == 0
assert e(backend_fallback) == 0
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "1"
global VCKSS_ROUTING_NATIVE_CALLED 0

// Explicit Mata and Counter-V1 conflict before any plugin call.
capture quietly fevc y c1 c2, worker(worker) firm(firm)  ///
    deletion(match) deletionid(match) algorithm(exact)         ///
    backend(mata) rng(counter_v1) nodisplay
assert _rc == 498
assert `"`e(withholding_status)'"' == "COUNTER_RNG_BACKEND_MISMATCH"
assert `"`e(backend_requested)'"' == "mata"
assert `"`e(backend_selected)'"' == ""
assert e(backend_fallback) == 0
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "0"

// Counter-V1 with automatic backend selection pins strict Rust and therefore
// does not fall back when the plugin is unavailable.
foreach auto_backend in "" "backend(auto)" {
    global VCKSS_ROUTING_NATIVE_CALLED 0
    capture quietly fevc y c1 c2, worker(worker) firm(firm) ///
        deletion(match) deletionid(match) algorithm(exact)        ///
        `auto_backend' rng(counter_v1) nodisplay
    assert _rc == 498
    assert `"`e(withholding_status)'"' == "RUST_BACKEND_UNAVAILABLE"
    assert `"`e(backend_requested)'"' == "auto"
    assert `"`e(backend_selected)'"' == ""
    assert `"`e(rng_requested)'"' == "counter_v1"
    assert `"`e(rng_selected)'"' == ""
    assert e(backend_fallback) == 0
    assert "$VCKSS_ROUTING_NATIVE_CALLED" == "1"
}
global VCKSS_ROUTING_NATIVE_CALLED 0

// rng(stata) selects Mata immediately on an automatic backend request.
capture quietly fevc y c1 c2, worker(worker) firm(firm)  ///
    deletion(match) deletionid(match) algorithm(exact)         ///
    rng(stata) nodisplay
assert _rc == 0
assert `"`e(backend_requested)'"' == "auto"
assert `"`e(backend_selected)'"' == "mata"
assert e(backend_option_supplied) == 0
assert `"`e(rng_requested)'"' == "stata"
assert `"`e(rng_selected)'"' == "stata"
assert e(rng_option_supplied) == 1
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "0"

capture quietly fevc y c1 c2, worker(worker) firm(firm)  ///
    deletion(match) deletionid(match) algorithm(exact)         ///
    backend(mata) rng(stata) nodisplay
assert _rc == 0
assert `"`e(rng_requested)'"' == "stata"
assert `"`e(rng_selected)'"' == "stata"
assert e(rng_option_supplied) == 1
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "0"

capture quietly fevc y c1 c2, worker(worker) firm(firm)  ///
    deletion(match) deletionid(match) algorithm(exact)         ///
    backend(auto) rng(stata) nodisplay
assert _rc == 0
assert `"`e(rng_requested)'"' == "stata"
assert `"`e(rng_selected)'"' == "stata"
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "0"

capture quietly fevc y c1 c2, worker(worker) firm(firm)  ///
    deletion(match) deletionid(match) algorithm(exact)         ///
    rng(garbage) nodisplay
assert _rc == 198
assert `"`e(withholding_status)'"' == "INVALID_RNG"
assert `"`e(backend_requested)'"' == "auto"
assert `"`e(backend_selected)'"' == ""
assert `"`e(backend_routing_reason)'"' == "invalid rng() value"
assert e(backend_option_supplied) == 0
assert `"`e(rng_requested)'"' == "garbage"
assert `"`e(rng_selected)'"' == ""
assert e(rng_option_supplied) == 1
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "0"

// Even with Counter-V1 consent, unsupported structure fails before probing.
capture quietly fevc y c1 c2, worker(worker) firm(firm)  ///
    deletion(match) deletionid(match) algorithm(exact)         ///
    backend(rust) rng(counter_v1) preconditioner(diagonal)      ///
    batch(2) nodisplay
assert _rc == 498
assert `"`e(withholding_status)'"' == "RUST_OPTION_UNSUPPORTED"
assert `"`e(backend_requested)'"' == "rust"
assert `"`e(backend_selected)'"' == ""
assert `"`e(backend_routing_reason)'"' ==                  ///
    "explicit Rust exact route rejected an unsupported option combination"
assert e(backend_option_supplied) == 1
assert `"`e(rng_requested)'"' == "counter_v1"
assert `"`e(rng_selected)'"' == ""
assert e(rng_option_supplied) == 1
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "0"

// General validation after strict-route consent keeps the complete routing
// receipt and still fails before the native helper is probed.
capture quietly fevc y, worker(worker) firm(firm)        ///
    deletion(match) algorithm(jla) engine(compressed)           ///
    preconditioner(diagonal) batch(2) probes(1)                 ///
    backend(rust) rng(counter_v1) stayers(movers) nodisplay
assert _rc == 198
assert `"`e(withholding_status)'"' == "INVALID_TUNING"
assert `"`e(backend_requested)'"' == "rust"
assert `"`e(backend_selected)'"' == ""
assert `"`e(backend_routing_reason)'"' ==                  ///
    "strict Rust route selected before capability preflight"
assert e(backend_option_supplied) == 1
assert `"`e(rng_requested)'"' == "counter_v1"
assert `"`e(rng_selected)'"' == ""
assert e(rng_option_supplied) == 1
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "0"

// The public route rejects a GiB limit that rounds to zero bytes before it
// probes the helper.  This avoids losing the typed error in helper-side
// argument validation.
capture quietly fevc y, worker(worker) firm(firm)        ///
    deletion(match) deletionid(match) algorithm(jla)            ///
    backend(rust) rng(counter_v1) preconditioner(diagonal)       ///
    batch(2) memory_gib(1e-12) stayers(movers) nodisplay
assert _rc == 198
assert `"`e(withholding_status)'"' == "INVALID_MEMORY_ENVELOPE"
assert `"`e(backend_requested)'"' == "rust"
assert `"`e(backend_selected)'"' == ""
assert `"`e(rng_requested)'"' == "counter_v1"
assert `"`e(rng_selected)'"' == ""
assert `"`e(backend_routing_reason)'"' ==                  ///
    "explicit strict Rust route rejected by memory-envelope validation"
assert e(backend_option_supplied) == 1
assert e(rng_option_supplied) == 1
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "0"

// A fully supported request that cannot load the helper is typed unavailable
// and retains every routing field.
global VCKSS_ROUTING_PROXY_MODE unavailable
capture quietly fevc y, worker(worker) firm(firm)        ///
    deletion(match) algorithm(jla) engine(compressed)           ///
    preconditioner(diagonal) batch(2) probes(4)                 ///
    backend(rust) rng(counter_v1) stayers(movers) nodisplay
assert _rc == 498
assert `"`e(withholding_status)'"' == "RUST_BACKEND_UNAVAILABLE"
assert `"`e(backend_requested)'"' == "rust"
assert `"`e(backend_selected)'"' == ""
assert `"`e(backend_routing_reason)'"' ==                  ///
    "explicit strict Rust route could not load or probe the native backend"
assert e(backend_option_supplied) == 1
assert `"`e(rng_requested)'"' == "counter_v1"
assert `"`e(rng_selected)'"' == ""
assert e(rng_option_supplied) == 1
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "1"

// A probe that loads but withholds any required capability is typed
// unqualified and retains the same complete routing surface.
global VCKSS_ROUTING_NATIVE_CALLED 0
global VCKSS_ROUTING_PROXY_MODE unqualified
capture quietly fevc y, worker(worker) firm(firm)        ///
    deletion(match) algorithm(jla) engine(compressed)           ///
    preconditioner(diagonal) batch(2) probes(4)                 ///
    backend(rust) rng(counter_v1) stayers(movers) nodisplay
assert _rc == 498
assert `"`e(withholding_status)'"' == "RUST_BACKEND_UNQUALIFIED"
assert `"`e(backend_requested)'"' == "rust"
assert `"`e(backend_selected)'"' == ""
assert `"`e(backend_routing_reason)'"' ==                  ///
    "explicit strict Rust route rejected an unqualified native capability receipt"
assert e(backend_option_supplied) == 1
assert `"`e(rng_requested)'"' == "counter_v1"
assert `"`e(rng_selected)'"' == ""
assert e(rng_option_supplied) == 1
assert e(rust_core_ready_flags) == 237
assert e(rust_support_flags) == 0
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "1"
global VCKSS_ROUTING_NATIVE_CALLED 0

// A plugin predating the production full-CMG readiness bit is rejected before
// preparation or estimator RNG even when every legacy bit is present.
global VCKSS_ROUTING_PROXY_MODE stale_runtime
global VCKSS_ROUTING_PREPARE_CALLED 0
capture quietly fevc y, worker(worker) firm(firm)        ///
    deletion(match) algorithm(jla) engine(compressed)           ///
    preconditioner(diagonal) batch(2) probes(4)                 ///
    backend(rust) rng(counter_v1) stayers(movers) nodisplay
assert _rc == 498
assert `"`e(withholding_status)'"' == "RUST_BACKEND_UNQUALIFIED"
assert e(rust_core_ready_flags) == 255
assert "$VCKSS_ROUTING_PREPARE_CALLED" == "0"
global VCKSS_ROUTING_NATIVE_CALLED 0

// Exact fails closed when the typed request query is missing or when any
// echoed tuple/signature field is corrupted.  Neither path reaches prepare.
if strpos(lower(`"`c(machine_type)'"'),"mac")>0 | `"`c(os)'"'=="Unix" {
    foreach alg in exact auto {
        global VCKSS_ROUTING_PROXY_MODE stale_exact
        if "`alg'"=="auto" global VCKSS_ROUTING_PROXY_MODE stale_auto_exact
        global VCKSS_ROUTING_PREPARE_CALLED 0
        capture quietly fevc y, worker(worker) firm(firm) deletion(observation) ///
            algorithm(`alg') backend(rust) stayers(movers) nodisplay
        assert _rc==498
        assert "`e(withholding_status)'"=="RUST_BACKEND_UNAVAILABLE"
        assert "$VCKSS_ROUTING_PREPARE_CALLED"=="0"
        quietly fevc y, worker(worker) firm(firm) deletion(observation) ///
            algorithm(`alg') backend(auto) stayers(movers) nodisplay
        assert "`e(backend_selected)'"=="mata"
        assert "`e(backend_fallback_phase)'"=="preflight"
        assert "$VCKSS_ROUTING_PREPARE_CALLED"=="0"
    }
    global VCKSS_ROUTING_PROXY_MODE stale_transport
    global VCKSS_ROUTING_PREPARE_CALLED 0
    capture quietly fevc y, worker(worker) firm(firm) deletion(observation) ///
        algorithm(jla) engine(generic) preconditioner(diagonal) batch(2) ///
        probes(4) backend(rust) rng(counter_v1) stayers(movers) nodisplay
    assert _rc==498
    assert "`e(withholding_status)'"=="RUST_BACKEND_UNQUALIFIED"
    assert e(rust_core_ready_flags)==8191
    assert "$VCKSS_ROUTING_PREPARE_CALLED"=="0"

    // Automatic executor resolution requires both its additive readiness bit
    // and transport API V3.  Either stale runtime is rejected before prepare.
    foreach stale_mode in stale_resolved_bit stale_resolved_api {
        global VCKSS_ROUTING_PROXY_MODE `stale_mode'
        global VCKSS_ROUTING_PREPARE_CALLED 0
        capture quietly fevc y c1 c2, worker(worker) firm(firm) ///
            deletion(observation) algorithm(auto) engine(generic) ///
            preconditioner(auto) batch(auto) probes(4)             ///
            backend(rust) rng(counter_v1) stayers(movers) nodisplay
        local stale_resolved_rc = _rc
        display as txt "stale resolved mode=`stale_mode' rc=`stale_resolved_rc' status=`e(withholding_status)' prepare=$VCKSS_ROUTING_PREPARE_CALLED"
        assert `stale_resolved_rc'==498
        assert "`e(withholding_status)'"=="RUST_BACKEND_UNQUALIFIED"
        assert "$VCKSS_ROUTING_PREPARE_CALLED"=="0"
    }
}
foreach capability_mode in cap_missing cap_corrupt {
    global VCKSS_ROUTING_PROXY_MODE `capability_mode'
    global VCKSS_ROUTING_NATIVE_CALLED 0
    global VCKSS_ROUTING_PREPARE_CALLED 0
    capture quietly fevc y c1 c2, worker(worker) firm(firm) ///
        deletion(match) deletionid(match) algorithm(exact)        ///
        backend(rust) rng(auto) engine(generic) nodisplay
    assert _rc == 498
    if "`capability_mode'" == "cap_missing" {
        assert `"`e(withholding_status)'"' == "RUST_BACKEND_UNAVAILABLE"
        assert `"`e(native_error_phase)'"' == "request_capability"
    }
    else {
        assert `"`e(withholding_status)'"' == "RUST_BACKEND_UNQUALIFIED"
        assert `"`e(native_error_phase)'"' ==                        ///
            "request_capability_reconcile"
    }
    assert `"`e(rng_requested)'"' == "auto"
    assert `"`e(rng_selected)'"' == ""
    assert "$VCKSS_ROUTING_NATIVE_CALLED" == "1"
    assert "$VCKSS_ROUTING_PREPARE_CALLED" == "0"
}
global VCKSS_ROUTING_NATIVE_CALLED 0

// The engine-aware generic route crosses the same fail-closed query boundary
// only after its explicit tuple and materialized controls have been accepted.
foreach capability_mode in cap_missing cap_corrupt {
    global VCKSS_ROUTING_PROXY_MODE `capability_mode'
    global VCKSS_ROUTING_NATIVE_CALLED 0
    global VCKSS_ROUTING_PREPARE_CALLED 0
    capture quietly fevc y c1 c2, worker(worker) firm(firm) ///
        deletion(observation) nuisance(fixedoffset) algorithm(jla) ///
        backend(rust) rng(counter_v1) engine(generic)              ///
        preconditioner(diagonal) batch(2) probes(4) nodisplay
    assert _rc == 498
    if "`capability_mode'" == "cap_missing" {
        assert `"`e(withholding_status)'"' == "RUST_BACKEND_UNAVAILABLE"
        assert `"`e(native_error_phase)'"' == "request_capability"
    }
    else {
        assert `"`e(withholding_status)'"' == "RUST_BACKEND_UNQUALIFIED"
        assert `"`e(native_error_phase)'"' ==                     ///
            "request_capability_reconcile"
    }
    assert `"`e(algorithm)'"' == "jla"
    assert `"`e(engine_requested)'"' == "generic"
    assert e(engine_option_supplied) == 1
    assert `"`e(backend_selected)'"' == ""
    assert `"`e(rng_selected)'"' == ""
    assert "$VCKSS_ROUTING_NATIVE_CALLED" == "1"
    assert "$VCKSS_ROUTING_PREPARE_CALLED" == "0"
}
global VCKSS_ROUTING_NATIVE_CALLED 0

capture quietly fevc y c1 c2, worker(worker) firm(firm)  ///
    deletion(match) deletionid(match) algorithm(exact)         ///
    backend(garbage) nodisplay
local invalid_rc = _rc
assert `invalid_rc' == 198
assert `"`e(status)'"' == "WITHHELD"
assert `"`e(withholding_status)'"' == "INVALID_BACKEND"
assert `"`e(backend_requested)'"' == "garbage"
assert `"`e(backend_selected)'"' == ""
assert `"`e(backend_routing_reason)'"' == "invalid backend() value"
assert e(backend_option_supplied) == 1
assert `"`e(rng_requested)'"' == "auto"
assert `"`e(rng_selected)'"' == ""
assert e(rng_option_supplied) == 0
assert "$VCKSS_ROUTING_NATIVE_CALLED" == "0"

// A current-looking old plugin must not reinterpret parallel match units.
// The proxy traps every native preparation; JLA fallback must restore state.
preserve
generate long parallel_match=obsid
global VCKSS_ROUTING_PROXY_MODE stale_deletion_units
global VCKSS_ROUTING_PREPARE_CALLED 0
foreach route in automatic strict counter {
    local request backend(auto) rng(auto)
    if "`route'"=="strict" local request backend(rust) rng(auto)
    if "`route'"=="counter" local request backend(auto) rng(counter_v1)
    capture quietly fevc y, worker(worker) firm(firm) deletionid(parallel_match) ///
        algorithm(jla) engine(generic) preconditioner(diagonal) batch(2) ///
        probes(8) stayers(movers) `request' nodisplay
    if "`route'"=="automatic" {
        assert _rc==0
        assert "`e(backend_selected)'"=="mata"
        assert e(backend_fallback)==1
        assert "`e(backend_fallback_reason)'"=="RUST_PARALLEL_DELETION_UNSUPPORTED"
        assert "`e(backend_fallback_phase)'"=="preflight"
    }
    else {
        assert _rc==498
        assert "`e(withholding_status)'"=="RUST_PARALLEL_DELETION_UNSUPPORTED"
    }
    assert "$VCKSS_ROUTING_PREPARE_CALLED"=="0"
    assert `"`c(rngstate)'"'==`"`caller_rngstate'"'
}
restore

// Point-centering support alone must not admit a centered projection on an
// older native plugin; the new attachment capability is required pre-RNG.
foreach capability_mode in stale_projection_missing stale_projection_zero {
    global VCKSS_ROUTING_PROXY_MODE `capability_mode'
    global VCKSS_ROUTING_PREPARE_CALLED 0
    capture quietly fevc y, worker(worker) firm(firm) ///
        deletion(observation) stayers(movers) algorithm(jla) ///
        backend(rust) rng(counter_v1) engine(generic) ///
        preconditioner(diagonal) batch(2) probes(4) ///
        project(c1) projecteffect(firm) nodisplay
    assert _rc==498
    assert "`e(withholding_status)'"=="RUST_BACKEND_UNAVAILABLE"
    assert "$VCKSS_ROUTING_PREPARE_CALLED"=="0"
    assert `"`c(rngstate)'"'==`"`caller_rngstate'"'
}

// Component Mean needs its own capability even if point/projection centering
// are available. Neither a missing nor a false flag may reach preparation.
foreach capability_mode in stale_component_missing stale_component_zero {
    global VCKSS_ROUTING_PROXY_MODE `capability_mode'
    foreach reference in highrank q1 {
        global VCKSS_ROUTING_PREPARE_CALLED 0
        capture quietly fevc y, worker(worker) firm(firm) ///
            deletion(observation) stayers(movers) algorithm(jla) ///
            backend(rust) rng(counter_v1) engine(generic) ///
            preconditioner(diagonal) batch(2) probes(4) ///
            inference(`reference') nodisplay
        assert _rc==498
        assert "`e(withholding_status)'"=="RUST_BACKEND_UNAVAILABLE"
        assert "$VCKSS_ROUTING_PREPARE_CALLED"=="0"
        assert `"`c(rngstate)'"'==`"`caller_rngstate'"'
    }
}

// The successful and typed-failure routes cumulatively preserve caller state.
assert `"`c(rng)'"' == `"`caller_rng'"'
assert c(rngstream) == `caller_rngstream'
assert `"`c(rngstate)'"' == `"`caller_rngstate'"'
quietly _datasignature
assert `"`r(datasignature)'"' == `"`routed_signature'"'
local restored_sortedby : sortedby
assert `"`restored_sortedby'"' == `"`caller_sortedby'"'
mata:
VCKSS_BACKEND_ROUTING_AFTER = vckss_rng__capture_full()
assert(VCKSS_BACKEND_ROUTING_AFTER.status == "OK")
assert(VCKSS_BACKEND_ROUTING_AFTER.active.algorithm ==
    VCKSS_BACKEND_ROUTING_BEFORE.active.algorithm)
assert(VCKSS_BACKEND_ROUTING_AFTER.active.stream ==
    VCKSS_BACKEND_ROUTING_BEFORE.active.stream)
assert(VCKSS_BACKEND_ROUTING_AFTER.active.state ==
    VCKSS_BACKEND_ROUTING_BEFORE.active.state)
assert(VCKSS_BACKEND_ROUTING_AFTER.sort_state ==
    VCKSS_BACKEND_ROUTING_BEFORE.sort_state)
assert(VCKSS_BACKEND_ROUTING_AFTER.mt64s_stream1_state ==
    VCKSS_BACKEND_ROUTING_BEFORE.mt64s_stream1_state)
assert(VCKSS_BACKEND_ROUTING_AFTER.mt64s_stream2_state ==
    VCKSS_BACKEND_ROUTING_BEFORE.mt64s_stream2_state)
assert(VCKSS_BACKEND_ROUTING_AFTER.mt64s_selected_stream_state ==
    VCKSS_BACKEND_ROUTING_BEFORE.mt64s_selected_stream_state)
end

capture program drop fevc_rust
// A missing core mask must never inherit bit 15 from a prior native call.
capture program drop fevc__rust_plugin_call
program define fevc__rust_plugin_call, rclass
    scalar __vckss_rust_abi_compiled=1
    scalar __vckss_rust_abi_runtime=1
    scalar __vckss_rust_support_flags=38
    scalar __vckss_rust_deterministic=1
    if "$VCKSS_ROUTING_PROXY_MODE"=="stale_projection_scalar" {
        scalar __vckss_rust_core_flags=65535
    }
    if inlist("$VCKSS_ROUTING_PROXY_MODE","partial_probe_error","malformed_probe") {
        foreach field in progress_api execution_api numerical_api centering_api ///
            proj_center_api comp_center_api exact_api exact_resolved_api exact_legacy_api {
            scalar __vckss_rust_`field'=1
        }
        if "$VCKSS_ROUTING_PROXY_MODE"=="partial_probe_error" {
            scalar __vckss_rust_core_flags=131071
            exit 909
        }
        // A successful transport without its required core mask fails collection.
    }
end
scalar __vckss_rust_core_flags=65535
capture quietly fevc_rust probe
assert _rc!=0
capture confirm scalar __vckss_rust_core_flags
assert _rc!=0
// A platform loader that fails stops fevc_rust with the loader's return code
// and leaves no scalar of an earlier probe, whatever the subcommand. A loader
// that exits with 9999 stands in for a plugin that does not load. The stub
// folder takes a temporary file's name, which no other Stata process uses.
tempfile loader_stub
mkdir `"`loader_stub'"'
tempname loader_file
foreach loader in fevc__rust_macos fevc__rust_windows fevc__rust_linux {
    file open `loader_file' using `"`loader_stub'/`loader'.ado"', write text replace
    file write `loader_file' "exit 9999" _n
    file close `loader_file'
}
quietly adopath ++ `"`loader_stub'"'
foreach subcommand in probe snapshot {
    scalar __vckss_rust_core_flags=65535
    scalar __vckss_rust_comp_split_api=3
    capture quietly fevc_rust `subcommand'
    assert _rc==9999
    capture confirm scalar __vckss_rust_core_flags
    assert _rc!=0
    capture confirm scalar __vckss_rust_comp_split_api
    assert _rc!=0
}
quietly adopath - `"`loader_stub'"'
foreach loader in fevc__rust_macos fevc__rust_windows fevc__rust_linux {
    erase `"`loader_stub'/`loader'.ado"'
}
rmdir `"`loader_stub'"'
// No loader on the adopath is the same kind of failed load: rc 601 and no
// scalar of an earlier probe. For this call the adopath is Stata's own
// folder alone, so that no folder supplies a loader; fevc_rust is in memory.
local caller_adopath `"$S_ADO"'
global S_ADO "BASE"
scalar __vckss_rust_core_flags=65535
scalar __vckss_rust_comp_split_api=3
capture quietly fevc_rust probe
local missing_loader_rc = _rc
global S_ADO `"`caller_adopath'"'
assert `missing_loader_rc'==601
capture confirm scalar __vckss_rust_core_flags
assert _rc!=0
capture confirm scalar __vckss_rust_comp_split_api
assert _rc!=0
global VCKSS_ROUTING_PROXY_MODE stale_projection_scalar
scalar __vckss_rust_proj_center_api=1
scalar __vckss_rust_comp_center_api=1
quietly fevc_rust probe
assert r(projection_centering_api)==0
assert r(component_centering_api)==0
capture confirm scalar __vckss_rust_proj_center_api
assert _rc!=0
capture confirm scalar __vckss_rust_comp_center_api
assert _rc!=0
// A late transport failure and a malformed successful transport both clear
// every produced scalar, including readiness written before the failure.
foreach probe_mode in partial_probe_error malformed_probe {
    global VCKSS_ROUTING_PROXY_MODE `probe_mode'
    scalar __vckss_rust_comp_center_api=1
    capture quietly fevc_rust probe
    local probe_rc=_rc
    if "`probe_mode'"=="partial_probe_error" assert `probe_rc'==909
    else assert `probe_rc'!=0
    foreach field in abi_compiled abi_runtime core_flags support_flags ///
        deterministic progress_api execution_api numerical_api centering_api ///
        proj_center_api comp_center_api exact_api exact_resolved_api exact_legacy_api {
        capture confirm scalar __vckss_rust_`field'
        assert _rc!=0
    }
    assert missing(r(component_centering_api))
}
capture program drop fevc__rust_plugin_call
foreach field in abi_compiled abi_runtime support_flags deterministic {
    capture scalar drop __vckss_rust_`field'
}
macro drop VCKSS_ROUTING_NATIVE_CALLED
macro drop VCKSS_ROUTING_PREPARE_CALLED
macro drop VCKSS_ROUTING_PROXY_MODE
global FEVC_DEFAULT_INFERENCE "`caller_setting'"
di as result "PASS test_backend_routing.do"
