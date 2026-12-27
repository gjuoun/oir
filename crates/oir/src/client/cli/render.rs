//! Renders canonical daemon protocol lines into CLI stdout/stderr/exit code.

use std::io::Write;

use crate::client::daemon::proto::{ErrorKind, Line, SessionLine, encode_line};

use super::markdown::Markdown;
use super::wrap::wrap_to_columns;

/// Stateful line renderer for one CLI invocation.
pub struct Renderer<'a> {
    output_format: String,
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
    exit: u8,
    interactive: Option<usize>,
    markdown: Option<Markdown>,
    line_start: bool,
}

impl<'a> Renderer<'a> {
    pub fn new(output_format: &str, out: &'a mut dyn Write, err: &'a mut dyn Write) -> Self {
        Renderer {
            output_format: output_format.to_owned(),
            out,
            err,
            exit: 0,
            interactive: None,
            markdown: None,
            line_start: true,
        }
    }

    /// Enables interactive text rendering: tool calls print `✓ <tool> {params}`
    /// on stdout, wrapped to `columns` terminal columns, and assistant text
    pub fn interactive(mut self, columns: usize, ansi: bool) -> Self {
        self.interactive = Some(columns);
        self.markdown = Some(Markdown::new(ansi));
        self
    }

    fn is_text(&self) -> bool {
        self.output_format == "text"
    }

    fn is_stream(&self) -> bool {
        self.output_format == "stream-json"
    }

    fn write_encoded(&mut self, line: &Line) -> std::io::Result<()> {
        let encoded = encode_line(line)
            .map_err(|e| std::io::Error::other(format!("failed to encode line: {e}")))?;
        self.out.write_all(encoded.as_bytes())?;
        self.out.write_all(b"\n")?;
        self.out.flush()
    }

