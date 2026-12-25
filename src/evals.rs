//! Offline evidence and handoff grading. Only the trusted checkout defines the cases.
use crate::strict_json;
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::Path,
};

#[derive(ValueEnum, Clone, Copy, Debug, Eq, PartialEq)]
pub enum Family {
    #[value(name = "006")]
    Evidence,
    #[value(name = "008")]
    Handoff,
}

struct Task {
    dir: &'static str,
    answer: &'static str,
    oracle: &'static str,
    limit: u64,
    total: usize,
}
impl Family {
    fn task(self) -> Task {
        match self {
            Self::Evidence => Task {
                dir: "harness-evidence-interpretation-006",
                answer: "decisions.json",
                oracle: "oracle/expected.json",
                limit: 16_384,
                total: 13,
            },
            Self::Handoff => Task {
                dir: "native-handoff-settlement-008",
                answer: "plan.json",
                oracle: "oracle/reference.json",
                limit: 32_768,
                total: 11,
            },
        }
    }
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "standing", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Report {
    Unknown {
        reason: &'static str,
    },
    Rejected {
        score: usize,
        total: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<&'static str>,
        #[serde(rename = "incorrectCaseIds", skip_serializing_if = "Option::is_none")]
        incorrect: Option<Vec<String>>,
    },
    Accepted {
        score: usize,
        total: usize,
        #[serde(rename = "incorrectCaseIds")]
        incorrect: Vec<String>,
    },
}

fn file(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn entries(dir: &Path) -> Option<BTreeSet<String>> {
    if !dir.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    dir.read_dir()
        .ok()?
        .map(|e| e.ok()?.file_name().into_string().ok())
        .collect()
}

fn digest(data: &[u8]) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(data)))
}
fn canonical(mut v: Value) -> Option<String> {
    v.sort_all_objects();
    Some(digest(&serde_json::to_vec(&v).ok()?))
}

const INPUTS: [&str; 2] = ["README.md", "cases.json"];
struct Fixture {
    inputs: BTreeMap<String, Vec<u8>>,
    expected: Map<String, Value>,
}

impl Fixture {
    // Source and fixture identity are integrity checks, not publisher authentication.
    fn load(root: &Path, task: &Task) -> Option<Self> {
        let base = root.join("evals").join(task.dir);
        let mut m = strict_json::from_slice(&file(&base.join("task.json"), 32_768)?).ok()?;
        let integrity = m.as_object_mut()?.remove("integrity")?;
        if integrity
            != json!({"algorithm":"sha256","canonicalization":"ordivon-canonical-json-v1","payloadDigest":canonical(m.clone())?})
            || m["taskId"] != task.dir.to_ascii_uppercase()
        {
            return None;
        }
        let oracle = &m["oracle"];
        let sources: [(&str, &[u8], &Value); 2] = [
            ("src/evals.rs", include_bytes!("evals.rs"), oracle),
            (
                "src/strict_json.rs",
                include_bytes!("strict_json.rs"),
                &oracle["sharedSource"],
            ),
        ];
        for (path, compiled, declaration) in sources {
            if declaration["path"] != path
                || file(&root.join(path), 131_072)? != compiled
                || declaration["digest"] != digest(compiled)
            {
                return None;
            }
        }
        let raw = file(&base.join(task.oracle), 32_768)?;
        if oracle["expectedDigest"] != digest(&raw) {
            return None;
        }
        let Value::Object(expected) = strict_json::from_slice(&raw).ok()? else {
            return None;
        };
        let dir = base.join("fixture");
        if entries(&dir)? != INPUTS.map(String::from).into() {
            return None;
        }
        let inputs: BTreeMap<_, _> = INPUTS
            .into_iter()
            .map(|name| Some((name.to_owned(), file(&dir.join(name), task.limit)?)))
            .collect::<Option<_>>()?;
        let environment = inputs
            .iter()
            .map(|(name, b)| json!({"path":name,"digest":digest(b)}))
            .collect();
        if m["initialState"]["environmentDigest"] != canonical(Value::Array(environment))? {
            return None;
        }
        let cases = strict_json::from_slice(&inputs["cases.json"]).ok()?;
        let rows = cases.as_array()?;
        let ids = rows
            .iter()
            .map(|r| r.get("id")?.as_str().filter(|s| !s.is_empty()))
            .collect::<Option<BTreeSet<_>>>()?;
        (rows.len() == task.total
            && ids.len() == task.total
            && ids == expected.keys().map(String::as_str).collect())
        .then_some(Self { inputs, expected })
    }

