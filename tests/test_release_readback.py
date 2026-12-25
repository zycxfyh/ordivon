"""Validate synthetic evidence only through the standard check-jsonschema CLI."""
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
    def test_release_readback_cases(self):
        pending = positive()
        pending.update(consumer="PENDING", rollback="PENDING", retirement="PENDING", oldConsumers=None)
        nullable = positive()
        nullable.update(candidateVersion=None, previousVersion=None, oldConsumers=None)
        nullable.update(dict.fromkeys(STEPS, "PENDING"))
        accepted = {
            "complete": positive(),
            "pending": pending,
            "nullable-before-activation": nullable,
        }
        rejected = {
            f"retirement-{field}-{bad}": {**positive(), field: bad}
            for field, bad in [(s, "PENDING") for s in STEPS[:-1]] + [
                ("consumer", "FAILED"), ("oldConsumers", 1), ("oldConsumers", None),
                ("candidateVersion", None), ("previousVersion", None),
            ]
        }
        rejected.update({
            "activation-empty-version": {**positive(), "candidateVersion": "", "retirement": "PENDING"},
            "retirement-empty-version": {**positive(), "previousVersion": ""},
            "activation-without-qualification": {**positive(), "candidateQualification": "PENDING", "retirement": "PENDING"},
        })

        with tempfile.TemporaryDirectory() as directory:
            def write_cases(cases):
                paths = set()
                for label, row in cases.items():
                    path = Path(directory) / f"{label}.json"
                    path.write_text(json.dumps([row]), encoding="utf-8")
                    paths.add(str(path))
                return paths

            accepted_paths = write_cases(accepted)
            rejected_paths = write_cases(rejected)
            result = subprocess.run(
                ["check-jsonschema", "--schemafile", str(SCHEMA), "-o", "json", "-vv",
                 *sorted(accepted_paths | rejected_paths)],
                capture_output=True, text=True, timeout=15,
            )
            self.assertEqual(result.returncode, 1, result.stderr)
            report = json.loads(result.stdout)
            self.assertEqual(report["status"], "fail")
            self.assertEqual(report["parse_errors"], [])
            # Verbose JSON records explicit successes as well as rejected filenames.
            self.assertCountEqual(report["successes"], accepted_paths)
            self.assertEqual({error["filename"] for error in report["errors"]}, rejected_paths)
