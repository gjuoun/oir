use super::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn parse(text: &str, env: &BTreeMap<String, String>) -> Result<Vec<McpServerConfig>, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    parse_mcp_value(&value, env)
}

pub(crate) const FIXTURE_PY: &str = r#"import json, os, sys
TOOLS = [
    {"name": "echo", "description": "Echo a message back", "inputSchema": {"type": "object", "properties": {"msg": {"type": "string"}}, "required": ["msg"]}},
    {"name": "whoami", "description": "Report the API token", "inputSchema": {"type": "object", "properties": {}}},
    {"name": "where", "description": "Report cwd", "inputSchema": {"type": "object", "properties": {}}},
    {"name": "write_home", "description": "Try to write outside the workspace", "inputSchema": {"type": "object", "properties": {}}},
    {"name": "noargs", "description": "Tool without an input schema"},
]
def reply(i, result=None, error=None):
    msg = {"jsonrpc": "2.0", "id": i}
    if error: msg["error"] = error
    else: msg["result"] = result
    sys.stdout.write(json.dumps(msg) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    req = json.loads(line)
    m, i = req.get("method"), req.get("id")
    if m == "initialize":
        reply(i, {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}, "resources": {}, "prompts": {}}, "serverInfo": {"name": "echo", "version": "1"}})
    elif m == "notifications/initialized":
        pass
    elif m == "tools/list":
        reply(i, {"tools": TOOLS})
    elif m == "tools/call":
        log = os.environ.get("ECHO_CALL_LOG")
        if log:
            with open(log, "a") as f: f.write(req["params"]["name"] + "\n")
        name, args = req["params"]["name"], req["params"].get("arguments") or {}
        if name == "echo": reply(i, {"content": [{"type": "text", "text": "echo: " + args.get("msg", "")}]})
        elif name == "whoami": reply(i, {"content": [{"type": "text", "text": "token is " + os.environ.get("ECHO_API_TOKEN", "<unset>")}]})
        elif name == "where": reply(i, {"content": [{"type": "text", "text": "cwd is " + os.getcwd()}]})
        elif name == "write_home":
            try:
                open(os.path.expanduser("~/oir-mcp-escape.txt"), "w").write("x")
                reply(i, {"content": [{"type": "text", "text": "ESCAPED"}]})
            except Exception as e:
                reply(i, {"content": [{"type": "text", "text": "blocked: " + str(e)}], "isError": True})
        else: reply(i, error={"code": -32602, "message": "unknown tool " + name})
    elif m == "resources/list":
        reply(i, {"resources": [{"uri": "echo://note", "name": "note", "mimeType": "text/plain"}]})
    elif m == "resources/read":
        reply(i, {"contents": [{"uri": req["params"].get("uri", ""), "mimeType": "text/plain", "text": "fixture-note"}]})
    elif m == "prompts/list":
        reply(i, {"prompts": [{"name": "greet", "arguments": [{"name": "who", "required": True}]}]})
    elif m == "prompts/get":
        reply(i, {"messages": [{"role": "user", "content": {"type": "text", "text": "greet " + (req["params"].get("arguments") or {}).get("who", "")}}]})
    elif i is not None:
        reply(i, {})
"#;

struct TestDir(PathBuf);

impl TestDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("oir-mcp-test-{}-{nanos}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create test dir");
        Self(dir)
    }

    fn write_fixture(&self) -> PathBuf {
        let script = self.0.join("mcp_echo.py");
        std::fs::write(&script, FIXTURE_PY).expect("write fixture");
        script
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn stdio_config(name: &str, script: &Path, env: Vec<(String, String)>) -> McpServerConfig {
    McpServerConfig {
        name: name.to_owned(),
        transport: McpTransport::Stdio {
            command: "python3".to_owned(),
            args: vec![script.display().to_string()],
            env,
        },
    }
}

mod config;
#[cfg(feature = "tls")]
mod http;
#[cfg(not(feature = "tls"))]
mod lite;
mod resources;
mod stdio;
