//! `// __block.<name>` … `// __end__` extraction (aligned with xiaoyi
//! `blocks.parser.ts`): the raw lines between the markers become a file under
//! `<temp_dir>/oir-blocks-<session>/<name>`, the block is removed from the
//! script, and the script sees a `const blocks = {...};` global.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Block {
    pub name: String,
    pub text: String,
    pub path: String,
}

/// Directory the block files land in: `<temp_dir>/oir-blocks-<session>`, with
/// every character outside `[A-Za-z0-9_.-]` replaced by `_` so a session id
/// cannot escape the temp directory.
pub(crate) fn dir_for(session: &str) -> PathBuf {
    let safe: String = session
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let safe = if safe.is_empty() {
        "default"
    } else {
        safe.as_str()
    };
    std::env::temp_dir().join(format!("oir-blocks-{safe}"))
}

/// `^//[ \t]*__block\.([A-Za-z_][A-Za-z0-9_.-]*)[ \t]*$` on one line.
fn open_name(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("//")?;
    let rest = rest.trim_start_matches([' ', '\t']);
    let rest = rest.strip_prefix("__block.")?;
    let name_end = rest
        .char_indices()
        .find(|(_, ch)| !is_name_char(*ch))
        .map_or(rest.len(), |(idx, _)| idx);
    let (name, tail) = rest.split_at(name_end);
    let first = name.chars().next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    if !tail.chars().all(|ch| ch == ' ' || ch == '\t') {
        return None;
    }
    Some(name)
}

fn is_name_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-')
}

/// `^//[ \t]*__end__[ \t]*$` on one line.
fn is_end(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("//") else {
        return false;
    };
    let rest = rest.trim_start_matches([' ', '\t']);
    let Some(tail) = rest.strip_prefix("__end__") else {
        return false;
    };
    tail.chars().all(|ch| ch == ' ' || ch == '\t')
}

/// Lift every `// __block.<name>` … `// __end__` region out of `code`.
///
/// Returns the remaining code, the blocks in declaration order (a repeated
/// name keeps its first position and its later text, with a warning), and the
/// warnings. An open marker without a close stays in the code untouched.
pub(crate) fn strip(code: &str, dir: &Path) -> (String, Vec<Block>, Vec<String>) {
    let lines: Vec<&str> = code.split('\n').collect();
    let mut blocks: Vec<Block> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut kept: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let Some(name) = open_name(lines[i]) else {
            kept.push(lines[i]);
            i += 1;
            continue;
        };
        let Some(end) = (i + 1..lines.len()).find(|&j| is_end(lines[j])) else {
            kept.push(lines[i]);
            i += 1;
            continue;
        };
        let text = lines[i + 1..end].join("\n");
        let path = dir.join(name).to_string_lossy().into_owned();
        if blocks.iter().any(|block| block.name == name) {
            warnings.push(format!("block \"{name}\" declared twice — later wins"));
        }
        let block = Block {
            name: name.to_owned(),
            text,
            path,
        };
        if let Some(slot) = blocks.iter_mut().find(|existing| existing.name == name) {
            *slot = block;
        } else {
            blocks.push(block);
        }
        i = end + 1;
    }
    (kept.join("\n"), blocks, warnings)
}

/// Write every block's text to its path and return the `const blocks = …;`
/// prefix to put at the top of the script (`""` when there are no blocks).
pub(crate) fn materialize(blocks: &[Block]) -> String {
    if blocks.is_empty() {
        return String::new();
    }
    if let Some(parent) = blocks.first().and_then(|b| Path::new(&b.path).parent()) {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut obj = Map::new();
    for block in blocks {
        let _ = std::fs::write(&block.path, &block.text);
        obj.insert(
            block.name.clone(),
            json!({"name":block.name,"text":block.text,"path":block.path,}),
        );
    }
    let value = Value::Object(obj);
    format!("const blocks = {value};\n")
}

#[cfg(test)]
#[path = "../../../tests/unit/kernel/codemode/blocks_inline_tests.rs"]
mod tests;
