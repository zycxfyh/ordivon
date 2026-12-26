// SPDX-License-Identifier: Apache-2.0
//! Verify a pinned triad of regular Git blobs in a caller-selected local worktree.
//! The result records byte identity, not publication authority or an atomic ref lock.

use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    env,
    ffi::OsStr,
    io::Read,
    path::{Path, PathBuf},
    process::{Output, Stdio},
    time::Duration,
};
use tokio::{process::Command, time::timeout};

const MAX_INPUT_CHARS: usize = 65_536;
const MAX_BLOB_BYTES: u64 = 8 * 1024 * 1024;
type Invalid = String;
const INVALID_ROOT: &str = "run at the selected local Git worktree root";

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Role {
    Carrier,
    Receipt,
    Verification,
}

// JSON's Serde struct decoder also accepts positional arrays. Restrict wire
// records to named maps without an intermediate Value that loses duplicate keys.
struct Object<T>(T);
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
        struct Named<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Named<T> {
            type Value = Object<T>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        d.deserialize_map(Named(std::marker::PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpectedMember {
    role: Role,
    path: String,
    bytes: u64,
    sha256: String,
}

fn present_ref<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    commit: String,
    #[serde(default, rename = "ref", deserialize_with = "present_ref")]
    reference: Option<String>,
    members: [Object<ExpectedMember>; 3],
}

fn lower_hex(text: &str) -> bool {
    text.bytes()
        .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn git_oid(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && lower_hex(text)
}

impl Manifest {
    fn read(reader: impl Read) -> Result<Self, Invalid> {
        // The interface budget counts Unicode scalar values rather than bytes.
        let mut raw = Vec::new();
        reader
            .take((4 * MAX_INPUT_CHARS + 1) as u64)
            .read_to_end(&mut raw)
            .map_err(|e| e.to_string())?;
        if raw.len() > 4 * MAX_INPUT_CHARS {
            return Err("manifest exceeds local input budget".into());
        }
        let text = std::str::from_utf8(&raw).map_err(|_| "invalid manifest UTF-8")?;
        if text.len() > MAX_INPUT_CHARS && text.chars().count() > MAX_INPUT_CHARS {
            return Err("manifest exceeds local input budget".into());
        }
        let Object(m): Object<Self> = serde_json::from_str(text).map_err(|e| {
            let e = e.to_string();
            if e.starts_with("duplicate field") {
                "duplicate JSON key".to_owned()
            } else {
                e
            }
        })?;
        if !git_oid(&m.commit) {
            return Err("commit must be a full lowercase Git object ID".into());
        }
        if m.reference
            .as_ref()
            .is_some_and(|name| !name.starts_with("refs/") || name.contains('\0'))
        {
            return Err("ref must be a full Git ref name".into());
        }
        let mut roles = HashSet::new();
        let mut paths = HashSet::new();
        for Object(member) in &m.members {
            if !roles.insert(member.role) {
                return Err("three distinct carrier/receipt/verification roles required".into());
            }
            let path = &member.path;
            if !paths.insert(path)
                || path.contains('\\')
                || path.bytes().any(|c| c < 32 || c == 127)
                || path.split('/').any(|s| matches!(s, "" | "." | ".."))
            {
                return Err("unique literal relative paths required".into());
            }
            if member.sha256.len() != 64 || !lower_hex(&member.sha256) {
                return Err("expected nonnegative byte count and lowercase SHA-256".into());
            }
        }
        Ok(m)
    }
}

// Enum order defines aggregation of independent evidence: an observed contradiction
// cannot be hidden by an unavailable read or an absent path.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Standing {
    Accepted,
    Missing,
    Unknown,
    Contradiction,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MemberReport {
    role: Role,
    path: String,
    status: Standing,
    reason: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    object_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    observed_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    observed_sha256: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    commit: String,
    #[serde(rename = "ref")]
    reference: Option<String>,
    members: Vec<MemberReport>,
    pub status: Standing,
    reason: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    observed_commit: Option<String>,
}

impl Report {
    fn finish(mut self, status: Standing, reason: &'static str) -> Self {
        self.status = status;
        self.reason = reason;
        self
    }
}

impl MemberReport {
    fn finish(mut self, status: Standing, reason: &'static str) -> Self {
        self.status = status;
        self.reason = reason;
        self
    }
}

async fn git(repo: &Path, args: &[&str]) -> Option<Output> {
    let mut cmd = Command::new("git");
    // Windows environment keys are case insensitive. Preserve native non-UTF-8 env values.
    for (key, _) in env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            cmd.env_remove(key);
        }
    }
    cmd.env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .args(["--no-replace-objects", "--literal-pathspecs", "-C"])
        .arg(repo)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    timeout(Duration::from_secs(10), cmd.output())
        .await
        .ok()?
        .ok()
}

async fn stdout(repo: &Path, args: &[&str]) -> Option<Vec<u8>> {
    git(repo, args)
        .await
        .filter(|o| o.status.success())
        .map(|o| o.stdout)
}

#[cfg(unix)]
fn git_path(bytes: &[u8]) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    Some(PathBuf::from(OsStr::from_bytes(bytes)))
}

