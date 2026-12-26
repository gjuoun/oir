use std::path::Path;

use super::*;

/// Per-turn setup state. Root turns use root (base + optional root-only
/// append); worker children inherit the shared base system prompt — never
/// the append — and carry depth+1.
#[derive(Debug, Clone)]
pub(crate) struct TurnSetup {
    pub system: Arc<str>,
    /// Inherited base (root system prompt) children extend.
    pub base_system: Arc<str>,
    /// Root-only working directory, rendered as the <cwd> section; worker
    /// children carry None and keep base + codemode only.
    pub cwd: Option<Arc<str>>,
    /// Root-only append (config append_system_prompt); worker uses schema
    /// instructions here.
    append: Option<Arc<str>>,
    /// Root-only `<project_context>` section (pi parity); None when no files.
    project_context: Option<Arc<str>>,
    pub can_spawn: bool,
    pub depth: u8,
    pub subagents: Subagents,
    pub limits: Limits,
    pub emit_events: bool,
    /// MCP supervisor handle (root turns wired by the CLI; None otherwise).
    pub mcp: Option<Arc<Supervisor>>,
}

impl TurnSetup {
    pub(super) fn root(
        limits: Limits,
        subagents: Subagents,
        system_prompt: Option<&Arc<str>>,
        append: Option<&Arc<str>>,
        cwd: &Path,
    ) -> TurnSetup {
        let can_spawn = limits.can_spawn(subagents, 0);
        let base_system = match system_prompt {
            Some(p) => p.clone(),
            None => Arc::from(agent::system_prompt()),
        };
        let mut setup = TurnSetup {
            system: base_system.clone(),
            base_system,
            cwd: Some(Arc::from(cwd.to_string_lossy().as_ref())),
            append: append.cloned(),
            project_context: project_context::section(cwd).map(Arc::from),
            can_spawn,
            depth: 0,
            subagents,
            limits,
            emit_events: true,
            mcp: None,
        };
        setup.apply_codemode_section();
        setup
    }

    pub(super) fn worker(
        output_schema: Option<&serde_json::Value>,
        depth: u8,
        subagents: Subagents,
        limits: Limits,
        base_system: &Arc<str>,
    ) -> TurnSetup {
        let instructions = subagent::schema_instructions(output_schema);
        let append = if instructions.is_empty() {
            None
        } else {
            Some(Arc::from(instructions))
        };
        let mut setup = TurnSetup {
            system: base_system.clone(),
            base_system: base_system.clone(),
            cwd: None,
            append,
            project_context: None,
            can_spawn: false,
            depth,
            subagents,
            limits,
            emit_events: false,
            mcp: None,
        };
        setup.apply_codemode_section();
        setup
    }

    /// Rebuild the system prompt as base → <rules> → <codemode> section →
    /// append → <project_context> → <cwd> (<rules>, <project_context> and
    /// <cwd> are root-only; <cwd> goes last because the working directory
    /// may change).
    pub(super) fn apply_codemode_section(&mut self) {
        let defs = self.reachable_defs();
        let section = codemode_prompt::section(&defs);
        let rules = self.cwd.is_some().then(prompt_sections::rules_section);
        let project_context = self.project_context.as_deref();
        let cwd = self.cwd.as_deref().map(prompt_sections::cwd_section);
        let mut system = String::with_capacity(
            self.base_system.len()
                + rules.as_ref().map_or(0, |r| r.len() + 2)
                + section.len()
                + self.append.as_ref().map_or(0, |a| a.len() + 2)
                + project_context.map_or(0, |p| p.len() + 2)
                + cwd.as_ref().map_or(0, |c| c.len() + 2)
                + 2,
        );
        system.push_str(&self.base_system);
        if let Some(rules) = &rules {
            system.push_str("\n\n");
            system.push_str(rules);
        }
        system.push_str("\n\n");
        system.push_str(&section);
        if let Some(append) = self.append.as_deref().filter(|a| !a.is_empty()) {
            system.push_str("\n\n");
            system.push_str(append);
        }
        if let Some(project_context) = project_context {
            system.push_str("\n\n");
            system.push_str(project_context);
        }
        if let Some(cwd) = &cwd {
            system.push_str("\n\n");
            system.push_str(cwd);
        }
        self.system = Arc::from(system);
    }

