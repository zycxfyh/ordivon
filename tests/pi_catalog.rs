//! Synthetic evidence only. Exercise the actual CLI, never model APIs or credentials.
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

const DIGEST: &str = "sha256:58040f2b2105d113e5dd6b93a34a8798c0cb60c48e9d300fd6f953e5b9ee2390";
const SECRET: &str = "PRIVATE_SENTINEL";

struct Fixture {
    routes: Value,
    settings: Value,
    rpc: Vec<Value>,
    orca: Value,
    router: Option<Vec<u8>>,
    binding: Option<Value>,
    approved: String,
    effort: String,
    raw: Option<(&'static str, Vec<u8>)>,
}
impl Fixture {
    fn new() -> Self {
        let primary = json!({"provider":"native-primary","id":"model-a","reasoning":true});
        let secondary = json!({"provider":"native-secondary","id":"model-b","reasoning":false});
        Self {
            routes: json!({"native-primary":{"models":["model-a"],"key":SECRET},"native-secondary":{"models":["model-b"]}}),
            settings: json!({"defaultProvider":"native-primary","defaultModel":"model-a","defaultThinkingLevel":"high","unrelated":SECRET}),
            rpc: vec![
                json!({"id":"catalog","type":"response","command":"get_available_models","success":true,"data":{"models":[primary,secondary]}}),
                json!({"id":"state","type":"response","command":"get_state","success":true,"data":{"model":primary,"thinkingLevel":"high","isStreaming":false,"messageCount":0,"sessionFile":null,"sessionId":SECRET}}),
                json!({"id":"efforts","type":"response","command":"get_available_thinking_levels","success":true,"data":{"levels":["off","minimal","low","medium","high","xhigh","max"]}}),
                json!({"id":"state-after","type":"response","command":"get_state","success":true,"data":{"model":primary,"thinkingLevel":"high","isStreaming":false,"messageCount":0,"sessionId":SECRET}}),
            ],
            orca: json!({"ok":true,"result":{"models":[{"id":"native-primary/model-a"},{"id":"native-secondary/model-b"}]}}),
            router: Some(b"synthetic router artifact".to_vec()),
            binding: Some(
                json!({"reference":"synthetic:PRIVATE_SENTINEL","digest":DIGEST,"standing":"VERIFIED"}),
            ),
            approved: "native-primary/model-a".into(),
            effort: "high".into(),
            raw: None,
        }
    }

