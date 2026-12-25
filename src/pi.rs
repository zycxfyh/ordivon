//! Independent, local Pi/Orca catalog, default and router-release observations.
//! No model invocation, provider authentication or private observation payload is emitted.

use clap::Parser;
use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::LazyLock,
};

const INPUT_LIMIT: usize = 2_097_152;

#[derive(Parser)]
#[command(
    about = "Read native catalog and release evidence. Does not contact providers or run a model."
)]
pub struct Inputs {
    /// Existing provider-to-model route policy JSON.
    #[arg(long)]
    pub routes: PathBuf,
    /// Effective settings selected by the actual Pi launcher.
    #[arg(long)]
    pub settings: PathBuf,
    /// Ordered native catalog, state, available thinking levels and state-after from one isolated read-only Pi process, JSONL or - for stdin.
    #[arg(long)]
    pub pi_rpc: PathBuf,
    /// Output of orca-ide agent models --agent pi --json.
    #[arg(long)]
    pub orca_catalog: PathBuf,
    /// Independent approved provider/model identity.
    #[arg(long)]
    pub approved_default: String,
    /// Independently approved thinking level.
    #[arg(long)]
    pub approved_effort: String,
    /// Actual router file read by the launcher.
    #[arg(long)]
    pub router: Option<PathBuf>,
    /// Independently verified router release binding JSON.
    #[arg(long)]
    pub expected_router_binding: Option<PathBuf>,
}

#[derive(Clone, Copy)]
enum Problem {
    Input,
    DuplicateModel,
    ReservedAlias,
}
type Observation<T> = Result<T, Problem>;

fn read_bytes(path: Option<&Path>) -> Observation<Vec<u8>> {
    fn bounded(r: impl Read) -> Observation<Vec<u8>> {
        let mut bytes = Vec::new();
        r.take((INPUT_LIMIT + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| Problem::Input)?;
        if bytes.len() > INPUT_LIMIT {
            Err(Problem::Input)
        } else {
            Ok(bytes)
        }
    }
    let path = path.ok_or(Problem::Input)?;
    if path == Path::new("-") {
        bounded(io::stdin().lock())
    } else {
        bounded(File::open(path).map_err(|_| Problem::Input)?)
    }
}

// Keep the old command's BOM and null-pattern detection, including PowerShell UTF-16 files.
fn json_bytes(bytes: &[u8]) -> Observation<Cow<'_, [u8]>> {
    let (width, little, data) = match bytes {
        [0, 0, 0xfe, 0xff, rest @ ..] => (4, false, rest),
        [0xff, 0xfe, 0, 0, rest @ ..] => (4, true, rest),
        [0xfe, 0xff, rest @ ..] => (2, false, rest),
        [0xff, 0xfe, rest @ ..] => (2, true, rest),
        [0xef, 0xbb, 0xbf, rest @ ..] => return Ok(Cow::Borrowed(rest)),
        [0, 0, _, _, ..] => (4, false, bytes),
        [a, 0, 0, 0, ..] if *a != 0 => (4, true, bytes),
        [0, _, ..] => (2, false, bytes),
        [_, 0, ..] => (2, true, bytes),
        _ => return Ok(Cow::Borrowed(bytes)),
    };
    if data.len() % width != 0 {
        return Err(Problem::Input);
    }
    let text = if width == 2 {
        let words = data.chunks_exact(2).map(|s| {
            if little {
                u16::from_le_bytes([s[0], s[1]])
            } else {
                u16::from_be_bytes([s[0], s[1]])
            }
        });
        char::decode_utf16(words)
            .collect::<Result<String, _>>()
            .map_err(|_| Problem::Input)?
    } else {
        data.chunks_exact(4)
            .map(|s| {
                let word = [s[0], s[1], s[2], s[3]];
                char::from_u32(if little {
                    u32::from_le_bytes(word)
                } else {
                    u32::from_be_bytes(word)
                })
                .ok_or(Problem::Input)
            })
            .collect::<Observation<String>>()?
    };
    Ok(Cow::Owned(text.into_bytes()))
}