    /// Tools reachable from this setup's codemode scripts: builtins in specs
    /// order (agent only when spawning is allowed) plus the MCP catalog.
    pub(super) fn reachable_defs(&self) -> Vec<ToolDef> {
        let show_agent = self.can_spawn && self.subagents != Subagents::Off;
        let mut defs: Vec<ToolDef> = crate::tools::specs()
            .into_iter()
            .filter(|s| s.name != subagent::TOOL_NAME || show_agent)
            .map(|s| ToolDef::new(s.name, s.description, s.schema))
            .collect();
        if let Some(sup) = &self.mcp {
            for tool in sup.catalog() {
                defs.push(ToolDef::new(
                    mcp::wire_name(&tool.server, &tool.name),
                    tool.description.clone(),
                    tool.input_schema.clone(),
                ));
            }
        }
        defs
    }
}

/// The codemode-only declared set: codemode is the only top-level tool.
fn codemode_only_defs() -> Vec<ToolDef> {
    crate::tools::specs()
        .into_iter()
        .filter(|s| s.name == "codemode")
        .map(|s| ToolDef::new(s.name, s.description, s.schema))
        .collect()
}

/// Every setup projects to the single declared codemode tool.
#[cfg(test)]
pub(crate) fn tool_defs_for(_setup: &TurnSetup) -> Vec<ToolDef> {
    codemode_only_defs()
}

/// Static codemode-only tool-def set shared across sessions (OIR-73).
fn cached_tool_defs() -> Arc<Vec<ToolDef>> {
    static CACHE: std::sync::OnceLock<Arc<Vec<ToolDef>>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| Arc::new(codemode_only_defs())).clone()
}

/// Process-wide shared tool defs for a worker child (also codemode-only).
pub(crate) fn worker_tool_defs() -> Arc<Vec<ToolDef>> {
    cached_tool_defs()
}

/// Tool defs for a step: the shared static codemode-only Arc.
pub(crate) fn tool_defs_arc(_setup: &TurnSetup) -> Arc<Vec<ToolDef>> {
    cached_tool_defs()
}

/// Default step budget per turn (oi config max_steps default).
pub const DEFAULT_MAX_STEPS: usize = 200;

/// Parameters of one Turn.
#[derive(Debug, Clone)]
pub struct TurnParams {
    pub model: String,
    /// Resolved media_read per-kind model specs (config `media_read`);
    /// empty = media_read answers with the session model.
    pub media_read: std::collections::BTreeMap<String, crate::kernel::catalog::ModelSpec>,
    pub max_steps: usize,
    pub max_tokens: u32,
    /// Model context window in tokens (0 = unknown). With `max_tokens` it
    /// derives the compaction threshold (OIR-79); 0 disables compaction.
    pub context_window: i64,
    /// Lifecycle hook specs (config `hooks` key), shared with child turns.
    pub hooks: Arc<Vec<HookSpec>>,
    /// Root system prompt override (base incl. skills); None = default.
    pub system_prompt: Option<Arc<str>>,
    /// Text appended after the base in the root system prompt only (config
    /// `append_system_prompt`); worker children never see it.
    pub append_system_prompt: Option<Arc<str>>,
    /// Daemon seam: pending steer messages drained at each step boundary.
    pub steer: SteerQueue,
}

/// Payload for a user event: {"text": ...}.
pub fn user_event_payload(prompt: &str) -> String {
    agent::user_payload(prompt)
}

/// What a finished Turn produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnOutcome {
    pub stop_reason: Option<String>,
    pub steps: usize,
    pub usage: Usage,
}

/// Observer events emitted by the turn loop (root turns only; child
/// turns run with emit_events disabled). Used for --output-format.
#[derive(Debug, Clone, PartialEq)]
pub enum TurnEvent {
    TextDelta(String),
    ToolCall {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        id: String,
        name: String,
        content: String,
        is_error: bool,
    },
    TurnEnd {
        stop_reason: Option<String>,
        steps: usize,
        usage: Usage,
    },
}

#[derive(Debug)]
pub enum TurnError {
    Store(StoreError),
    Llm(LlmError),
    Cancelled,
}

impl fmt::Display for TurnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TurnError::Store(e) => write!(f, "store error: {e:?}"),
            TurnError::Llm(e) => write!(f, "model error: {e}"),
            TurnError::Cancelled => write!(f, "turn cancelled"),
        }
    }
}

impl std::error::Error for TurnError {}

impl From<StoreError> for TurnError {
    fn from(e: StoreError) -> Self {
        TurnError::Store(e)
    }
}

impl From<LlmError> for TurnError {
    fn from(e: LlmError) -> Self {
        if matches!(e, LlmError::Cancelled) {
            TurnError::Cancelled
        } else {
            TurnError::Llm(e)
        }
    }
}

pub(super) fn tokens(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}