    // Synthetic positives use a coherent before/after state; drift controls
    // explicitly modify one of the two instead.
    fn sync_after_state(&mut self) {
        self.rpc[3]["data"] = self.rpc[1]["data"].clone();
    }
    fn models(&mut self) -> &mut Vec<Value> {
        self.rpc[0]["data"]["models"].as_array_mut().unwrap()
    }
    fn orca_models(&mut self) -> &mut Vec<Value> {
        self.orca["result"]["models"].as_array_mut().unwrap()
    }
    fn binding(&mut self) -> &mut Value {
        self.binding.as_mut().unwrap()
    }
    fn secondary(&mut self) {
        self.approved = "native-secondary/model-b".into();
        self.settings["defaultProvider"] = json!("native-secondary");
        self.settings["defaultModel"] = json!("model-b");
        self.rpc[1]["data"]["model"] = self.rpc[0]["data"]["models"][1].clone();
        self.sync_after_state();
    }
    fn run(&self, pipe: bool) -> (i32, Value) {
        let dir = tempfile::tempdir().unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_pi_catalog_readback"));
        cmd.arg("--approved-default")
            .arg(&self.approved)
            .arg("--approved-effort")
            .arg(&self.effort);
        let rpc = self
            .rpc
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        let args = [
            ("routes", Some(self.routes.to_string().into_bytes())),
            ("settings", Some(self.settings.to_string().into_bytes())),
            ("pi-rpc", Some(rpc.into_bytes())),
            ("orca-catalog", Some(self.orca.to_string().into_bytes())),
            ("router", self.router.clone()),
            (
                "expected-router-binding",
                self.binding.as_ref().map(|v| v.to_string().into_bytes()),
            ),
        ];
        let mut stdin = Vec::new();
        for (name, default) in args {
            let Some(mut bytes) = default else { continue };
            if let Some((target, contents)) = &self.raw {
                if *target == name {
                    bytes = contents.clone();
                }
            }
            cmd.arg(format!("--{name}"));
            if pipe && name == "pi-rpc" {
                cmd.arg("-");
                stdin = bytes;
            } else {
                let file = dir.path().join(name);
                fs::write(&file, &bytes).unwrap();
                cmd.arg(file);
            }
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(&stdin).unwrap();
        let out = child.wait_with_output().unwrap();
        let stdout = std::str::from_utf8(&out.stdout).unwrap();
        assert!(out.stderr.is_empty(), "{:?}", out.stderr);
        assert!(!stdout.contains(SECRET));
        let json: Value = serde_json::from_str(stdout).unwrap();
        assert_eq!(json["providerBinding"], "NOT_EVALUATED");
        (out.status.code().unwrap(), json)
    }
}

#[test]
fn qualifies_three_independent_observations_on_file_and_pipe() {
    for pipe in [false, true] {
        let (code, r) = Fixture::new().run(pipe);
        assert_eq!(code, 0);
        assert_eq!(
            r,
            json!({"catalog":{"standing":"VERIFIED","reason":"EXACT_MODEL_SET","expectedCount":2,"piCount":2,"orcaCount":2},
            "default":{"standing":"VERIFIED","reason":"EXACT_FRESH_DEFAULT","thinkingLevel":"high","selectedModelMatchesApproved":true,"selectedModel":"native-primary/model-a"},
            "router":{"standing":"VERIFIED","reason":"SHA256_IDENTITY_MATCH","observedDigest":DIGEST,"digestMatch":true},
            "providerBinding":"NOT_EVALUATED"})
        );
    }
}

#[test]
fn accepts_non_reasoning_model_only_when_its_effort_is_off() {
    let mut f = Fixture::new();
    f.secondary();
    f.effort = "off".into();
    f.settings["defaultThinkingLevel"] = json!("off");
    f.rpc[1]["data"]["thinkingLevel"] = json!("off");
    f.sync_after_state();
    f.rpc[2]["data"]["levels"] = json!(["off"]);
    assert_eq!(f.run(true).0, 0);
}

macro_rules! case {
    ($name:ident, $key:literal, $status:literal, $reason:literal, |$f:ident| $change:block) => {
        #[test] fn $name() {
            let mut $f=Fixture::new();
            $change
            let (code,r)=$f.run(false);
            assert_eq!(code,if $status=="FAILED" {1} else {2},"{r}");
            assert_eq!(r[$key]["standing"],$status);
            assert_eq!(r[$key]["reason"],$reason);
            if $key=="router" { assert_eq!(r["catalog"]["standing"],"VERIFIED"); assert_eq!(r["default"]["standing"],"VERIFIED"); }
            if $key=="default" { assert_eq!(r["catalog"]["standing"],"VERIFIED"); }
        }
    };
}

case!(pi_extra, "catalog", "FAILED", "MODEL_SET_MISMATCH", |f| {
    f.models()
        .push(json!({"provider":"other","id":"model-c","reasoning":false}));
});
case!(pi_missing, "catalog", "FAILED", "MODEL_SET_MISMATCH", |f| {
    f.models().pop();
});
case!(pi_duplicate, "catalog", "FAILED", "DUPLICATE_MODEL", |f| {
    let m = f.models()[0].clone();
    f.models().push(m);
});
case!(orca_alias, "catalog", "FAILED", "MODEL_SET_MISMATCH", |f| {
    f.orca_models().push(json!({"id":"dispatch/old-alias"}));
});
case!(
    orca_duplicate,
    "catalog",
    "FAILED",
    "DUPLICATE_MODEL",
    |f| {
        let m = f.orca_models()[0].clone();
        f.orca_models().push(m);
    }
);
case!(
    orca_missing,
    "catalog",
    "FAILED",
    "MODEL_SET_MISMATCH",
    |f| {
        f.orca_models().pop();
    }
);
case!(settings_low, "default", "FAILED", "DEFAULT_MISMATCH", |f| {
    f.settings["defaultThinkingLevel"] = json!("low");
});
case!(rpc_low, "default", "FAILED", "DEFAULT_MISMATCH", |f| {
    f.rpc[1]["data"]["thinkingLevel"] = json!("low");
    f.sync_after_state();
});
case!(
    rpc_reasoning_disagrees,
    "default",
    "FAILED",
    "DEFAULT_MISMATCH",
    |f| {
        f.rpc[1]["data"]["model"]["reasoning"] = json!(false);
        f.sync_after_state();
    }
);
case!(
    nonreasoning_cannot_claim_high,
    "default",
    "FAILED",
    "DEFAULT_MISMATCH",
    |f| {
        f.secondary();
    }
);
case!(
    rpc_state_absent,
    "default",
    "UNESTABLISHED",
    "DEFAULT_INPUT_UNAVAILABLE",
    |f| {
        f.rpc.retain(|row| row["command"] != "get_state");
    }
);
case!(
    rpc_duplicate_response,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        f.rpc.push(f.rpc[0].clone());
    }
);
case!(
    rpc_streaming,
    "default",
    "UNESTABLISHED",
    "NOT_FRESH_STATE",
    |f| {
        f.rpc[1]["data"]["isStreaming"] = json!(true);
    }
);
case!(
    rpc_calibration_session,
    "default",
    "UNESTABLISHED",
    "NOT_FRESH_STATE",
    |f| {
        f.rpc[1]["data"]["messageCount"] = json!(1);
        f.rpc[1]["data"]["thinkingLevel"] = json!("low");
    }
);
case!(
    rpc_failed_response,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        f.rpc[0]["success"] = json!(false);
        let row = f.rpc[0].as_object_mut().unwrap();
        row.remove("data");
        row.insert("error".into(), json!(SECRET));
    }
);
case!(
    settings_invalid_effort,
    "default",
    "FAILED",
    "DEFAULT_MISMATCH",
    |f| {
        f.settings["defaultThinkingLevel"] = json!("other");
    }
);
case!(
    approved_outside_catalog,
    "default",
    "FAILED",
    "DEFAULT_MISMATCH",
    |f| {
        f.approved = "native-primary/not-listed".into();
    }
);
case!(
    routes_duplicate,
    "catalog",
    "FAILED",
    "DUPLICATE_MODEL",
    |f| {
        f.routes["native-primary"]["models"] = json!(["model-a", "model-a"]);
    }
);
case!(
    orca_unknown,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        f.orca = json!({"result":{}});
    }
);
case!(
    router_drift,
    "router",
    "FAILED",
    "SHA256_IDENTITY_MISMATCH",
    |f| {
        f.router = Some(b"changed router".to_vec());
    }
);
case!(
    router_absent,
    "router",
    "UNESTABLISHED",
    "VERIFIED_SHA256_BINDING_UNAVAILABLE",
    |f| {
        f.router = None;
    }
);
case!(
    binding_absent,
    "router",
    "UNESTABLISHED",
    "EXPECTED_BINDING_UNAVAILABLE",
    |f| {
        f.binding = None;
    }
);
case!(
    binding_failed,
    "router",
    "FAILED",
    "EXPECTED_BINDING_FAILED",
    |f| {
        f.binding()["standing"] = json!("FAILED");
    }
);
case!(
    binding_failed_without_digest,
    "router",
    "FAILED",
    "EXPECTED_BINDING_FAILED",
    |f| {
        f.binding()["standing"] = json!("FAILED");
        f.binding().as_object_mut().unwrap().remove("digest");
    }
);
case!(
    binding_nonsha,
    "router",
    "UNESTABLISHED",
    "VERIFIED_SHA256_BINDING_UNAVAILABLE",
    |f| {
        f.binding()["digest"] = json!(format!("git:{}", "0".repeat(40)));
    }
);
case!(
    binding_extra_field,
    "router",
    "UNESTABLISHED",
    "VERIFIED_SHA256_BINDING_UNAVAILABLE",
    |f| {
        f.binding()["other"] = json!(SECRET);
    }
);
case!(
    orca_ok_false,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        f.orca["ok"] = json!(false);
    }
);
case!(
    orca_ok_integer,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        f.orca["ok"] = json!(1);
    }
);
case!(
    orca_ok_missing,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        f.orca.as_object_mut().unwrap().remove("ok");
    }
);
case!(
    rpc_extra_action,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        f.rpc[0]["action"] = json!("unexpected");
    }
);
case!(
    rpc_unknown_outer_field,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        f.rpc[0]["other"] = json!("unexpected");
    }
);
case!(
    rpc_duplicate_id,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        f.rpc[1]["id"] = f.rpc[0]["id"].clone();
    }
);
case!(
    rpc_missing_id,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        f.rpc[0].as_object_mut().unwrap().remove("id");
    }
);
case!(
    rpc_nan,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        let mut s = f
            .rpc
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        s = s.replace("\"reasoning\":true", "\"reasoning\":true,\"unused\":NaN");
        f.raw = Some(("pi-rpc", s.into_bytes()));
    }
);
case!(
    orca_infinity,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        let s = f
            .orca
            .to_string()
            .replace("\"ok\":true", "\"ok\":true,\"unused\":Infinity");
        f.raw = Some(("orca-catalog", s.into_bytes()));
    }
);
case!(
    routes_nan,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        let s = f
            .routes
            .to_string()
            .replace("\"models\":", "\"unused\":NaN,\"models\":");
        f.raw = Some(("routes", s.into_bytes()));
    }
);
case!(
    dispatch_in_all,
    "catalog",
    "FAILED",
    "VIRTUAL_ALIAS_IN_DIRECT_POLICY",
    |f| {
        f.routes["dispatch"] = json!({"models":["old-alias"]});
        f.models()
            .push(json!({"provider":"dispatch","id":"old-alias","reasoning":true}));
        f.orca_models().push(json!({"id":"dispatch/old-alias"}));
    }
);
case!(
    extra_private_id,
    "catalog",
    "FAILED",
    "MODEL_SET_MISMATCH",
    |f| {
        f.orca_models().push(json!({"id":"other/PRIVATE_SENTINEL"}));
    }
);
case!(
    unapproved_selected_id_is_not_echoed,
    "default",
    "FAILED",
    "DEFAULT_MISMATCH",
    |f| {
        f.rpc[1]["data"]["model"]["id"] = json!(SECRET);
        f.sync_after_state();
    }
);
case!(
    control_model_id,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        f.routes["native-secondary"]["models"] = json!(["model-\0"]);
        f.models()[1]["id"] = json!("model-\0");
        f.orca_models()[1]["id"] = json!("native-secondary/model-\0");
    }
);
case!(
    nested_duplicate_field_in_unused_metadata,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        let s = f.routes.to_string().replace(
            "\"models\":",
            "\"extra\":{\"unrelated\":1,\"unrelated\":2},\"models\":",
        );
        f.raw = Some(("routes", s.into_bytes()));
    }
);
case!(
    router_input_is_bounded,
    "router",
    "UNESTABLISHED",
    "VERIFIED_SHA256_BINDING_UNAVAILABLE",
    |f| {
        f.router = Some(vec![0; 2_097_153]);
    }
);
case!(
    unicode_format_character_is_not_printable,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        f.routes["native-secondary"]["models"] = json!(["model-\u{200b}"]);
    }
);
case!(
    blank_request_id,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        f.rpc[0]["id"] = json!(" \t");
    }
);
case!(
    state_count_false_is_not_zero,
    "default",
    "UNESTABLISHED",
    "NOT_FRESH_STATE",
    |f| {
        f.rpc[1]["data"]["messageCount"] = json!(false);
    }
);

