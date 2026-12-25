//! Official Codex app-server discovery and invocation of the native Network MCP executable.
//! No model turn, account, project trust grant, or persistent registration.
use serde_json::{Value, json};
use std::{
    env, fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::Stdio,
    thread,
    time::Duration,
};
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{ChildStdin, ChildStdout, Command},
    time::timeout,
};

#[path = "support/network_prometheus.rs"]
mod prometheus;
use prometheus::{assert_no_connections, serve_prometheus};

struct Context {
    temp: TempDir,
    vendor: PathBuf,
    proxy_url: String,
}
impl Context {
    fn new(provider_port: u16, proxy_port: u16) -> Self {
        let vendor =
            PathBuf::from(env::var_os("ORDIVON_CODEX_VENDOR_CLI").expect(
                "select the existing official Codex CLI by absolute native executable path",
            ));
        assert!(
            vendor.is_absolute() && vendor.is_file(),
            "Codex executable must exist"
        );
        let temp = tempfile::tempdir().expect("isolated Codex qualification");
        for name in ["home", "codex", "project", "runtime"] {
            fs::create_dir(temp.path().join(name)).unwrap();
        }
        // Even a platform keyring or startup update check must stay outside this probe.
        fs::write(
            temp.path().join("codex/config.toml"),
            format!(
                concat!(
                    "model_provider = \"ordivon_qualification_local\"\n",
                    "cli_auth_credentials_store = \"file\"\n",
                    "mcp_oauth_credentials_store = \"file\"\n",
                    "check_for_update_on_startup = false\n",
                    "[analytics]\nenabled = false\n",
                    "[model_providers.ordivon_qualification_local]\n",
                    "name = \"Isolated MCP qualification only\"\n",
                    "base_url = \"http://127.0.0.1:{}/v1\"\n",
                    "wire_api = \"responses\"\n",
                    "requires_openai_auth = false\n",
                    "supports_websockets = false\n",
                    // Built-in MCP is separate from unrelated remote plugin discovery.
                    "[features]\nplugins = false\n",
                ),
                provider_port
            ),
        )
        .unwrap();
        Self {
            temp,
            vendor,
            proxy_url: format!("http://127.0.0.1:{proxy_port}"),
        }
    }
    fn command(&self) -> Command {
        let home = self.temp.path().join("home");
        let mut cmd = Command::new(&self.vendor);
        cmd.current_dir(self.temp.path().join("project"))
            .env_clear()
            .env("CODEX_HOME", self.temp.path().join("codex"))
            .env("XDG_RUNTIME_DIR", self.temp.path().join("runtime"))
            .env("TMP", self.temp.path())
            .env("TEMP", self.temp.path())
            .env("TMPDIR", self.temp.path())
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .kill_on_drop(true);
        // The trap does not forward connections or return provider responses.
        for name in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
        ] {
            cmd.env(name, &self.proxy_url);
        }
        for name in [
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "XDG_DATA_HOME",
        ] {
            cmd.env(name, &home);
        }
        // Do not inherit API credentials, accounts, or provider configuration.
        for name in ["PATH", "SystemRoot", "ComSpec", "SystemDrive", "PATHEXT"] {
            if let Some(value) = env::var_os(name) {
                cmd.env(name, value);
            }
        }
        cmd
    }
    async fn assert_configured(&self, expected: &[&str]) {
        let output = timeout(
            Duration::from_secs(10),
            self.command()
                .args(["mcp", "list", "--json"])
                .stdin(Stdio::null())
                .output(),
        )
        .await
        .expect("bounded native Codex configuration discovery")
        .expect("launch native Codex");
        assert!(
            output.status.success(),
            "native Codex configuration must be inspectable"
        );
        let rows: Vec<Value> =
            serde_json::from_slice(&output.stdout).expect("native Codex configuration list");
        let mut names = rows
            .iter()
            .map(|row| {
                assert_eq!(row["enabled"], true, "configured server must be enabled");
                row["name"].as_str().expect("configured server name")
            })
            .collect::<Vec<_>>();
        names.sort_unstable();
        assert_eq!(
            names, expected,
            "isolated discovery must not contain unrelated managed or global MCP servers"
        );
    }
    async fn register(&self, name: &str, binary: &Path, port: u16) {
        let status = timeout(
            Duration::from_secs(10),
            self.command()
                .args(["mcp", "add", name, "--"])
                .arg(binary)
                .args(["--port", &port.to_string()])
                .stdin(Stdio::null())
                .status(),
        )
        .await
        .expect("bounded native Codex mcp add")
        .expect("launch native Codex");
        assert!(
            status.success(),
            "vendor must accept the isolated registration"
        );
    }
}

