use std::path::Path;

use super::decide::host_of;
use super::parse::{has_file_redirect, has_substitution, split_command};
use super::shell::{command_prefix, runs_anything};
use super::types::{Call, Kind};

/// “always allow” 会保存的规则：shell 每段生成一条前缀规则；路径按目录；
/// URL 按 host；其他工具直接写工具名。无法安全生成时返回空。
pub fn suggest(call: &Call<'_>) -> Vec<String> {
    let mut out = Vec::new();
    match call.kind {
        Kind::Shell => {
            if has_substitution(call.subject) {
                return out;
            }
            for part in split_command(call.subject) {
                let prefix = command_prefix(part);
                if prefix.is_empty() || has_file_redirect(part) || runs_anything(prefix) {
                    return Vec::new();
                }
                let rule = format!("{}({} *)", call.tool, prefix);
                if !out.iter().any(|existing| existing == &rule) {
                    out.push(rule);
                }
            }
        }
        Kind::Path => {
            let rel = rel_to(call.cwd, call.subject);
            let tool = if call.tool == "write" {
                "edit"
            } else {
                call.tool
            };
            let path = Path::new(rel);
            let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
            if path.is_absolute() {
                let dir_text = dir.map_or_else(
                    || rel.to_string(),
                    |d| d.to_string_lossy().replace('\\', "/"),
                );
                out.push(format!("{tool}({dir_text}/**)"));
            } else if let Some(dir) = dir {
                out.push(format!(
                    "{}({}/**)",
                    tool,
                    dir.to_string_lossy().replace('\\', "/")
                ));
            } else {
                out.push(format!("{tool}(*)"));
            }
        }
        Kind::Url => {
            if let Some(host) = host_of(call.subject) {
                out.push(format!("{}(domain:{})", call.tool, host));
            }
        }
        Kind::Other => out.push(call.tool.to_string()),
    }
    out
}

fn rel_to<'a>(cwd: &str, abs: &'a str) -> &'a str {
    let cwd = cwd.trim_end_matches(['/', '\\']);
    let boundary = abs
        .as_bytes()
        .get(cwd.len())
        .is_some_and(|&b| b == b'/' || b == b'\\');
    if abs.len() > cwd.len() + 1 && abs.starts_with(cwd) && boundary {
        &abs[cwd.len() + 1..]
    } else {
        abs
    }
}