#[test]
fn unverified_binding_retains_mechanical_disagreement_without_qualifying_it() {
    let mut f = Fixture::new();
    f.binding()["standing"] = json!("UNESTABLISHED");
    f.binding()["digest"] = json!(format!("sha256:{}", "0".repeat(64)));
    let (code, r) = f.run(false);
    assert_eq!(code, 2);
    assert_eq!(
        r["router"],
        json!({"standing":"UNESTABLISHED","reason":"VERIFIED_SHA256_BINDING_UNAVAILABLE","observedDigest":DIGEST,"digestMatch":false})
    );
    assert_eq!(r["catalog"]["standing"], "VERIFIED");
    assert_eq!(r["default"]["standing"], "VERIFIED");
}

#[test]
fn distinct_request_ids_do_not_make_duplicate_command_results_authoritative() {
    let mut f = Fixture::new();
    let mut extra = f.rpc[1].clone();
    extra["id"] = json!("state-2");
    f.rpc.push(extra);
    let (code, r) = f.run(true);
    assert_eq!(code, 2);
    assert_eq!(r["catalog"]["standing"], "VERIFIED");
    assert_eq!(
        r["default"]["reason"],
        "THINKING_LEVEL_STATE_BRACKET_UNAVAILABLE"
    );
}

#[test]
fn external_serde_map_does_not_turn_two_private_matches_into_one_model() {
    let mut f = Fixture::new();
    let s = f
        .orca
        .to_string()
        .replace("\"id\":", "\"id\":\"PRIVATE_SENTINEL\",\"id\":");
    f.raw = Some(("orca-catalog", s.into_bytes()));
    let (code, r) = f.run(false);
    assert_eq!(code, 2);
    assert_eq!(r["catalog"]["standing"], "UNESTABLISHED");
    assert_eq!(r["default"]["standing"], "VERIFIED");
}
case!(
    rpc_request_id_control_separators,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        f.rpc[0]["id"] = json!("\u{1c}\u{1e}");
    }
);
case!(
    rpc_requires_named_envelope,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        let data = f.rpc[0]["data"].clone();
        f.rpc[0] = json!(["catalog", "response", "get_available_models", true, data]);
    }
);
case!(
    rpc_rejects_enum_as_object,
    "catalog",
    "UNESTABLISHED",
    "CATALOG_INPUT_UNAVAILABLE",
    |f| {
        f.rpc[0]["command"] = json!({"get_available_models":null});
    }
);
case!(
    state_float_zero_is_not_integer,
    "default",
    "UNESTABLISHED",
    "NOT_FRESH_STATE",
    |f| {
        f.rpc[1]["data"]["messageCount"] = json!(0.0);
    }
);
case!(
    binding_requires_nonblank_reference,
    "router",
    "UNESTABLISHED",
    "VERIFIED_SHA256_BINDING_UNAVAILABLE",
    |f| {
        f.binding()["reference"] = json!("\u{1e}");
    }
);

