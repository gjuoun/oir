use super::super::rpc::connect_server;
use super::super::transport_stdio::StdioConn;
use super::*;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Duration;
const FAKE_SERVER: &str = r#"
import json, os, sys
mode = os.environ.get("FAKE_MCP_MODE", "normal")
pidfile = os.environ.get("FAKE_PID_FILE")
if pidfile:
    with open(pidfile, "w") as fh:
        fh.write(str(os.getpid()))
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    if mode == "hang":
        continue
    if mode == "badjson":
        print("this is not json", flush=True)
        continue
    try:
        req = json.loads(line)
    except Exception:
        continue
    method = req.get("method", "")
    rid = req.get("id")
    if mode == "crash" and method == "initialize":
        print("boom: explode on initialize", file=sys.stderr, flush=True)
        sys.exit(3)
    if rid is None:
        continue
    if method == "initialize":
        result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}}
    elif method == "tools/list":
        result = {"tools": [{"name": "echo", "description": "Echo", "inputSchema": {"type": "object"}}]}
    elif method == "tools/call":
        result = {"content": [{"type": "text", "text": "stdio echo: hi"}]}
    else:
        result = {}
    print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": result}), flush=True)
"#;
fn write_fake_server(dir: &Path) -> PathBuf {
    let script = dir.join("fake_mcp_server.py");
    std::fs::write(&script, FAKE_SERVER).expect("write fake server");
    script
}
fn stdio_config(name: &str, script: &Path, env: Vec<(String, String)>) -> McpServerConfig {
    McpServerConfig {
        name: name.to_owned(),
        transport: McpTransport::Stdio {
            command: "python3".to_owned(),
            args: vec![script.to_string_lossy().into_owned()],
            env,
        },
    }
}
fn env_pair(key: &str, value: &str) -> Vec<(String, String)> {
    vec![(key.to_owned(), value.to_owned())]
}
#[tokio::test]
async fn mcp_stdio_handshake_list_and_call() {
    let dir = TestDir::new("stdio-basic");
    let script = write_fake_server(&dir.0);
    let pidfile = dir.0.join("server.pid");
    let env = env_pair("FAKE_PID_FILE", &pidfile.to_string_lossy());
    let cfg = stdio_config("echo", &script, env);
    let sup = Supervisor::connect(&[cfg], &dir.0).await;
    let names = catalog_names(&sup);
    assert_eq!(names, vec!["mcp__echo__echo".to_owned()], "{names:?}");
    let __c1 = sup.call_tool("echo", "echo", json!({}));
    let out = __c1.await.expect("call echo over stdio");
    assert!(!out.is_error, "{out:?}");
    assert!(out.content.contains("stdio echo: hi"), "{}", out.content);
    assert!(pidfile.exists(), "fake server saw FAKE_PID_FILE env");
}
#[tokio::test]
async fn mcp_stdio_child_crash_reports_exit_and_stderr() {
    let dir = TestDir::new("stdio-crash");
    let script = write_fake_server(&dir.0);
    let cfg = stdio_config("echo", &script, env_pair("FAKE_MCP_MODE", "crash"));
    let sup = Supervisor::connect(&[cfg], &dir.0).await;
    assert!(sup.catalog().is_empty(), "crashing server lists no tools");
}
#[tokio::test]
async fn mcp_stdio_connect_errors() {
    let cases: &[(&str, &str, &[&str])] = &[
        ("stdio-crash-err", "crash", &["exited", "3", "boom"]),
        ("stdio-badjson", "badjson", &["invalid JSON"]),
    ];
    for (tag, mode, needles) in cases {
        let dir = TestDir::new(tag);
        let script = write_fake_server(&dir.0);
        let cfg = stdio_config("echo", &script, env_pair("FAKE_MCP_MODE", mode));
        let __c2 = connect_server(&cfg, &dir.0).await;
        let err = __c2.err().expect("bad server must fail connect");
        for needle in *needles {
            assert!(err.contains(needle), "{tag}: {err}");
        }
    }
    let dir = TestDir::new("stdio-missing");
    let cfg = McpServerConfig {
        name: "nope".to_owned(),
        transport: McpTransport::Stdio {
            command: "/nonexistent/oir-no-such-mcp-binary".to_owned(),
            args: vec![],
            env: vec![],
        },
    };
    let __c3 = connect_server(&cfg, &dir.0).await;
    let err = __c3.err().expect("missing binary must fail connect");
    assert!(err.contains("failed to start"), "{err}");
}
#[tokio::test]
async fn mcp_stdio_request_timeout() {
    let dir = TestDir::new("stdio-timeout");
    let script = write_fake_server(&dir.0);
    let env = env_pair("FAKE_MCP_MODE", "hang");
    let __a0 = "python3";
    let __a1 = &[script.to_string_lossy().into_owned()];
    let mut conn = StdioConn::spawn(__a0, __a1, &env, &dir.0).expect("spawn fake server");
    let err = conn
        .request("initialize", json!({}), Duration::from_millis(300))
        .await
        .expect_err("silent server must time out");
    assert!(err.to_string().contains("timed out"), "{err}");
}
fn pid_alive(pid: i32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}
#[tokio::test]
async fn mcp_stdio_drop_kills_child() {
    let dir = TestDir::new("stdio-drop");
    let script = write_fake_server(&dir.0);
    let pidfile = dir.0.join("server.pid");
    let env = env_pair("FAKE_PID_FILE", &pidfile.to_string_lossy());
    let cfg = stdio_config("echo", &script, env);
    let sup = Supervisor::connect(&[cfg], &dir.0).await;
    assert_eq!(sup.catalog().len(), 1, "connected: {:?}", sup.catalog());
    let pid_text = std::fs::read_to_string(&pidfile).expect("pid file written");
    let pid: i32 = pid_text.trim().parse().expect("pid parses");
    assert!(pid_alive(pid), "child {pid} alive while connected");
    drop(sup);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while pid_alive(pid) {
        let __a = std::time::Instant::now() < deadline;
        assert!(__a, "child {pid} still alive after Supervisor drop");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
