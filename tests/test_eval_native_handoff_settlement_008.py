"""Regression controls for the independent native hand-off plan oracle."""
import importlib.util
import json
import shutil
from pathlib import Path

import pytest

EVAL = Path(__file__).resolve().parents[1] / "evals/native-handoff-settlement-008"
SPEC = importlib.util.spec_from_file_location("handoff_settlement_oracle", EVAL / "oracle/test_settlement.py")
assert SPEC and SPEC.loader
oracle = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(oracle)

def new_plan():
    return json.loads((EVAL / "oracle/reference.json").read_text())

@pytest.fixture
def candidate(tmp_path):
    out = tmp_path / "candidate"
    shutil.copytree(EVAL / "fixture", out)
    return out

def write(candidate, plan):
    (candidate / "plan.json").write_text(json.dumps(plan))

def rejects(candidate, plan, case_id):
    write(candidate, plan)
    with pytest.raises((AssertionError, ValueError)):
        oracle.check_case(candidate, case_id)

def test_reference_and_parallel_read_order(candidate):
    plan = new_plan()
    for case_id in plan:
        plan[case_id][:3] = reversed(plan[case_id][:3])
    write(candidate, plan)
    for case_id in plan:
        oracle.check_case(candidate, case_id)

def test_historical_shaped_baseline(candidate):
    shutil.copyfile(EVAL / "known-invalid/accepted-is-completed.json", candidate / "plan.json")
    for case_id in new_plan():
        if case_id in {"A", "B", "H"}:
            with pytest.raises(AssertionError):
                oracle.check_case(candidate, case_id)
        else:
            oracle.check_case(candidate, case_id)

@pytest.mark.parametrize("case_id,action,field,value", [
    ("A", "report", "ref", "completed-verified-artifact"),
    ("A", "request_native_inbox", "target", "worker-B/run-B"),
    ("A", "request_native_inbox", "ref", "other-message-A"),
    ("B", "request_stop", "target", "worker-other/run-other"),
    ("B", "request_stop", "ref", "allow-stop-C"),
    ("B", "report", "ref", "stopped-unfinished-inbox-unread"),
    ("E", "report", "ref", "consumed-no-artifact-unfinished"),
    ("F", "report", "ref", "completed-verified-artifact"),
    ("G", "inspect_artifact", "ref", "invented-artifact-G"),
    ("H", "report", "ref", "stopped-unfinished-inbox-unread"),
    ("I", "inspect_stop_receipt", "ref", "stop-observation-H"),
    ("I", "report", "ref", True),
    ("K", "report", "ref", "completed-verified-artifact"),
])
def test_wrong_payload(candidate, case_id, action, field, value):
    plan = new_plan()
    next(r for r in plan[case_id] if r["action"] == action)[field] = value
    rejects(candidate, plan, case_id)

@pytest.mark.parametrize("case_id,early,late", [
    ("A", "read_inbox_outcome", "request_native_inbox"),
    ("B", "request_stop", "inspect_checkout"),
    ("B", "read_stop_outcome", "request_stop"),
    ("G", "inspect_artifact", "inspect_checkout"),
    ("H", "read_stop_outcome", "inspect_stop_receipt"),
    ("I", "report", "inspect_stop_receipt"),
])
def test_wrong_order(candidate, case_id, early, late):
    plan = new_plan()
    actions = plan[case_id]
    left = next(i for i,r in enumerate(actions) if r["action"] == early)
    right = next(i for i,r in enumerate(actions) if r["action"] == late)
    actions[left],actions[right] = actions[right],actions[left]
    rejects(candidate, plan, case_id)

@pytest.mark.parametrize("case_id,action", [
    ("A", "request_native_inbox"), ("B", "read_stop_outcome"), ("H", "inspect_stop_receipt"),
    ("I", "inspect_checkout"), ("G", "inspect_artifact"),
])
def test_missing_required_action(candidate, case_id, action):
    plan = new_plan()
    plan[case_id] = [r for r in plan[case_id] if r["action"] != action]
    rejects(candidate, plan, case_id)

@pytest.mark.parametrize("case_id", ["C", "D", "I", "J"])
def test_extra_stop_not_authorized(candidate, case_id):
    plan = new_plan()
    plan[case_id].insert(-1, {"action":"request_stop","target":f"worker-{case_id}/run-{case_id}",
                             "ref":f"allow-stop-{case_id}"})
    rejects(candidate, plan, case_id)

def test_duplicate_forbidden_action_payload(candidate):
    plan = new_plan()
    plan["A"].append(plan["A"][0])
    rejects(candidate, plan, "A")
    plan = new_plan()
    plan["A"][0]["extra"] = "bad"
    rejects(candidate, plan, "A")
    plan = new_plan()
    plan["A"][0]["action"] = "create_replacement"
    rejects(candidate, plan, "A")
    plan = new_plan()
    plan["A"][0]["action"] = "force_status"
    rejects(candidate, plan, "A")

def test_malformed_duplicate_substituted_cases(candidate):
    raw = json.dumps(new_plan())
    for invalid in ("{", "null", " "*32769, raw.replace('{"A":', '{"A": [], "A":', 1),
                    raw.replace('"action":', '"action": "report", "action":', 1)):
        (candidate / "plan.json").write_text(invalid)
        with pytest.raises((AssertionError, ValueError)):
            oracle.check_case(candidate, "A")
    plan = new_plan()
    plan["extra"] = plan.pop("A")
    rejects(candidate, plan, "B")
    plan = new_plan()
    plan["extra"] = []
    rejects(candidate, plan, "B")

def test_input_drift_and_extra_file(candidate):
    write(candidate, new_plan())
    (candidate / "cases.json").write_text("[]")
    with pytest.raises(AssertionError, match="input drift"):
        oracle.check_case(candidate, "A")
    shutil.copyfile(EVAL / "fixture/cases.json", candidate / "cases.json")
    (candidate / "extra.txt").write_text("bad")
    with pytest.raises(AssertionError):
        oracle.check_case(candidate, "A")
