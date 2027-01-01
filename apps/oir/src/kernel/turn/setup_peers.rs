//! Peer registry installation for TurnSetup (split from setup.rs
//! for the 300-line gate): set_peers, peer tool defs, and the
//! shared-bundle root system prompt assembly.

use std::path::Path;
use std::sync::Arc;

use super::*;

impl TurnSetup {
    /// Install the loaded peer registry; when `rebuild` is set,
    /// re-renders the codemode section so peer tools appear in it.
    pub(super) fn set_peers(
        &mut self,
        templates: Arc<Vec<crate::kernel::peer::PeerTemplate>>,
        errors: Arc<Vec<crate::kernel::peer::PeerLoadError>>,
        max_parallel: u32,
        rebuild: bool,
    ) {
        self.peer_templates = templates;
        self.peer_errors = errors;
        self.peer_max_parallel = max_parallel.max(1);
        if rebuild {
            self.apply_codemode_section();
        }
    }
}

impl TurnSetup {
    pub(super) fn peer_defs(&self) -> Vec<ToolDef> {
        let mut defs = Vec::new();
        if self.peer_templates.is_empty() {
            return defs;
        }
        for (name, description, schema) in [
            (
                crate::kernel::peer::PROMPT_NAME,
                crate::kernel::peer::prompt_description(&self.peer_templates),
                crate::kernel::peer::prompt_schema(&self.peer_templates),
            ),
            (
                crate::kernel::peer::STEER_NAME,
                crate::kernel::peer::steer_description().to_owned(),
                crate::kernel::peer::steer_schema(),
            ),
            (
                crate::kernel::peer::KILL_NAME,
                crate::kernel::peer::kill_description().to_owned(),
                crate::kernel::peer::kill_schema(),
            ),
        ] {
            if self.allows_tool(name) {
                defs.push(ToolDef::new(name, description, schema));
            }
        }
        defs
    }
}

/// Fully assembled root system prompt for the shared daemon bundle.
#[allow(clippy::too_many_arguments)]
pub(crate) fn root_system_prompt(
    limits: Limits,
    subagents: Subagents,
    system_prompt: Option<&Arc<str>>,
    append: Option<&Arc<str>>,
    cwd: &Path,
    templates: &Arc<Vec<subagent::Template>>,
    peer_templates: &Arc<Vec<crate::kernel::peer::PeerTemplate>>,
    peer_errors: &Arc<Vec<crate::kernel::peer::PeerLoadError>>,
    peer_max_parallel: u32,
    context_section: Option<Arc<str>>,
) -> Arc<str> {
    // Build the setup on the prebuilt path (which skips root()'s
    // codemode-section apply), restore the project context that path
    // omits, then apply exactly once below with the real
    // templates/peers installed.
    let fallback: Arc<str>;
    let prebuilt = if let Some(p) = system_prompt {
        p
    } else {
        fallback = Arc::from(agent::system_prompt());
        &fallback
    };
    let mut setup = TurnSetup::root_with(
        limits,
        subagents,
        system_prompt,
        append,
        cwd,
        Some(prebuilt),
    );
    setup.project_context = context_section;
    setup.set_templates(templates.clone(), false);
    setup.set_peers(
        peer_templates.clone(),
        peer_errors.clone(),
        peer_max_parallel,
        false,
    );
    setup.apply_codemode_section();
    setup.system
}
