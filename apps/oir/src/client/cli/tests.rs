use std::path::PathBuf;

use crate::kernel::config::Config;

mod global;
mod init_profile;
mod line_edit;
mod markdown;
mod models;
mod output;
mod parse;
mod peers;
mod render;
mod render_blocks;
mod render_box;
mod render_tools;
mod tool_display;
mod tool_helpers;
mod wiring;

pub(super) fn cfg_for(db: PathBuf, cwd: PathBuf, session: Option<String>, cont: bool) -> Config {
    Config {
        cwd,
        profile: "default".to_owned(),
        model: None,
        db,
        session,
        continue_last: cont,
        max_tokens: 0,
        effort: "high".to_owned(),
        fast: false,
        interactive: false,
        output_format: "text".to_owned(),
        providers: std::collections::BTreeMap::new(),
        models: std::collections::BTreeMap::new(),
        cache_retention: crate::kernel::config::CacheRetention::default(),
        media_read: std::collections::BTreeMap::new(),
        subagents: crate::kernel::config::Subagents::On,
        subagent_max_parallel: 20,
        subagent_templates: std::sync::Arc::new(Vec::new()),
        peer_templates: std::sync::Arc::new(Vec::new()),
        peer_errors: std::sync::Arc::new(Vec::new()),
        peer_max_parallel: 10,
        mcp_servers: Vec::new(),
        hooks: Vec::new(),
        append_system_prompt: None,
    }
}