    fn write_session(&mut self, s: &SessionLine) -> std::io::Result<()> {
        writeln!(self.out, "id: {}", s.id)?;
        writeln!(self.out, "title: {}", s.title)?;
        writeln!(self.out, "cwd: {}", s.cwd)?;
        writeln!(self.out, "created: {}", s.created_ns)?;
        writeln!(self.out, "updated: {}", s.updated_ns)?;
        writeln!(self.out, "events: {}", s.events)?;
        writeln!(self.out, "state: {}", s.state)?;
        writeln!(
            self.out,
            "stop_reason: {}",
            s.stop_reason.as_deref().unwrap_or("-")
        )?;
        writeln!(self.out, "model: {}", s.model.as_deref().unwrap_or("-"))?;
        writeln!(
            self.out,
            "usage: input={} output={} cache_read={} cache_write={}",
            s.usage.input_tokens,
            s.usage.output_tokens,
            s.usage.cache_read_tokens,
            s.usage.cache_write_tokens
        )?;
        let cost = s
            .cost
            .map_or_else(|| "-".to_owned(), |c| format!("{:.6}", c.total));
        writeln!(self.out, "cost: {cost}")?;
        writeln!(
            self.out,
            "tool_calls: {} (errors {})",
            s.stats.tool_calls, s.stats.tool_errors
        )?;
        writeln!(
            self.out,
            "inner_tool_calls: {} (errors {})",
            s.stats.inner_tool_calls, s.stats.inner_tool_errors
        )?;
        writeln!(self.out, "poll_calls: {}", s.stats.poll_calls)?;
        writeln!(self.out, "retries: {}", s.stats.retries)?;
        writeln!(self.out, "steps: {}", s.stats.steps)?;
        let stop_reasons = if s.stats.stop_reasons.is_empty() {
            "-".to_owned()
        } else {
            s.stats
                .stop_reasons
                .iter()
                .map(|(reason, count)| format!("{reason}={count}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        writeln!(self.out, "stop_reasons: {stop_reasons}")?;
        self.out.flush()
    }

    fn flush_markdown(&mut self) -> std::io::Result<()> {
        let Some(md) = self.markdown.as_mut() else {
            return Ok(());
        };
        let rendered = md.flush();
        if rendered.is_empty() {
            return Ok(());
        }
        self.out.write_all(rendered.as_bytes())?;
        self.out.write_all(b"\n")?;
        self.out.flush()?;
        self.line_start = true;
        Ok(())
    }

    fn write_tool(&mut self, name: &str, input: &serde_json::Value) -> std::io::Result<()> {
        let Some(columns) = self.interactive else {
            return Ok(());
        };
        self.flush_markdown()?;
        if !self.line_start {
            self.out.write_all(b"\n")?;
        }
        if name == "codemode" {
            writeln!(self.out, "✓ codemode")?;
        } else {
            let params = serde_json::to_string(input).unwrap_or_else(|_| "{}".to_owned());
            let line = format!("✓ {name} {params}");
            for wrapped in wrap_to_columns(&line, columns) {
                writeln!(self.out, "{wrapped}")?;
            }
        }
        self.line_start = true;
        self.out.flush()
    }

    /// Consumes one protocol line, updating stdout/stderr and exit state.
    pub fn line(&mut self, line: &Line) -> std::io::Result<()> {
        match line {
            Line::TextDelta { text, .. } if self.is_text() && self.interactive.is_some() => {
                let rendered = self
                    .markdown
                    .as_mut()
                    .map_or_else(|| text.clone(), |md| md.push(text));
                if !rendered.is_empty() {
                    self.line_start = rendered.ends_with('\n');
                    self.out.write_all(rendered.as_bytes())?;
                    self.out.flush()?;
                }
                Ok(())
            }
            Line::TextDelta { text, .. } if self.is_text() => {
                if !text.is_empty() {
                    self.line_start = false;
                }
                self.out.write_all(text.as_bytes())?;
                self.out.flush()
            }
            Line::ToolCall { name, input, .. } if self.is_text() && self.interactive.is_some() => {
                self.write_tool(name, input)
            }
            Line::InnerToolCall { name, input, .. }
                if self.is_text() && self.interactive.is_some() =>
            {
                self.write_tool(name, input)
            }
            Line::TextDelta { .. }
            | Line::ToolCall { .. }
            | Line::InnerToolCall { .. }
            | Line::ToolResult { .. }
            | Line::TurnEnd { .. }
            | Line::Shutdown => {
                if self.is_stream() {
                    self.write_encoded(line)?;
                }
                Ok(())
            }
            Line::Result {
                is_error,
                stop_reason,
                ..
            } => {
                if stop_reason.as_deref() == Some("cancelled") {
                    self.exit = 130;
                } else if *is_error {
                    self.exit = 1;
                }
                if self.is_text() {
                    if self.interactive.is_some() {
                        self.flush_markdown()?;
                    }
                    if !*is_error && (self.interactive.is_none() || !self.line_start) {
                        self.out.write_all(b"\n")?;
                        self.out.flush()?;
                    }
                    self.line_start = true;
                    Ok(())
                } else {
                    self.write_encoded(line)
                }
            }
            Line::Warning { message } => {
                writeln!(self.err, "{message}")?;
                self.err.flush()
            }
            Line::Error { kind, message } => {
                match kind {
                    ErrorKind::Config => {
                        writeln!(self.err, "oir: {message}")?;
                        self.err.flush()?;
                        self.exit = 2;
                    }
                    ErrorKind::Runtime => {
                        if self.is_text() {
                            writeln!(self.err, "oir: {message}")?;
                            self.err.flush()?;
                        }
                        self.exit = 1;
                    }
                    ErrorKind::VersionMismatch => {
                        self.exit = 1;
                    }
                }
                Ok(())
            }
            Line::Ack { action, session_id } => {
                if self.is_text() {
                    writeln!(self.out, "{action} {session_id}")?;
                    self.out.flush()
                } else {
                    self.write_encoded(line)
                }
            }
            Line::Sessions { sessions } => {
                if self.is_text() {
                    for s in sessions {
                        let title = if s.title.is_empty() { &s.cwd } else { &s.title };
                        writeln!(
                            self.out,
                            "{} {} {} {} {}",
                            s.id, s.state, s.created_ns, s.updated_ns, title
                        )?;
                    }
                    self.out.flush()
                } else {
                    self.write_encoded(line)
                }
            }
            Line::Session { session } => {
                if self.is_text() {
                    self.write_session(session)
                } else {
                    self.write_encoded(line)
                }
            }
        }
    }

    /// Reports a client-side transport failure on stderr and exits 1.
    pub fn report_fatal(&mut self, message: &str) {
        let _ = writeln!(self.err, "oir: {message}");
        let _ = self.err.flush();
        self.exit = 1;
    }

    pub fn exit_code(&self) -> u8 {
        self.exit
    }
}
