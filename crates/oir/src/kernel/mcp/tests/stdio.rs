//! stdio transport tests against a fake MCP server (a small python3
//! script speaking newline-delimited JSON-RPC). Runs with and without
//! the `tls` feature.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;

use super::super::transport_stdio::StdioConn;
use super::*;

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

#[tokio::test]
async fn mcp_stdio_handshake_list_and_call() {
    let dir = TestDir::new("stdio-basic");
    let script = write_fake_server(&dir.0);
    let pidfile = dir.0.join("server.pid");
    let cfg = stdio_config(
        "echo",
        &script,
        vec![(
            "FAKE_PID_FILE".to_owned(),
            pidfile.to_string_lossy().into_owned(),
        )],
    );
    let sup = Supervisor::connect(&[cfg], &dir.0).await;
    let names: Vec<String> = sup
        .catalog()
        .iter()
        .map(|t| wire_name(&t.server, &t.name))
        .collect();
    assert_eq!(names, vec!["mcp__echo__echo".to_owned()], "{names:?}");
    let out = sup
        .call_tool("echo", "echo", json!({}))
        .await
        .expect("call echo over stdio");
    assert!(!out.is_error, "{out:?}");
    assert!(out.content.contains("stdio echo: hi"), "{}", out.content);
    // The env pair reached the child (it wrote its pid file at startup).
    assert!(pidfile.exists(), "fake server saw FAKE_PID_FILE env");
}

#[tokio::test]
async fn mcp_stdio_child_crash_reports_exit_and_stderr() {
    let dir = TestDir::new("stdio-crash");
    let script = write_fake_server(&dir.0);
    let cfg = stdio_config(
        "echo",
        &script,
        vec![("FAKE_MCP_MODE".to_owned(), "crash".to_owned())],
    );
    let sup = Supervisor::connect(&[cfg], &dir.0).await;
    assert!(sup.catalog().is_empty(), "crashing server lists no tools");
}

#[tokio::test]
async fn mcp_stdio_crash_error_is_actionable() {
    use super::super::rpc::connect_server;
    let dir = TestDir::new("stdio-crash-err");
    let script = write_fake_server(&dir.0);
    let cfg = stdio_config(
        "echo",
        &script,
        vec![("FAKE_MCP_MODE".to_owned(), "crash".to_owned())],
    );
    let err = connect_server(&cfg, &dir.0)
        .await
        .err()
        .expect("crashing child must fail connect");
    assert!(err.contains("exited"), "{err}");
    assert!(err.contains('3'), "{err}");
    assert!(err.contains("boom"), "{err}");
}

#[tokio::test]
async fn mcp_stdio_bad_json_line_errors() {
    use super::super::rpc::connect_server;
    let dir = TestDir::new("stdio-badjson");
    let script = write_fake_server(&dir.0);
    let cfg = stdio_config(
        "echo",
        &script,
        vec![("FAKE_MCP_MODE".to_owned(), "badjson".to_owned())],
    );
    let err = connect_server(&cfg, &dir.0)
        .await
        .err()
        .expect("garbage stdout must fail connect");
    assert!(err.contains("invalid JSON"), "{err}");
}

#[tokio::test]
async fn mcp_stdio_missing_binary_errors() {
    use super::super::rpc::connect_server;
    let dir = TestDir::new("stdio-missing");
    let cfg = McpServerConfig {
        name: "nope".to_owned(),
        transport: McpTransport::Stdio {
            command: "/nonexistent/oir-no-such-mcp-binary".to_owned(),
            args: vec![],
            env: vec![],
        },
    };
    let err = connect_server(&cfg, &dir.0)
        .await
        .err()
        .expect("missing binary must fail connect");
    assert!(err.contains("failed to start"), "{err}");
}

#[tokio::test]
async fn mcp_stdio_request_timeout() {
    let dir = TestDir::new("stdio-timeout");
    let script = write_fake_server(&dir.0);
    let env = vec![("FAKE_MCP_MODE".to_owned(), "hang".to_owned())];
    let mut conn = StdioConn::spawn(
        "python3",
        &[script.to_string_lossy().into_owned()],
        &env,
        &dir.0,
    )
    .expect("spawn fake server");
    let err = conn
        .request("initialize", json!({}), Duration::from_millis(300))
        .await
        .expect_err("silent server must time out");
    assert!(err.to_string().contains("timed out"), "{err}");
}

fn pid_alive(pid: i32) -> bool {
    // Probe existence with the external `kill -0` command (no libc/unsafe
    // needed): a zero exit status means the process exists. A zombie
    // counts as existing until the parent (tokio's orphan reaper, after
    // the killed Child is dropped) reaps it.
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
    let cfg = stdio_config(
        "echo",
        &script,
        vec![(
            "FAKE_PID_FILE".to_owned(),
            pidfile.to_string_lossy().into_owned(),
        )],
    );
    let sup = Supervisor::connect(&[cfg], &dir.0).await;
    assert_eq!(sup.catalog().len(), 1, "connected: {:?}", sup.catalog());
    let pid_text = std::fs::read_to_string(&pidfile).expect("pid file written");
    let pid: i32 = pid_text.trim().parse().expect("pid parses");
    assert!(pid_alive(pid), "child {pid} alive while connected");

    drop(sup);

    // The killed child may linger briefly as a zombie until tokio's
    // orphan reaper reaps the dropped Child; poll until the pid is gone.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while pid_alive(pid) {
        assert!(
            std::time::Instant::now() < deadline,
            "child {pid} still alive after Supervisor drop"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
