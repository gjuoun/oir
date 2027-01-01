#![allow(dead_code)]
//! Shared fixture builders for the kernel unit tests (wire, llm, turn,
//! agent, context, subagent): a default-caps model spec, a plain
//! request, wire options, a bare event row and a process-group probe.
use crate::kernel::catalog::{Credential, ModelCaps, ModelSpec, WireApi};
use crate::kernel::config::CacheRetention;
use crate::kernel::llm::Request;
use crate::kernel::store::Event;
use crate::kernel::wire::WireOptions;
use serde_json::Value;
use std::sync::Arc;
/// A model spec with default caps and an API-key credential.
pub(crate) fn model_spec(id: &str, wire: WireApi, base_url: &str, key: &str) -> ModelSpec {
    model_spec_caps(id, wire, base_url, key, ModelCaps::default())
}
/// A model spec with explicit caps and an API-key credential.
pub(crate) fn model_spec_caps(
    id: &str,
    wire: WireApi,
    base_url: &str,
    key: &str,
    caps: ModelCaps,
) -> ModelSpec {
    ModelSpec {
        id: id.to_owned(),
        wire,
        base_url: base_url.to_owned(),
        credential: Credential::ApiKey(key.to_owned()),
        caps,
    }
}
/// Anthropic fixture spec (claude-sonnet-4-5, default caps).
pub(crate) fn anthropic_spec() -> ModelSpec {
    model_spec(
        "claude-sonnet-4-5",
        WireApi::Anthropic,
        "https://api.anthropic.com/v1",
        "k",
    )
}
/// Completions fixture spec (group/flash via http://x/v1, default caps).
pub(crate) fn completions_spec() -> ModelSpec {
    model_spec("group/flash", WireApi::Completions, "http://x/v1", "k")
}
/// Responses fixture spec (gpt-5 via the OpenAI host, default caps).
pub(crate) fn responses_spec() -> ModelSpec {
    model_spec(
        "gpt-5",
        WireApi::Responses,
        "https://api.openai.com/v1",
        "openai",
    )
}
/// Gemini fixture spec (gemini-2.5-pro, default caps).
pub(crate) fn gemini_spec() -> ModelSpec {
    model_spec(
        "gemini-2.5-pro",
        WireApi::Gemini,
        "https://generativelanguage.googleapis.com/v1beta",
        "gemini",
    )
}
/// A plain request: no tools, caller-chosen system prompt and token cap.
pub(crate) fn request(
    model: &str,
    system: Option<&str>,
    messages: Value,
    max_tokens: u32,
) -> Request {
    Request {
        model: model.to_owned(),
        system: system.map(Arc::from),
        messages,
        tools: Arc::default(),
        max_tokens,
    }
}
/// Fully-specified wire options (effort / fast / retention / cache key).
pub(crate) fn wire_options(
    effort: &str,
    fast: bool,
    cache_retention: CacheRetention,
    cache_key: &str,
) -> WireOptions {
    WireOptions {
        effort: effort.to_owned(),
        fast,
        cache_retention,
        cache_key: cache_key.to_owned(),
    }
}
/// A bare event row on session `s1` with zeroed counters.
pub(crate) fn event(kind: &str, payload: &str) -> Event {
    event_in("s1", kind, payload)
}
/// A bare event row on an explicit session with zeroed counters.
pub(crate) fn event_in(session: &str, kind: &str, payload: &str) -> Event {
    Event {
        id: 0,
        parent_id: None,
        session_id: session.to_owned(),
        seq: 0,
        depth: 0,
        ts_ns: 0,
        kind: kind.to_owned(),
        job_status: None,
        job_ref: None,
        tokens_in: 0,
        tokens_out: 0,
        cost_micro: 0,
        tainted: false,
        payload: payload.to_owned(),
    }
}
/// A bare event row on session `s1` with explicit token counters.
pub(crate) fn event_tokens(kind: &str, payload: &str, tokens_in: i64, tokens_out: i64) -> Event {
    let mut ev = event(kind, payload);
    ev.tokens_in = tokens_in;
    ev.tokens_out = tokens_out;
    ev
}
/// True while process group `-pid` still exists (`kill -0` probe).
pub(crate) fn pid_alive(pid: &str) -> bool {
    debug_assert_ne!(pid, "");
    std::process::Command::new("kill")
        .args(["-0", "--", &format!("-{pid}")])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
static TEMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Unique temp directory, removed on drop, canonicalized.
pub(crate) struct TempDir(pub std::path::PathBuf);
impl TempDir {
    pub(crate) fn new(tag: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("oir-{tag}-{}-{nanos}-{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
        Self(dir)
    }
    pub(crate) fn path(&self) -> &std::path::Path {
        &self.0
    }
    pub(crate) fn file(&self, name: &str) -> std::path::PathBuf {
        self.0.join(name)
    }
    pub(crate) fn ctx(&self) -> crate::tools::ToolCtx {
        crate::tools::ToolCtx {
            cwd: self.0.clone(),
            ..crate::tools::ToolCtx::default()
        }
    }
    pub(crate) fn script(&self, name: &str, body: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write script");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .expect("chmod script");
        }
        format!("/bin/sh {}", path.display())
    }
}
impl std::ops::Deref for TempDir {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
/// A completed-agent report with the usual test defaults (worker
/// template, cancelled/Killed); mutate fields for other shapes.
pub(crate) fn completed_agent(
    parent: &str,
    job: &str,
    content: &str,
) -> crate::kernel::jobs::CompletedAgent {
    crate::kernel::jobs::CompletedAgent {
        parent_sid: parent.to_owned(),
        job_id: job.to_owned(),
        template_name: "worker".to_owned(),
        template_description: "test worker".to_owned(),
        status: "cancelled".to_owned(),
        name: String::new(),
        outcome: crate::kernel::jobs::JobOutcome::Killed,
        content: content.to_owned(),
        report_path: String::new(),
        usage: crate::kernel::llm::Usage::default(),
        wake: true,
    }
}
/// A hook spec with no matcher and the default 10s timeout.
pub(crate) fn hook_spec(
    event: crate::kernel::hooks::HookEvent,
    command: String,
) -> crate::kernel::hooks::HookSpec {
    crate::kernel::hooks::HookSpec {
        event,
        command,
        matcher: String::new(),
        timeout_ms: 10_000,
    }
}
/// Write an executable hook script and return the /bin/sh command line.
pub(crate) fn hook_script(dir: &std::path::Path, name: &str, body: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write hook script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("chmod hook script");
    }
    format!("/bin/sh {}", path.display())
}
