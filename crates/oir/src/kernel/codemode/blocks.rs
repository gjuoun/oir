//! `// __block.<name>` … `// __end__` extraction (aligned with xiaoyi
//! `blocks.parser.ts`): the raw lines between the markers become a file under
//! `<temp_dir>/jun-blocks-<session>/<name>`, the block is removed from the
//! script, and the script sees a `const blocks = {...};` global.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Block {
    pub name: String,
    pub text: String,
    pub path: String,
}

/// Directory the block files land in: `<temp_dir>/jun-blocks-<session>`, with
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
    std::env::temp_dir().join(format!("jun-blocks-{safe}"))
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
            json!({
                "name": block.name,
                "text": block.text,
                "path": block.path,
            }),
        );
    }
    let value = Value::Object(obj);
    format!("const blocks = {value};\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("oir-blocks-{tag}-{}", std::process::id()))
    }

    #[test]
    fn strip_lifts_single_block_and_materialize_writes_it() {
        let dir = tmp_dir("single");
        let _ = std::fs::remove_dir_all(&dir);
        let code = "const x = 1;\n// __block.body\nraw `ticks` $VAR\n// __end__\nlog(x);";
        let (out, blocks, warnings) = strip(code, &dir);
        assert_eq!(warnings, Vec::<String>::new());
        assert_eq!(blocks.len(), 1);
        let block = &blocks[0];
        assert_eq!(block.name, "body");
        assert_eq!(block.text, "raw `ticks` $VAR");
        assert_eq!(block.path, dir.join("body").to_string_lossy());
        assert!(!out.contains("__block"));
        assert_eq!(out, "const x = 1;\nlog(x);");
        let globals = materialize(&blocks);
        assert_eq!(
            std::fs::read_to_string(dir.join("body")).unwrap(),
            "raw `ticks` $VAR"
        );
        assert!(globals.starts_with("const blocks = {"), "{globals}");
        assert!(globals.contains("\"path\""), "{globals}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn strip_duplicate_name_later_wins_with_warning() {
        let dir = tmp_dir("dup");
        let code = "// __block.a\nfirst\n// __end__\n// __block.a\nsecond\n// __end__";
        let (out, blocks, warnings) = strip(code, &dir);
        assert_eq!(out, "");
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].text, "second");
        assert_eq!(
            warnings,
            vec!["block \"a\" declared twice — later wins".to_owned()]
        );
    }

    #[test]
    fn strip_open_without_close_keeps_lines_verbatim() {
        let dir = tmp_dir("open");
        let code = "// __block.x\ncontent\nlog(1);";
        let (out, blocks, warnings) = strip(code, &dir);
        assert_eq!(out, code);
        assert_eq!(blocks, Vec::<Block>::new());
        assert_eq!(warnings, Vec::<String>::new());
    }

    #[test]
    fn strip_rejects_non_own_line_markers() {
        let dir = tmp_dir("inline");
        let code = "const s = '// __block.x';\n// __block.y trailing\nlog(s);";
        let (out, blocks, warnings) = strip(code, &dir);
        assert_eq!(out, code);
        assert_eq!(blocks, Vec::<Block>::new());
        assert_eq!(warnings, Vec::<String>::new());
    }

    #[test]
    fn strip_no_blocks_passes_code_through_and_globals_is_empty() {
        let dir = tmp_dir("none");
        let code = "const x = 1;";
        let (out, blocks, warnings) = strip(code, &dir);
        assert_eq!(out, code);
        assert_eq!(blocks, Vec::<Block>::new());
        assert_eq!(warnings, Vec::<String>::new());
        assert_eq!(materialize(&blocks), "");
    }

    #[test]
    fn dir_for_keeps_session_inside_temp_dir() {
        let dir = std::env::temp_dir();
        assert_eq!(dir_for("abc-1.2"), dir.join("jun-blocks-abc-1.2"));
        assert_eq!(dir_for(""), dir.join("jun-blocks-default"));
        let escaped = dir_for("../a/b");
        assert_eq!(escaped.parent(), Some(dir.as_path()));
        assert_eq!(
            escaped.file_name().and_then(|n| n.to_str()),
            Some("jun-blocks-.._a_b")
        );
    }
}