#[cfg(not(unix))]
fn git_path(bytes: &[u8]) -> Option<PathBuf> {
    Some(PathBuf::from(OsStr::new(std::str::from_utf8(bytes).ok()?)))
}

enum RefRead {
    Observed(String),
    Missing,
    Unknown,
}

async fn read_ref(repo: &Path, name: &str) -> Result<RefRead, Invalid> {
    let Some(check) = git(repo, &["check-ref-format", name]).await else {
        return Ok(RefRead::Unknown);
    };
    if !check.status.success() {
        return Err("invalid ref name".into());
    }
    let Some(exists) = git(repo, &["show-ref", "--exists", name]).await else {
        return Ok(RefRead::Unknown);
    };
    match exists.status.code() {
        Some(0) => {
            let value = stdout(repo, &["show-ref", "--verify", "--hash", name]).await;
            Ok(value
                .map(|v| RefRead::Observed(String::from_utf8_lossy(v.trim_ascii()).into_owned()))
                .unwrap_or(RefRead::Unknown))
        }
        Some(2) => Ok(RefRead::Missing),
        _ => Ok(RefRead::Unknown),
    }
}

async fn member(repo: &Path, commit: &str, expected: &ExpectedMember) -> MemberReport {
    use Standing::*;
    let mut r = MemberReport {
        role: expected.role,
        path: expected.path.clone(),
        status: Unknown,
        reason: "tree_unavailable",
        object_id: None,
        observed_bytes: None,
        observed_sha256: None,
    };
    let Some(entries) = stdout(repo, &["ls-tree", "-z", commit, "--", &expected.path]).await else {
        return r;
    };
    if entries.is_empty() {
        return r.finish(Missing, "path_absent");
    }
    let trimmed = entries.strip_suffix(b"\0").unwrap_or(&entries);
    if trimmed.contains(&0) {
        return r.finish(Contradiction, "ambiguous_tree_entry");
    }
    let Some(tab) = trimmed.iter().position(|b| *b == b'\t') else {
        return r.finish(Unknown, "tree_protocol_error");
    };
    let Ok(header) = std::str::from_utf8(&trimmed[..tab]) else {
        return r.finish(Unknown, "tree_protocol_error");
    };
    let mut fields = header.split_ascii_whitespace();
    let (Some(mode), Some(kind), Some(oid), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return r.finish(Unknown, "tree_protocol_error");
    };
    if &trimmed[tab + 1..] != expected.path.as_bytes()
        || kind != "blob"
        || !matches!(mode, "100644" | "100755")
        || !git_oid(oid)
    {
        return r.finish(Contradiction, "not_exact_regular_blob");
    }
    r.object_id = Some(oid.to_owned());
    let Some(size) = stdout(repo, &["cat-file", "-s", oid]).await else {
        return r.finish(Unknown, "blob_unavailable");
    };
    let Some(count) = std::str::from_utf8(size.trim_ascii())
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
    else {
        return r.finish(Unknown, "invalid_blob_size");
    };
    if count != expected.bytes {
        r.observed_bytes = Some(count);
        return r.finish(Contradiction, "byte_count_mismatch");
    }
    if count > MAX_BLOB_BYTES {
        r.observed_bytes = Some(count);
        return r.finish(Unknown, "outside_local_read_budget");
    }
    let Some(body) = stdout(repo, &["cat-file", "blob", oid]).await else {
        return r.finish(Unknown, "blob_unavailable");
    };
    let len = body.len() as u64;
    let digest = hex::encode(Sha256::digest(&body));
    let equal = len == count && digest == expected.sha256;
    r.observed_bytes = Some(len);
    r.observed_sha256 = Some(digest);
    if equal {
        r.finish(Accepted, "exact_bytes")
    } else {
        r.finish(Contradiction, "blob_bytes_mismatch")
    }
}

