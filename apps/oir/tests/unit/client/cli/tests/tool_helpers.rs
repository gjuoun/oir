//! Shared helpers for interactive tool rendering tests.
use super::super::render::Renderer;
use crate::client::daemon::proto::{CostLine, Line, UsageLine};
use crate::kernel::stats::SessionStats;
pub(super) fn render_interactive(lines: &[Line], columns: usize) -> (String, String, u8) {
    render_interactive_ansi(lines, columns, false)
}
pub(super) fn render_interactive_ansi(
    lines: &[Line],
    columns: usize,
    ansi: bool,
) -> (String, String, u8) {
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    let exit;
    {
        let mut r = Renderer::new("text", &mut out, &mut err).interactive(columns, ansi);
        for line in lines {
            r.line(line).expect("render line");
        }
        exit = r.exit_code();
    }
    (
        String::from_utf8(out).expect("utf8 out"),
        String::from_utf8(err).expect("utf8 err"),
        exit,
    )
}
pub(super) fn render_format(lines: &[Line], format: &str, columns: Option<usize>) -> String {
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    {
        let mut r = Renderer::new(format, &mut out, &mut err);
        if let Some(columns) = columns {
            r = r.interactive(columns, false);
        }
        for line in lines {
            r.line(line).expect("render line");
        }
    }
    String::from_utf8(out).expect("utf8 out")
}
pub(super) fn text(text: &str) -> Line {
    Line::TextDelta {
        session_id: "s1".to_owned(),
        text: text.to_owned(),
    }
}
pub(super) fn tool_call(name: &str, input: serde_json::Value) -> Line {
    Line::ToolCall {
        session_id: "s1".to_owned(),
        id: "c1".to_owned(),
        name: name.to_owned(),
        input,
    }
}
pub(super) fn inner(name: &str, input: serde_json::Value, is_error: bool) -> Line {
    Line::InnerToolCall {
        session_id: "s1".to_owned(),
        name: name.to_owned(),
        input,
        is_error,
    }
}
pub(super) fn tool_result(name: &str, content: &str, is_error: bool) -> Line {
    Line::ToolResult {
        session_id: "s1".to_owned(),
        id: "c1".to_owned(),
        name: name.to_owned(),
        content: content.to_owned(),
        is_error,
    }
}
pub(super) fn result() -> Line {
    Line::Result {
        session_id: "s1".to_owned(),
        model: "m".to_owned(),
        model_name: "m".to_owned(),
        stop_reason: Some("stop".to_owned()),
        is_error: false,
        error: None,
        result: String::new(),
        report_path: String::new(),
        steps: 1,
        stats: SessionStats::default(),
        usage: UsageLine::default(),
        cost: CostLine::default(),
    }
}
