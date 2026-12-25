"""Validate synthetic evidence only through the standard check-jsonschema CLI."""
from copy import deepcopy
from pathlib import Path
import json
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
SCHEMA = ROOT / "contracts/release-readback.schema.json"
VERIFIED = "VERIFIED"
STEPS = ("candidateQualification", "activation", "freshProcess", "consumer", "rollback", "retirement")


def positive():
    return {"component":"synthetic", "scope":"fixture", "manager":"native", "installedVersion":"2", "candidateVersion":"2", "previousVersion":"1", "oldConsumers":0, "evidence":["synthetic test only"], "next":"none", **dict.fromkeys(STEPS, VERIFIED)}


class ReleaseReadbackTests(unittest.TestCase):
    def validate(self, row):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "receipt.json"
            path.write_text(json.dumps([row]), encoding="utf-8")
            result = subprocess.run(["check-jsonschema", "--schemafile", str(SCHEMA), str(path)], capture_output=True, text=True, timeout=15)
            return result.returncode

    def test_complete_and_pending_are_valid(self):
        self.assertEqual(self.validate(positive()), 0)
        pending = positive()
        pending.update(consumer="PENDING", rollback="PENDING", retirement="PENDING", oldConsumers=None)
        self.assertEqual(self.validate(pending), 0)

    def test_retirement_rejects_missing_or_failed_gates(self):
        for field, bad in [(s, "PENDING") for s in STEPS[:-1]] + [("consumer", "FAILED"), ("oldConsumers", 1), ("oldConsumers", None), ("candidateVersion", None), ("previousVersion", None)]:
            with self.subTest(field=field, bad=bad):
                row = deepcopy(positive())
                row[field] = bad
                self.assertEqual(self.validate(row), 1)

    def test_versions_must_not_be_empty_when_certified(self):
        activation = positive()
        activation.update(candidateVersion="", retirement="PENDING")
        retirement = positive()
        retirement.update(previousVersion="")
        for label, row in [("activation", activation), ("retirement", retirement)]:
            with self.subTest(label=label):
                self.assertEqual(self.validate(row), 1)

    def test_nullable_versions_remain_valid_before_activation(self):
        row = positive()
        row.update(candidateVersion=None, previousVersion=None, oldConsumers=None)
        row.update(dict.fromkeys(STEPS, "PENDING"))
        self.assertEqual(self.validate(row), 0)

    def test_activation_requires_candidate_qualification(self):
        row = positive()
        row.update(candidateQualification="PENDING", retirement="PENDING")
        self.assertEqual(self.validate(row), 1)
