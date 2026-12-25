//! Shared fixtures for the config-bind e2e: a temp config/work tree, a
//! scripted mock HTTP/SSE server that records every request, and binary
//! spawn/parse helpers.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

mod server;

#[allow(unused_imports)]
pub use server::{Captured, MockServer};

pub struct TempTree {
    root: PathBuf,
}

impl TempTree {
    pub fn new(test: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let root =
            std::env::temp_dir().join(format!("oir-config-bind-{}-{test}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("cfg")).expect("cfg dir");
        fs::create_dir_all(root.join("work")).expect("work dir");
        Self { root }
    }

    pub fn write(&self, rel: &str, content: &str) {
        let path = self.root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("parent");
        }
        fs::write(&path, content).expect("write fixture");
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn cfg(&self) -> PathBuf {
        self.root.join("cfg")
    }

    pub fn work(&self) -> PathBuf {
        self.root.join("work")
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        if let Ok(pid) = fs::read_to_string(self.cfg().join("daemon.pid")) {
            let pid = pid.trim();
            if !pid.is_empty() {
                let _ = Command::new("kill").args(["-9", pid]).status();
            }
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub struct RunOutcome {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Writes default providers/models into cfg/config.json when the test
/// did not declare them, pointing every api at this mock server. Existing
/// providers/models/model keys written by a test are left untouched.
pub fn write_default_config(tree: &TempTree, base_url: &str) {
    let path = tree.cfg().join("config.json");
    let mut obj = match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default(),
        Err(_) => serde_json::Map::new(),
    };
    obj.entry("model".to_string())
        .or_insert_with(|| serde_json::json!("group/flash"));
    obj.entry("providers".to_string()).or_insert_with(|| {
        serde_json::json!({
            "magpie": {"api": "openai-compatible", "base_url": base_url, "api_key": "test-key"},
            "openai": {"api": "responses", "base_url": base_url, "api_key": "test-key"},
            "anthropic": {"api": "anthropic", "base_url": base_url, "api_key": "test-key"},
            "gemini": {"api": "gemini", "base_url": base_url, "api_key": "test-key"}
        })
    });
    // Default providers always point at the server for this run (a test
    // may reuse one tree across two mock servers).
    if let Some(providers) = obj.get_mut("providers").and_then(|v| v.as_object_mut()) {
        for name in ["magpie", "openai", "anthropic", "gemini"] {
            if let Some(entry) = providers.get_mut(name).and_then(|v| v.as_object_mut()) {
                entry.insert("base_url".to_string(), serde_json::json!(base_url));
            }
        }
    }
    obj.entry("models".to_string()).or_insert_with(|| {
        serde_json::json!({
            "group/flash": {"provider": "magpie"},
            "group/pinned": {"provider": "magpie"},
            "gpt-5": {"provider": "openai", "fast": "service_tier"},
            "claude-sonnet-4-5": {"provider": "anthropic", "fast": "speed"},
            "gemini-2.5-pro": {"provider": "gemini"},
            "gemini-3.1-pro": {"provider": "gemini", "efforts": ["low", "medium", "high"]}
        })
    });
    let text = serde_json::Value::Object(obj).to_string();
    tree.write("cfg/config.json", &text);
}

pub fn run_oir(tree: &TempTree, work: &Path, server: &MockServer, args: &[&str]) -> RunOutcome {
    run_oir_with(tree, work, server, args, &[], &[])
}

pub fn run_oir_with(
    tree: &TempTree,
    work: &Path,
    server: &MockServer,
    args: &[&str],
    set_env: &[(&str, &str)],
    remove_env: &[&str],
) -> RunOutcome {
    write_default_config(tree, &server.base_url());
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_oir"));
    cmd.args(args)
        .current_dir(work)
        .env("OIR_CONFIG_DIR", tree.cfg())
        .env("XDG_CONFIG_HOME", tree.root().join("xdg"))
        .env("XDG_DATA_HOME", tree.root().join("data"))
        .env("OIR_DAEMON_IDLE_MS", "300")
        .stdin(Stdio::null());
    for (k, v) in set_env {
        cmd.env(k, v);
    }
    for k in remove_env {
        cmd.env_remove(k);
    }
    let output = cmd.output().expect("spawn oir");
    RunOutcome {
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

pub fn json_lines(stdout: &str) -> Vec<serde_json::Value> {
    stdout
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.starts_with('{') {
                serde_json::from_str(trimmed).ok()
            } else {
                None
            }
        })
        .collect()
}

pub fn last_json_line(stdout: &str) -> serde_json::Value {
    json_lines(stdout).pop().expect("a JSON line on stdout")
}

pub fn request_json(body: &str) -> serde_json::Value {
    serde_json::from_str(body).expect("request json")
}

/// System prompt text from a captured completions request.
pub fn system_text(body: &str) -> String {
    request_json(body)["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["role"] == "system")
        .filter_map(|m| m["content"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Joined string content of every message in a captured request.
pub fn message_texts(body: &str) -> String {
    request_json(body)["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["content"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Tool names advertised in a captured request.
pub fn tool_names(body: &str) -> Vec<String> {
    request_json(body)["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t["function"]["name"].as_str().map(str::to_owned))
        .collect()
}

/// Parameters schema of the agent tool in a captured request.
pub fn agent_parameters(body: &str) -> serde_json::Value {
    request_json(body)["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| t["function"]["name"] == "agent")
        .map(|t| t["function"]["parameters"].clone())
        .expect("agent tool schema in parent request")
}

/// Content of the last tool-result message in a captured request.
pub fn last_tool_content(body: &str) -> String {
    request_json(body)["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["role"] == "tool")
        .filter_map(|m| m["content"].as_str())
        .next_back()
        .unwrap_or_default()
        .to_owned()
}

fn sse_data(chunks: &[serde_json::Value]) -> String {
    let mut out = String::new();
    for chunk in chunks {
        out.push_str("data: ");
        out.push_str(&chunk.to_string());
        out.push_str("\n\n");
    }
    out.push_str("data: [DONE]\n\n");
    out
}

pub fn completions_text(text: &str) -> String {
    sse_data(&[
        serde_json::json!({"id":"cb","model":"group/flash","choices":[{"delta":{"content":text},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"cb","model":"group/flash","choices":[{"delta":{},"finish_reason":"stop"}],"usage":null}),
        serde_json::json!({"id":"cb","model":"group/flash","choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}),
    ])
}

pub fn completions_tool_call(id: &str, name: &str, args: &serde_json::Value) -> String {
    let args_s = args.to_string();
    let (head, tail) = args_s.split_at(args_s.len() / 2);
    sse_data(&[
        serde_json::json!({"id":"cb","model":"group/flash","choices":[{"delta":{"tool_calls":[{"index":0,"id":id,"type":"function","function":{"name":name,"arguments":head}}]},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"cb","model":"group/flash","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":tail}}]},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"cb","model":"group/flash","choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":null}),
        serde_json::json!({"id":"cb","model":"group/flash","choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}),
    ])
}

pub fn responses_text(text: &str) -> String {
    format!(
        "event: response.created\ndata: {{\"type\":\"response.created\",\"response\":{{\"id\":\"r1\",\"model\":\"gpt-5\",\"status\":\"in_progress\"}}}}\n\nevent: response.output_item.added\ndata: {{\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{{\"type\":\"message\",\"id\":\"m1\"}}}}\n\nevent: response.output_text.delta\ndata: {{\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"{text}\"}}\n\nevent: response.completed\ndata: {{\"type\":\"response.completed\",\"response\":{{\"id\":\"r1\",\"model\":\"gpt-5\",\"status\":\"completed\",\"usage\":{{\"input_tokens\":3,\"output_tokens\":2}}}}}}\n\n"
    )
}

pub fn anthropic_text(text: &str) -> String {
    format!(
        "event: message_start\ndata: {{\"type\":\"message_start\",\"message\":{{\"id\":\"msg_1\",\"model\":\"claude-sonnet-4-5\",\"usage\":{{\"input_tokens\":3,\"output_tokens\":1}}}}}}\n\nevent: content_block_start\ndata: {{\"type\":\"content_block_start\",\"index\":0,\"content_block\":{{\"type\":\"text\",\"text\":\"\"}}}}\n\nevent: content_block_delta\ndata: {{\"type\":\"content_block_delta\",\"index\":0,\"delta\":{{\"type\":\"text_delta\",\"text\":\"{text}\"}}}}\n\nevent: content_block_stop\ndata: {{\"type\":\"content_block_stop\",\"index\":0}}\n\nevent: message_delta\ndata: {{\"type\":\"message_delta\",\"delta\":{{\"stop_reason\":\"end_turn\"}},\"usage\":{{\"output_tokens\":2}}}}\n\nevent: message_stop\ndata: {{\"type\":\"message_stop\"}}\n\n"
    )
}

pub fn gemini_text(text: &str) -> String {
    sse_data(&[
        serde_json::json!({"candidates":[{"content":{"parts":[{"text":text}]}}]}),
        serde_json::json!({"candidates":[{"content":{"parts":[]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":3,"candidatesTokenCount":2}}),
    ])
}