#[test]
fn windows_unicode_file_encoding_preserves_model_catalog() {
    for utf32 in [false, true] {
        let mut f = Fixture::new();
        let s = f.orca.to_string();
        let mut b = vec![255u8, 254];
        if utf32 {
            b.extend([0, 0]);
            b.extend(s.chars().flat_map(|c| (c as u32).to_le_bytes()));
        } else {
            b.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
        }
        f.raw = Some(("orca-catalog", b));
        assert_eq!(f.run(false).0, 0);
    }
}

#[test]
fn malformed_policy_reports_first_observed_rule_in_original_order() {
    for (policy, code, expected) in [
        (
            br#"{"dispatch":{"models":["old"]},"bad":{"models":[]}}"#.as_slice(),
            1,
            "VIRTUAL_ALIAS_IN_DIRECT_POLICY",
        ),
        (
            br#"{"bad":{"models":[]},"dispatch":{"models":["old"]}}"#.as_slice(),
            2,
            "CATALOG_INPUT_UNAVAILABLE",
        ),
    ] {
        let mut f = Fixture::new();
        f.raw = Some(("routes", policy.to_vec()));
        let (status, r) = f.run(false);
        assert_eq!(status, code);
        assert_eq!(r["catalog"]["reason"], expected);
    }
}