fn json(bytes: &[u8]) -> Observation<Value> {
    crate::strict_json::from_slice(&json_bytes(bytes)?).map_err(|_| Problem::Input)
}
fn document(path: Option<&Path>) -> Observation<Value> {
    json(&read_bytes(path)?)
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum Standing {
    Verified,
    Failed,
    Unestablished,
}
use Standing::{Failed, Unestablished, Verified};

#[derive(Serialize)]
struct Claim<F> {
    standing: Standing,
    reason: &'static str,
    #[serde(flatten)]
    facts: Option<F>,
}
impl<F> Claim<F> {
    fn new(standing: Standing, reason: &'static str) -> Self {
        Self {
            standing,
            reason,
            facts: None,
        }
    }
    fn with(mut self, facts: F) -> Self {
        self.facts = Some(facts);
        self
    }
    fn matching(eq: bool, yes: &'static str, no: &'static str) -> Self {
        if eq {
            Self::new(Verified, yes)
        } else {
            Self::new(Failed, no)
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Differences {
    missing_pi_count: usize,
    extra_pi_count: usize,
    missing_orca_count: usize,
    extra_orca_count: usize,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Counts {
    expected_count: usize,
    pi_count: usize,
    orca_count: usize,
    #[serde(flatten)]
    differences: Option<Differences>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Selection {
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking_level: Option<String>,
    selected_model_matches_approved: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    selected_model: Option<String>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RouterFacts {
    observed_digest: Option<String>,
    digest_match: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    catalog: Claim<Counts>,
    default: Claim<Selection>,
    router: Claim<RouterFacts>,
    provider_binding: &'static str,
}
impl Report {
    pub fn exit_code(&self) -> u8 {
        let states = [
            self.catalog.standing,
            self.default.standing,
            self.router.standing,
        ];
        if states.contains(&Failed) {
            1
        } else if states.contains(&Unestablished) {
            2
        } else {
            0
        }
    }
}

static NON_PRINTABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{C}\p{Z}]").expect("constant Unicode class"));

fn blank(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}'))
}
fn model_id(provider: &str, model: &str) -> Observation<String> {
    if provider.is_empty()
        || model.is_empty()
        || provider.contains('/')
        || NON_PRINTABLE.is_match(provider)
        || NON_PRINTABLE.is_match(model)
    {
        Err(Problem::Input)
    } else {
        Ok(format!("{provider}/{model}"))
    }
}
fn string<'a>(o: &'a Value, k: &str) -> Observation<&'a str> {
    o.get(k).and_then(Value::as_str).ok_or(Problem::Input)
}
fn array<'a>(o: &'a Value, k: &str) -> Observation<&'a Vec<Value>> {
    o.get(k).and_then(Value::as_array).ok_or(Problem::Input)
}

#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Command {
    GetAvailableModels,
    GetState,
    GetAvailableThinkingLevels,
}
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    value: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(value).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireEnvelope {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    command: Command,
    success: bool,
    #[serde(default, deserialize_with = "present")]
    data: Option<Value>,
    #[serde(default, deserialize_with = "present")]
    error: Option<String>,
}
enum Payload {
    Success(Value),
    // Native command failure. Error strings may be private and are not emitted.
    Failure,
}
struct Envelope {
    command: Command,
    payload: Payload,
}
type Responses = Vec<Envelope>;
fn responses(path: &Path) -> Observation<Responses> {
    let bytes = read_bytes(Some(path))?;
    let mut ids = BTreeSet::new();
    let mut rows = Responses::new();
    for line in bytes.split(|b| matches!(b, b'\n' | b'\r')) {
        if line.iter().all(|b| b.is_ascii_whitespace() || *b == 0x0b) {
            continue;
        }
        let raw = json(line)?;
        if !raw.is_object() || !raw["command"].is_string() {
            return Err(Problem::Input);
        }
        let row: WireEnvelope = serde_json::from_value(raw).map_err(|_| Problem::Input)?;
        if row.kind != "response" || blank(&row.id) || !ids.insert(row.id.clone()) {
            return Err(Problem::Input);
        }
        let payload = match (row.success, row.data, row.error) {
            (true, Some(data), None) => Payload::Success(data),
            (false, None, Some(_)) => Payload::Failure,
            _ => return Err(Problem::Input),
        };
        // Preserve observed order for the selected-model state bracket.
        rows.push(Envelope {
            command: row.command,
            payload,
        });
    }
    Ok(rows)
}
fn response_data(r: &Envelope) -> Observation<&Value> {
    match &r.payload {
        Payload::Success(data) => Ok(data),
        Payload::Failure => Err(Problem::Input),
    }
}
fn rpc_data(rpc: &Responses, cmd: Command) -> Observation<&Value> {
    let mut rows = rpc.iter().filter(|r| r.command == cmd);
    let r = rows.next().ok_or(Problem::Input)?;
    if rows.next().is_some() {
        return Err(Problem::Input);
    }
    response_data(r)
}

