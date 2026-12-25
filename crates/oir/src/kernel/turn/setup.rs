use super::*;

/// Per-turn setup state. Root turns use root (base + optional root-only
/// append); worker children inherit the shared base system prompt — never
/// the append — and carry depth+1.
#[derive(Debug, Clone)]
pub(crate) struct TurnSetup {
    pub system: Arc<str>,
    /// Inherited base (root system prompt incl. skills) children extend.
    pub base_system: Arc<str>,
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
    ) -> TurnSetup {
        let can_spawn = limits.can_spawn(subagents, 0);
        let base_system = match system_prompt {
            Some(p) => p.clone(),
            None => Arc::from(agent::system_prompt()),
        };
        // Root-only append (config append_system_prompt): an empty append
        // keeps `system` byte-identical to the base Arc.
        let system = match append {
            Some(a) if !a.is_empty() => Arc::from(format!("{base_system}\n\n{a}")),
            _ => base_system.clone(),
        };
        TurnSetup {
            system,
            base_system,
            can_spawn,
            depth: 0,
            subagents,
            limits,
            emit_events: true,
            mcp: None,
        }
    }

    pub(super) fn worker(
        output_schema: Option<&serde_json::Value>,
        depth: u8,
        subagents: Subagents,
        limits: Limits,
        base_system: &Arc<str>,
    ) -> TurnSetup {
        let instructions = subagent::schema_instructions(output_schema);
        let system = if instructions.is_empty() {
            base_system.clone()
        } else {
            Arc::from(format!("{base_system}\n\n{instructions}"))
        };
        TurnSetup {
            system,
            base_system: base_system.clone(),
            can_spawn: false,
            depth,
            subagents,
            limits,
            emit_events: false,
            mcp: None,
        }
    }
}

/// Tool defs for a setup: specs order, agent dropped when the caller
/// may not spawn or subagents are off. MCP catalog tools are appended
/// after the builtins (startup snapshot).
pub(crate) fn tool_defs_for(setup: &TurnSetup) -> Vec<ToolDef> {
    let show_agent = setup.can_spawn && setup.subagents != Subagents::Off;
    let show_mcp_resources = setup.mcp.as_ref().is_some_and(|sup| sup.has_servers());
    let mut defs: Vec<ToolDef> = crate::tools::specs()
        .into_iter()
        .filter(|s| {
            if s.name == subagent::TOOL_NAME && !show_agent {
                return false;
            }
            !mcp::is_resource_tool_name(s.name) || show_mcp_resources
        })
        .map(|s| ToolDef::new(s.name, s.description, s.schema))
        .collect();
    if let Some(sup) = &setup.mcp {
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

/// Static tool-def sets for the shared fast path, shared across
/// sessions (OIR-73): four variants keyed by (show_agent, show_mcp).
fn cached_tool_defs(show_agent: bool, show_mcp_resources: bool) -> Arc<Vec<ToolDef>> {
    static CACHE: std::sync::OnceLock<Vec<Arc<Vec<ToolDef>>>> = std::sync::OnceLock::new();
    let sets = CACHE.get_or_init(|| {
        (0..4)
            .map(|i| {
                let show_agent = i & 1 == 1;
                let show_mcp = i & 2 == 2;
                Arc::new(
                    crate::tools::specs()
                        .into_iter()
                        .filter(|s| {
                            if s.name == subagent::TOOL_NAME && !show_agent {
                                return false;
                            }
                            if mcp::is_resource_tool_name(s.name) && !show_mcp {
                                return false;
                            }
                            true
                        })
                        .map(|s| ToolDef::new(s.name, s.description, s.schema))
                        .collect(),
                )
            })
            .collect()
    });
    let idx = usize::from(show_agent) | (usize::from(show_mcp_resources) << 1);
    sets[idx].clone()
}

/// Process-wide shared tool defs for a worker child (no agent tool,
/// no MCP). Prewarmed by the daemon bundle so children reuse one Arc.
pub(crate) fn worker_tool_defs() -> Arc<Vec<ToolDef>> {
    cached_tool_defs(false, false)
}

/// Tool defs for a step: the shared static Arc when there is no MCP
/// catalog to append, freshly built otherwise.
pub(crate) fn tool_defs_arc(setup: &TurnSetup) -> Arc<Vec<ToolDef>> {
    let show_agent = setup.can_spawn && setup.subagents != Subagents::Off;
    if setup
        .mcp
        .as_ref()
        .is_none_or(|sup| sup.catalog().is_empty())
    {
        let show_mcp = setup.mcp.as_ref().is_some_and(|sup| sup.has_servers());
        return cached_tool_defs(show_agent, show_mcp);
    }
    Arc::new(tool_defs_for(setup))
}

/// Default step budget per turn (oi config max_steps default).
pub const DEFAULT_MAX_STEPS: usize = 200;

/// Parameters of one Turn.
#[derive(Debug, Clone)]
pub struct TurnParams {
    pub model: String,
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
    /// The slash command as typed ("/foo bar"), when the prompt was a
    /// custom-command expansion; recorded in the user event payload.
    pub command: Option<String>,
}

/// Payload for a user event: {"text": ...}, plus "command" when the
/// prompt came from a custom slash command expansion. Without a
/// command the payload is byte-identical to agent::user_payload.
pub fn user_event_payload(prompt: &str, command: Option<&str>) -> String {
    match command {
        Some(cmd) if !cmd.is_empty() => json!({ "text": prompt, "command": cmd }).to_string(),
        _ => agent::user_payload(prompt),
    }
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
