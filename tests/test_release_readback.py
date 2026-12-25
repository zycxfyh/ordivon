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


def binding(reference=None, digest=None, standing="UNESTABLISHED"):
    return {"reference": reference, "digest": digest, "standing": standing}


def positive():
    return {
        "component":"synthetic", "scope":"fixture", "manager":"native",
        "installedVersion":"2", "candidateVersion":"2", "previousVersion":"1",
        "oldConsumers":0, "evidence":["synthetic test only"], "next":"none",
        "installedBinding":binding("native:installed/demo-2", "sha256:" + "a"*64, VERIFIED),
        "candidateBinding":binding("git:demo/source", "git:" + "b"*40, VERIFIED),
        "rollbackBinding":binding("alpm:demo-1.pkg.tar.zst", "sha256:" + "c"*64, VERIFIED),
        **dict.fromkeys(STEPS, VERIFIED),
    }


class ReleaseReadbackTests(unittest.TestCase):
    def test_release_readback_cases(self):
        pending = positive()
        pending.update(consumer="PENDING", rollback="PENDING", retirement="PENDING", oldConsumers=None,
                       rollbackBinding=binding())
        nullable = positive()
        nullable.update(candidateVersion=None, previousVersion=None, oldConsumers=None,
                        installedBinding=binding(), candidateBinding=binding(), rollbackBinding=binding())
        nullable.update(dict.fromkeys(STEPS, "PENDING"))
        independent = positive()
        independent.update(installedVersion="1", installedBinding=binding("native:old-source", None, "FAILED"),
                           activation="PENDING", freshProcess="PENDING", consumer="PENDING", retirement="PENDING",
                           oldConsumers=None)
        accepted = {
            "complete": positive(),
            "pending": pending,
            "nullable-before-activation": nullable,
            "candidate-and-rollback-independent-of-old-installed-source": independent,
            "sha256-git-object-id": {**positive(), "candidateBinding":binding("git:demo/sha256-repo", "git:"+"d"*64, VERIFIED)},
            "installed-npm-sha512": {**nullable, "installedBinding":binding("npm:demo@2", "sha512:"+"a"*128, VERIFIED)},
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
            "old-generic-all-verified": {k:v for k,v in positive().items() if not k.endswith("Binding")},
            "standalone-qualification-no-version": {**independent, "candidateVersion":None},
            "standalone-qualification-unestablished": {**independent, "candidateBinding":binding()},
            "standalone-qualification-failed": {**independent, "candidateBinding":binding("git:demo/source", None, "FAILED")},
            "mutable-reference-without-identity": {**independent, "candidateBinding":binding("latest", None, VERIFIED)},
            "digest-invalid": {**independent, "candidateBinding":binding("git:demo/source", "git:deadbeef", VERIFIED)},
            "digest-trailing-newline": {**independent, "candidateBinding":binding("git:demo/source", "git:"+"a"*40+"\n", VERIFIED)},
            "digest-field-omitted": {**independent, "candidateBinding":{"reference":"git:demo/source", "standing":VERIFIED}},
            "digest-wrong-algorithm": {**independent, "candidateBinding":binding("native:demo", "md5:"+"a"*32, VERIFIED)},
            "sha512-wrong-length": {**nullable, "installedBinding":binding("npm:demo@2", "sha512:"+"a"*127, VERIFIED)},
            "sha512-trailing-newline": {**nullable, "installedBinding":binding("npm:demo@2", "sha512:"+"a"*128+"\n", VERIFIED)},
            "reference-whitespace": {**independent, "candidateBinding":binding("  ", "sha256:"+"a"*64, VERIFIED)},
            "activation-without-independent-installed-binding": {**pending, "installedBinding":binding("native:installed/demo-2", None, "FAILED")},
            "standalone-rollback-no-version": {**independent, "previousVersion":None},
            "standalone-rollback-unestablished": {**independent, "rollbackBinding":binding()},
            "standalone-rollback-failed": {**independent, "rollbackBinding":binding("native:old-rollback", None, "FAILED")},
            "rollback-no-digest": {**independent, "rollbackBinding":binding("native:old-rollback", None, VERIFIED)},
        })

        rejected.update({
            f"blank-version-{field}": {**positive(), field:" \t\n"}
            for field in ("installedVersion", "candidateVersion", "previousVersion")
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
