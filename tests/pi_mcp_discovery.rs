//! Independent vendor CLI discovery; requires an explicitly selected installed Pi binary.
//! No real provider, persisted session, project trust grant, or persistent MCP registration.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Output, Stdio},
    time::Duration,
};
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    time::timeout,
};

const VENDOR_CLI: &str = "ORDIVON_PI_VENDOR_CLI";
const TOOL: &str = "network_readout";

struct Context {
    temp: TempDir,
    vendor: PathBuf,
}
impl Context {
    fn new() -> Self {
        let vendor = PathBuf::from(env::var_os(VENDOR_CLI).expect(
            "set ORDIVON_PI_VENDOR_CLI to the installed native Pi CLI; this qualification cannot be skipped",
        ));
        assert!(
            vendor.is_absolute() && vendor.is_file(),
            "Pi CLI must be an existing absolute file"
        );
        let temp = tempfile::tempdir().expect("isolated Pi qualification");
        for d in ["home", "agent", "project"] {
            fs::create_dir(temp.path().join(d)).unwrap();
        }
        Self { temp, vendor }
    }

    // The vendor-supported global configuration is global ONLY within a temporary agent-dir.
    // The project directory is empty; no existing project trust or global configuration is used.
    fn configure(&self, binary: &Path, port: u16) {
        fs::write(
            self.temp.path().join("agent/mcp.json"),
            serde_json::to_vec(&json!({"mcpServers":{"ordivon-native":{
                "type":"stdio", "command":binary, "args":["--port", port.to_string()],
                "exposure":"direct", "timeout":3
            }}}))
            .unwrap(),
        )
        .unwrap();
    }

    fn command(&self) -> Command {
        let home = self.temp.path().join("home");
        let mut cmd = Command::new(&self.vendor);
        cmd.current_dir(self.temp.path().join("project"))
            .env_clear()
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("APPDATA", &home)
            .env("LOCALAPPDATA", &home)
            .env("XDG_CONFIG_HOME", &home)
            .env("XDG_CACHE_HOME", &home)
            .env("XDG_DATA_HOME", &home)
            .env("PI_CODING_AGENT_DIR", self.temp.path().join("agent"))
            .env(
                "PI_CODING_AGENT_SESSION_DIR",
                self.temp.path().join("agent"),
            )
            .env("PI_OFFLINE", "1")
            .kill_on_drop(true);
        // Runtime path/system variables only: never pass API credentials or provider settings.
        for name in ["PATH", "SystemRoot", "ComSpec", "SystemDrive", "PATHEXT"] {
            if let Some(value) = env::var_os(name) {
                cmd.env(name, value);
            }
        }
        cmd
    }

    async fn discover(&self) -> Output {
        timeout(
            Duration::from_secs(15),
            self.command()
                .args(["mcp", "list", "--json"])
                .stdin(Stdio::null())
                .output(),
        )
        .await
        .expect("bounded native Pi discovery")
        .expect("launch explicitly selected Pi CLI")
    }

    fn configure_model(&self, port: u16, supports_max: bool) {
        let mut levels = json!({"xhigh":"xhigh"});
        if supports_max {
            levels["max"] = json!("max");
        }
        let models = json!({"providers":{"fixture":{
            "baseUrl":format!("http://127.0.0.1:{port}/v1"),
            "api":"openai-completions","apiKey":"synthetic-dummy",
            "models":[{"id":"model-a","name":"Fixture","reasoning":true,"thinkingLevelMap":levels}]
        }}});
        let settings = json!({"defaultProvider":"fixture","defaultModel":"model-a","defaultThinkingLevel":"max"});
        fs::write(
            self.temp.path().join("agent/models.json"),
            serde_json::to_vec(&models).unwrap(),
        )
        .unwrap();
        fs::write(
            self.temp.path().join("agent/settings.json"),
            serde_json::to_vec(&settings).unwrap(),
        )
        .unwrap();
    }