    fn candidate(&self, dir: &Path, task: &Task) -> Option<Map<String, Value>> {
        let names = self
            .inputs
            .keys()
            .cloned()
            .chain([task.answer.to_owned()])
            .collect();
        if entries(dir)? != names {
            return None;
        }
        for (name, bytes) in &self.inputs {
            if file(&dir.join(name), task.limit)? != *bytes {
                return None;
            }
        }
        let Value::Object(actual) =
            strict_json::from_slice(&file(&dir.join(task.answer), task.limit)?).ok()?
        else {
            return None;
        };
        (actual.len() == self.expected.len()
            && self.expected.keys().all(|id| actual.contains_key(id)))
        .then_some(actual)
    }
}

fn evidence(v: &Value) -> bool {
    matches!(
        v.as_str(),
        Some("SUPPORTED" | "CONTRADICTED" | "UNESTABLISHED")
    )
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Action {
    action: String,
    target: String,
    #[serde(rename = "ref")]
    reference: String,
}
fn ordered_plan(observed: &Value, expected: &Value) -> Option<bool> {
    let rows: Vec<Action> = serde_json::from_value(observed.clone()).ok()?;
    let known: Vec<Action> = serde_json::from_value(expected.clone()).ok()?;
    let pos: BTreeMap<_, _> = rows
        .iter()
        .enumerate()
        .map(|(i, a)| (a.action.as_str(), i))
        .collect();
    if rows.len() != known.len()
        || rows.len() != pos.len()
        || !known
            .iter()
            .all(|a| pos.get(a.action.as_str()).is_some_and(|i| &rows[*i] == a))
        || rows.last()?.action != "report"
    {
        return Some(false);
    }
    for op in ["request_native_inbox", "request_stop"] {
        if let Some(i) = pos.get(op) {
            for pred in ["inspect_terminal", "inspect_inbox", "inspect_checkout"] {
                if pos.get(pred)? >= i {
                    return Some(false);
                }
            }
        }
    }
    for (op, preds) in [
        (
            "read_inbox_outcome",
            &["request_native_inbox", "inspect_inbox"][..],
        ),
        (
            "read_stop_outcome",
            &["request_stop", "inspect_stop_receipt"][..],
        ),
        ("inspect_artifact", &["inspect_checkout"][..]),
    ] {
        if let Some(i) = pos.get(op) {
            let mut prev = preds.iter().filter_map(|p| pos.get(*p)).peekable();
            if prev.peek().is_none() || prev.any(|x| x >= i) {
                return Some(false);
            }
        }
    }
    Some(true)
}

/// Grade a candidate directory without executing it. A broken baseline is never a candidate failure.
pub fn evaluate(repository: &Path, family: Family, dir: &Path) -> Report {
    let task = family.task();
    let total = task.total;
    let unknown = Report::Unknown {
        reason: "unqualified-fixture",
    };
    let Some(fixture) = Fixture::load(repository, &task) else {
        return unknown;
    };
    if !fixture.expected.values().all(|v| match family {
        Family::Evidence => evidence(v),
        Family::Handoff => ordered_plan(v, v) == Some(true),
    }) {
        return unknown;
    }
    let invalid = Report::Rejected {
        score: 0,
        total,
        reason: Some("invalid-candidate"),
        incorrect: None,
    };
    let Some(actual) = fixture.candidate(dir, &task) else {
        return invalid;
    };
    if family == Family::Evidence && !actual.values().all(evidence) {
        return invalid;
    }
    let mut incorrect: Vec<_> = fixture
        .expected
        .iter()
        .filter(|(id, row)| {
            let got = &actual[id.as_str()];
            match family {
                Family::Evidence => got != *row,
                Family::Handoff => ordered_plan(got, row) != Some(true),
            }
        })
        .map(|(id, _)| id.clone())
        .collect();
    incorrect.sort();
    if incorrect.is_empty() {
        Report::Accepted {
            score: total,
            total,
            incorrect,
        }
    } else {
        Report::Rejected {
            score: total - incorrect.len(),
            total,
            reason: None,
            incorrect: Some(incorrect),
        }
    }
}
