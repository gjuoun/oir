use std::collections::HashSet;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use serde_json::{Value, json};

use tokio_util::sync::CancellationToken;

use crate::kernel::rules::Rules;
use crate::kernel::types::PermissionMode;

/// Default per-hook timeout when timeout_ms is omitted (oi 60s).
pub const DEFAULT_TIMEOUT_MS: u32 = 60_000;
/// Lower bound for a configured timeout_ms (oi clamps to 1000ms).
pub const MIN_TIMEOUT_MS: u32 = 1_000;
/// Upper bound for a configured timeout_ms (oi clamps to 30 minutes).
pub const MAX_TIMEOUT_MS: u32 = 1_800_000;
/// Upper bound on consecutive stop continuations in one turn (oi).
pub const MAX_STOP_CONTINUES: u32 = 8;

pub(super) const MAX_HOOK_OUTPUT: usize = 1 << 20;

/// The six lifecycle hook events (oi config.zig HookEvent).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEvent {
    SessionStart,
    UserPrompt,
    BeforeTool,
    AfterTool,
    Stop,
    Notification,
}

impl HookEvent {
    pub fn parse(s: &str) -> Option<HookEvent> {
        match s {
            "session_start" => Some(HookEvent::SessionStart),
            "user_prompt" => Some(HookEvent::UserPrompt),
            "before_tool" => Some(HookEvent::BeforeTool),
            "after_tool" => Some(HookEvent::AfterTool),
            "stop" => Some(HookEvent::Stop),
            "notification" => Some(HookEvent::Notification),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            HookEvent::SessionStart => "session_start",
            HookEvent::UserPrompt => "user_prompt",
            HookEvent::BeforeTool => "before_tool",
            HookEvent::AfterTool => "after_tool",
            HookEvent::Stop => "stop",
            HookEvent::Notification => "notification",
        }
    }
}

/// One configured shell hook (oi config.zig HookSpec).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookSpec {
    pub event: HookEvent,
    pub command: String,
    /// Anchored pattern over the tool name (tool events); "" = every tool.
    pub matcher: String,
    pub timeout_ms: u32,
    /// From the user's own files; hooks from a project's .oir/config.json
    /// run only when approved.
    pub trusted: bool,
}

/// Seam for plugin (JS) hooks (OIR-34). Called before shell hooks; returns
/// an answer object to merge, or None when no plugin hook answered. Until
/// OIR-34 installs a plugin runtime this stays unset.
pub type PluginHookFn = fn(HookEvent, &Value, &str) -> Option<Value>;

pub(super) static PLUGIN_HOOK: OnceLock<PluginHookFn> = OnceLock::new();

/// Installs the plugin hook callback (OIR-34). Returns false if one was
/// already installed.
pub fn install_plugin_hook(f: PluginHookFn) -> bool {
    PLUGIN_HOOK.set(f).is_ok()
}

/// Per-run context shared by the runner and approval checks.
pub struct HookCtx<'a> {
    pub cwd: &'a Path,
    pub session_id: &'a str,
    pub cancel: &'a CancellationToken,
    pub mode: PermissionMode,
    pub rules: &'a Rules,
}

/// Merged answer of one event plus notices for the user.
#[derive(Debug, Clone, PartialEq)]
pub struct HookOutcome {
    pub answer: Value,
    pub notices: Vec<String>,
}

impl HookOutcome {
    pub(super) fn empty() -> Self {
        Self {
            answer: json!({}),
            notices: Vec::new(),
        }
    }

    /// A non-empty string answer field (context / append / deny / block /
    /// content / continue), if any hook set one.
    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.answer
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
    }

    /// An object input rewrite, if any before_tool hook asked for one.
    pub fn get_input(&self) -> Option<&Value> {
        self.answer.get("input").filter(|v| v.is_object())
    }
}

/// True when any hook (plugin or shell) is registered for event.
pub fn any(specs: &[HookSpec], event: HookEvent) -> bool {
    specs.iter().any(|s| s.event == event) || PLUGIN_HOOK.get().is_some()
}

/// Marks sid as started; true when this call is the first in this process
/// (oi sessionHooks: mark before running).
pub fn mark_started(sid: &str) -> bool {
    let set = started_set();
    let mut set = set
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    set.insert(sid.to_owned())
}

fn started_set() -> &'static Mutex<HashSet<String>> {
    static STARTED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    STARTED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Test seam: forget every session_start marker.
#[cfg(test)]
pub fn clear_started() {
    let set = started_set();
    set.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
}

/// Anchored matcher over the tool name: empty matcher or empty tool name
/// matches all; "*" matches all; otherwise "|"-separated alternatives with
/// "*" wildcards must cover the whole name. Unsupported pattern syntax
/// degrades to exact equality (oi's compile-failure fallback).
pub fn matches(spec: &HookSpec, tool: &str) -> bool {
    if spec.matcher.is_empty() || tool.is_empty() {
        return true;
    }
    if spec.matcher == "*" {
        return true;
    }
    if !valid_pattern(&spec.matcher) {
        return spec.matcher == tool;
    }
    spec.matcher.split('|').any(|alt| wildcard_match(alt, tool))
}

fn valid_pattern(pattern: &str) -> bool {
    !pattern.chars().any(|c| {
        matches!(
            c,
            '(' | ')' | '[' | ']' | '+' | '?' | '.' | '^' | '$' | '{' | '}' | '\\'
        )
    })
}

fn wildcard_match(pattern: &str, tool: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = tool.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while ti < t.len() {
        if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            mark = ti;
        } else if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if let Some(sp) = star {
            pi = sp + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}
