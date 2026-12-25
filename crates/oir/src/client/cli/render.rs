//! Renders canonical daemon protocol lines into CLI stdout/stderr/exit code.

use std::io::Write;

use crate::client::daemon::proto::{ErrorKind, Line, encode_line};

/// Stateful line renderer for one CLI invocation.
pub struct Renderer<'a> {
    output_format: String,
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
    exit: u8,
}

impl<'a> Renderer<'a> {
    pub fn new(output_format: &str, out: &'a mut dyn Write, err: &'a mut dyn Write) -> Self {
        Renderer {
            output_format: output_format.to_owned(),
            out,
            err,
            exit: 0,
        }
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

    /// Consumes one protocol line, updating stdout/stderr and exit state.
    pub fn line(&mut self, line: &Line) -> std::io::Result<()> {
        match line {
            Line::TextDelta { text, .. } if self.is_text() => {
                self.out.write_all(text.as_bytes())?;
                self.out.flush()
            }
            Line::TextDelta { .. }
            | Line::ToolCall { .. }
            | Line::ToolResult { .. }
            | Line::TurnEnd { .. }
            | Line::Shutdown => {
                if self.is_stream() {
                    self.write_encoded(line)?;
                }
                Ok(())
            }
            Line::Result { is_error, .. } => {
                if *is_error {
                    self.exit = 1;
                }
                if self.is_text() {
                    if !*is_error {
                        self.out.write_all(b"\n")?;
                        self.out.flush()?;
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

#[cfg(test)]
#[path = "tests/render.rs"]
mod tests;
