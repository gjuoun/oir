use super::*;
use crate::kernel::catalog::WireApi;
use crate::kernel::jobs;
use crate::kernel::llm::RetryPolicy;
use crate::kernel::mcp::McpToolDef;
use crate::kernel::mcp::tests::fixtures::model_spec;
pub(crate) use crate::kernel::mcp::tests::mock_http::{self, http_response, read_request};
use crate::kernel::store::{SessionInfo, SessionOptions};
use crate::kernel::{peer, store};
use crate::tools::shell;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
mod agent_background;
mod agent_executor;
mod agent_executor_more;
mod agent_executor_wait;
mod agent_model;
mod agent_report;
mod agent_shared;
mod agent_support;
mod agent_templates;
#[path = "agent.rs"]
mod agent_tests;
mod agent_tools;
mod append_prompt;
mod background_notify;
mod background_notify_race;
mod codemode;
mod codemode_agent;
mod codemode_agent_bg;
mod codemode_agent_ctx;
mod codemode_agent_limit;
mod codemode_only;
mod codemode_timeout;
mod common_support;
mod compact_prefix;
mod compaction;
mod events;
mod history_support;
mod hooks;
mod hooks_e2e;
mod hooks_e2e_more;
mod hooks_stop;
mod hooks_support;
mod hub;
mod job_cascade;
mod job_tools;
mod jobs_projection;
mod loops;
#[cfg(feature = "tls")]
mod mcp;
mod media_read;
mod output_cut;
mod peer_tools;
mod perf_c1;
mod prep_support;
mod project_context;
mod retry;
mod runner_support;
mod steer;
pub(crate) use agent_support::*;
pub(crate) use common_support::*;
pub(crate) use history_support::*;
pub(crate) use hooks_support::*;
pub(crate) use prep_support::*;
pub(crate) use runner_support::*;
fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("oir-turn-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}
pub(crate) struct Fixture {
    dir: PathBuf,
    store: Store,
    sid: String,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
fn fixture(tag: &str) -> Fixture {
    let dir = temp_dir(tag);
    let mut store = Store::open(dir.join("oir.db")).expect("open store");
    let sid = store
        .create_session(&dir.to_string_lossy(), SessionOptions::default())
        .expect("create session");
    Fixture { dir, store, sid }
}
fn opts_for(base: &str) -> StreamOptions {
    StreamOptions {
        spec: Some(model_spec(
            "group/flash",
            WireApi::Completions,
            base,
            "acme",
        )),
        api_key: Some("test-key".to_owned()),
        policy: Some(RetryPolicy {
            max_attempts: 8,
            base_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
            max_retry_after: Duration::ZERO,
        }),
        ..StreamOptions::default()
    }
}
fn params() -> TurnParams {
    TurnParams {
        model: "group/flash".to_owned(),
        media_read: std::collections::BTreeMap::new(),
        max_tokens: 1024,
        context_window: 0,
        hooks: Arc::new(Vec::new()),
        system_prompt: None,
        append_system_prompt: None,
        system_prebuilt: None,
        steer: SteerQueue::default(),
        model_resolver: None,
        session_run: None,
    }
}
fn kinds(store: &Store, sid: &str) -> Vec<String> {
    store
        .head_path(sid)
        .expect("head path")
        .iter()
        .map(|e| e.kind.clone())
        .collect()
}
fn codemode_sse(id: &str, script: &str) -> Vec<u8> {
    let args = json!({ "code": script }).to_string();
    let body = tool_call_sse(id, "codemode", &args);
    http_response("200 OK", "content-type: text/event-stream\r\n", &body)
}
fn child_sessions(store: &Store, parent: &str) -> Vec<SessionInfo> {
    let ids: Vec<String> = {
        let conn = store.lock_conn();
        let mut stmt = conn
            .prepare("SELECT id FROM sessions WHERE parent_session = ?1 ORDER BY rowid")
            .expect("prepare");
        let __c1 = stmt.query_map([parent], |row| row.get::<_, String>(0));
        let rows = __c1.expect("query");
        rows.filter_map(std::result::Result::ok).collect()
    };
    ids.iter()
        .filter_map(|id| store.get_session(id).ok().flatten())
        .collect()
}
fn tool_ctx(dir: &Path) -> ToolCtx {
    ToolCtx {
        cwd: dir.to_path_buf(),
        data_dir: None,
        session: None,
        bash_timeout_ms: None,
    }
}