type Ids = BTreeSet<String>;
type Capabilities = BTreeMap<String, bool>;
fn expected_models(routes: &Value) -> Observation<Ids> {
    let routes = routes
        .as_object()
        .filter(|o| !o.is_empty())
        .ok_or(Problem::Input)?;
    let mut ids = Ids::new();
    for (prov, route) in routes {
        if prov == "dispatch" {
            return Err(Problem::ReservedAlias);
        }
        let models = array(route, "models")?;
        if models.is_empty() {
            return Err(Problem::Input);
        }
        for m in models {
            if !ids.insert(model_id(prov, m.as_str().ok_or(Problem::Input)?)?) {
                return Err(Problem::DuplicateModel);
            }
        }
    }
    Ok(ids)
}
fn pi_models(rpc: &Responses) -> Observation<Capabilities> {
    let mut ids = Capabilities::new();
    for row in array(rpc_data(rpc, Command::GetAvailableModels)?, "models")? {
        let reasoning = row
            .get("reasoning")
            .and_then(Value::as_bool)
            .ok_or(Problem::Input)?;
        let id = model_id(string(row, "provider")?, string(row, "id")?)?;
        if ids.insert(id, reasoning).is_some() {
            return Err(Problem::DuplicateModel);
        }
    }
    Ok(ids)
}
fn orca_models(v: &Value) -> Observation<Ids> {
    if v.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err(Problem::Input);
    }
    let mut ids = Ids::new();
    for m in array(&v["result"], "models")? {
        let (p, n) = string(m, "id")?.split_once('/').ok_or(Problem::Input)?;
        if !ids.insert(model_id(p, n)?) {
            return Err(Problem::DuplicateModel);
        }
    }
    Ok(ids)
}

fn compare(expected: &Ids, pi: &Capabilities, orca: &Ids) -> Claim<Counts> {
    let missing_pi = expected.iter().filter(|id| !pi.contains_key(*id)).count();
    let extra_pi = pi.keys().filter(|id| !expected.contains(*id)).count();
    let missing_orca = expected.difference(orca).count();
    let extra_orca = orca.difference(expected).count();
    let equal = missing_pi + extra_pi + missing_orca + extra_orca == 0;
    Claim::matching(equal, "EXACT_MODEL_SET", "MODEL_SET_MISMATCH").with(Counts {
        expected_count: expected.len(),
        pi_count: pi.len(),
        orca_count: orca.len(),
        differences: (!equal).then_some(Differences {
            missing_pi_count: missing_pi,
            extra_pi_count: extra_pi,
            missing_orca_count: missing_orca,
            extra_orca_count: extra_orca,
        }),
    })
}

