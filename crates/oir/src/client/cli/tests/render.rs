use super::super::render::Renderer;
use crate::client::daemon::proto::{CostLine, ErrorKind, Line, UsageLine};
use crate::kernel::stats::SessionStats;

fn usage() -> UsageLine {
    UsageLine {
        input_tokens: 3,
        output_tokens: 2,
        cache_read_tokens: 0,
        cache_write_tokens: 0,
    }
}

fn cost() -> CostLine {
    CostLine {
        input: 0.0,
        output: 0.0,
        cache_read: 0.0,
        cache_write: 0.0,
        total: 0.0,
    }
}

fn result(is_error: bool, error: Option<&str>) -> Line {
    Line::Result {
        session_id: "s1".to_owned(),
        model: "group/flash".to_owned(),
        model_name: "group/flash".to_owned(),
        stop_reason: if is_error {
            None
        } else {
            Some("stop".to_owned())
        },
        is_error,
        error: error.map(str::to_owned),
        result: "e2e-ok".to_owned(),
        report_path: String::new(),
        steps: usize::from(!is_error),
        stats: SessionStats::default(),
        usage: usage(),
        cost: cost(),
    }
}

fn render(format: &str, lines: &[Line]) -> (String, String, u8) {
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    let exit;
    {
        let mut r = Renderer::new(format, &mut out, &mut err);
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

#[test]
fn render_text_success_and_warning() {
    let lines = [
        Line::Warning {
            message: "oir: warn".to_owned(),
        },
        Line::TextDelta {
            session_id: "s1".to_owned(),
            text: "e2e-".to_owned(),
        },
        Line::TextDelta {
            session_id: "s1".to_owned(),
            text: "ok".to_owned(),
        },
        result(false, None),
    ];
    let (out, err, exit) = render("text", &lines);
    assert_eq!(out, "e2e-ok\n");
    assert_eq!(err, "oir: warn\n");
    assert_eq!(exit, 0);
}

#[test]
fn render_json_only_prints_result_line() {
    let lines = [
        Line::TextDelta {
            session_id: "s1".to_owned(),
            text: "e2e-ok".to_owned(),
        },
        Line::ToolCall {
            session_id: "s1".to_owned(),
            id: "c1".to_owned(),
            name: "read".to_owned(),
            input: serde_json::json!({"path": "a.txt"}),
        },
        result(false, None),
    ];
    let (out, err, exit) = render("json", &lines);
    assert_eq!(out.lines().count(), 1, "{out}");
    let v: serde_json::Value = serde_json::from_str(out.trim()).expect("json");
    assert_eq!(v["type"], "result");
    assert_eq!(v["result"], "e2e-ok");
    assert_eq!(v["is_error"], false);
    assert_eq!(err, "");
    assert_eq!(exit, 0);
}

#[test]
fn render_stream_json_prints_all_event_lines() {
    let lines = [
        Line::TextDelta {
            session_id: "s1".to_owned(),
            text: "e2e-ok".to_owned(),
        },
        Line::TurnEnd {
            session_id: "s1".to_owned(),
            stop_reason: Some("stop".to_owned()),
            steps: 1,
            usage: usage(),
        },
        result(false, None),
    ];
    let (out, err, exit) = render("stream-json", &lines);
    let objs: Vec<serde_json::Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).expect("json line"))
        .collect();
    let types: Vec<&str> = objs
        .iter()
        .map(|o| o["type"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(types, vec!["text_delta", "turn_end", "result"]);
    assert_eq!(
        objs.last().map(|o| &o["result"]),
        Some(&serde_json::json!("e2e-ok"))
    );
    assert_eq!(err, "");
    assert_eq!(exit, 0);
}

#[test]
fn render_runtime_error_text_vs_json() {
    let lines = [
        Line::TextDelta {
            session_id: "s1".to_owned(),
            text: "partial".to_owned(),
        },
        Line::Error {
            kind: ErrorKind::Runtime,
            message: "model error: boom".to_owned(),
        },
        result(true, Some("model error: boom")),
    ];
    let (out_text, err_text, exit_text) = render("text", &lines);
    assert_eq!(out_text, "partial");
    assert_eq!(err_text, "oir: model error: boom\n");
    assert_eq!(exit_text, 1);

    let (out_json, err_json, exit_json) = render("json", &lines);
    assert_eq!(out_json.lines().count(), 1, "{out_json}");
    let v: serde_json::Value = serde_json::from_str(out_json.trim()).expect("json");
    assert_eq!(v["type"], "result");
    assert_eq!(v["is_error"], true);
    assert_eq!(v["error"], "model error: boom");
    assert_eq!(err_json, "");
    assert_eq!(exit_json, 1);
}

#[test]
fn render_config_error_exits_2() {
    let lines = [Line::Error {
        kind: ErrorKind::Config,
        message: "invalid config".to_owned(),
    }];
    let (out, err, exit) = render("text", &lines);
    assert_eq!(out, "");
    assert_eq!(err, "oir: invalid config\n");
    assert_eq!(exit, 2);
    let (out_json, err_json, exit_json) = render("json", &lines);
    assert_eq!(out_json, "");
    assert_eq!(err_json, "oir: invalid config\n");
    assert_eq!(exit_json, 2);
}

fn render_interactive(format: &str, lines: &[Line], columns: usize) -> (String, String, u8) {
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    let exit;
    {
        let mut r = Renderer::new(format, &mut out, &mut err).interactive(columns, false);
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

fn tool_call(name: &str, input: serde_json::Value) -> Line {
    Line::ToolCall {
        session_id: "s1".to_owned(),
        id: "c1".to_owned(),
        name: name.to_owned(),
        input,
    }
}

#[test]
fn interactive_tool_line_wraps_to_columns() {
    let long = tool_call(
        "read",
        serde_json::json!({"path": "very/long/path/that/overflows/terminal/width/file.txt"}),
    );
    let (out, err, exit) = render_interactive("text", &[long, result(false, None)], 36);
    assert_eq!(err, "");
    assert_eq!(exit, 0);
    let first = out.lines().next().expect("tool line");
    assert!(first.starts_with("\u{2713} read {"), "{out}");
    assert!(first.chars().count() <= 36, "{first}");
    assert!(!out.contains('\u{2026}'), "nothing truncated away: {out}");
    for line in out.lines() {
        assert!(line.chars().count() <= 36, "{line}");
    }
    let joined: String = out
        .lines()
        .enumerate()
        .map(|(i, l)| {
            if i == 0 {
                l.to_owned()
            } else {
                l[2..].to_owned()
            }
        })
        .collect();
    assert!(
        joined.contains("very/long/path/that/overflows/terminal/width/file.txt"),
        "full params survive wrapping: {joined}"
    );
    assert!(
        out.lines().count() > 1,
        "wrapped over multiple lines: {out:?}"
    );
}

#[test]
fn interactive_tool_line_only_in_interactive() {
    let short = tool_call("ls", serde_json::json!({}));
    let (out, err, exit) = render_interactive("text", std::slice::from_ref(&short), 80);
    assert_eq!(out, "\u{2713} ls {}\n");
    assert_eq!((err.as_str(), exit), ("", 0));
    let (headless, _, _) = render("text", &[short]);
    assert_eq!(headless, "");
}

#[test]
fn interactive_text_streams_around_tool_lines() {
    let lines = [
        Line::TextDelta {
            session_id: "s1".to_owned(),
            text: "hi".to_owned(),
        },
        tool_call("ls", serde_json::json!({})),
        Line::TextDelta {
            session_id: "s1".to_owned(),
            text: "bye".to_owned(),
        },
        result(false, None),
    ];
    let (out, _, exit) = render_interactive("text", &lines, 80);
    assert_eq!(out, "hi\n\u{2713} ls {}\nbye\n", "{out:?}");
    assert_eq!(exit, 0);
}
