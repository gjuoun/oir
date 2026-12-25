use std::path::PathBuf;

use crate::kernel::commands;
use crate::kernel::config::Config;
use crate::kernel::types::PermissionMode;

mod output;
mod parse;
mod wiring;

pub(super) fn commands_wiring_foo_set(model: &str) -> commands::CommandSet {
    commands::CommandSet {
        list: vec![commands::Command {
            name: "foo".to_owned(),
            description: String::new(),
            argument_hint: String::new(),
            model: model.to_owned(),
            template: "EXPANDED [$ARGUMENTS] $1".to_owned(),
            source: PathBuf::from("foo.md"),
        }],
        warnings: Vec::new(),
    }
}

pub(super) fn cfg_for(db: PathBuf, cwd: PathBuf, session: Option<String>, cont: bool) -> Config {
    Config {
        cwd,
        model: None,
        db,
        mode: PermissionMode::Ask,
        session,
        continue_last: cont,
        max_steps: 200,
        max_tokens: 0,
        bash_timeout_ms: 120_000,
        write_roots: Vec::new(),
        effort: "high".to_owned(),
        fast: false,
        no_save: false,
        output_format: "text".to_owned(),
        providers: std::collections::BTreeMap::new(),
        models: std::collections::BTreeMap::new(),
        prompt_cache: crate::kernel::config::PromptCache::default(),
        subagents: crate::kernel::config::Subagents::On,
        subagent_max_parallel: 20,
        subagent_max_depth: 1,
        mcp_servers: Vec::new(),
        hooks: Vec::new(),
        skills: crate::kernel::config::SkillsConfig::default(),
        append_system_prompt: None,
    }
}