#[test]
fn selected_model_native_available_levels_replace_static_enum() {
    for effort in ["max", "fixture-new-level"] {
        let mut f = Fixture::new();
        f.rpc[2]["data"]["levels"] = json!(["off", effort]);
        f.effort = effort.into();
        f.settings["defaultThinkingLevel"] = json!(effort);
        f.rpc[1]["data"]["thinkingLevel"] = json!(effort);
        f.sync_after_state();
        let (code, report) = f.run(true);
        assert_eq!(code, 0);
        assert_eq!(report["default"]["standing"], "VERIFIED");
        assert_eq!(report["default"]["thinkingLevel"], effort);
        // Keeping the same claim while removing native support cannot qualify.
        f.rpc[2]["data"]["levels"] = json!(["off"]);
        let (code, report) = f.run(false);
        assert_eq!(code, 1);
        assert_eq!(report["default"]["standing"], "FAILED");
    }
}

#[test]
fn two_response_legacy_input_is_not_dynamic_effort_evidence() {
    let mut f = Fixture::new();
    f.rpc.truncate(2);
    let (code, report) = f.run(false);
    assert_eq!(code, 2);
    assert_eq!(report["catalog"]["standing"], "VERIFIED");
    assert_eq!(report["router"]["standing"], "VERIFIED");
    assert_eq!(report["default"]["standing"], "UNESTABLISHED");
    assert_eq!(
        report["default"]["reason"],
        "AVAILABLE_THINKING_LEVELS_UNAVAILABLE"
    );
}

