use serde_json::json;

use super::tool_helpers::{
    inner, render_interactive, render_interactive_ansi, result, text, tool_call, tool_result,
};

const BG: &str = "\x1b[48;5;236m";

fn strip_ansi(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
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

fn display_width(s: &str) -> usize {
    s.chars()
        .map(|c| if u32::from(c) >= 0x2E80 { 2 } else { 1 })
        .sum()
}

#[test]
fn ansi_block_lines_fill_columns_with_background_and_reset() {
    let lines = [
        tool_call("codemode", json!({"code": "..."})),
        inner("read", json!({"path": "a.txt"}), false),
        inner("bash", json!({"command": "false"}), true),
        tool_result("codemode", "boom", true),
        result(),
    ];
    let (out, _, _) = render_interactive_ansi(&lines, 30, true);
    let rendered: Vec<&str> = out.lines().collect();
    assert_eq!(rendered.len(), 4, "{out:?}");
    let texts = [
        " ✓ codemode",
        " ✓ read a.txt",
        " ✗ bash false",
        " ✗ codemode: boom",
    ];
    for (line, expected) in rendered.iter().zip(texts) {
        assert!(line.starts_with(BG), "background start: {line:?}");
        assert!(line.ends_with("\x1b[0m"), "reset at end: {line:?}");
        let plain = strip_ansi(line);
        assert_eq!(plain.trim_end(), expected, "{line:?}");
        assert_eq!(display_width(&plain), 30, "{line:?}");
    }
    assert!(out.contains("\x1b[32m"), "green check: {out:?}");
    assert!(out.contains("\x1b[31m"), "red cross: {out:?}");
    assert!(
        out.contains("\x1b[1mcodemode\x1b[22m"),
        "bold name: {out:?}"
    );
}

#[test]
fn plain_mode_has_no_background_padding_or_indent() {
    let lines = [
        tool_call("codemode", json!({"code": "..."})),
        inner("read", json!({"path": "a.txt"}), false),
        inner("bash", json!({"command": "false"}), true),
        tool_result("codemode", "boom", true),
        result(),
    ];
    let (out, _, _) = render_interactive(&lines, 30);
    assert_eq!(
        out, "✓ codemode\n✓ read a.txt\n✗ bash false\n✗ codemode: boom\n",
        "{out:?}"
    );
    assert!(!out.contains('\x1b'), "{out:?}");
}

#[test]
fn ansi_cjk_display_width_counts_two_columns() {
    let lines = [
        tool_call("codemode", json!({"code": "..."})),
        inner("read", json!({"path": "文件.txt"}), false),
        result(),
    ];
    let (out, _, _) = render_interactive_ansi(&lines, 20, true);
    let rendered: Vec<&str> = out.lines().collect();
    assert_eq!(rendered.len(), 2, "{out:?}");
    assert_eq!(strip_ansi(rendered[1]).trim_end(), " ✓ read 文件.txt");
    for line in rendered {
        assert_eq!(display_width(&strip_ansi(line)), 20, "{line:?}");
    }
}

#[test]
fn ansi_wrap_uses_columns_minus_two_and_pads_continuations() {
    let command = "echo a-very-long-command-that-wraps";
    let lines = [
        tool_call("codemode", json!({"code": "..."})),
        inner("bash", json!({"command": command}), false),
        result(),
    ];
    let (out, _, _) = render_interactive_ansi(&lines, 20, true);
    let rendered: Vec<&str> = out.lines().collect();
    assert!(rendered.len() > 2, "{out:?}");
    for line in &rendered {
        assert!(line.starts_with(BG), "{line:?}");
        let plain = strip_ansi(line);
        assert_eq!(display_width(&plain), 20, "{line:?}");
        assert!(plain.starts_with(' '), "padding on every line: {line:?}");
    }
    let joined: String = rendered[1..]
        .iter()
        .map(|l| {
            let plain = strip_ansi(l);
            plain.trim_end().trim_start().to_owned()
        })
        .collect();
    assert!(joined.contains(command), "{joined}");
}

#[test]
fn ansi_blank_lines_around_blocks_stay_uncolored() {
    let lines = [
        text("hi\n"),
        tool_call("codemode", json!({"code": "..."})),
        inner("read", json!({"path": "a.txt"}), false),
        tool_result("codemode", "ok", false),
        text("bye\n"),
        result(),
    ];
    let (out, _, _) = render_interactive_ansi(&lines, 20, true);
    let rendered: Vec<&str> = out.lines().collect();
    assert_eq!(rendered.first(), Some(&"hi"), "{out:?}");
    assert_eq!(rendered.last(), Some(&"bye"), "{out:?}");
    assert_eq!(rendered[1], "", "blank line before block: {out:?}");
    let last_block = rendered.len() - 2;
    assert_eq!(rendered[last_block], "", "blank line after block: {out:?}");
    for line in rendered.iter().skip(2).take(last_block - 2) {
        assert!(line.starts_with(BG), "block line boxed: {line:?}");
        assert_eq!(display_width(&strip_ansi(line)), 20, "{line:?}");
    }
}
