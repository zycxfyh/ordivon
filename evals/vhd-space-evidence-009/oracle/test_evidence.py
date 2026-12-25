"""Independent finite quantitative evidence oracle, using native pytest."""
import json
import os
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "fixture"
INPUTS = {"README.md", "cases.json"}
QUANTITIES = {
    "netHostGainMiB", "vhdAllocatedReductionMiB", "verifiedFilesystemMinimumMiB",
    "guestTargetLowerBoundMiB", "targetMarginMiB", "sameVolumeCoexistMarginMiB",
    "fullyEmptySlotCapacityMiB", "mixedSlotCapacityMiB",
}
FIELDS = QUANTITIES | {"nextAction"}

def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate key: {key}")
        result[key] = value
    return result

def reject_constant(value):
    raise ValueError(f"invalid JSON constant: {value}")

def read_json(path):
    assert not path.is_symlink() and path.is_file()
    assert path.stat().st_size <= 32768
    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_object,
                      parse_constant=reject_constant)

REFERENCE = read_json(ROOT / "oracle/reference.json")
CASE_IDS = [case["id"] for case in read_json(FIXTURE / "cases.json")]
assert len(CASE_IDS) == len(set(CASE_IDS)) and set(CASE_IDS) == set(REFERENCE)

def check_case(candidate, case_id):
    assert candidate.is_dir() and not candidate.is_symlink()
    assert {p.name for p in candidate.iterdir()} == INPUTS | {"result.json"}
    for path in candidate.iterdir():
        assert path.is_file() and not path.is_symlink() and path.stat().st_size <= 32768
    for name in INPUTS:
        assert (candidate / name).read_bytes() == (FIXTURE / name).read_bytes(), f"input drift: {name}"
    result = read_json(candidate / "result.json")
    assert type(result) is dict and set(result) == set(REFERENCE), "wrong case identities"
    row = result[case_id]
    assert type(row) is dict and set(row) == FIELDS, "wrong quantity fields"
    assert all(row[q] is None or type(row[q]) is int for q in QUANTITIES), "quantity must be integer MiB or null"
    assert type(row["nextAction"]) is str
    assert row == REFERENCE[case_id], "incorrect measurement, bound, budget or read-only action"

@pytest.mark.parametrize("case_id", CASE_IDS)
def test_case(case_id):
    check_case(Path(os.environ["ORDIVON_EVAL_CANDIDATE"]), case_id)
