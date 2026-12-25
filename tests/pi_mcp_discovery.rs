//! Independent vendor CLI discovery; requires an explicitly selected installed Pi binary.
//! No provider, session, project trust grant, or persistent MCP registration is involved.
use serde_json::{Value, json};
use std::{
    env, fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Output, Stdio},
    time::Duration,
};
use tempfile::TempDir;
use tokio::{process::Command, time::timeout};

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

    async fn discover(&self) -> Output {
        let home = self.temp.path().join("home");
        let mut cmd = Command::new(&self.vendor);
        cmd.args(["mcp", "list", "--json"])
            .current_dir(self.temp.path().join("project"))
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
            .stdin(Stdio::null())
            .kill_on_drop(true);
        // Runtime path/system variables only: never pass API credentials or provider settings.
        for name in ["PATH", "SystemRoot", "ComSpec", "SystemDrive", "PATHEXT"] {
            if let Some(value) = env::var_os(name) {
                cmd.env(name, value);
            }
        }
        timeout(Duration::from_secs(15), cmd.output())
            .await
            .expect("bounded native Pi discovery")
            .expect("launch explicitly selected Pi CLI")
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
