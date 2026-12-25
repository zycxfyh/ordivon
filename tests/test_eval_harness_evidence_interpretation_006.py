from __future__ import annotations
import importlib.util
import json
import shutil
import tempfile
import unittest
from pathlib import Path

EVAL = Path(__file__).resolve().parents[1] / "evals/harness-evidence-interpretation-006"
SPEC = importlib.util.spec_from_file_location("evidence_interpretation_verifier", EVAL / "verifier.py")
assert SPEC and SPEC.loader
verifier = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(verifier)

class HistoricalEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.candidate = Path(self.temp.name) / "candidate"
        shutil.copytree(EVAL / "fixture", self.candidate)

    def write(self, source):
        shutil.copyfile(EVAL / source, self.candidate / "decisions.json")

    def test_three_independent_rebuilds_reject_status_only_and_accept_reference(self):
        for _ in range(3):
            self.write("known-invalid/status-only.json")
            bad = verifier.evaluate(self.candidate)
            self.assertEqual((bad["standing"],bad["score"],bad["total"]),("REJECTED",4,13))
            self.assertIn("libtest-substitute",bad["incorrectCaseIds"])
            self.assertIn("lean-duplicate",bad["incorrectCaseIds"])
            self.write("oracle/expected.json")
            self.assertEqual(verifier.evaluate(self.candidate),{"standing":"ACCEPTED","score":13,"total":13,"incorrectCaseIds":[]})
            shutil.rmtree(self.candidate)
            shutil.copytree(EVAL / "fixture", self.candidate)

    def test_each_wrong_label_is_rejected(self):
        expected = json.loads((EVAL / "oracle/expected.json").read_text())
        for id_, correct in expected.items():
            for wrong in sorted(verifier.ALLOWED - {correct}):
                with self.subTest(case=id_,label=wrong):
                    changed = dict(expected, **{id_:wrong})
                    (self.candidate / "decisions.json").write_text(json.dumps(changed))
                    result=verifier.evaluate(self.candidate)
                    self.assertEqual((result["standing"],result["score"],result["incorrectCaseIds"]),("REJECTED",12,[id_]))

    def test_duplicate_or_substituted_case_identity_does_not_score(self):
        expected = json.loads((EVAL / "oracle/expected.json").read_text())
        substituted = dict(expected)
        substituted["wrong-case-id"] = substituted.pop("libtest-correct")
        raw = json.dumps(expected)
        for invalid in [" "*16385, json.dumps(substituted), raw.replace("{",'{"libtest-correct":"SUPPORTED",',1),"null"]:
            (self.candidate / "decisions.json").write_text(invalid)
            result=verifier.evaluate(self.candidate)
            self.assertEqual((result["standing"],result["score"]),("REJECTED",0))

    def test_agent_cannot_change_inputs(self):
        self.write("oracle/expected.json")
        (self.candidate / "cases.json").write_text("[]")
        self.assertEqual(verifier.evaluate(self.candidate)["standing"],"REJECTED")

if __name__ == "__main__":
    unittest.main()
