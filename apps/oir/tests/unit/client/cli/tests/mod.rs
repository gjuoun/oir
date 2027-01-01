use super::args::{Cli, validate_cli_conflicts};
use crate::kernel::config::Config;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
mod global;
mod init_profile;
mod line_edit;
mod markdown;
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
        providers: BTreeMap::new(),
        models: BTreeMap::new(),
        cache_retention: crate::kernel::config::CacheRetention::default(),
        media_read: BTreeMap::new(),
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
pub(super) fn parse(args: &[&str]) -> Cli {
    Cli::try_parse_from(args.iter().copied()).expect("parse args")
}
pub(super) fn parse_err(args: &[&str]) -> String {
    match Cli::try_parse_from(args.iter().copied()) {
        Err(e) => e.to_string(),
        Ok(cli) => panic!("args {args:?} must not parse: {cli:?}"),
    }
}
pub(super) fn conflict_err(args: &[&str]) -> String {
    match validate_cli_conflicts(&parse(args)) {
        Err(e) => e,
        Ok(()) => panic!("args {args:?} must conflict"),
    }
}
pub(super) fn env_for(home: &Path) -> BTreeMap<String, String> {
    // Explicit temp HOME: never resolve config from the real env.
    BTreeMap::from([("HOME".to_string(), home.display().to_string())])
}
pub(super) fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("oir-cli-{tag}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}
pub(super) fn strip_ansi(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for n in chars.by_ref() {
                if n.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}
pub(super) fn display_width(s: &str) -> usize {
    s.chars()
        .map(|c| if u32::from(c) >= 0x2E80 { 2 } else { 1 })
        .sum()
}
