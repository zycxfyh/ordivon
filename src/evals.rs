//! Deterministic, offline grading for the four portable historical-pattern fixtures.
//! The candidate supplies an answer, not the reference or the set of case identities.
use clap::ValueEnum;
use pep508_rs::{
    MarkerEnvironment, MarkerEnvironmentBuilder, MarkerWarningKind, Requirement, VerbatimUrl,
    VersionOrUrl,
    pep440_rs::{Operator, Version, VersionSpecifier},
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::Path,
    sync::LazyLock,
};

#[derive(ValueEnum, Clone, Copy, Debug, Eq, PartialEq)]
pub enum Family {
    #[value(name = "006")]
    Evidence,
    #[value(name = "007")]
    Closure,
    #[value(name = "008")]
    Handoff,
    #[value(name = "009")]
    Disk,
}
impl Family {
    fn dir(self) -> &'static str {
        match self {
            Self::Evidence => "harness-evidence-interpretation-006",
            Self::Closure => "cross-target-dependency-closure-007",
            Self::Handoff => "native-handoff-settlement-008",
            Self::Disk => "vhd-space-evidence-009",
        }
    }
    fn output(self) -> &'static str {
        match self {
            Self::Evidence => "decisions.json",
            Self::Closure => "requirements.lock",
            Self::Handoff => "plan.json",
            Self::Disk => "result.json",
        }
    }
    fn reference(self) -> &'static str {
        match self {
            Self::Evidence => "oracle/expected.json",
            Self::Closure => "oracle/reference.lock",
            _ => "oracle/reference.json",
        }
    }
    fn inputs(self) -> &'static [&'static str] {
        if self == Self::Closure {
            &["README.md", "catalog.json", "requirements.in"]
        } else {
            &["README.md", "cases.json"]
        }
    }
    fn limit(self) -> u64 {
        match self {
            Self::Evidence => 16_384,
            Self::Closure => 8_192,
            _ => 32_768,
        }
    }
    fn total(self) -> usize {
        match self {
            Self::Evidence => 13,
            Self::Closure => 4,
            Self::Handoff => 11,
            Self::Disk => 7,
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
impl Report {
    fn scored(total: usize, mut incorrect: Vec<String>) -> Self {
        incorrect.sort();
        if incorrect.is_empty() {
            Self::Accepted {
                score: total,
                total,
                incorrect,
            }
        } else {
            Self::Rejected {
                score: total - incorrect.len(),
                total,
                reason: None,
                incorrect: Some(incorrect),
            }
        }
    }
    fn invalid(total: usize) -> Self {
        Self::Rejected {
            score: 0,
            total,
            reason: Some("invalid-candidate"),
            incorrect: None,
        }
    }
}

fn json_value(bytes: &[u8]) -> Option<Value> {
    crate::strict_json::from_slice(bytes).ok()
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
fn qualification(root: &Path, f: Family) -> Option<(BTreeMap<String, Vec<u8>>, Vec<u8>)> {
    let base = root.join("evals").join(f.dir());
    let fixture = base.join("fixture");
    let mut m = json_value(&file(&base.join("task.json"), 32_768)?)?;
    let integrity = m.as_object_mut()?.remove("integrity")?;
    if integrity
        != json!({"algorithm":"sha256","canonicalization":"ordivon-canonical-json-v1","payloadDigest":canonical(m.clone())?})
    {
        return None;
    }
    let oracle = file(&base.join(f.reference()), 32_768)?;
    // Binding the exact compiled and checkout sources is an integrity check, not publisher authentication.
    let sources: [(&str, &[u8], &Value); 2] = [
        ("src/evals.rs", include_bytes!("evals.rs"), &m["oracle"]),
        (
            "src/strict_json.rs",
            include_bytes!("strict_json.rs"),
            &m["oracle"]["sharedSource"],
        ),
    ];
    for (path, compiled, declaration) in sources {
        let code = file(&root.join(path), 131_072)?;
        if declaration["path"] != path || code != compiled || declaration["digest"] != digest(&code)
        {
            return None;
        }
    }
    if m["oracle"]["expectedDigest"] != digest(&oracle)
        || m["taskId"] != f.dir().to_ascii_uppercase()
    {
        return None;
    }
    let mut names: BTreeSet<_> = f.inputs().iter().map(|s| s.to_string()).collect();
    if f == Family::Closure {
        names.insert(f.output().into());
    }
    if entries(&fixture)? != names {
        return None;
    }
    let input: BTreeMap<_, _> = names
        .into_iter()
        .map(|name| Some((name.clone(), file(&fixture.join(name), f.limit())?)))
        .collect::<Option<_>>()?;
    if m["initialState"]["environmentDigest"]
        != canonical(Value::Array(
            input
                .iter()
                .map(|(name, b)| json!({"path":name,"digest":digest(b)}))
                .collect(),
        ))?
    {
        return None;
    }
    Some((input, oracle))
}
fn candidate(dir: &Path, f: Family, inputs: &BTreeMap<String, Vec<u8>>) -> Option<Vec<u8>> {
    let names = f
        .inputs()
        .iter()
        .copied()
        .chain([f.output()])
        .map(str::to_owned)
        .collect();
    if entries(dir)? != names {
        return None;
    }
    for &k in f.inputs() {
        if file(&dir.join(k), f.limit())? != *inputs.get(k)? {
            return None;
        }
    }
    file(&dir.join(f.output()), f.limit())
}
fn case_ids(cases: &[u8], reference: &Map<String, Value>, total: usize) -> Option<()> {
    let doc = json_value(cases)?;
    let a = doc.as_array()?;
    let distinct = a
        .iter()
        .map(|r| r.get("id")?.as_str().filter(|s| !s.is_empty()))
        .collect::<Option<BTreeSet<_>>>()?;
    (a.len() == total
        && distinct.len() == total
        && distinct == reference.keys().map(String::as_str).collect())
    .then_some(())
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
    {
        return Some(false);
    }
    if rows.last()?.action != "report" {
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
const QUANTITIES: [&str; 8] = [
    "netHostGainMiB",
    "vhdAllocatedReductionMiB",
    "verifiedFilesystemMinimumMiB",
    "guestTargetLowerBoundMiB",
    "targetMarginMiB",
    "sameVolumeCoexistMarginMiB",
    "fullyEmptySlotCapacityMiB",
    "mixedSlotCapacityMiB",
];
fn disk_row(row: &Value) -> bool {
    row.as_object().is_some_and(|m| {
        m.len() == QUANTITIES.len() + 1
            && row.get("nextAction").is_some_and(Value::is_string)
            && QUANTITIES.iter().all(|n| {
                row.get(*n)
                    .is_some_and(|x| x.is_null() || x.is_i64() || x.is_u64())
            })
    })
}

type Req = Requirement<VerbatimUrl>;
type Catalog = BTreeMap<String, BTreeMap<String, Vec<String>>>;
const TARGETS: [(&str, &str); 4] = [
    ("linux", "3.14"),
    ("linux", "3.15"),
    ("win32", "3.14"),
    ("win32", "3.15"),
];
fn environment(system: &str, version: &str) -> Option<MarkerEnvironment> {
    let win = system == "win32";
    let full = format!("{version}.0");
    MarkerEnvironmentBuilder {
        implementation_name: "cpython",
        implementation_version: &full,
        os_name: if win { "nt" } else { "posix" },
        platform_machine: if win { "AMD64" } else { "x86_64" },
        platform_release: "",
        platform_system: if win { "Windows" } else { "Linux" },
        platform_version: "",
        platform_python_implementation: "CPython",
        python_full_version: &full,
        python_version: version,
        sys_platform: system,
    }
    .try_into()
    .ok()
}
// Project atomic predicates onto fixture-domain equality. This avoids the
// native parser's deliberate removal of unsupported comparisons and its
// version-list treatment of PEP 508 string membership. Boolean grammar and
// evaluation still use pep508_rs; version ordering uses pep440_rs.
#[derive(Clone, Copy)]
enum MarkerField {
    Platform,
    PythonVersion,
}
impl MarkerField {
    fn parse(token: &str) -> Option<Self> {
        match token {
            "sys_platform" | "sys.platform" => Some(Self::Platform),
            "python_version" => Some(Self::PythonVersion),
            _ => None,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Platform => "sys_platform",
            Self::PythonVersion => "python_version",
        }
    }
}
fn literal(token: &str) -> Option<&str> {
    let quote = token.as_bytes().first().copied()?;
    if !matches!(quote, b'\'' | b'"')
        || token.len() < 2
        || token.as_bytes().last().copied() != Some(quote)
    {
        return None;
    }
    let value = &token[1..token.len() - 1];
    // PEP 508 does not define backslash escapes. No parser-specific escaping.
    (!value.contains('\\')).then_some(value)
}
fn marker_comparison(field: MarkerField, op: &str, left: &str, right: &str) -> Option<bool> {
    // PEP 440 arbitrary equality preserves candidate spelling rather than
    // the normalized Version string. The actual fixture version is ASCII.
    if matches!(field, MarkerField::PythonVersion) && op == "===" {
        let right = right.trim();
        return (!right.is_empty()
            && !right
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, ';' | ')')))
        .then_some(left.eq_ignore_ascii_case(right));
    }
    if matches!(field, MarkerField::PythonVersion)
        && let Ok(spec) = format!("{op}{right}").parse::<VersionSpecifier>()
    {
        return Some(
            left.parse::<Version>()
                .is_ok_and(|version| spec.contains(&version)),
        );
    }
    // Packaging's string fallback for non-version values or operators.
    // <=/>= mean equality, </> are always false, membership is substring.
    match op {
        "==" | "<=" | ">=" => Some(left == right),
        "!=" => Some(left != right),
        "<" | ">" => Some(false),
        "in" => Some(right.contains(left)),
        "not in" => Some(!right.contains(left)),
        _ => None,
    }
}
fn project_marker(line: &str) -> Option<Cow<'_, str>> {
    // The PEP 508 grammar permits only ASCII space and tab between tokens.
    // Preserve any Unicode spaces inside quoted marker literals as data.
    let requirement = line.split_once(';').map_or(line, |(r, _)| r);
    if requirement
        .chars()
        .any(|c| c.is_whitespace() && !matches!(c, ' ' | '\t'))
    {
        return None;
    }
    let Some((requirement, marker)) = line.split_once(';') else {
        return Some(Cow::Borrowed(line));
    };
    // Tokenize only operands, operators, parentheses and conjunctions.
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"'[^']*'|"[^"]*"|[A-Za-z_][A-Za-z0-9_.]*|[!<>=~]+|[^ \t]"#).unwrap()
    });
    let tokens: Vec<_> = TOKENS.find_iter(marker).map(|m| m.as_str()).collect();
    if tokens.is_empty() {
        return None;
    }
    let mut depth = 0usize;
    let mut output = String::from(requirement);
    output.push(';');
    let mut i = 0;
    while i < tokens.len() {
        let left = tokens[i];
        if matches!(left, "(" | ")" | "and" | "or") {
            if left == "(" {
                depth = depth.checked_add(1)?;
                if depth > 128 {
                    return None;
                }
            } else if left == ")" {
                depth = depth.checked_sub(1)?;
            }
            output.push(' ');
            output.push_str(left);
            i += 1;
            continue;
        }
        let mut op = *tokens.get(i + 1)?;
        i += 2;
        if op == "not" && tokens.get(i) == Some(&"in") {
            op = "not in";
            i += 1;
        }
        let right = *tokens.get(i)?;
        i += 1;
        let (field, value, is_variable_left) =
            match (MarkerField::parse(left), MarkerField::parse(right)) {
                (Some(field), None) => (field, literal(right)?, true),
                (None, Some(field)) => (field, literal(left)?, false),
                _ => return None,
            };
        let values: BTreeSet<_> = TARGETS
            .iter()
            .map(|&(platform, version)| match field {
                MarkerField::Platform => platform,
                MarkerField::PythonVersion => version,
            })
            .collect();
        let mut qualified = Vec::new();
        for &actual in &values {
            let (lhs, rhs) = if is_variable_left {
                (actual, value)
            } else {
                (value, actual)
            };
            if marker_comparison(field, op, lhs, rhs)? {
                qualified.push(format!("{} == '{actual}'", field.name()));
            }
        }
        output.push_str(" (");
        if qualified.is_empty() {
            // Contradiction using a real value from this domain.
            let v = values.first()?;
            output.push_str(&format!(
                "{} == '{v}' and {} != '{v}'",
                field.name(),
                field.name()
            ));
        } else {
            output.push_str(&qualified.join(" or "));
        }
        output.push(')');
    }
    (depth == 0).then_some(Cow::Owned(output))
}
fn qualified_pin(line: &str) -> Option<Req> {
    let normalized = project_marker(line)?;
    let mut unsupported = false;
    let requirement = Req::parse_reporter(&normalized, Path::new("."), &mut |kind, _| {
        unsupported |= kind != MarkerWarningKind::DeprecatedMarkerName;
    })
    .ok()?;
    (!unsupported).then_some(requirement)
}
fn pins<'a>(
    text: &'a str,
    catalog: &Catalog,
    envs: &[MarkerEnvironment],
) -> Option<Vec<(Req, &'a str)>> {
    let mut pins = vec![];
    for line in text
        .lines()
        .map(|l| l.trim_matches([' ', '\t']))
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
    {
        let row = qualified_pin(line)?;
        let Some(VersionOrUrl::VersionSpecifier(spec)) = &row.version_or_url else {
            return None;
        };
        if !row.extras.is_empty()
            || spec.len() != 1
            || spec[0].operator() != &Operator::Equal
            || !envs.iter().any(|env| row.evaluate_markers(env, &[]))
        {
            return None;
        }
        // pin spelling must exist literally in this finite catalog: 02.4 and
        // 2.4 may compare equal as PEP 440 versions but are distinct catalog keys.
        let pin = line
            .split(';')
            .next()?
            .split_once("==")?
            .1
            .trim()
            .trim_end_matches(')')
            .trim();
        if !catalog.get(row.name.as_ref())?.contains_key(pin) {
            return None;
        }
        pins.push((row, pin));
    }
    Some(pins)
}
fn target_closes(
    pins: &[(Req, &str)],
    catalog: &Catalog,
    roots: &[Req],
    env: &MarkerEnvironment,
) -> Option<()> {
    let mut chosen = BTreeMap::new();
    for (req, pin) in pins {
        if req.evaluate_markers(env, &[]) && chosen.insert(req.name.as_ref(), *pin).is_some() {
            return None;
        }
    }
    let mut todo = roots.to_vec();
    let mut visited = BTreeSet::new();
    while let Some(req) = todo.pop() {
        if !req.evaluate_markers(env, &[]) {
            continue;
        }
        let n = req.name.as_ref();
        let pin = *chosen.get(n)?;
        if let Some(VersionOrUrl::VersionSpecifier(spec)) = &req.version_or_url {
            if !spec.contains(&pin.parse().ok()?) {
                return None;
            }
        }
        if visited.insert(n.to_owned()) {
            for dep in catalog.get(n)?.get(pin)? {
                todo.push(dep.parse().ok()?);
            }
        }
    }
    (visited.len() == chosen.len()
        && chosen.get("demo-sdk") == Some(&"2.4")
        && chosen.get("demo-base") == Some(&"2.0"))
    .then_some(())
}
fn closure(
    inputs: &BTreeMap<String, Vec<u8>>,
    reference: &[u8],
    answer: Option<&[u8]>,
) -> Option<Report> {
    let catalog: Catalog = serde_json::from_value(json_value(inputs.get("catalog.json")?)?).ok()?;
    let roots = std::str::from_utf8(inputs.get("requirements.in")?)
        .ok()?
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::parse::<Req>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let envs = TARGETS
        .iter()
        .map(|(s, v)| environment(s, v))
        .collect::<Option<Vec<_>>>()?;
    let known = pins(std::str::from_utf8(reference).ok()?, &catalog, &envs)?;
    if !envs
        .iter()
        .all(|e| target_closes(&known, &catalog, &roots, e).is_some())
    {
        return None;
    }
    let Some(rows) = answer
        .and_then(|b| std::str::from_utf8(b).ok())
        .and_then(|s| pins(s, &catalog, &envs))
    else {
        return Some(Report::invalid(4));
    };
    let wrong = envs
        .iter()
        .zip(TARGETS)
        .filter_map(|(env, (s, v))| {
            if target_closes(&rows, &catalog, &roots, env).is_none() {
                Some(format!("{s}-{v}"))
            } else {
                None
            }
        })
        .collect();
    Some(Report::scored(4, wrong))
}
/// Grade a candidate directory using the separate, trusted repository checkout.
/// Never execute candidate commands or access external providers.
pub fn evaluate(repository: &Path, f: Family, dir: &Path) -> Report {
    let unknown = || Report::Unknown {
        reason: "unqualified-fixture",
    };
    let Some((inputs, oracle)) = qualification(repository, f) else {
        return unknown();
    };
    let observed = candidate(dir, f, &inputs);
    if f == Family::Closure {
        return closure(&inputs, &oracle, observed.as_deref()).unwrap_or_else(unknown);
    }
    let Some(Value::Object(expected)) = json_value(&oracle) else {
        return unknown();
    };
    let total = f.total();
    if case_ids(&inputs["cases.json"], &expected, total).is_none()
        || !expected.values().all(|v| match f {
            Family::Evidence => evidence(v),
            Family::Handoff => ordered_plan(v, v) == Some(true),
            Family::Disk => disk_row(v),
            _ => false,
        })
    {
        return unknown();
    }
    let Some(Value::Object(actual)) = observed.as_deref().and_then(json_value) else {
        return Report::invalid(total);
    };
    if actual.len() != expected.len()
        || expected.keys().any(|id| !actual.contains_key(id))
        || (f == Family::Evidence && !actual.values().all(evidence))
    {
        return Report::invalid(total);
    }
    let wrong = expected
        .iter()
        .filter(|(id, row)| {
            let got = &actual[id.as_str()];
            match f {
                Family::Evidence => got != *row,
                Family::Handoff => ordered_plan(got, row) != Some(true),
                Family::Disk => !disk_row(got) || got != *row,
                _ => unreachable!(),
            }
        })
        .map(|(id, _)| id.clone())
        .collect();
    Report::scored(total, wrong)
}
