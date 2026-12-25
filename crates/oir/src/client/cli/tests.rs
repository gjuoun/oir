use std::path::PathBuf;

use crate::kernel::config::Config;

mod output;
mod parse;
mod wiring;

pub(super) fn cfg_for(db: PathBuf, cwd: PathBuf, session: Option<String>, cont: bool) -> Config {
    Config {
        cwd,
        model: None,
        db,
        session,
        continue_last: cont,
        max_steps: 200,
        max_tokens: 0,
        bash_timeout_ms: 120_000,
        effort: "high".to_owned(),
        fast: false,
        no_save: false,
        output_format: "text".to_owned(),
        providers: std::collections::BTreeMap::new(),
        models: std::collections::BTreeMap::new(),
        prompt_cache: crate::kernel::config::PromptCache::default(),
        media_read: std::collections::BTreeMap::new(),
        subagents: crate::kernel::config::Subagents::On,
        subagent_max_parallel: 20,
        subagent_max_depth: 1,
        mcp_servers: Vec::new(),
        hooks: Vec::new(),
        append_system_prompt: None,
    }
}
