//! Lightweight markdown rendering for interactive (`-i`) assistant text.
//!
//! Streamed `TextDelta`s are buffered until a newline arrives, then the
//! completed line is rendered and emitted (per-line streaming, never a
//! whole paragraph held back). Supported: `#`/`##`/`###` headings,
//! `**bold**`, `*italic*`, inline code, fenced code blocks (verbatim
//! inside), `-`/`*` and ordered lists, `>` quotes, `[text](url)` links,
//! and GFM pipe tables (buffered until the table ends or `flush()`).
//! ANSI styling is applied only when `ansi` is set (stdout TTY and
//! `NO_COLOR` unset, decided by the caller); otherwise plain text.

mod table;

#[derive(Default)]
enum TableState {
    #[default]
    None,
    Header(String),
    Body {
        header: Vec<String>,
        aligns: Vec<table::Align>,
        rows: Vec<Vec<String>>,
    },
}

/// Stateful per-turn markdown line renderer.
pub(crate) struct Markdown {
    ansi: bool,
    in_fence: bool,
    pending: String,
    table: TableState,
}

impl Markdown {
    pub(crate) fn new(ansi: bool) -> Self {
        Markdown {
            ansi,
            in_fence: false,
            pending: String::new(),
            table: TableState::None,
        }
    }

    /// Feeds one text delta; returns rendered output for every line the
    /// delta completes (each terminated with `\n`).
    pub(crate) fn push(&mut self, text: &str) -> String {
        self.pending.push_str(text);
        let mut out = String::new();
        while let Some(pos) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=pos).collect();
            self.push_line(line.trim_end_matches('\n'), &mut out);
        }
        out
    }

    /// Renders the buffered partial line and any pending table (no trailing
    /// newline); empty when nothing is buffered.
    pub(crate) fn flush(&mut self) -> String {
        let mut out = String::new();
        if !self.pending.is_empty() {
            let line = std::mem::take(&mut self.pending);
            self.push_line(&line, &mut out);
        }
        match std::mem::take(&mut self.table) {
            TableState::None => {}
            TableState::Header(hdr) => {
                out.push_str(&self.render_plain_line(&hdr));
            }
            TableState::Body {
                header,
                aligns,
                rows,
            } => {
                out.push_str(&table::render(
                    &header,
                    &aligns,
                    &rows,
                    |s| self.inline(s),
                    |c, s| self.style(c, s),
                ));
            }
        }
        if out.ends_with('\n') {
            out.pop();
        }
        out
    }

    fn style(&self, code: u8, text: &str) -> String {
        if self.ansi {
            format!("\u{1b}[{code}m{text}\u{1b}[0m")
        } else {
            text.to_owned()
        }
    }

    fn push_line(&mut self, line: &str, out: &mut String) {
        if self.in_fence {
            if line.trim_start().starts_with("```") {
                self.in_fence = false;
            } else {
                out.push_str(&self.style(36, line));
                out.push('\n');
            }
            return;
        }
        match std::mem::take(&mut self.table) {
            TableState::None => {
                if line.trim_start().starts_with("```") {
                    self.in_fence = true;
                } else if !is_block_start(line) && table::is_row(line) {
                    self.table = TableState::Header(line.to_owned());
                } else {
                    out.push_str(&self.render_plain_line(line));
                    out.push('\n');
                }
            }
            TableState::Header(hdr) => {
                if let Some(aligns) = table::parse_delimiter(line) {
                    let header = table::split_row(&hdr);
                    if header.len() == aligns.len() {
                        self.table = TableState::Body {
                            header,
                            aligns,
                            rows: Vec::new(),
                        };
                        return;
                    }
                }
                out.push_str(&self.render_plain_line(&hdr));
                out.push('\n');
                self.push_line(line, out);
            }
            TableState::Body {
                header,
                aligns,
                mut rows,
            } => {
                if !is_block_start(line) && table::is_row(line) {
                    rows.push(table::split_row(line));
                    self.table = TableState::Body {
                        header,
                        aligns,
                        rows,
                    };
                    return;
                }
                out.push_str(&table::render(
                    &header,
                    &aligns,
                    &rows,
                    |s| self.inline(s),
                    |c, s| self.style(c, s),
                ));
                out.push('\n');
                self.push_line(line, out);
            }
        }
    }

    fn render_plain_line(&self, line: &str) -> String {
        if let Some(heading) = heading_text(line) {
            return self.style(1, &self.inline(heading));
        }
        if let Some(rest) = line.strip_prefix("> ") {
            return format!("{} {}", self.style(2, "│"), self.inline(rest));
        }
        if line == ">" {
            return self.style(2, "│");
        }
        if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            return format!("• {}", self.inline(rest));
        }
        if let Some(rest) = ordered_item(line) {
            return format!("{rest}. {}", self.inline(rest_item(line, rest)));
        }
        self.inline(line)
    }

    fn inline(&self, text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix("**") {
                match after.find("**") {
                    Some(end) if end > 0 => {
                        let inner = self.inline(&after[..end]);
                        out.push_str(&self.style(1, &inner));
                        rest = &after[end + 2..];
                    }
                    _ => {
                        out.push_str("**");
                        rest = after;
                    }
                }
                continue;
            }
            if let Some(after) = rest.strip_prefix('*') {
                match after.find('*') {
                    Some(end) if end > 0 => {
                        let inner = self.inline(&after[..end]);
                        out.push_str(&self.style(3, &inner));
                        rest = &after[end + 1..];
                    }
                    _ => {
                        out.push('*');
                        rest = after;
                    }
                }
                continue;
            }
            if let Some(after) = rest.strip_prefix('`') {
                match after.find('`') {
                    Some(end) if end > 0 => {
                        out.push_str(&self.style(36, &after[..end]));
                        rest = &after[end + 1..];
                    }
                    _ => {
                        out.push('`');
                        rest = after;
                    }
                }
                continue;
            }
            if rest.starts_with('[')
                && let Some((rendered, consumed)) = parse_link(rest, self.ansi)
            {
                out.push_str(&rendered);
                rest = &rest[consumed..];
                continue;
            }
            let ch = rest.chars().next().unwrap_or_default();
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
        out
    }
}

fn parse_link(text: &str, ansi: bool) -> Option<(String, usize)> {
    let close = text.find("](")?;
    let end = text[close + 2..].find(')')?;
    let url = &text[close + 2..close + 2 + end];
    let url = if ansi {
        format!("\u{1b}[2m{url}\u{1b}[0m")
    } else {
        url.to_owned()
    };
    Some((format!("{} ({url})", &text[1..close]), close + 2 + end + 1))
}

fn heading_text(line: &str) -> Option<&str> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    if (1..=3).contains(&hashes) {
        let rest = &line[hashes..];
        if let Some(stripped) = rest.strip_prefix(' ') {
            return Some(stripped);
        }
        if rest.is_empty() {
            return Some("");
        }
    }
    None
}

fn ordered_item(line: &str) -> Option<&str> {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && line[digits..].starts_with(". ") {
        Some(&line[..digits])
    } else {
        None
    }
}

fn is_block_start(line: &str) -> bool {
    line.trim_start().starts_with("```")
        || heading_text(line).is_some()
        || line.starts_with("> ")
        || line == ">"
        || line.starts_with("- ")
        || line.starts_with("* ")
        || ordered_item(line).is_some()
}

fn rest_item<'a>(line: &'a str, marker: &str) -> &'a str {
    &line[marker.len() + 2..]
}
