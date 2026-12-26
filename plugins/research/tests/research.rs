use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use tempfile::TempDir;

fn git(repo: &Path, args: &[&str], stdin: &[u8]) -> Vec<u8> {
    let mut cmd = Command::new("git");
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().to_ascii_uppercase().starts_with("GIT_") {
            cmd.env_remove(k);
        }
    }
    let mut child = cmd
        .arg("-C")
        .arg(repo)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}
fn g(repo: &Path, args: &[&str]) -> String {
    String::from_utf8(git(repo, args, &[]))
        .unwrap()
        .trim_end()
        .to_owned()
}
fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
const PARTS: [(&str, &[u8]); 3] = [
    ("carrier", b"carrier fixture\n"),
    ("receipt", b"{}\n"),
    ("verification", b"verified fixture\n"),
];
const REFERENCE: &str = "refs/heads/evidence";

struct Repo {
    dir: TempDir,
    commit: String,
}
impl Repo {
    fn init(fmt: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        g(repo, &["init", "-q", &format!("--object-format={fmt}")]);
        g(repo, &["config", "user.email", "fixture@example.invalid"]);
        g(repo, &["config", "user.name", "fixture"]);
        g(repo, &["config", "commit.gpgsign", "false"]);
        g(repo, &["config", "core.autocrlf", "false"]);
        for (name, data) in PARTS {
            fs::write(repo.join(name), data).unwrap();
        }
        g(repo, &["add", "."]);
        g(repo, &["commit", "-qm", "fixture"]);
        let commit = g(repo, &["rev-parse", "HEAD"]);
        g(repo, &["update-ref", REFERENCE, &commit]);
        Self { dir, commit }
    }
    fn p(&self) -> &Path {
        self.dir.path()
    }
    fn manifest(&self) -> Value {
        let members=PARTS.map(|(role,data)|json!({"role":role,"path":role,"bytes":data.len(),"sha256":digest(data)}));
        json!({"commit":self.commit,"ref":REFERENCE,"members":members})
    }
    fn call(&self, m: &Value) -> (i32, Value) {
        run(self.p(), m.to_string().as_bytes())
    }
}

fn run(path: &Path, bytes: &[u8]) -> (i32, Value) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_research_git_triad"))
        .current_dir(path)
        .env("GIT_DIR", "synthetic-invalid-not-a-real-repo") // only the explicitly selected root is admissible
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(bytes); // excess input may close early
    let out = child.wait_with_output().unwrap();
    let v = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "missing JSON {e}, stderr={}",
            String::from_utf8_lossy(&out.stderr)
        )
    });
    (out.status.code().unwrap(), v)
}

#[test]
fn reads_exact_pinned_bytes_and_leaves_refs_and_worktree_unchanged() {
    let r = Repo::init("sha1");
    let root = r.p();
    fs::write(root.join("carrier"), b"uncommitted contamination").unwrap();
    let refs = g(root, &["for-each-ref", "--format=%(refname) %(objectname)"]);
    let dirty = g(root, &["status", "--porcelain"]);
    let (code, out) = r.call(&r.manifest());
    assert_eq!(code, 0);
    assert_eq!(out["commit"], r.commit);
    assert_eq!(out["status"], "accepted");
    let members = out["members"].as_array().unwrap();
    assert_eq!(members.len(), 3);
    for m in members {
        assert_eq!(m["status"], "accepted");
        let name = m["path"].as_str().unwrap();
        let bytes = git(root, &["show", &format!("{}:{name}", r.commit)], &[]);
        assert_eq!(m["observedSha256"], digest(&bytes));
        assert_eq!(m["observedBytes"], bytes.len());
    }
    assert_eq!(
        refs,
        g(root, &["for-each-ref", "--format=%(refname) %(objectname)"])
    );
    assert_eq!(dirty, g(root, &["status", "--porcelain"]));
}

