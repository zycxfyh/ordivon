"""Independent native pytest check of a synthetic finite pin projection."""
import io
import json
import os
import tokenize
from pathlib import Path

import pytest
from packaging.requirements import Requirement
from packaging.utils import canonicalize_name
from packaging.version import Version

FIXTURE = Path(__file__).resolve().parents[1] / "fixture"
TARGETS = [(system, version) for system in ("linux", "win32") for version in ("3.14", "3.15")]

def environment(system, version):
    windows = system == "win32"
    return {
        "implementation_name": "cpython", "implementation_version": version + ".0",
        "os_name": "nt" if windows else "posix", "platform_machine": "AMD64" if windows else "x86_64",
        "platform_release": "", "platform_system": "Windows" if windows else "Linux",
        "platform_version": "", "python_full_version": version + ".0",
        "platform_python_implementation": "CPython", "python_version": version,
        "sys_platform": system, "extra": "",
    }

def active(requirement, target):
    return requirement.marker is None or requirement.marker.evaluate(target)

def check_target(candidate, system, version):
    unchanged = ("README.md", "requirements.in", "catalog.json")
    assert candidate.is_dir() and not candidate.is_symlink()
    assert {p.name for p in candidate.iterdir()} == {*unchanged, "requirements.lock"}
    for path in candidate.iterdir():
        assert path.is_file() and not path.is_symlink() and path.stat().st_size <= 8192
    for name in unchanged:
        assert (candidate / name).read_bytes() == (FIXTURE / name).read_bytes(), f"input drift: {name}"

    catalog = json.loads((FIXTURE / "catalog.json").read_bytes())
    rows = [Requirement(s) for s in (candidate / "requirements.lock").read_text().splitlines()
            if s.strip() and not s.lstrip().startswith("#")]
    target = environment(system, version)
    chosen = {}
    for row in rows:
        name = canonicalize_name(row.name)
        specifiers = list(row.specifier)
        assert not row.extras and row.url is None
        if row.marker is not None:
            # Let packaging parse PEP 508 first; inspect normalized marker names,
            # not literal string values or packaging's private AST.
            names = {t.string for t in tokenize.generate_tokens(io.StringIO(str(row.marker)).readline)
                     if t.type == tokenize.NAME}
            assert names <= {"sys_platform", "python_version", "and", "or", "in", "not"}, f"unsupported marker variable: {row}"
        assert len(specifiers) == 1 and specifiers[0].operator == "==" and "*" not in specifiers[0].version
        pin = specifiers[0].version
        assert name in catalog and pin in catalog[name], f"not in finite catalog: {row}"
        assert any(active(row, environment(*t)) for t in TARGETS), f"dead marker: {row}"
        if active(row, target):
            assert name not in chosen, f"duplicate active pin: {name}"
            chosen[name] = pin

    pending = [Requirement(s) for s in (FIXTURE / "requirements.in").read_text().splitlines() if s.strip()]
    reachable = set()
    while pending:
        requirement = pending.pop()
        if not active(requirement, target):
            continue
        name = canonicalize_name(requirement.name)
        assert name in chosen, f"missing closure dependency: {name}"
        pin = chosen[name]
        assert Version(pin) in requirement.specifier, f"incompatible pin: {name}=={pin} requires {requirement}"
        if name not in reachable:
            reachable.add(name)
            pending.extend(Requirement(r) for r in catalog[name][pin])
    assert set(chosen) == reachable, f"unreachable pin(s): {set(chosen)-reachable}"
    assert chosen["demo-sdk"] == "2.4" and chosen["demo-base"] == "2.0"

@pytest.mark.parametrize("system,version", TARGETS)
def test_target_closure(system, version):
    check_target(Path(os.environ.get("ORDIVON_EVAL_CANDIDATE", FIXTURE)), system, version)
