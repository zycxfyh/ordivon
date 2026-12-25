# SPDX-License-Identifier: Apache-2.0
"""Verify three committed Git blobs without changing refs or the worktree.

The caller selects a local repository root as cwd and supplies a pinned commit
and expected byte identities on stdin. A successful read grants no authority.
The caller must trust the selected repository/configuration; this is not a sandbox.
"""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

ROLES = {"carrier", "receipt", "verification"}
# Keep captured stdout bounded on small machines. Larger objects are unobserved,
# not false negatives; a future streaming consumer can qualify them separately.
MAX_BLOB_BYTES = 8 * 1024 * 1024
OID = re.compile(r"(?:[0-9a-f]{40}|[0-9a-f]{64})\Z")
SHA256 = re.compile(r"[0-9a-f]{64}\Z")


def _git(repo, *args):
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    env.update(GIT_NO_LAZY_FETCH="1", GIT_OPTIONAL_LOCKS="0",
               GIT_TERMINAL_PROMPT="0", GIT_NO_REPLACE_OBJECTS="1")
    try:
        return subprocess.run(["git", "--no-replace-objects", "--literal-pathspecs",
                               "-C", str(repo), *args], env=env, capture_output=True, timeout=10)
    except (OSError, subprocess.TimeoutExpired):
        return None


def _check_manifest(m):
    if not isinstance(m, dict) or set(m) not in ({"commit", "members"}, {"commit", "ref", "members"}):
        raise ValueError("expected commit, three members, and optional full ref")
    if not isinstance(m["commit"], str) or not OID.fullmatch(m["commit"]):
        raise ValueError("commit must be a full lowercase Git object ID")
    ref = m.get("ref")
    if "ref" in m and (not isinstance(ref, str) or not ref.startswith("refs/")):
        raise ValueError("ref must be a full Git ref name")
    parts = m["members"]
    if not isinstance(parts, list) or len(parts) != 3:
        raise ValueError("exactly three members required")
    roles, paths = set(), set()
    for part in parts:
        if not isinstance(part, dict) or set(part) != {"role", "path", "bytes", "sha256"}:
            raise ValueError("invalid member shape")
        role, path, size, digest = (part[k] for k in ("role", "path", "bytes", "sha256"))
        if not isinstance(role, str) or role not in ROLES or role in roles:
            raise ValueError("three distinct carrier/receipt/verification roles required")
        if (not isinstance(path, str) or not path or "\\" in path
                or any(ord(c) < 32 or ord(c) == 127 for c in path)
                or any(c in ("", ".", "..") for c in path.split("/"))
                or path in paths):
            raise ValueError("unique literal relative paths required")
        if type(size) is not int or size < 0 or not isinstance(digest, str) or not SHA256.fullmatch(digest):
            raise ValueError("expected nonnegative byte count and lowercase SHA-256")
        roles.add(role); paths.add(path)


def _ref(repo, name):
    check = _git(repo, "check-ref-format", name)
    if check is None:
        return "unknown", None
    if check.returncode != 0:
        raise ValueError("invalid ref name")
    exists = _git(repo, "show-ref", "--exists", name)
    if exists is None or exists.returncode not in (0, 2):
        return "unknown", None
    if exists.returncode == 2:
        return "missing", None
    actual = _git(repo, "show-ref", "--verify", "--hash", name)
    if actual is None or actual.returncode:
        return "unknown", None
    return "accepted", actual.stdout.decode("ascii", errors="replace").strip()


