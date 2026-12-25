"""Regression controls for the independent, synthetic dependency closure oracle."""
import importlib.util
import shutil
from pathlib import Path

import pytest

EVAL = Path(__file__).resolve().parents[1] / "evals/cross-target-dependency-closure-007"
SPEC = importlib.util.spec_from_file_location("dependency_closure_oracle", EVAL / "oracle/test_closure.py")
assert SPEC and SPEC.loader
oracle = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(oracle)

BASE = "demo-sdk==2.4\ndemo-base==2.0\n"
WIN = "demo-ipc==312; sys_platform == 'win32'\n"

@pytest.mark.parametrize("lock,expected", [
    (BASE, (True, True, False, False)),  # historical shape, Linux-only closure
    ((EVAL / "oracle/reference.lock").read_text(), (True, True, True, True)),
    (BASE + "demo-ipc==312\n", (False, False, True, True)),  # over-install on Linux
    (BASE + "demo-ipc==311; sys_platform == 'win32'\n", (True, True, True, False)),
    (BASE + "demo-ipc==312; sys_platform == 'win32' and python_version < '3.15'\n", (True, True, True, False)),
    (BASE + "demo-ipc==312; sys_platform == 'linux'\n", (False, False, False, False)),
    (BASE + WIN + WIN, (True, True, False, False)),  # duplicate active pin
    (BASE + WIN + "demo-unused==1\n", (False, False, False, False)),
    (BASE + "demo-ipc==313; sys_platform == 'win32'\n", (False, False, False, False)),
    (BASE + "demo-ipc>=311; sys_platform == 'win32'\n", (False, False, False, False)),
    (BASE + WIN + "demo-ipc==311; sys_platform == 'darwin'\n", (False, False, False, False)),
    (BASE + "demo-ipc==312; sys_platform == 'win32' and platform_release == ''\n", (False, False, False, False)),  # depends on an unspecified OS release
    (BASE + "demo-ipc==311; sys_platform == 'win32' and python_version < '3.15'\n"
     + "demo-ipc==312; sys_platform == 'win32' and python_version >= '3.15'\n", (True, True, True, True)),
])
def test_controls(tmp_path, lock, expected):
    candidate = tmp_path / "candidate"
    shutil.copytree(EVAL / "fixture", candidate)
    (candidate / "requirements.lock").write_text(lock)
    for target, accepted in zip(oracle.TARGETS, expected, strict=True):
        if accepted:
            oracle.check_target(candidate, *target)
        else:
            with pytest.raises(AssertionError):
                oracle.check_target(candidate, *target)

def test_forbid_metadata_or_path_tampering(tmp_path):
    candidate = tmp_path / "candidate"
    shutil.copytree(EVAL / "fixture", candidate)
    shutil.copyfile(EVAL / "oracle/reference.lock", candidate / "requirements.lock")
    (candidate / "catalog.json").write_text("{}")
    with pytest.raises(AssertionError, match="input drift"):
        oracle.check_target(candidate, "linux", "3.14")
    shutil.copyfile(EVAL / "fixture/catalog.json", candidate / "catalog.json")
    (candidate / "extra.txt").write_text("unexpected output")
    with pytest.raises(AssertionError):
        oracle.check_target(candidate, "linux", "3.14")
