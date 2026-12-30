use std::path::Path;

use serde_json::Value;

use super::path::resolve_path;
use crate::tools::{FileChange, ToolCtx, ToolOutput};

const MAX_SNAPSHOT: u64 = 16 << 20;

pub(crate) fn write(input: &Value, ctx: &ToolCtx) -> ToolOutput {
    let p = input.get("path").and_then(Value::as_str).unwrap_or("");
    if p.is_empty() {
        return ToolOutput::err("path is required");
    }
    let Some(content) = input.get("content").and_then(Value::as_str) else {
        return ToolOutput::err("content (string) is required");
    };
    let abs = resolve_path(&ctx.cwd, p);
    if let Some(parent) = abs.parent()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        return ToolOutput::err(format!("cannot create parent of {p}: {err}"));
    }
    let mut existed = false;
    let mut before: Option<String> = None;
    match std::fs::metadata(&abs) {
        Ok(meta) => {
            existed = true;
            if content.len() as u64 <= MAX_SNAPSHOT && meta.len() <= MAX_SNAPSHOT {
                match std::fs::read_to_string(&abs) {
                    Ok(text) => before = Some(text),
                    Err(err) if err.kind() == std::io::ErrorKind::InvalidData => {}
                    Err(err) => return ToolOutput::err(format!("cannot write {p}: {err}")),
                }
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return ToolOutput::err(format!("cannot write {p}: {err}")),
    }
    if let Err(err) = std::fs::write(&abs, content) {
        return ToolOutput::err(format!("cannot write {p}: {err}"));
    }
    let verb = if existed { "Overwrote" } else { "Created" };
    let lines = content.matches('\n').count() + 1;
    let mut out = ToolOutput::ok(format!(
        "{verb} {p} ({} bytes, {lines} lines)",
        content.len()
    ));
    if content.len() as u64 <= MAX_SNAPSHOT && (!existed || before.is_some()) {
        out.change = Some(FileChange {
            path: abs,
            before,
            after: content.to_string(),
        });
    }
    out
}

pub(super) fn list_dir(p: &str, abs: &Path) -> ToolOutput {
    let entries = match std::fs::read_dir(abs) {
        Ok(entries) => entries,
        Err(err) => return ToolOutput::err(format!("cannot list {p}: {err}")),
    };
    let mut names: Vec<String> = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_dir {
            names.push(format!("{name}/"));
        } else {
            names.push(name);
        }
    }
    names.sort();
    let mut out = String::new();
    for name in names {
        out.push_str(&name);
        out.push('\n');
    }
    ToolOutput::ok(out)
}