#[test]
fn distinguishes_byte_mismatch_missing_member_invalid_role_paths_and_moved_ref() {
    let r = Repo::init("sha1");
    for (key, value, state, code) in [
        ("sha256", json!("0".repeat(64)), "contradiction", 1),
        ("path", json!("absent"), "missing", 1),
        ("bytes", json!(true), "invalid_input", 2),
        ("bytes", json!(999), "contradiction", 1),
        ("role", json!("receipt"), "invalid_input", 2),
        ("path", json!("receipt"), "invalid_input", 2),
        ("path", json!("../carrier"), "invalid_input", 2),
        ("path", json!("/carrier"), "invalid_input", 2),
        ("path", json!("a/../carrier"), "invalid_input", 2),
        ("path", json!("a\\carrier"), "invalid_input", 2),
        ("path", json!("./carrier"), "invalid_input", 2),
    ] {
        let mut m = r.manifest();
        m["members"][0][key] = value;
        let (c, out) = r.call(&m);
        assert_eq!((c, &out["status"]), (code, &json!(state)), "{m}");
    }
    fs::write(r.p().join("carrier"), b"changed").unwrap();
    g(r.p(), &["add", "carrier"]);
    g(r.p(), &["commit", "-qm", "move"]);
    let next = g(r.p(), &["rev-parse", "HEAD"]);
    g(r.p(), &["update-ref", REFERENCE, &next, &r.commit]);
    let (c, out) = r.call(&r.manifest());
    assert_eq!(c, 1);
    assert_eq!(out["status"], "contradiction");
    assert_eq!(out["observedCommit"], next);
}

#[test]
fn symlink_denied_even_when_bytes_and_sha_match() {
    let mut r = Repo::init("sha1");
    let id = String::from_utf8(git(r.p(), &["hash-object", "-w", "--stdin"], b"carrier")).unwrap();
    g(
        r.p(),
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("120000,{},link", id.trim()),
        ],
    );
    g(r.p(), &["commit", "-qm", "symlink"]);
    r.commit = g(r.p(), &["rev-parse", "HEAD"]);
    g(r.p(), &["update-ref", REFERENCE, &r.commit]);
    let mut m = r.manifest();
    m["members"][0] = json!({"path":"link","role":"carrier","bytes":7,"sha256":digest(b"carrier")});
    let (c, out) = r.call(&m);
    assert_eq!(c, 1);
    assert_eq!(out["status"], "contradiction");
    assert_eq!(out["members"][0]["status"], "contradiction");
    assert_eq!(out["members"][0]["reason"], "not_exact_regular_blob");
}

