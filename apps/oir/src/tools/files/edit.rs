use serde_json::Value;

use super::path::resolve_path;
use crate::tools::{FileChange, ToolCtx, ToolOutput};

const MAX_EDIT_BYTES: u64 = 256 << 20;

struct Edit {
    number: usize,
    old: String,
    new: String,
    start: usize,
    end: usize,
}

/// First line of `old_string` (truncated) for error messages.
fn summary(text: &str) -> String {
    let first = text.split('\n').next().unwrap_or("");
    let mut out: String = first.chars().take(60).collect();
    if first.chars().count() > 60 {
        out.push('…');
    }
    out
}

/// Lines touched by a replacement string: a trailing newline ends the last
/// line instead of starting an empty one.
fn line_count(text: &str) -> usize {
    if text.is_empty() {
        0
    } else if text.ends_with('\n') {
        text.matches('\n').count()
    } else {
        text.matches('\n').count() + 1
    }
}

/// Replace every `{old_string, new_string}` in `edits` atomically: each
/// `old_string` must match the original file exactly once, the matched ranges
/// must not overlap, and nothing is written unless every entry validates.
pub(crate) fn edit(input: &Value, ctx: &ToolCtx) -> ToolOutput {
    let p = input.get("path").and_then(Value::as_str).unwrap_or("");
    if p.is_empty() {
        return ToolOutput::err("path is required");
    }
    let Some(entries) = input.get("edits").and_then(Value::as_array) else {
        return ToolOutput::err("edits (array of {old_string, new_string}) is required");
    };
    if entries.is_empty() {
        return ToolOutput::err("edits must not be empty");
    }
    let mut pairs: Vec<(String, String)> = Vec::with_capacity(entries.len());
    for (idx, entry) in entries.iter().enumerate() {
        let number = idx + 1;
        let Some(old) = entry.get("old_string").and_then(Value::as_str) else {
            return ToolOutput::err(format!("edit {number}: old_string (string) is required"));
        };
        let Some(new) = entry.get("new_string").and_then(Value::as_str) else {
            return ToolOutput::err(format!("edit {number}: new_string (string) is required"));
        };
        if old.is_empty() {
            return ToolOutput::err(format!(
                "edit {number}: old_string must not be empty (use write to create files)"
            ));
        }
        pairs.push((old.to_owned(), new.to_owned()));
    }
    let abs = resolve_path(&ctx.cwd, p);
    let meta = match std::fs::metadata(&abs) {
        Ok(meta) => meta,
        Err(err) => return ToolOutput::err(format!("cannot read {p}: {err}")),
    };
    if meta.len() > MAX_EDIT_BYTES {
        return ToolOutput::err(format!("cannot read {p}: file is larger than 256 MiB"));
    }
    let text = match std::fs::read_to_string(&abs) {
        Ok(text) => text,
        Err(err) => return ToolOutput::err(format!("cannot read {p}: {err}")),
    };
    let mut located: Vec<Edit> = Vec::with_capacity(pairs.len());
    for (idx, (old, new)) in pairs.into_iter().enumerate() {
        let number = idx + 1;
        let Some(start) = text.find(&old) else {
            return ToolOutput::err(format!(
                "edit {number}: old_string not found in {p} ({}). Read the file and copy the exact text, including whitespace.",
                summary(&old)
            ));
        };
        let end = start + old.len();
        if text[end..].contains(&old) {
            let count = 1 + text[end..].matches(&old).count();
            return ToolOutput::err(format!(
                "edit {number}: old_string matches {count} places in {p} ({}); add surrounding context to make it unique",
                summary(&old)
            ));
        }
        if old == new {
            return ToolOutput::err(format!(
                "edit {number}: old_string and new_string are identical"
            ));
        }
        if let Some(prev) = located
            .iter()
            .find(|prev| start < prev.end && prev.start < end)
        {
            return ToolOutput::err(format!(
                "edit {number} overlaps edit {} in {p} ({}); edits must not overlap",
                prev.number,
                summary(&old)
            ));
        }
        located.push(Edit {
            number,
            old,
            new,
            start,
            end,
        });
    }
    let mut order: Vec<usize> = (0..located.len()).collect();
    order.sort_by_key(|&idx| located[idx].start);
    let mut new_text = String::with_capacity(text.len());
    let mut cursor = 0;
    let mut added = 0;
    let mut removed = 0;
    for &idx in &order {
        let entry = &located[idx];
        new_text.push_str(&text[cursor..entry.start]);
        new_text.push_str(&entry.new);
        cursor = entry.end;
        added += line_count(&entry.new);
        removed += line_count(&entry.old);
    }
    new_text.push_str(&text[cursor..]);
    if new_text == text {
        return ToolOutput::err(format!("edits do not change {p} (net no-op)"));
    }
    if let Err(err) = std::fs::write(&abs, &new_text) {
        return ToolOutput::err(format!("cannot write {p}: {err}"));
    }
    let count = located.len();
    let mut out = ToolOutput::ok(format!(
        "edited {p} — replaced {count} block(s) (+{added} -{removed})"
    ));
    out.change = Some(FileChange {
        path: abs,
        before: Some(text),
        after: new_text,
    });
    out
}