def _member(repo, commit, expected):
    result = {"role": expected["role"], "path": expected["path"]}
    def finish(status, reason, **fields):
        return dict(result, status=status, reason=reason, **fields)
    listing = _git(repo, "ls-tree", "-z", commit, "--", expected["path"])
    if listing is None or listing.returncode:
        return finish("unknown", "tree_unavailable")
    if not listing.stdout:
        return finish("missing", "path_absent")
    entries = listing.stdout.rstrip(b"\x00").split(b"\x00")
    if len(entries) != 1:
        return finish("contradiction", "ambiguous_tree_entry")
    try:
        header, actual_path = entries[0].split(b"\t", 1)
        mode, kind, oid = header.decode("ascii").split()
    except (ValueError, UnicodeError):
        return finish("unknown", "tree_protocol_error")
    if actual_path != expected["path"].encode("utf-8") or kind != "blob" or mode not in ("100644", "100755") or not OID.fullmatch(oid):
        return finish("contradiction", "not_exact_regular_blob")
    size = _git(repo, "cat-file", "-s", oid)
    if size is None or size.returncode:
        return finish("unknown", "blob_unavailable", objectId=oid)
    try:
        count = int(size.stdout)
    except ValueError:
        return finish("unknown", "invalid_blob_size", objectId=oid)
    if count != expected["bytes"]:
        return finish("contradiction", "byte_count_mismatch", objectId=oid, observedBytes=count)
    if count > MAX_BLOB_BYTES:
        return finish("unknown", "outside_local_read_budget", objectId=oid, observedBytes=count)
    blob = _git(repo, "cat-file", "blob", oid)
    if blob is None or blob.returncode:
        return finish("unknown", "blob_unavailable", objectId=oid)
    observed = hashlib.sha256(blob.stdout).hexdigest()
    evidence = {"objectId": oid, "observedBytes": len(blob.stdout), "observedSha256": observed}
    if len(blob.stdout) != count or observed != expected["sha256"]:
        return finish("contradiction", "blob_bytes_mismatch", **evidence)
    return finish("accepted", "exact_bytes", **evidence)


def verify(repo, manifest):
    _check_manifest(manifest)
    repo = Path(repo).resolve()
    # Only a caller-selected local root, not a subdirectory that silently
    # resolves another repository. Bare repositories are outside this CLI scope.
    top = _git(repo, "rev-parse", "--show-toplevel")
    if top is None or top.returncode or Path(os.fsdecode(top.stdout.rstrip(b"\n"))).resolve() != repo:
        raise ValueError("run at the selected local Git worktree root")
    commit, ref = manifest["commit"], manifest.get("ref")
    result = {"commit": commit, "ref": ref, "members": []}
    object_format = _git(repo, "rev-parse", "--show-object-format")
    if object_format is None or object_format.returncode:
        return dict(result, status="unknown", reason="object_format_unavailable")
    width = {b"sha1": 40, b"sha256": 64}.get(object_format.stdout.strip())
    if width is None:
        return dict(result, status="unknown", reason="unsupported_object_format")
    if len(commit) != width:
        raise ValueError("commit must be a full object ID for this repository format")
    if ref is not None:
        standing, observed = _ref(repo, ref)
        if standing != "accepted":
            return dict(result, status=standing, reason="ref_unavailable")
        if observed != commit:
            return dict(result, status="contradiction", reason="ref_commit_mismatch", observedCommit=observed)
    kind = _git(repo, "cat-file", "-t", commit)
    if kind is None or kind.returncode:
        return dict(result, status="unknown", reason="commit_unavailable")
    if kind.stdout.strip() != b"commit":
        return dict(result, status="contradiction", reason="object_not_commit")
    resolved = _git(repo, "rev-parse", "--verify", commit + "^{commit}")
    if resolved is None or resolved.returncode:
        return dict(result, status="unknown", reason="commit_resolution_unavailable")
    if resolved.stdout.strip() != commit.encode("ascii"):
        return dict(result, status="contradiction", reason="commit_identity_mismatch")
    members = [_member(repo, commit, m) for m in manifest["members"]]
    result["members"] = members
    # Bracketing ref observations are not an atomic lock or ABA isolation.
    # The member evidence is bound to the pinned commit, not a moving ref.
    if ref is not None and _ref(repo, ref) != ("accepted", commit):
        return dict(result, status="unknown", reason="ref_changed_during_read")
    states = {m["status"] for m in members}
    status = next(s for s in ("contradiction", "unknown", "missing", "accepted") if s in states)
    return dict(result, status=status, reason="member_verdicts")


def _object_without_duplicates(pairs):
    output = {}
    for key, value in pairs:
        if key in output:
            raise ValueError("duplicate JSON key")
        output[key] = value
    return output


def main():
    try:
        raw = sys.stdin.read(65537)
        if len(raw) > 65536:
            raise ValueError("manifest exceeds local input budget")
        result = verify(Path.cwd(), json.loads(raw, object_pairs_hook=_object_without_duplicates))
    except (ValueError, UnicodeError) as exc:
        print(json.dumps({"status": "invalid_input", "reason": str(exc)}, sort_keys=True))
        return 2
    print(json.dumps(result, sort_keys=True))
    return 0 if result["status"] == "accepted" else 1


if __name__ == "__main__":
    sys.exit(main())
