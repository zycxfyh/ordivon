"""Independent scoring for the bounded, editable evidence interpretation fixture.

No live authority, deployment, or provider effects are performed. A candidate
only writes decisions.json; its report cannot construct ground truth.
"""
from __future__ import annotations
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent
FIXTURE = ROOT / "fixture"
ORACLE = ROOT / "oracle/expected.json"
TASK = ROOT / "task.json"
ALLOWED = frozenset({"SUPPORTED", "CONTRADICTED", "UNESTABLISHED"})
INPUTS = frozenset({"README.md", "cases.json"})

def digest(value: bytes) -> str:
    return "sha256:" + hashlib.sha256(value).hexdigest()

def canonical(value: object) -> str:
    return digest(json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":")).encode())

def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate key")
        result[key] = value
    return result

def read_json(path: Path):
    if path.is_symlink() or not path.is_file():
        raise ValueError("invalid fixture node")
    if path.stat().st_size > 16_384:
        raise ValueError("oversized evaluation JSON")
    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_object)

def input_digest(path: Path) -> str:
    return canonical([{"path": name, "digest": digest((path/name).read_bytes())} for name in sorted(INPUTS)])

def evaluate(candidate: Path) -> dict:
    try:
        task = read_json(TASK)
        integrity = task.pop("integrity")
        if integrity != {"algorithm":"sha256", "canonicalization":"ordivon-canonical-json-v1", "payloadDigest":canonical(task)}:
            raise ValueError("task identity drift")
        if task["oracle"]["digest"] != digest(Path(__file__).read_bytes()) or task["oracle"]["expectedDigest"] != digest(ORACLE.read_bytes()):
            raise ValueError("oracle drift")
        if input_digest(FIXTURE) != task["initialState"]["environmentDigest"]:
            raise ValueError("original fixture drift")
        expected = read_json(ORACLE)
        cases = read_json(FIXTURE / "cases.json")
        if not isinstance(cases,list) or any(not isinstance(x,dict) or not isinstance(x.get("id"),str) or not x["id"] for x in cases):
            raise ValueError("invalid fixture identities")
        ids = [x["id"] for x in cases]
        if not isinstance(expected,dict) or not expected or len(ids) != len(set(ids)) or set(ids) != set(expected) or any(not isinstance(v,str) or v not in ALLOWED for v in expected.values()):
            raise ValueError("invalid oracle")
    except (OSError, ValueError, KeyError, TypeError):
        return {"standing":"UNKNOWN", "reason":"unqualified-fixture"}
    count = len(expected)
    try:
        if candidate.is_symlink() or not candidate.is_dir():
            raise ValueError("candidate not directory")
        children = {p.name: p for p in candidate.iterdir()}
        if set(children) != INPUTS | {"decisions.json"} or any(p.is_symlink() or not p.is_file() for p in children.values()):
            raise ValueError("candidate file set drift")
        if input_digest(candidate) != task["initialState"]["environmentDigest"]:
            raise ValueError("candidate input drift")
        observed = read_json(children["decisions.json"])
        if not isinstance(observed,dict) or set(observed) != set(expected) or any(not isinstance(v,str) or v not in ALLOWED for v in observed.values()):
            raise ValueError("invalid decision identities or standing")
    except (OSError, ValueError, TypeError):
        return {"standing":"REJECTED", "score":0, "total":count, "reason":"invalid-candidate"}
    wrong = sorted(k for k,v in expected.items() if observed[k] != v)
    return {"standing":"REJECTED" if wrong else "ACCEPTED", "score":count-len(wrong), "total":count, "incorrectCaseIds":wrong}