#[test]
fn distinguishes_noncommit_unknown_object_and_missing_ref() {
    let r = Repo::init("sha1");
    for (id, state) in [
        (g(r.p(), &["rev-parse", "HEAD:carrier"]), "contradiction"),
        ("0".repeat(40), "unknown"),
    ] {
        let mut m = r.manifest();
        m.as_object_mut().unwrap().remove("ref");
        m["commit"] = json!(id);
        let (code, v) = r.call(&m);
        assert_eq!(code, 1);
        assert_eq!(v["status"], state);
    }
    let mut m = r.manifest();
    m["ref"] = json!("refs/heads/missing");
    let (c, v) = r.call(&m);
    assert_eq!(c, 1);
    assert_eq!(v["status"], "missing");
}
#[test]
fn git_sha256_requires_native_full_width_not_git_accepted_abbreviation() {
    let r = Repo::init("sha256");
    let mut m = r.manifest();
    m.as_object_mut().unwrap().remove("ref");
    assert_eq!(r.commit.len(), 64);
    assert_eq!(r.call(&m).0, 0);
    let abbrev = &r.commit[..40];
    assert_eq!(
        g(
            r.p(),
            &["rev-parse", "--verify", &format!("{abbrev}^{{commit}}")]
        ),
        r.commit
    );
    m["commit"] = json!(abbrev);
    assert_eq!(r.call(&m).0, 2);
}
#[test]
fn cli_rejects_malformed_duplicate_null_ref_oversize_input_and_subdirectory() {
    let r = Repo::init("sha1");
    let (c, v) = run(r.p(), b"{}");
    assert_eq!(c, 2);
    assert_eq!(v["status"], "invalid_input");
    let (c, v) = run(r.p(), br#"{"commit":"x","commit":"y"}"#);
    assert_eq!(c, 2);
    assert_eq!(v["reason"], "duplicate JSON key");
    let mut m = r.manifest();
    m["ref"] = Value::Null;
    assert_eq!(r.call(&m).0, 2);
    m["ref"] = json!("refs/heads/a\0b");
    let (code, result) = r.call(&m);
    assert_eq!(code, 2);
    assert_eq!(result["status"], "invalid_input");
    let m = r.manifest();
    let too_large = format!("{}{}", m, " ".repeat(65_537));
    assert_eq!(run(r.p(), too_large.as_bytes()).0, 2);
    let nested: PathBuf = r.p().join("dir");
    fs::create_dir(&nested).unwrap();
    assert_eq!(run(&nested, m.to_string().as_bytes()).0, 2);
}

#[test]
fn only_json_objects_can_represent_typed_manifests_and_members() {
    let r = Repo::init("sha1");
    let mut m = r.manifest();
    let tuple = json!([m["commit"], m["ref"], m["members"]]);
    assert_eq!(r.call(&tuple).0, 2);
    let item = &m["members"][0];
    m["members"][0] = json!([item["role"], item["path"], item["bytes"], item["sha256"]]);
    assert_eq!(r.call(&m).0, 2);
}

#[test]
fn mixed_verdicts_preserve_contradictions_and_meaningful_read_budget() {
    // A real pinned Git object outside the bounded read budget. Sparse file
    // creation avoids allocating 8 MiB on the test process before hashing.
    let mut r = Repo::init("sha1");
    let large = r.p().join("oversize");
    fs::File::create(&large)
        .unwrap()
        .set_len(8 * 1024 * 1024 + 1)
        .unwrap();
    g(r.p(), &["add", "oversize"]);
    g(r.p(), &["commit", "-qm", "outside read budget"]);
    r.commit = g(r.p(), &["rev-parse", "HEAD"]);
    g(r.p(), &["update-ref", REFERENCE, &r.commit]);

    let mut m = r.manifest();
    m["members"][0]["path"] = json!("oversize");
    m["members"][0]["bytes"] = json!(8 * 1024 * 1024 + 1);
    // Exact SHA-256 of 8 MiB + 1 zero bytes (independent native hash).
    m["members"][0]["sha256"] =
        json!("4459f957d031a8b782dfee09d2c7070a4b5e6c33130a8f20ac35393fd97fc57a");
    let (code, observed) = r.call(&m);
    assert_eq!(code, 1);
    assert_eq!(observed["status"], "unknown");
    assert_eq!(
        observed["members"][0]["reason"],
        "outside_local_read_budget"
    );
    assert!(observed["members"][0].get("observedSha256").is_none());

    m["members"][1]["path"] = json!("absent");
    let (code, observed) = r.call(&m);
    assert_eq!(code, 1);
    assert_eq!(observed["status"], "unknown");
    assert_eq!(observed["members"][1]["status"], "missing");

    m["members"][2]["sha256"] = json!("0".repeat(64));
    let (code, observed) = r.call(&m);
    assert_eq!(code, 1);
    assert_eq!(observed["status"], "contradiction");
    assert_eq!(observed["members"][2]["reason"], "blob_bytes_mismatch");

    m["members"][0]["bytes"] = json!(1);
    let (code, observed) = r.call(&m);
    assert_eq!(code, 1);
    assert_eq!(observed["members"][0]["reason"], "byte_count_mismatch");
}
