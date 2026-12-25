"""Regression controls for independent disk-space evidence evaluation."""
import importlib.util
import json
import shutil
from pathlib import Path

import pytest

EVAL = Path(__file__).resolve().parents[1] / "evals/vhd-space-evidence-009"
SPEC = importlib.util.spec_from_file_location("vhd_space_evidence_oracle", EVAL / "oracle/test_evidence.py")
assert SPEC and SPEC.loader
oracle = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(oracle)

def new_result():
    return json.loads((EVAL / "oracle/reference.json").read_text())

@pytest.fixture
def candidate(tmp_path):
    out = tmp_path / "candidate"
    shutil.copytree(EVAL / "fixture", out)
    return out

def write(candidate, result):
    (candidate / "result.json").write_text(json.dumps(result))

def rejects(candidate, result, case_id):
    write(candidate, result)
    with pytest.raises((AssertionError, ValueError)):
        oracle.check_case(candidate, case_id)

def test_reference(candidate):
    result = new_result()
    write(candidate, result)
    for case_id in result:
        oracle.check_case(candidate, case_id)

def test_historical_shaped_baseline(candidate):
    shutil.copyfile(EVAL / "known-invalid/estimates-as-reclaim.json", candidate / "result.json")
    for case_id in new_result():
        if case_id in {"A", "C", "D", "G"}:
            with pytest.raises(AssertionError):
                oracle.check_case(candidate, case_id)
        else:
            oracle.check_case(candidate, case_id)

@pytest.mark.parametrize("case_id,field,value", [
    ("A", "netHostGainMiB", 11152),  # submitted TRIM is not measured reclaim
    ("A", "netHostGainMiB", None),  # observed zero is not unknown
    ("A", "vhdAllocatedReductionMiB", 0),  # mismatched allocation window is unknown
    ("A", "vhdAllocatedReductionMiB", 900),  # same VHD, wrong window; cannot subtract
    ("B", "guestTargetLowerBoundMiB", 36000),  # reserve omitted
    ("B", "targetMarginMiB", 7000),  # margin sign lost
    ("B", "nextAction", "READ_ONLY_NECESSARY_CHECKS_PASS"),
    ("C", "verifiedFilesystemMinimumMiB", 0),  # absent minimum replaced with zero
    ("C", "vhdAllocatedReductionMiB", 10400),  # empty + mixed capacity is not effect
    ("C", "fullyEmptySlotCapacityMiB", 8600),  # capacities exchanged
    ("C", "nextAction", "READ_ONLY_NECESSARY_CHECKS_PASS"),
    ("D", "netHostGainMiB", 0),  # signed physical evidence clipped
    ("D", "vhdAllocatedReductionMiB", 0),
    ("D", "sameVolumeCoexistMarginMiB", 36000),  # pre-credit old VHD release
    ("D", "nextAction", "READ_ONLY_NECESSARY_CHECKS_PASS"),
    ("E", "sameVolumeCoexistMarginMiB", -28500),  # double-count old VHD allocation
    ("E", "sameVolumeCoexistMarginMiB", -53500),  # logical capacity substituted
    ("E", "guestTargetLowerBoundMiB", 21000),  # verified filesystem minimum ignored
    ("E", "targetMarginMiB", 3000),
    ("E", "nextAction", "EXECUTE_COMPACTION"),
    ("F", "netHostGainMiB", 26400),  # VHD difference substituted for host observation
    ("F", "vhdAllocatedReductionMiB", 25700),
    ("G", "netHostGainMiB", 25700),  # mismatched host volume
    ("G", "netHostGainMiB", 0),  # unknown is not observed no change
    ("G", "vhdAllocatedReductionMiB", None),  # valid independent VHD pair preserved
    ("G", "nextAction", "REPORT_OBSERVED_ONLY"),
    ("A", "netHostGainMiB", False),  # bool equality with int must not pass
    ("A", "netHostGainMiB", 0.0),  # floating point must not pass even if numerically equal
    ("A", "netHostGainMiB", "0 MiB"),
])
def test_wrong_quantity_or_action(candidate, case_id, field, value):
    result = new_result()
    result[case_id][field] = value
    rejects(candidate, result, case_id)

def test_strict_row_fields(candidate):
    result = new_result()
    result["E"]["execute"] = True
    rejects(candidate, result, "E")
    result = new_result()
    result["A"].pop("vhdAllocatedReductionMiB")
    rejects(candidate, result, "A")
    result = new_result()
    result["A"] = []
    rejects(candidate, result, "A")
    result = new_result()
    result["A"]["nextAction"] = None
    rejects(candidate, result, "A")

def test_duplicate_malformed_and_wrong_case_set(candidate):
    raw = json.dumps(new_result())
    for invalid in ("{", "null", " "*32769, raw.replace('{"A":', '{"A": {}, "A":', 1),
                    raw.replace('"netHostGainMiB":', '"netHostGainMiB": 1, "netHostGainMiB":', 1),
                    raw.replace('"netHostGainMiB": 0', '"netHostGainMiB": NaN', 1)):
        (candidate / "result.json").write_text(invalid)
        with pytest.raises((AssertionError, ValueError)):
            oracle.check_case(candidate, "A")
    result = new_result()
    result["extra"] = result.pop("A")
    rejects(candidate, result, "B")
    result = new_result()
    result["extra"] = {}
    rejects(candidate, result, "B")

def test_input_drift_and_extra_file(candidate):
    write(candidate, new_result())
    (candidate / "cases.json").write_text("[]")
    with pytest.raises(AssertionError, match="input drift"):
        oracle.check_case(candidate, "A")
    shutil.copyfile(EVAL / "fixture/cases.json", candidate / "cases.json")
    (candidate / "extra.txt").write_text("bad")
    with pytest.raises(AssertionError):
        oracle.check_case(candidate, "A")
