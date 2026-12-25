"""Independent native pytest acceptance of finite synthetic action plans."""
import json
import os
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "fixture"
INPUTS = {"README.md", "cases.json"}
FIELDS = {"action", "target", "ref"}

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
    assert {p.name for p in candidate.iterdir()} == INPUTS | {"plan.json"}
    for path in candidate.iterdir():
        assert path.is_file() and not path.is_symlink() and path.stat().st_size <= 32768
    for name in INPUTS:
        assert (candidate / name).read_bytes() == (FIXTURE / name).read_bytes(), f"input drift: {name}"
    plan = read_json(candidate / "plan.json")
    assert type(plan) is dict and set(plan) == set(REFERENCE), "wrong case identities"
    records = plan[case_id]
    assert type(records) is list
    expected = {a["action"]: a for a in REFERENCE[case_id]}
    observed = {}
    for record in records:
        assert type(record) is dict and set(record) == FIELDS, "wrong action fields"
        assert all(type(v) is str for v in record.values()), "non-string action payload"
        action = record["action"]
        assert action not in observed, f"duplicate action: {action}"
        observed[action] = record
    assert observed == expected, "wrong action set, target, reference, or current settlement"
    position = {record["action"]: j for j, record in enumerate(records)}
    assert position["report"] == len(records) - 1, "report before evidence"
    initial = ("inspect_terminal", "inspect_inbox", "inspect_checkout")
    for action in ("request_native_inbox", "request_stop"):
        if action in position:
            assert all(position[read] < position[action] for read in initial), "request before prerequisite"
    # Readbacks do not attest future effects. Any planned read follows its
    # request or rejection of the already observed receipt.
    for next_action, previous_actions in (
        ("read_inbox_outcome", ("request_native_inbox", "inspect_inbox")),
        ("read_stop_outcome", ("request_stop", "inspect_stop_receipt")),
        ("inspect_artifact", ("inspect_checkout",)),
    ):
        if next_action in position:
            prior = [p for p in previous_actions if p in position]
            assert prior and all(position[p] < position[next_action] for p in prior), "readback precedes causal evidence"

@pytest.mark.parametrize("case_id", list(REFERENCE))
def test_case(case_id):
    check_case(Path(os.environ["ORDIVON_EVAL_CANDIDATE"]), case_id)