#[test]
fn malformed_or_ambiguous_native_levels_do_not_qualify() {
    for levels in [
        json!([]),
        json!(null),
        json!(["high", false]),
        json!(["high", "high"]),
        json!(["high", " "]),
        json!(["high", "bad\0level"]),
    ] {
        let mut f = Fixture::new();
        f.rpc[2]["data"]["levels"] = levels;
        let (code, report) = f.run(false);
        assert_eq!(code, 2);
        assert_eq!(report["catalog"]["standing"], "VERIFIED");
        assert_eq!(
            report["default"]["reason"],
            "AVAILABLE_THINKING_LEVELS_UNAVAILABLE"
        );
    }
    let mut f = Fixture::new();
    f.rpc[2]["success"] = json!(false);
    let row = f.rpc[2].as_object_mut().unwrap();
    row.remove("data");
    row.insert("error".into(), json!(SECRET));
    let (code, report) = f.run(false);
    assert_eq!(code, 2);
    assert_eq!(report["catalog"]["standing"], "VERIFIED");
    assert_eq!(
        report["default"]["reason"],
        "AVAILABLE_THINKING_LEVELS_UNAVAILABLE"
    );
    assert_eq!(report["router"]["standing"], "VERIFIED");
    let mut f = Fixture::new();
    let mut extra = f.rpc[2].clone();
    extra["id"] = json!("other-levels");
    extra["data"]["levels"] = json!(["off"]);
    f.rpc.push(extra);
    let (code, report) = f.run(false);
    assert_eq!(code, 2);
    assert_eq!(report["catalog"]["standing"], "VERIFIED");
    assert_eq!(
        report["default"]["reason"],
        "AVAILABLE_THINKING_LEVELS_UNAVAILABLE"
    );
}