async fn send(writer: &mut ChildStdin, request: Value) {
    let mut line = serde_json::to_vec(&request).unwrap();
    line.push(b'\n');
    writer.write_all(&line).await.unwrap();
    writer.flush().await.unwrap();
}
async fn receive_response(reader: &mut Lines<BufReader<ChildStdout>>, id: u64) -> Value {
    for _ in 0..64 {
        let reply: Value = serde_json::from_str(
            &reader
                .next_line()
                .await
                .unwrap()
                .expect("native JSON-RPC response"),
        )
        .unwrap();
        if reply.get("id").and_then(Value::as_u64) == Some(id) {
            return reply;
        }
    }
    panic!("bounded native JSON-RPC response not discovered");
}
async fn receive(reader: &mut Lines<BufReader<ChildStdout>>, id: u64) -> Value {
    let reply = receive_response(reader, id).await;
    assert!(
        reply.get("error").is_none(),
        "native app-server returned a JSON-RPC error: {reply}"
    );
    reply.get("result").expect("native RPC result").clone()
}
async fn tool_call(
    writer: &mut ChildStdin,
    reader: &mut Lines<BufReader<ChildStdout>>,
    id: u64,
    thread_id: &str,
    server: &str,
    tool: &str,
    args: Value,
) -> Value {
    send(
        writer,
        json!({"method":"mcpServer/tool/call","id":id,"params":{
            "threadId":thread_id,"server":server,"tool":tool,"arguments":args
        }}),
    )
    .await;
    receive_response(reader, id).await
}
async fn inventory(
    writer: &mut ChildStdin,
    reader: &mut Lines<BufReader<ChildStdout>>,
    id: u64,
    name: &str,
) -> Value {
    send(writer,json!({"method":"mcpServerStatus/list","id":id,"params":{"serverName":name,"detail":"toolsAndAuthOnly"}})).await;
    let result = receive(reader, id).await;
    assert!(
        result["nextCursor"].is_null(),
        "one explicitly selected server"
    );
    let data = result["data"].as_array().expect("native inventory");
    assert_eq!(data.len(), 1);
    assert_eq!(data[0]["name"], name);
    data[0].clone()
}

