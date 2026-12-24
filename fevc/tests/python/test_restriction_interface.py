"""The layers of fevc_test name the same request and the same results."""
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


ADO = read("fevc/fevc_test.ado")
SHIM = read("rust/stata_backend/cshim/stata_entry.c")
HEADER = read("rust/stata_backend/include/vckss_rust.h")
API = read("rust/stata_backend/src/split_api.rs")


def test_results_have_the_same_names_and_order_in_all_layers():
    names = re.search(r"vckss_test_names\[VCKSS_TEST_OUTPUT_LEN\] = \{(.*?)\};", SHIM, re.S)[1]
    names = re.findall(r'"(\w+)"', names)
    ado = re.search(r"    local names (.*?)\n    foreach name of local names", ADO, re.S)[1]
    assert ado.replace("///", " ").split() == names
    assert f"#define VCKSS_TEST_OUTPUT_LEN {len(names)}u" in HEADER
    values = re.search(r"let values = \[\n(.*?)\n    \];", API, re.S)[1].strip().split("\n")
    assert len(values) == len(names)
    # The Rust fields in the order of the names, up to abbreviations.
    for value, name in zip(values, names):
        fields = [word for word in re.findall(r"[a-z]+", value) if word not in ("x", "f", "count", "from", "u")]
        word = name.split("_")[-1]
        renamed = {"p": "normal", "stayers": "", "draws": "error", "sampling": "error", "entries": "error",
                   "first": "error", "contrasts": "units", "prediction": "units", "shared": "firms",
                   "single": "", "plan": "seconds", "geometry": "seconds", "evaluate": "start",
                   "ratios": "exact", "sets": "choices", "seed": "choice"}
        word = word if name.startswith(("design_", "replaced_")) else renamed.get(word, word)
        assert word in " ".join(fields), (name, value)
    assert max(len("__fevc_test_" + name) for name in names) <= 32
    assert names[-4:] == ["prediction_sets", "prediction_seed", "choice_spread", "replaced_sets"]


def test_request_and_schema_agree():
    schema = int(re.search(r"SPLIT_SCHEMA_V1: u32 = (\d+);", API)[1])
    assert f"#define VCKSS_SPLIT_SCHEMA {schema}u" in HEADER
    assert f"if `schema'<{schema} {{" in ADO and schema >= 9
    assert "#define VCKSS_SPLIT_MODE_RESTRICTION_TEST 5u" in HEADER and "if mode == 5 {" in API
    assert "restrictiontestv1 `classes' `inferencedraws' `probes' `seed' `threads' `kss' 0 `width' ///" in ADO
    assert "        `predictionsets' `predictionseed'\n" in ADO and "argc != 11" in SHIM
    assert 'strcmp(argv[0], "restrictiontestv1") == 0' in SHIM
    # The older commands ask for a schema that this plugin still has.
    for path in ("fevc/fevc_split.ado", "fevc/fevc_match.ado"):
        assert int(re.search(r"__fevc_split_schema\) >= (\d)", read(path))[1]) <= schema


def test_the_command_is_installed_documented_and_apart_from_fevc():
    package = read("fevc/fevc.pkg").splitlines()
    assert "f fevc_test.ado" in package and "f fevc_test.sthlp" in package
    assert "fevc_test" not in read("fevc/fevc.ado")
    help_text = read("fevc/fevc_test.sthlp")
    for name in re.findall(r"return (?:scalar|local|matrix) (\w+)", ADO):
        if name not in ("rc", "plugin"):
            assert f"r({name})" in help_text, name
    for option in ("equalgroups", "equalwithin", "pairrule", "probes", "inferencedraws", "nativethreads", "generate",
                   "predictionsets", "predictionseed"):
        assert option in re.sub(r"[{}:]|cmdab", "", help_text)
    suite = read("fevc/tests/stata/run_all.do")
    assert suite.count("test_restriction_test.do") == 1


def test_documents_say_what_the_test_does_not_guarantee():
    document = " ".join(read("fevc/docs/RESTRICTION_TEST.md").split())
    help_text = " ".join(read("fevc/fevc_test.sthlp").split())
    assert "This is not a guarantee." in document and "This is not a general property." in help_text
    assert "chi-square" in document and "chi-square" in help_text
    returns = read("fevc/docs/FAILURES_AND_RETURNS.md")
    codes = set(re.findall(r"^\| (\d+) \|", returns[returns.index("## fevc_test"):], re.M))
    assert {"101", "110", "198", "199", "459", "498", "2000"} <= codes