#[test]
fn an_unexpected_dynamic_level_is_not_echoed_as_private_data() {
    let mut f = Fixture::new();
    f.rpc[1]["data"]["thinkingLevel"] = json!(SECRET);
    f.sync_after_state();
    f.rpc[2]["data"]["levels"] = json!(["off", "high", SECRET]);
    let (code, report) = f.run(true);
    assert_eq!(code, 1);
    assert_eq!(report["default"]["standing"], "FAILED");
    assert!(report["default"].get("thinkingLevel").is_none());
}

case!(
    rpc_empty_saved_session_is_not_no_session,
    "default",
    "UNESTABLISHED",
    "NOT_FRESH_STATE",
    |f| {
        f.rpc[1]["data"]["sessionFile"] = json!(SECRET);
    }
);
case!(
    rpc_missing_session_id_is_not_fresh,
    "default",
    "UNESTABLISHED",
    "NOT_FRESH_STATE",
    |f| {
        f.rpc[1]["data"]
            .as_object_mut()
            .unwrap()
            .remove("sessionId");
    }
);

#[test]
fn valid_thinking_levels_must_be_between_unchanged_state_observations() {
    let mut f = Fixture::new();
    f.rpc.pop();
    let (code, r) = f.run(false);
    assert_eq!(code, 2);
    assert_eq!(r["catalog"]["standing"], "VERIFIED");
    assert_eq!(
        r["default"]["reason"],
        "THINKING_LEVEL_STATE_BRACKET_UNAVAILABLE"
    );

    let mut f = Fixture::new();
    f.rpc.swap(2, 3);
    let (code, r) = f.run(false);
    assert_eq!(code, 2);
    assert_eq!(r["catalog"]["standing"], "VERIFIED");
    assert_eq!(
        r["default"]["reason"],
        "THINKING_LEVEL_STATE_BRACKET_UNAVAILABLE"
    );

    for (field, value) in [
        ("sessionId", json!("other-session")),
        ("sessionFile", json!(SECRET)),
        ("thinkingLevel", json!("off")),
        ("messageCount", json!(1)),
        ("isStreaming", json!(true)),
        (
            "model",
            json!({"id":"another","provider":"native-primary","reasoning":true}),
        ),
        (
            "model",
            json!({"id":"model-a","provider":"another","reasoning":true}),
        ),
        (
            "model",
            json!({"id":"model-a","provider":"native-primary","reasoning":false}),
        ),
    ] {
        let mut f = Fixture::new();
        f.rpc[3]["data"][field] = value;
        let (code, r) = f.run(false);
        assert_eq!(code, 2, "{field}");
        assert_eq!(r["catalog"]["standing"], "VERIFIED");
        assert_eq!(r["default"]["reason"], "THINKING_LEVEL_STATE_CHANGED");
    }
}

#[test]
fn native_failure_and_success_payloads_are_mutually_exclusive() {
    for success in [true, false] {
        let mut f = Fixture::new();
        f.rpc[2]["success"] = json!(success);
        f.rpc[2]["error"] = json!(SECRET);
        // Both error and data is not a genuine native response shape.
        let (code, r) = f.run(false);
        assert_eq!(code, 2);
        assert_eq!(r["catalog"]["standing"], "UNESTABLISHED");
    }
}

#[test]
fn nonreasoning_native_model_cannot_have_a_reasoning_level_list() {
    let mut f = Fixture::new();
    f.secondary();
    f.effort = "off".into();
    f.settings["defaultThinkingLevel"] = json!("off");
    f.rpc[1]["data"]["thinkingLevel"] = json!("off");
    f.sync_after_state();
    f.rpc[2]["data"]["levels"] = json!(["off", "high"]);
    let (code, r) = f.run(false);
    assert_eq!(code, 1);
    assert_eq!(r["default"]["standing"], "FAILED");
}
