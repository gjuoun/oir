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
    /// Working directory rendered as `<cwd>` (inherited by worker children).
    pub cwd: Option<Arc<str>>,
    /// Root-only append (config append_system_prompt).
    append: Option<Arc<str>>,
    /// Root-only `<layerfs>` section (config experimental_layerfs).
    layerfs: Option<Arc<str>>,
    /// `<project_context>` section (pi parity, inherited by worker children); None when no files.
    pub(super) project_context: Option<Arc<str>>,
    pub can_spawn: bool,
    pub depth: u8,
    pub subagents: Subagents,
    pub limits: Limits,
    pub emit_events: bool,
    /// MCP supervisor handle (inherited by worker children from root).
    pub mcp: Option<Arc<Supervisor>>,
    /// Optional template inner-tool allowlist (None allows all tools).
    pub allowed_tools: Option<Arc<[String]>>,
    /// Available sub-agent templates; empty hides the three agent tools.
    pub templates: Arc<Vec<subagent::Template>>,
    /// Available peer templates; empty hides the three peer tools.
    pub peer_templates: Arc<Vec<crate::kernel::peer::PeerTemplate>>,
    /// Peer template parse errors (scoped to the peer surface).
    pub peer_errors: Arc<Vec<crate::kernel::peer::PeerLoadError>>,
    /// Max simultaneously running peer jobs (peer_max_parallel).
    pub peer_max_parallel: u32,
    /// Running children of this turn (steer/kill registry).
    pub running: ChildRegistry,
    /// Daemon host for `type: oir` peer turns (None outside the daemon).
    pub(super) oir_host: Option<Arc<dyn crate::kernel::peer::OirHost>>,
}

impl TurnSetup {
    pub(super) fn root(
        limits: Limits,
        subagents: Subagents,
        system_prompt: Option<&Arc<str>>,
        append: Option<&Arc<str>>,
        cwd: &Path,
    ) -> TurnSetup {
        Self::root_with(limits, subagents, system_prompt, append, cwd, None, None)
    }

