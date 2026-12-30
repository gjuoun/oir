//! GFM pipe table parsing, ANSI-aware display width, and box rendering.

/// Horizontal alignment for one table column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Align {
    Left,
    Center,
    Right,
}

/// Returns `true` when `line` is non-blank and contains an unescaped `|`.
pub(super) fn is_row(line: &str) -> bool {
    !line.trim().is_empty() && has_unescaped_pipe(line)
}

/// Splits a pipe-delimited row into trimmed cells, unescaping `\|` as `|`.
/// Outer leading/trailing pipes are optional.
pub(super) fn split_row(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let starts_with_pipe = trimmed.starts_with('|');
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut ends_with_pipe = false;
    let mut chars = trimmed.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.peek().copied() {
                Some('|') => {
                    cur.push('|');
                    chars.next();
                    ends_with_pipe = false;
                }
                Some('\\') => {
                    cur.push('\\');
                    cur.push('\\');
                    chars.next();
                    ends_with_pipe = false;
                }
                _ => {
                    cur.push('\\');
                    ends_with_pipe = false;
                }
            }
        } else if ch == '|' {
            cells.push(cur.trim().to_owned());
            cur.clear();
            ends_with_pipe = true;
        } else {
            cur.push(ch);
            ends_with_pipe = false;
        }
    }
    if !ends_with_pipe {
        cells.push(cur.trim().to_owned());
    }
    if starts_with_pipe && !cells.is_empty() {
        cells.remove(0);
    }
    cells
}

/// Parses a GFM delimiter row (e.g. `|---|:---:|---:|`). Returns `None` if
/// the line has no unescaped `|` or any cell is not `:?-{1,}:?`.
pub(super) fn parse_delimiter(line: &str) -> Option<Vec<Align>> {
    if !is_row(line) {
        return None;
    }
    let cells = split_row(line);
    if cells.is_empty() {
        return None;
    }
    let mut aligns = Vec::with_capacity(cells.len());
    for cell in cells {
        let left = cell.starts_with(':');
        let rest = if left { &cell[1..] } else { &cell };
        let right = rest.ends_with(':');
        let dashes = if right { &rest[..rest.len() - 1] } else { rest };
        if dashes.is_empty() || !dashes.chars().all(|c| c == '-') {
            return None;
        }
        let align = match (left, right) {
            (true, true) => Align::Center,
            (false, true) => Align::Right,
            _ => Align::Left,
        };
        aligns.push(align);
    }
    Some(aligns)
}

/// Renders a parsed table with rounded box-drawing borders and aligned cells.
/// No trailing newline is appended.
pub(super) fn render(
    header: &[String],
    aligns: &[Align],
    rows: &[Vec<String>],
    inline: impl Fn(&str) -> String,
    style: impl Fn(u8, &str) -> String,
) -> String {
    let ncols = header.len();
    let mut widths = vec![0usize; ncols];

    let rendered_header: Vec<(String, usize)> = header
        .iter()
        .enumerate()
        .map(|(col, cell)| {
            let text = style(1, &inline(cell));
            let w = display_width(&text);
            if let Some(slot) = widths.get_mut(col) {
                *slot = (*slot).max(w);
            }
            (text, w)
        })
        .collect();

    let rendered_rows: Vec<Vec<(String, usize)>> = rows
        .iter()
        .map(|row| {
            (0..ncols)
                .map(|col| {
                    let raw = row.get(col).map_or("", String::as_str);
                    let text = inline(raw);
                    let w = display_width(&text);
                    if let Some(slot) = widths.get_mut(col) {
                        *slot = (*slot).max(w);
                    }
                    (text, w)
                })
                .collect()
        })
        .collect();

    let border = |left: char, mid: char, right: char| -> String {
        let mut line = String::new();
        line.push(left);
        for (i, &w) in widths.iter().enumerate() {
            if i > 0 {
                line.push(mid);
            }
            for _ in 0..(w + 2) {
                line.push('─');
            }
        }
        line.push(right);
        style(2, &line)
    };

    let sep = style(2, "│");
    let format_row = |cells: &[(String, usize)]| -> String {
        let mut line = String::new();
        line.push_str(&sep);
        for (col, (content, w)) in cells.iter().enumerate() {
            let target = widths.get(col).copied().unwrap_or(0);
            let align = aligns.get(col).copied().unwrap_or(Align::Left);
            line.push(' ');
            push_padded(&mut line, content, *w, target, align);
            line.push(' ');
            line.push_str(&sep);
        }
        line
    };

    let mut lines = Vec::with_capacity(rendered_rows.len() + 4);
    lines.push(border('╭', '┬', '╮'));
    lines.push(format_row(&rendered_header));
    if !rendered_rows.is_empty() {
        lines.push(border('├', '┼', '┤'));
        for row in &rendered_rows {
            lines.push(format_row(row));
        }
    }
    lines.push(border('╰', '┴', '╯'));
    lines.join("\n")
}

fn push_padded(out: &mut String, content: &str, width: usize, target: usize, align: Align) {
    let extra = target.saturating_sub(width);
    let (left, right) = match align {
        Align::Left => (0, extra),
        Align::Right => (extra, 0),
        Align::Center => (extra / 2, extra - extra / 2),
    };
    for _ in 0..left {
        out.push(' ');
    }
    out.push_str(content);
    for _ in 0..right {
        out.push(' ');
    }
}

fn has_unescaped_pipe(line: &str) -> bool {
    let mut escaped = false;
    for ch in line.chars() {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '|' {
            return true;
        }
    }
    false
}

/// Terminal column width ignoring ANSI CSI/OSC escape sequences; treats CJK
/// fullwidth and common emoji as width 2 and combining/zero-width chars as 0.
fn display_width(text: &str) -> usize {
    let mut width = 0usize;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            skip_escape(&mut chars);
            continue;
        }
        width += char_width(ch);
    }
    width
}

fn skip_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    match chars.peek().copied() {
        Some('[') => {
            chars.next();
            for c in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&c) {
                    break;
                }
            }
        }
        Some(']') => {
            chars.next();
            while let Some(c) = chars.next() {
                if c == '\u{07}' {
                    break;
                }
                if c == '\u{1b}' && chars.peek() == Some(&'\\') {
                    chars.next();
                    break;
                }
            }
        }
        Some(_) => {
            chars.next();
        }
        None => {}
    }
}

fn char_width(ch: char) -> usize {
    let cp = ch as u32;
    if ch.is_control()
        || matches!(
            cp,
            0x00AD
                | 0x0300..=0x036F
                | 0x1AB0..=0x1AFF
                | 0x1DC0..=0x1DFF
                | 0x200B..=0x200F
                | 0x20D0..=0x20FF
                | 0x3099..=0x309A
                | 0xFE00..=0xFE0F
                | 0xFE20..=0xFE2F
                | 0xFEFF
                | 0xE0100..=0xE01EF
        )
    {
        return 0;
    }
    if matches!(
        cp,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0x303E
            | 0x3040..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x2FFFD
            | 0x30000..=0x3FFFD
    ) {
        return 2;
    }
    1
}