/// Read-only per caller-selected real worktree root and pinned byte manifest.
/// The repository/configuration must be trusted. No credentials or Git refs are changed.
pub async fn verify(repo: &Path, input: impl Read) -> Result<Report, Invalid> {
    use Standing::*;
    let m = Manifest::read(input)?;
    let root = repo.canonicalize().map_err(|_| INVALID_ROOT)?;
    let top = stdout(&root, &["rev-parse", "--show-toplevel"])
        .await
        .ok_or(INVALID_ROOT)?;
    let top = top.strip_suffix(b"\n").unwrap_or(&top);
    #[cfg(windows)]
    let top = top.strip_suffix(b"\r").unwrap_or(top);
    if git_path(top).and_then(|p| p.canonicalize().ok()).as_deref() != Some(root.as_path()) {
        return Err(INVALID_ROOT.into());
    }
    let mut r = Report {
        commit: m.commit.clone(),
        reference: m.reference.clone(),
        members: Vec::new(),
        observed_commit: None,
        status: Unknown,
        reason: "object_format_unavailable",
    };
    let Some(fmt) = stdout(&root, &["rev-parse", "--show-object-format"]).await else {
        return Ok(r);
    };
    let width = match fmt.trim_ascii() {
        b"sha1" => 40,
        b"sha256" => 64,
        _ => return Ok(r.finish(Unknown, "unsupported_object_format")),
    };
    if m.commit.len() != width {
        return Err("commit must be a full object ID for this repository format".into());
    }
    if let Some(name) = &m.reference {
        match read_ref(&root, name).await? {
            RefRead::Missing => return Ok(r.finish(Missing, "ref_unavailable")),
            RefRead::Unknown => return Ok(r.finish(Unknown, "ref_unavailable")),
            RefRead::Observed(v) if v != m.commit => {
                r.observed_commit = Some(v);
                return Ok(r.finish(Contradiction, "ref_commit_mismatch"));
            }
            RefRead::Observed(_) => (),
        }
    }
    let Some(kind) = stdout(&root, &["cat-file", "-t", &m.commit]).await else {
        return Ok(r.finish(Unknown, "commit_unavailable"));
    };
    if kind.trim_ascii() != b"commit" {
        return Ok(r.finish(Contradiction, "object_not_commit"));
    }
    let Some(id) = stdout(
        &root,
        &["rev-parse", "--verify", &format!("{}^{{commit}}", m.commit)],
    )
    .await
    else {
        return Ok(r.finish(Unknown, "commit_resolution_unavailable"));
    };
    if id.trim_ascii() != m.commit.as_bytes() {
        return Ok(r.finish(Contradiction, "commit_identity_mismatch"));
    }
    for Object(part) in &m.members {
        r.members.push(member(&root, &m.commit, part).await);
    }
    if let Some(name) = &m.reference
        && !matches!(read_ref(&root,name).await?,RefRead::Observed(v) if v==m.commit)
    {
        return Ok(r.finish(Unknown, "ref_changed_during_read"));
    }
    let state = r
        .members
        .iter()
        .map(|s| s.status)
        .max()
        .expect("three manifest members");
    Ok(r.finish(state, "member_verdicts"))
}
