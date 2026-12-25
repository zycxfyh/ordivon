"""Native pytest process controls: a suppressed result cannot qualify a core run."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


class CoreEvidenceGateTests(unittest.TestCase):
    def test_native_exit_contract(self):
        cases = {
            "pass": ("def test_ok(): assert True", 0),
            "failure": ("def test_bad(): assert False", 1),
            "all_skip": ("import pytest\n@pytest.mark.skip(reason='fixture')\ndef test_skip(): pass", 1),
            "mixed_skip": ("import pytest\ndef test_ok(): assert True\n@pytest.mark.skip(reason='fixture')\ndef test_skip(): pass", 1),
            "xfail": ("import pytest\n@pytest.mark.xfail(reason='fixture')\ndef test_bad(): assert False", 1),
            "xpass": ("import pytest\n@pytest.mark.xfail(reason='fixture')\ndef test_ok(): assert True", 1),
            "module_skip": ("import pytest\npytest.skip('fixture', allow_module_level=True)", 5),
            "mixed_module_skip": ("import pytest\npytest.skip('fixture', allow_module_level=True)", 1),
            "collect_only": ("def test_ok(): assert True", 1),
            "empty": ("", 5),
            "collection_error": ("import deliberately_absent_gate_fixture", 2),
        }
        with tempfile.TemporaryDirectory() as directory:
            for name, (source, expected) in cases.items():
                with self.subTest(name=name):
                    root = Path(directory) / name
                    tests = root / "tests"
                    tests.mkdir(parents=True)
                    shutil.copyfile(ROOT / "pytest.ini", root / "pytest.ini")
                    shutil.copyfile(ROOT / "tests/conftest.py", tests / "conftest.py")
                    (tests / "test_control.py").write_text(source, encoding="utf-8")
                    if name == "mixed_module_skip":
                        (tests / "test_other.py").write_text("def test_ok(): assert True", encoding="utf-8")
                    command = [sys.executable, "-B", "-m", "pytest", "tests", "-q"]
                    if name == "collect_only":
                        command.append("--collect-only")
                    result = subprocess.run(
                        command,
                        cwd=root, capture_output=True, text=True, timeout=15,
                    )
                    self.assertEqual(result.returncode, expected, result.stdout + result.stderr)


if __name__ == "__main__":
    unittest.main()