// The selected model's native RPC reports its currently available levels.
// No model family, provider-specific effort map, or vendor enum is copied here.
fn available_efforts(rpc: &Responses) -> Observation<BTreeSet<&str>> {
    let mut levels = BTreeSet::new();
    for value in array(
        rpc_data(rpc, Command::GetAvailableThinkingLevels)?,
        "levels",
    )? {
        let level = value.as_str().ok_or(Problem::Input)?;
        if level.is_empty() || NON_PRINTABLE.is_match(level) || !levels.insert(level) {
            return Err(Problem::Input);
        }
    }
    if levels.is_empty() {
        return Err(Problem::Input);
    }
    Ok(levels)
}

#[derive(PartialEq, Eq)]
struct Selected<'a> {
    session_id: &'a str,
    model: String,
    effort: &'a str,
    reasoning: bool,
}

fn fresh_selection(row: &Envelope) -> Observation<Option<Selected<'_>>> {
    let state = response_data(row)?;
    // Pi's --no-session omits sessionFile (some versions represent it as null).
    // Neither form means an authenticated transcript, but a saved file does
    // contradict the no-session contract.
    let session_id = state
        .get("sessionId")
        .and_then(Value::as_str)
        .filter(|id| !blank(id));
    if state.get("isStreaming").ok_or(Problem::Input)?.as_bool() != Some(false)
        || state.get("messageCount").ok_or(Problem::Input)?.as_i64() != Some(0)
        || !state.get("sessionFile").is_none_or(Value::is_null)
        || session_id.is_none()
    {
        return Ok(None);
    }
    let m = &state["model"];
    Ok(Some(Selected {
        session_id: session_id.ok_or(Problem::Input)?,
        model: model_id(string(m, "provider")?, string(m, "id")?)?,
        effort: string(state, "thinkingLevel")?,
        reasoning: m
            .get("reasoning")
            .and_then(Value::as_bool)
            .ok_or(Problem::Input)?,
    }))
}

fn default_claim(
    a: &Inputs,
    rpc: &Responses,
    expected: Option<&Ids>,
    pi: Option<&Capabilities>,
) -> Observation<Claim<Selection>> {
    let first = rpc
        .iter()
        .find(|r| r.command == Command::GetState)
        .ok_or(Problem::Input)?;
    let Some(before) = fresh_selection(first)? else {
        return Ok(Claim::new(Unestablished, "NOT_FRESH_STATE"));
    };
    let Ok(levels) = available_efforts(rpc) else {
        return Ok(Claim::new(
            Unestablished,
            "AVAILABLE_THINKING_LEVELS_UNAVAILABLE",
        ));
    };

    // Available levels are specific to the active model; Pi's response does
    // not carry a model ID. Qualify only an ordered bracket from the caller's
    // isolated read-only process, not an arbitrary pair of state samples.
    // This validates supplied observations, not process provenance or ABA isolation.
    let [catalog, state_before, native_levels, state_after] = rpc.as_slice() else {
        return Ok(Claim::new(
            Unestablished,
            "THINKING_LEVEL_STATE_BRACKET_UNAVAILABLE",
        ));
    };
    if [
        catalog.command,
        state_before.command,
        native_levels.command,
        state_after.command,
    ] != [
        Command::GetAvailableModels,
        Command::GetState,
        Command::GetAvailableThinkingLevels,
        Command::GetState,
    ] {
        return Ok(Claim::new(
            Unestablished,
            "THINKING_LEVEL_STATE_BRACKET_UNAVAILABLE",
        ));
    }
    if fresh_selection(state_after).ok().flatten().as_ref() != Some(&before) {
        return Ok(Claim::new(Unestablished, "THINKING_LEVEL_STATE_CHANGED"));
    }
    let settings = document(Some(&a.settings))?;
    let configured = model_id(
        string(&settings, "defaultProvider")?,
        string(&settings, "defaultModel")?,
    )?;
    let configured_effort = string(&settings, "defaultThinkingLevel")?;
    let Selected {
        model: selected,
        effort,
        reasoning,
        ..
    } = before;
    let expected = expected.ok_or(Problem::Input)?;
    let pi = pi.ok_or(Problem::Input)?;
    let approved = selected == a.approved_default;
    let disclose = approved && expected.contains(&selected) && pi.contains_key(&selected);
    let equal = disclose
        && selected == configured
        && effort == configured_effort
        && effort == a.approved_effort
        && levels.contains(effort)
        && pi.get(&selected) == Some(&reasoning)
        && (reasoning || (effort == "off" && levels.len() == 1));
    Ok(
        Claim::matching(equal, "EXACT_FRESH_DEFAULT", "DEFAULT_MISMATCH").with(Selection {
            // A dynamically reported opaque value is not necessarily public.
            // Disclose only the independently approved value.
            thinking_level: (effort == a.approved_effort && levels.contains(effort))
                .then(|| effort.to_owned()),
            selected_model_matches_approved: approved,
            selected_model: disclose.then_some(selected),
        }),
    )
}

