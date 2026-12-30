//! Per-tool argument display and interactive tool-block rendering.

use std::io::{self, Write};

use serde_json::Value;

use super::wrap::{char_width, wrap_cells};

const BG: &str = "\x1b[48;5;236m";
const RESET: &str = "\x1b[0m";

/// Argument part rendered after the tool name: the extracted main parameter
/// for known built-in tools, compact JSON params for unknown/MCP tools or
/// when the expected parameters are missing. Always one line.
pub(crate) fn display(name: &str, input: &Value) -> String {
    let extracted = match name {
        "read" => read_display(input),
        "media_read" | "write" | "edit" => text(input, "path"),
        "bash" => collapsed(input, "command"),
        "process" => process_display(input),
        "job_list" => Some(String::new()),
        "job_status" | "job_kill" | "agent_kill" => text(input, "job_id"),
        "agent_prompt" => collapsed(input, "task"),
        "agent_steer" => steer_display(input),
        _ => None,
    };
    extracted.unwrap_or_else(|| serde_json::to_string(input).unwrap_or_else(|_| "{}".to_owned()))
}

fn text(input: &Value, key: &str) -> Option<String> {
    input
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn collapsed(input: &Value, key: &str) -> Option<String> {
    let raw = input.get(key).and_then(Value::as_str)?;
    let flat = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    (!flat.is_empty()).then_some(flat)
}

fn read_display(input: &Value) -> Option<String> {
    let path = text(input, "path")?;
    let start = input.get("start_line").and_then(Value::as_i64);
    let end = input.get("end_line").and_then(Value::as_i64);
    if start.is_none() && end.is_none() {
        return Some(path);
    }
    let start = start.map_or_else(String::new, |n| n.to_string());
    let end = end.map_or_else(String::new, |n| n.to_string());
    Some(format!("{path}:{start}-{end}"))
}

fn process_display(input: &Value) -> Option<String> {
    let action = text(input, "action")?;
    let job = input
        .get("job_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    Some(match job {
        Some(job) => format!("{action} {job}"),
        None => action,
    })
}

fn steer_display(input: &Value) -> Option<String> {
    let job = text(input, "job_id")?;
    let task = collapsed(input, "task")?;
    Some(format!("{job} {task}"))
}

/// Interactive text rendering state for tool blocks: a full-width background
/// block when ANSI is on, plain text otherwise, with one blank line around
/// each top-level block.
pub(crate) struct ToolView {
    columns: usize,
    ansi: bool,
    turn_output: bool,
    after_tool: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Plain,
    Green,
    Red,
    Bold,
}

type Styled = Vec<(char, Style)>;

impl ToolView {
    pub(crate) fn new(columns: usize, ansi: bool) -> Self {
        ToolView {
            columns,
            ansi,
            turn_output: false,
            after_tool: false,
        }
    }

    /// Resets blank-line state at the end of a turn.
    pub(crate) fn end_turn(&mut self) {
        self.turn_output = false;
        self.after_tool = false;
    }

    /// Prints a top-level tool header: blank line before when the turn
    /// already produced output, then `✓ codemode` or `✓ <name> <display>`.
    pub(crate) fn start_block(
        &mut self,
        out: &mut dyn Write,
        name: &str,
        input: &Value,
    ) -> io::Result<()> {
        if self.turn_output {
            writeln!(out)?;
        }
        let styled = if name == "codemode" {
            styled_line(Style::Green, "✓", name, "")
        } else {
            styled_line(Style::Green, "✓", name, &display(name, input))
        };
        self.write_line(out, &styled)?;
        self.turn_output = true;
        self.after_tool = true;
        Ok(())
    }

    /// Prints one inner tool call line: `✓ <name> <display>` or
    /// `✗ <name> <display>`.
    pub(crate) fn inner(
        &mut self,
        out: &mut dyn Write,
        name: &str,
        input: &Value,
        is_error: bool,
    ) -> io::Result<()> {
        let (style, mark) = if is_error {
            (Style::Red, "✗")
        } else {
            (Style::Green, "✓")
        };
        let styled = styled_line(style, mark, name, &display(name, input));
        self.write_line(out, &styled)?;
        self.turn_output = true;
        self.after_tool = true;
        Ok(())
    }

    /// Prints the trailing error line of an outer tool block:
    /// `✗ <name>: <first line of content>` (just `✗ <name>` when empty).
    pub(crate) fn tool_error(
        &mut self,
        out: &mut dyn Write,
        name: &str,
        content: &str,
    ) -> io::Result<()> {
        let first = content.lines().next().unwrap_or("").trim_end();
        let styled = styled_error(name, first);
        self.write_line(out, &styled)?;
        self.turn_output = true;
        self.after_tool = true;
        Ok(())
    }

    /// Called before assistant text is written: separates it from the
    /// preceding tool block with one blank line.
    pub(crate) fn before_text(&mut self, out: &mut dyn Write) -> io::Result<()> {
        if self.after_tool {
            writeln!(out)?;
            self.after_tool = false;
        }
        self.turn_output = true;
        Ok(())
    }

    fn write_line(&self, out: &mut dyn Write, styled: &Styled) -> io::Result<()> {
        let usable = if self.columns == 0 {
            usize::MAX
        } else {
            self.columns.saturating_sub(2).max(1)
        };
        for chunk in wrap_cells(styled, usable) {
            if self.ansi {
                self.write_boxed(out, &chunk)?;
            } else {
                let text: String = chunk.iter().map(|(c, _)| *c).collect();
                writeln!(out, "{text}")?;
            }
        }
        Ok(())
    }

    fn write_boxed(&self, out: &mut dyn Write, chunk: &[(char, Style)]) -> io::Result<()> {
        let width: usize = chunk.iter().map(|(c, _)| char_width(*c)).sum();
        write!(out, "{BG} ")?;
        let mut i = 0;
        while i < chunk.len() {
            let style = chunk[i].1;
            let start = i;
            while i < chunk.len() && chunk[i].1 == style {
                i += 1;
            }
            let (open, close) = style_codes(style);
            let text: String = chunk[start..i].iter().map(|(c, _)| *c).collect();
            write!(out, "{open}{text}{close}")?;
        }
        let fill = self.columns.saturating_sub(2 + width);
        writeln!(out, "{} {RESET}", " ".repeat(fill))
    }
}

fn style_codes(style: Style) -> (&'static str, &'static str) {
    match style {
        Style::Plain => ("", ""),
        Style::Green => ("\x1b[32m", "\x1b[39m"),
        Style::Red => ("\x1b[31m", "\x1b[39m"),
        Style::Bold => ("\x1b[1m", "\x1b[22m"),
    }
}

fn styled_error(name: &str, first: &str) -> Styled {
    let mut out: Styled = vec![('✗', Style::Red), (' ', Style::Plain)];
    for c in name.chars() {
        out.push((c, Style::Bold));
    }
    if !first.is_empty() {
        for c in format!(": {first}").chars() {
            out.push((c, Style::Plain));
        }
    }
    out
}

fn styled_line(style: Style, mark: &str, name: &str, rest: &str) -> Styled {
    let mut out: Styled = Vec::new();
    for c in mark.chars() {
        out.push((c, style));
    }
    out.push((' ', Style::Plain));
    for c in name.chars() {
        out.push((c, Style::Bold));
    }
    if !rest.is_empty() {
        out.push((' ', Style::Plain));
        for c in rest.chars() {
            out.push((c, Style::Plain));
        }
    }
    out
}