    // Use one precise isolated vendor process. Send only read requests, each
    // after receiving the previous response, with distinct correlated IDs.
    // The final get_state brackets the native levels observation; pass all
    // four untouched replies to the actual Rust readback contract.
    async fn native_effort_evidence(&self) -> (Vec<u8>, Value, Value) {
        let mut cmd = self.command();
        cmd.args([
            "--offline",
            "--no-session",
            "--mode",
            "rpc",
            "--no-extensions",
            "--no-mcp",
            "--no-approve",
            "--no-skills",
            "--no-prompt-templates",
            "--no-context-files",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
        let mut child = cmd.spawn().expect("native Pi RPC process");
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        timeout(Duration::from_secs(15), async {
            let mut retained = Vec::new();
            let mut before = None;
            let mut observed_levels = None;
            for (id, verb) in [
                ("catalog", "get_available_models"),
                ("state", "get_state"),
                ("efforts", "get_available_thinking_levels"),
                ("state-after", "get_state"),
            ] {
                let mut req = serde_json::to_vec(&json!({"id":id,"type":verb})).unwrap();
                req.push(b'\n');
                stdin.write_all(&req).await.unwrap();
                stdin.flush().await.unwrap();
                let mut line = Vec::new();
                assert_ne!(
                    stdout.read_until(b'\n', &mut line).await.unwrap(),
                    0,
                    "missing native response"
                );
                let row: Value = serde_json::from_slice(&line).expect("native JSONL response");
                assert_eq!(row["id"], id, "response correlated with current request");
                assert_eq!(row["type"], "response");
                assert_eq!(row["command"], verb);
                assert_eq!(row["success"], true, "native read request succeeded");
                retained.extend_from_slice(&line);
                let data = row["data"].clone();
                match id {
                    "catalog" => {
                        let models = data["models"].as_array().expect("native model array");
                        assert_eq!(models.len(), 1);
                        assert_eq!(models[0]["provider"], "fixture");
                        assert_eq!(models[0]["id"], "model-a");
                    }
                    "state" => {
                        assert_eq!(data["messageCount"], 0);
                        assert_eq!(data["isStreaming"], false);
                        assert!(data["sessionFile"].is_null());
                        assert!(data["sessionId"].as_str().is_some_and(|s| !s.is_empty()));
                        assert_eq!(data["model"]["provider"], "fixture");
                        assert_eq!(data["model"]["id"], "model-a");
                        before = Some(data);
                    }
                    "efforts" => observed_levels = Some(data["levels"].clone()),
                    "state-after" => {
                        let original = before.as_ref().unwrap();
                        for key in [
                            "sessionId",
                            "sessionFile",
                            "model",
                            "messageCount",
                            "isStreaming",
                            "thinkingLevel",
                        ] {
                            assert_eq!(
                                data[key], original[key],
                                "unchanged selected model and session {key}"
                            );
                        }
                    }
                    _ => unreachable!(),
                }
            }
            drop(stdin);
            assert!(child.wait().await.expect("native Pi exit").success());
            (retained, before.unwrap(), observed_levels.unwrap())
        })
        .await
        .expect("bounded native Pi evidence collection")
    }

    async fn certify_native_effort(&self, rpc: &[u8]) -> (i32, Value) {
        let root = self.temp.path();
        // Route policy and Orca catalog are deliberately synthetic here.
        // The native Pi messages and effective state are produced by the real vendor binary.
        fs::write(
            root.join("routes.json"),
            serde_json::to_vec(&json!({"fixture":{"models":["model-a"]}})).unwrap(),
        )
        .unwrap();
        fs::write(
            root.join("orca.json"),
            serde_json::to_vec(&json!({"ok":true,"result":{"models":[{"id":"fixture/model-a"}]}}))
                .unwrap(),
        )
        .unwrap();
        fs::write(root.join("rpc.jsonl"), rpc).unwrap();
        let router = b"synthetic router";
        fs::write(root.join("router"), router).unwrap();
        let binding = json!({"reference":"synthetic:router","standing":"VERIFIED","digest":format!("sha256:{}",hex::encode(Sha256::digest(router)))});
        fs::write(
            root.join("binding.json"),
            serde_json::to_vec(&binding).unwrap(),
        )
        .unwrap();
        let output = timeout(
            Duration::from_secs(15),
            Command::new(env!("CARGO_BIN_EXE_pi_catalog_readback"))
                .current_dir(root)
                .args([
                    "--routes",
                    "routes.json",
                    "--settings",
                    "agent/settings.json",
                    "--pi-rpc",
                    "rpc.jsonl",
                    "--orca-catalog",
                    "orca.json",
                    "--approved-default",
                    "fixture/model-a",
                    "--approved-effort",
                    "max",
                    "--router",
                    "router",
                    "--expected-router-binding",
                    "binding.json",
                ])
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(output.stderr.is_empty());
        (
            output.status.code().unwrap(),
            serde_json::from_slice(&output.stdout).expect("actual native Rust readback"),
        )
    }
}
fn report(out: &Output) -> Value {
    // The process and stdout originate from a vendor CLI; never synthesize a successful report.
    let value: Value = serde_json::from_slice(&out.stdout).expect("native vendor JSON");
    assert_eq!(
        value["errors"],
        json!([]),
        "valid isolated MCP configuration required"
    );
    assert_eq!(
        value["servers"]
            .as_array()
            .expect("native server list")
            .len(),
        1
    );
    assert_eq!(value["servers"][0]["name"], "ordivon-native");
    assert_eq!(value["servers"][0]["enabled"], true);
    assert_eq!(value["servers"][0]["exposure"], "direct");
    value["servers"][0].clone()
}

#[tokio::test(flavor = "current_thread")]
async fn installed_pi_discovers_exact_native_rust_tool_and_detects_missing_binary() {
    let ctx = Context::new();
    // Reserve a loopback endpoint for this test but never serve live/private data.
    // Discovery may initialize/listTools, but it must not execute a domain read.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    ctx.configure(Path::new(env!("CARGO_BIN_EXE_network_mcp")), port);
    let good = ctx.discover().await;
    assert!(
        good.status.success(),
        "vendor must actually connect to the native server"
    );
    let good = report(&good);
    assert_eq!(good["state"], "connected");
    assert_eq!(good["tools"], json!([TOOL]));

    let missing = ctx.temp.path().join("nonexistent-native-mcp-binary");
    assert!(!missing.exists());
    ctx.configure(&missing, port);
    let bad = ctx.discover().await;
    assert_eq!(bad.status.code(), Some(1));
    let bad = report(&bad);
    assert_eq!(bad["state"], "failed");
    assert_eq!(bad["tools"], json!([]));

    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener
            .accept()
            .expect_err("discovery must not execute arbitrary network readout")
            .kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[tokio::test(flavor = "current_thread")]
async fn installed_pi_selects_native_max_or_reports_clamped_effort() {
    for supports_max in [true, false] {
        let ctx = Context::new();
        // Reserve a provider endpoint, but a read-only catalog/state probe must
        // never connect to it or invoke a model.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        ctx.configure_model(listener.local_addr().unwrap().port(), supports_max);
        let (rpc, state, levels) = ctx.native_effort_evidence().await;
        assert_eq!(
            levels.as_array().unwrap().contains(&json!("max")),
            supports_max
        );
        assert_eq!(
            state["thinkingLevel"],
            if supports_max { "max" } else { "xhigh" }
        );
        let (code, report) = ctx.certify_native_effort(&rpc).await;
        assert_eq!(code, if supports_max { 0 } else { 1 }, "{report}");
        assert_eq!(report["catalog"]["standing"], "VERIFIED");
        assert_eq!(
            report["default"]["standing"],
            if supports_max { "VERIFIED" } else { "FAILED" }
        );
        if supports_max {
            assert_eq!(report["default"]["thinkingLevel"], "max");
        }
        assert_eq!(report["router"]["standing"], "VERIFIED");
        assert_eq!(report["providerBinding"], "NOT_EVALUATED");
        // Native provider dialog never occurred.
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener
                .accept()
                .expect_err("no model provider invocation")
                .kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}