    /// Like [TurnSetup::root], but reuses a prebuilt full root system
    /// prompt (daemon shared bundle) instead of rebuilding it per session.
    pub(super) fn root_with(
        limits: Limits,
        subagents: Subagents,
        system_prompt: Option<&Arc<str>>,
        append: Option<&Arc<str>>,
        cwd: &Path,
        prebuilt_system: Option<&Arc<str>>,
        layerfs: Option<&Arc<str>>,
    ) -> TurnSetup {
        let can_spawn = limits.can_spawn(subagents, 0);
        let base_system = match system_prompt {
            Some(p) => p.clone(),
            None => Arc::from(agent::system_prompt()),
        };
        let prebuilt = prebuilt_system.is_some();
        let mut setup = TurnSetup {
            system: match prebuilt_system {
                Some(p) => p.clone(),
                None => base_system.clone(),
            },
            base_system,
            cwd: Some(Arc::from(cwd.to_string_lossy().as_ref())),
            append: append.cloned(),
            layerfs: layerfs.cloned(),
            project_context: if prebuilt {
                None
            } else {
                project_context::section(cwd).map(Arc::from)
            },
            can_spawn,
            depth: 0,
            subagents,
            limits,
            emit_events: true,
            mcp: None,
            allowed_tools: None,
            templates: Arc::new(subagent::default_templates()),
            peer_templates: Arc::new(Vec::new()),
            peer_errors: Arc::new(Vec::new()),
            peer_max_parallel: 4,
            running: new_child_registry(),
            oir_host: None,
        };
        if !prebuilt {
            setup.apply_codemode_section();
        }
        setup
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn worker(
        depth: u8,
        subagents: Subagents,
        limits: Limits,
        base_system: &Arc<str>,
        cwd: Option<Arc<str>>,
        project_context: Option<Arc<str>>,
        mcp: Option<Arc<Supervisor>>,
        allowed_tools: Option<Arc<[String]>>,
    ) -> TurnSetup {
        let mut setup = TurnSetup {
            system: base_system.clone(),
            base_system: base_system.clone(),
            cwd,
            append: None,
            layerfs: None,
            project_context,
            can_spawn: false,
            depth,
            subagents,
            limits,
            emit_events: false,
            mcp,
            allowed_tools,
            templates: Arc::new(Vec::new()),
            peer_templates: Arc::new(Vec::new()),
            peer_errors: Arc::new(Vec::new()),
            peer_max_parallel: 4,
            running: new_child_registry(),
            oir_host: None,
        };
        setup.apply_codemode_section();
        setup
    }

    /// True when the active template allows `name` (or sets no allowlist).
    pub(super) fn allows_tool(&self, name: &str) -> bool {
        tool_allowed(self.allowed_tools.as_deref(), name)
    }

    /// Install the loaded template registry: recomputes spawn rights
    /// (empty registry = agent tool hidden everywhere) and, when
    /// `rebuild` is set, re-renders the codemode section from it.
    pub(super) fn set_templates(&mut self, templates: Arc<Vec<subagent::Template>>, rebuild: bool) {
        self.templates = templates;
        self.can_spawn =
            self.limits.can_spawn(self.subagents, self.depth) && !self.templates.is_empty();
        if rebuild {
            self.apply_codemode_section();
        }
    }

    /// Rebuild the system prompt as base → <rules> → <layerfs> → <codemode>
    /// section → append → <project_context> → <cwd> (<rules>, <layerfs> and
    /// append are root-only; <cwd> goes last because the working directory
    /// may change).
    pub(super) fn apply_codemode_section(&mut self) {
        let defs = self.reachable_defs();
        let section = codemode_prompt::section(&defs);
        let rules = (self.depth == 0).then(prompt_sections::rules_section);
        let layerfs = self.layerfs.as_deref();
        let project_context = self.project_context.as_deref();
        let cwd = self.cwd.as_deref().map(prompt_sections::cwd_section);
        let mut system = String::with_capacity(
            self.base_system.len()
                + rules.as_ref().map_or(0, |r| r.len() + 2)
                + layerfs.map_or(0, |l| l.len() + 2)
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
        if let Some(layerfs) = layerfs {
            system.push_str("\n\n");
            system.push_str(layerfs);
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
    /// order (the three agent tools only when spawning is allowed and at
    /// least one template is available, with dynamic prompt
    /// description/schema listing the templates) plus the MCP catalog.
    pub(super) fn reachable_defs(&self) -> Vec<ToolDef> {
        let show_agent = self.can_spawn && !self.templates.is_empty();
        let mut defs: Vec<ToolDef> = Vec::new();
        for s in crate::tools::spec_refs() {
            if subagent::is_agent_tool(s.name) {
                if show_agent {
                    let (description, schema) = match s.name {
                        subagent::PROMPT_NAME => (
                            subagent::prompt_description(self.subagents, &self.templates),
                            subagent::prompt_schema(&self.templates),
                        ),
                        subagent::STEER_NAME => {
                            (subagent::steer_description(), subagent::steer_schema())
                        }
                        _ => (subagent::kill_description(), subagent::kill_schema()),
                    };
                    defs.push(ToolDef::new(s.name, description, schema));
                }
            } else if self.allows_tool(s.name) {
                defs.push(ToolDef::new(s.name, s.description, s.schema.clone()));
            }
        }
        defs.extend(self.peer_defs());
        if let Some(sup) = &self.mcp {
            for tool in sup.catalog() {
                let wire = mcp::wire_name(&tool.server, &tool.name);
                if self.allows_tool(&wire) {
                    defs.push(ToolDef::new(
                        wire,
                        tool.description.clone(),
                        tool.input_schema.clone(),
                    ));
                }
            }
        }
        defs
    }
}

/// True when `allowed` is `None` or contains `name`.
pub(super) fn tool_allowed(allowed: Option<&[String]>, name: &str) -> bool {
    allowed.is_none_or(|list| list.iter().any(|t| t == name))
}

/// The codemode-only declared set: codemode is the only top-level tool.
fn codemode_only_defs() -> Vec<ToolDef> {
    crate::tools::spec_refs()
        .iter()
        .filter(|s| s.name == "codemode")
        .map(|s| ToolDef::new(s.name, s.description, s.schema.clone()))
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

/// Tool defs for a step: the shared static codemode-only Arc.
pub(crate) fn tool_defs_arc(_setup: &TurnSetup) -> Arc<Vec<ToolDef>> {
    cached_tool_defs()
}

/// Payload for a user event: {"text": ...}.
pub fn user_event_payload(prompt: &str) -> String {
    agent::user_payload(prompt)
}

pub(super) fn tokens(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}
