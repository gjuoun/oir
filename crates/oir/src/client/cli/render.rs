//! Renders canonical daemon protocol lines into CLI stdout/stderr/exit code.

use std::io::Write;

use crate::client::daemon::proto::{ErrorKind, Line, encode_line};

use super::markdown::Markdown;
use super::session_format::write_session;
use super::tool_display::ToolView;

/// Stateful line renderer for one CLI invocation.
pub struct Renderer<'a> {
    output_format: String,
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
    exit: u8,
    interactive: Option<usize>,
    markdown: Option<Markdown>,
    tool: Option<ToolView>,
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
            tool: None,
            line_start: true,
        }
    }

    /// Enables interactive text rendering: tool blocks print `✓ <tool> <display>`
    /// (indented inner calls with ✓/✗, blank lines around blocks) on stdout,
    /// wrapped to `columns` terminal columns, and assistant text
    pub fn interactive(mut self, columns: usize, ansi: bool) -> Self {
        self.interactive = Some(columns);
        self.markdown = Some(Markdown::new(ansi));
        self.tool = Some(ToolView::new(columns, ansi));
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

    fn flush_markdown(&mut self) -> std::io::Result<()> {
        let Some(md) = self.markdown.as_mut() else {
            return Ok(());
        };
        let rendered = md.flush();
        if rendered.is_empty() {
            return Ok(());
        }
        if let Some(view) = self.tool.as_mut() {
            view.before_text(&mut *self.out)?;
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
        if self.tool.is_none() {
            self.tool = Some(ToolView::new(columns, false));
        }
        if let Some(view) = self.tool.as_mut() {
            view.start_block(&mut *self.out, name, input)?;
        }
        self.line_start = true;
        self.out.flush()
    }

    fn write_inner(
        &mut self,
        name: &str,
        input: &serde_json::Value,
        is_error: bool,
    ) -> std::io::Result<()> {
        let Some(view) = self.tool.as_mut() else {
            return Ok(());
        };
        if !self.line_start {
            self.out.write_all(b"\n")?;
        }
        view.inner(&mut *self.out, name, input, is_error)?;
        self.line_start = true;
        self.out.flush()
    }

    fn write_tool_error(&mut self, name: &str, content: &str) -> std::io::Result<()> {
        let Some(view) = self.tool.as_mut() else {
            return Ok(());
        };
        if !self.line_start {
            self.out.write_all(b"\n")?;
        }
        view.tool_error(&mut *self.out, name, content)?;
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
                    if let Some(view) = self.tool.as_mut() {
                        view.before_text(&mut *self.out)?;
                    }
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
            Line::InnerToolCall {
                name,
                input,
                is_error,
                ..
            } if self.is_text() && self.interactive.is_some() => {
                self.write_inner(name, input, *is_error)
            }
            Line::ToolResult {
                name,
                content,
                is_error: true,
                ..
            } if self.is_text() && self.interactive.is_some() => {
                self.write_tool_error(name, content)
            }
            Line::TextDelta { .. }
            | Line::ToolCall { .. }
            | Line::InnerToolCall { .. }
            | Line::ToolResult { .. }
            | Line::TurnEnd { .. }
            | Line::HostToolAck { .. }
            | Line::HostTools { .. }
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
                    if let Some(view) = self.tool.as_mut() {
                        view.end_turn();
                    }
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
                    write_session(&mut *self.out, session)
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
