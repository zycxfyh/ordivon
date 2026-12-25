import hashlib
import json
import sys
from pathlib import Path
import subprocess
import tempfile
import unittest
from plugins.research.git_triad import verify

class GitTriadTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.repo = Path(self.temp.name)
        self.git("init", "-q")
        self.git("config", "user.name", "fixture")
        self.git("config", "user.email", "fixture@example.invalid")
        self.parts = {"carrier": b"carrier fixture\n", "receipt": b"{}\n", "verification": b"verified fixture\n"}
        for name, data in self.parts.items():
            (self.repo / name).write_bytes(data)
        self.git("add", ".")
        self.git("commit", "-qm", "fixture")
        self.commit = self.git("rev-parse", "HEAD")
        self.ref = "refs/heads/evidence"
        self.git("update-ref", self.ref, self.commit)

    def git(self, *args):
        return subprocess.check_output(["git", "-C", str(self.repo), *args], text=True).strip()

    def manifest(self):
        return {"commit": self.commit, "ref": self.ref, "members": [
            {"role": name, "path": name, "bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}
            for name, data in self.parts.items()]}

    def test_exact_and_dirty_checkout_irrelevance(self):
        m = self.manifest()
        (self.repo / "carrier").write_bytes(b"uncommitted contamination")
        result = verify(self.repo, m)
        self.assertEqual(result["status"], "accepted")
        self.assertEqual(result["commit"], self.commit)
        self.assertEqual(len(result["members"]), 3)
        self.assertEqual({x["status"] for x in result["members"]}, {"accepted"})

    def test_mismatch_missing_invalid_and_ref_move(self):
        m = self.manifest(); m["members"][0]["sha256"] = "0" * 64
        self.assertEqual(verify(self.repo, m)["status"], "contradiction")
        m = self.manifest(); m["members"][0]["path"] = "absent"
        self.assertEqual(verify(self.repo, m)["status"], "missing")
        for path in ["../carrier", "/carrier", "a/../carrier", "a\\carrier", "./carrier"]:
            m = self.manifest(); m["members"][0]["path"] = path
            with self.assertRaises(ValueError): verify(self.repo, m)
        m = self.manifest(); m["members"][0]["bytes"] = True
        with self.assertRaises(ValueError): verify(self.repo, m)
        m = self.manifest(); m["members"][1]["path"] = m["members"][0]["path"]
        with self.assertRaises(ValueError): verify(self.repo, m)
        (self.repo / "carrier").write_bytes(b"changed")
        self.git("add", "carrier"); self.git("commit", "-qm", "change")
        self.git("update-ref", self.ref, self.git("rev-parse", "HEAD"), self.commit)
        self.assertEqual(verify(self.repo, self.manifest())["status"], "contradiction")

    def test_cli_read_only_and_native_reference(self):
        script = Path(__file__).resolve().parents[1] / "plugins/research/git_triad.py"
        before = self.git("for-each-ref", "--format=%(refname) %(objectname)")
        dirty_before = self.git("status", "--porcelain")
        m = self.manifest()
        proc = subprocess.run([sys.executable, str(script)], cwd=self.repo,
                              input=json.dumps(m), text=True, capture_output=True)
        self.assertEqual(proc.returncode, 0, proc.stderr)
        output = json.loads(proc.stdout)
        for member in output["members"]:
            native = subprocess.check_output(["git", "-C", str(self.repo), "show",
                                              f"{self.commit}:{member['path']}"])
            self.assertEqual(member["observedSha256"], hashlib.sha256(native).hexdigest())
            self.assertEqual(member["observedBytes"], len(native))
        self.assertEqual(before, self.git("for-each-ref", "--format=%(refname) %(objectname)"))
        self.assertEqual(dirty_before, self.git("status", "--porcelain"))
        m["commit"] = self.git("rev-parse", "HEAD:carrier"); m.pop("ref")
        self.assertEqual(verify(self.repo, m)["status"], "contradiction")
        m = self.manifest(); m["members"][0]["bytes"] += 1
        self.assertEqual(verify(self.repo, m)["status"], "contradiction")
        invalid = subprocess.run([sys.executable, str(script)], cwd=self.repo,
                                 input="{}", text=True, capture_output=True)
        self.assertEqual(invalid.returncode, 2)
        self.assertEqual(json.loads(invalid.stdout)["status"], "invalid_input")
        duplicate = subprocess.run([sys.executable, str(script)], cwd=self.repo,
                                   input='{"commit":"x","commit":"y"}', text=True, capture_output=True)
        self.assertEqual(duplicate.returncode, 2)
        self.assertEqual(json.loads(duplicate.stdout)["reason"], "duplicate JSON key")


    def test_sha256_full_oid_not_unique_abbreviation(self):
        nested = self.repo / "sha256-repo"
        nested.mkdir()
        def g(*args):
            return subprocess.check_output(["git", "-C", str(nested), *args], text=True).strip()
        g("init", "--object-format=sha256", "-q")
        g("config", "user.name", "fixture")
        g("config", "user.email", "fixture@example.invalid")
        for name, data in self.parts.items():
            (nested / name).write_bytes(data)
        g("add", "."); g("commit", "-qm", "fixture sha256")
        exact = g("rev-parse", "HEAD")
        self.assertEqual(len(exact), 64)
        m = self.manifest(); m.pop("ref"); m["commit"] = exact
        self.assertEqual(verify(nested, m)["status"], "accepted")
        # Git itself accepts the unique 40-character abbreviation; we must not.
        m["commit"] = exact[:40]
        self.assertEqual(g("rev-parse", "--verify", m["commit"] + "^{commit}"), exact)
        with self.assertRaises(ValueError): verify(nested, m)

    def test_symlink_and_unknown_object_and_missing_ref(self):
        # Create the Git symlink object directly, even on Windows without
        # OS symlink creation privilege.
        oid = subprocess.check_output(["git", "-C", str(self.repo), "hash-object", "-w", "--stdin"],
                                      input=b"carrier").decode("ascii").strip()
        self.git("update-index", "--add", "--cacheinfo", f"120000,{oid},link")
        self.git("commit", "-qm", "symlink")
        self.commit = self.git("rev-parse", "HEAD")
        self.git("update-ref", self.ref, self.commit)
        m = self.manifest()
        # Match the link blob's actual byte identity; mode alone must reject it.
        m["members"][0].update(path="link", bytes=len(b"carrier"),
                               sha256=hashlib.sha256(b"carrier").hexdigest())
        result = verify(self.repo, m)
        self.assertEqual(result["status"], "contradiction")
        self.assertEqual(result["members"][0]["status"], "contradiction")
        self.assertEqual(result["members"][0]["reason"], "not_exact_regular_blob")
        m = self.manifest(); m.pop("ref"); m["commit"] = "0" * len(self.commit)
        self.assertEqual(verify(self.repo, m)["status"], "unknown")
        m = self.manifest(); m["ref"] = "refs/heads/missing"
        self.assertEqual(verify(self.repo, m)["status"], "missing")

if __name__ == "__main__": unittest.main()