fn valid_sha256(s: &str) -> bool {
    s.strip_prefix("sha256:").is_some_and(|h| {
        h.len() == 64
            && h.bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    })
}
fn router_claim(a: &Inputs) -> Claim<RouterFacts> {
    let observed = read_bytes(a.router.as_deref())
        .ok()
        .map(|b| format!("sha256:{}", hex::encode(Sha256::digest(b))));
    let mut comparison = None;
    let binding = document(a.expected_router_binding.as_deref()).ok();
    let result = binding
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|obj| {
            let digest = obj
                .get("digest")
                .and_then(Value::as_str)
                .filter(|s| valid_sha256(s));
            comparison = digest.zip(observed.as_deref()).map(|(e, o)| e == o);
            let standing = obj.get("standing")?;
            let has_ref = obj
                .get("reference")
                .and_then(Value::as_str)
                .is_some_and(|s| !blank(s));
            Some(match (standing.as_str(), has_ref, comparison, obj.len()) {
                (Some("FAILED"), _, _, _) => Claim::new(Failed, "EXPECTED_BINDING_FAILED"),
                (Some("VERIFIED"), true, Some(same), 3) => {
                    Claim::matching(same, "SHA256_IDENTITY_MATCH", "SHA256_IDENTITY_MISMATCH")
                }
                _ => Claim::new(Unestablished, "VERIFIED_SHA256_BINDING_UNAVAILABLE"),
            })
        })
        .unwrap_or_else(|| Claim::new(Unestablished, "EXPECTED_BINDING_UNAVAILABLE"));
    result.with(RouterFacts {
        observed_digest: observed,
        digest_match: comparison,
    })
}

pub fn readback(a: &Inputs) -> Report {
    let rpc = responses(&a.pi_rpc).unwrap_or_default();
    let expected = document(Some(&a.routes)).and_then(|v| expected_models(&v));
    let pi = expected
        .as_ref()
        .map_err(|p| *p)
        .and_then(|_| pi_models(&rpc));
    let catalog = (|| {
        let e = expected.as_ref().map_err(|p| *p)?;
        let p = pi.as_ref().map_err(|p| *p)?;
        Ok(compare(
            e,
            p,
            &orca_models(&document(Some(&a.orca_catalog))?)?,
        ))
    })()
    .unwrap_or_else(|err| match err {
        Problem::DuplicateModel => Claim::new(Failed, "DUPLICATE_MODEL"),
        Problem::ReservedAlias => Claim::new(Failed, "VIRTUAL_ALIAS_IN_DIRECT_POLICY"),
        Problem::Input => Claim::new(Unestablished, "CATALOG_INPUT_UNAVAILABLE"),
    });
    let default = default_claim(a, &rpc, expected.as_ref().ok(), pi.as_ref().ok())
        .unwrap_or_else(|_| Claim::new(Unestablished, "DEFAULT_INPUT_UNAVAILABLE"));
    Report {
        catalog,
        default,
        router: router_claim(a),
        provider_binding: "NOT_EVALUATED",
    }
}