#[tokio::test(flavor = "current_thread")]
async fn installed_codex_discovers_and_calls_native_tool_without_provider() {
    timeout(Duration::from_secs(30), async {
        // Independent traps for all configured provider and proxy connections; neither forwards.
        let provider = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let ctx = Context::new(
            provider.local_addr().unwrap().port(),
            proxy.local_addr().unwrap().port(),
        );
        ctx.assert_configured(&[]).await;
        let port = listener.local_addr().unwrap().port();
        let native = Path::new(env!("CARGO_BIN_EXE_network_mcp"));
        let missing = ctx.temp.path().join("nonexistent-native-mcp.exe");
        assert!(native.is_file());
        assert!(!missing.exists());
        ctx.register("ordivon_native", native, port).await;
        ctx.register("ordivon_missing", &missing, port).await;
        ctx.assert_configured(&["ordivon_missing", "ordivon_native"])
            .await;

        let mut child = ctx
            .command()
            .args(["app-server", "--stdio", "--strict-config"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("native Codex app-server");
        let mut input = child.stdin.take().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        send(
            &mut input,
            json!({"method":"initialize","id":1,"params":{"clientInfo":{
            "name":"ordivon-native-qualification","version":"1.0.0"}}}),
        )
        .await;
        let _ = receive(&mut lines, 1).await;
        send(&mut input, json!({"method":"initialized"})).await;

        let good = inventory(&mut input, &mut lines, 2, "ordivon_native").await;
        assert_eq!(good["serverInfo"]["name"], "ordivon-network-readout");
        assert!(good["toolsError"].is_null());
        let tools = good["tools"].as_object().expect("vendor-discovered tools");
        assert_eq!(tools.len(), 1);
        let tool = &tools["network_readout"];
        assert_eq!(tool["name"], "network_readout");
        assert_eq!(tool["inputSchema"]["required"], json!(["scope"]));
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        assert_eq!(tool["outputSchema"]["type"], "object");
        for (hint, expected) in [
            ("readOnlyHint", true),
            ("destructiveHint", false),
            ("idempotentHint", true),
            ("openWorldHint", false),
        ] {
            assert_eq!(tool["annotations"][hint], expected);
        }

        let bad = inventory(&mut input, &mut lines, 3, "ordivon_missing").await;
        // The RPC itself succeeds: only the native semantic error proves startup failure.
        assert!(bad["serverInfo"].is_null());
        assert_eq!(bad["tools"], json!({}));
        assert!(
            bad["toolsError"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty())
        );

        assert_no_connections(&listener, "discovery must not initiate a domain read");

        // A native thread is needed for MCP tool invocation; do not start a model turn.
        send(
            &mut input,
            json!({"method":"thread/start","id":4,"params":{
                "ephemeral":true,"cwd":ctx.temp.path().join("project")
            }}),
        )
        .await;
        let thread_receipt = receive(&mut lines, 4).await;
        assert_eq!(thread_receipt["thread"]["ephemeral"], true);
        assert_eq!(thread_receipt["thread"]["status"]["type"], "idle");
        let thread_id = thread_receipt["thread"]["id"]
            .as_str()
            .expect("native ephemeral thread ID");
        assert!(!thread_id.is_empty());
        assert_no_connections(&listener, "thread setup must not initiate a domain read");

        let fixture = thread::spawn(move || serve_prometheus(listener, false));
        let read = tool_call(
            &mut input,
            &mut lines,
            5,
            thread_id,
            "ordivon_native",
            "network_readout",
            json!({"scope":"windows"}),
        )
        .await;
        let (at, listener) = fixture.join().unwrap();
        assert!(read.get("error").is_none());
        let result = &read["result"];
        assert_eq!(result["isError"], false);
        assert_eq!(result["content"], json!([]));
        assert_eq!(
            result["structuredContent"],
            json!({"schemaVersion":1,"scope":"windows","observedAt":at,
            "maxAgeSeconds":300,"state":"DEGRADED","counts":{"healthy":2,"failed":1,"unknown":1}})
        );
        let validator = jsonschema::validator_for(&tool["outputSchema"]).unwrap();
        assert!(validator.is_valid(&result["structuredContent"]));

        for (id, tool_name, args, expected) in [
            (
                6,
                "network_readout",
                json!({"scope":{"windows":null}}),
                "INVALID_ARGUMENTS",
            ),
            (
                7,
                "arbitrary_tool",
                json!({"scope":"windows"}),
                "UNKNOWN_TOOL",
            ),
        ] {
            let bad = tool_call(
                &mut input,
                &mut lines,
                id,
                thread_id,
                "ordivon_native",
                tool_name,
                args,
            )
            .await;
            assert!(bad.get("error").is_none());
            assert_eq!(bad["result"]["isError"], true);
            assert!(bad["result"]["structuredContent"].is_null());
            assert_eq!(bad["result"]["content"][0]["text"], expected);
        }
        let missing = tool_call(
            &mut input,
            &mut lines,
            8,
            thread_id,
            "ordivon_missing",
            "network_readout",
            json!({"scope":"windows"}),
        )
        .await;
        assert!(missing.get("result").is_none());
        assert!(missing["error"]["code"].is_number());
        assert!(
            missing["error"]["message"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty())
        );

        input.shutdown().await.unwrap();
        drop(input);
        assert!(
            child
                .wait()
                .await
                .expect("native app-server shutdown")
                .success()
        );
        assert_no_connections(
            &listener,
            "one readout must make exactly three HTTP queries; negative calls may not make more",
        );
        assert_no_connections(
            &provider,
            "qualification must not contact even the isolated model provider",
        );
        assert_no_connections(
            &proxy,
            "unrelated vendor network traffic must remain disabled",
        );
    })
    .await
    .expect("bounded isolated Codex qualification");
}
