use crate::kernel::wire::json::sval;
use std::fs::File;
use std::io::{BufRead, BufReader, Seek};

use serde_json::Value;

use super::read_window::{
    self, MAX_RESPONSE_CHARS, format_success, render_line, response_truncation_marker,
    truncate_line,
};
use super::write::list_dir;
use super::{DOCUMENT_EXTS, MAX_FILE_BYTES};
use crate::tools::{ToolCtx, ToolOutput};

pub(crate) fn read(input: &Value, ctx: &ToolCtx) -> ToolOutput {
    let p = sval(input, "path");
    if p.is_empty() {
        return ToolOutput::err("path is required");
    }
    let (abs, meta) = match super::path::stat_path(&ctx.cwd, p) {
        Ok(found) => found,
        Err(msg) => return ToolOutput::err(msg),
    };
    if meta.is_dir() {
        return list_dir(p, &abs);
    }
    let size = meta.len();
    if size > MAX_FILE_BYTES {
        let tenths = size.saturating_mul(10) / 1_048_576;
        return ToolOutput::err(format!(
            "{p} is too large ({}.{} MB; limit {} MB); not shown",
            tenths / 10,
            tenths % 10,
            MAX_FILE_BYTES / (1024 * 1024)
        ));
    }
    let __c1 = abs.file_name().and_then(|name| name.to_str());
    let __c2 = __c1.and_then(|name| name.rsplit('.').next());
    let ext = __c2.unwrap_or("").to_ascii_lowercase();
    if DOCUMENT_EXTS.contains(&ext.as_str()) {
        return ToolOutput::err(format!("{p} is a document file (.{ext}); not shown"));
    }
    let (mut file, probe) = match super::path::open_probe(&abs, p) {
        Ok(found) => found,
        Err(msg) => return ToolOutput::err(msg),
    };
    // An image file is not text (OIR-108): point at media_read instead of
    // sending a block from here. Sniffing decides; the NUL probe below stays
    // for plain binaries.
    if super::image::sniff(&probe).is_some() {
        return ToolOutput::err(format!("{p} is an image file; use media_read"));
    }
    if probe.contains(&0) {
        return ToolOutput::err(format!(
            "{p} looks like a binary file ({size} bytes); not shown"
        ));
    }

    let __g3 = input.get("start_line").and_then(Value::as_i64);
    let __g4 = input.get("end_line").and_then(Value::as_i64);
    let (start_line, end_line) = read_window::normalize(__g3, __g4);
    let start_idx = start_line - 1;
    let scanned = match scan(&mut file, start_idx, end_line) {
        Ok(scanned) => scanned,
        Err(err) => return ToolOutput::err(format!("cannot read {p}: {err}")),
    };
    if size == 0 {
        return ToolOutput::ok(format!("{p} (empty)"));
    }
    let total_lines = scanned.total_lines;
    let clamped_end = read_window::clamp(end_line, total_lines);
    let width = read_window::width(clamped_end.max(start_idx + 1));
    let mut lines: Vec<String> = Vec::new();
    let mut length = 0usize;
    let mut truncated_at = None;
    for (idx, text) in scanned.raw {
        if idx >= clamped_end {
            break;
        }
        let rendered = render_line(idx + 1, &text, width);
        if !lines.is_empty() && length + rendered.len() + 1 > MAX_RESPONSE_CHARS {
            truncated_at = Some(idx);
            break;
        }
        length += rendered.len() + 1;
        lines.push(rendered);
    }
    if lines.is_empty() {
        return ToolOutput::ok(format!("{p} (empty)"));
    }
    let last_line = start_idx + lines.len();
    let mut out = format_success(p, start_line, last_line, &lines.join("\n"), total_lines);
    if let Some(at) = truncated_at {
        out.push('\n');
        out.push_str(&response_truncation_marker(at, total_lines));
    }
    ToolOutput::ok(out)
}

struct Scan {
    total_lines: usize,
    raw: Vec<(usize, String)>,
}

/// One pass over the file: counts lines the way agent-engine does (one
/// trailing newline does not open an extra empty line; a file without a
/// trailing newline still has its last partial line; each `read_until`
/// yields at most one line) and keeps the truncated text of window lines
/// `[start_idx, end_line)`, stopping collection once the response budget is
/// certainly exceeded.
fn scan(file: &mut File, start_idx: usize, end_line: Option<usize>) -> std::io::Result<Scan> {
    file.seek(std::io::SeekFrom::Start(0))?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut buf = Vec::new();
    let mut raw: Vec<(usize, String)> = Vec::new();
    let mut lower_len = 0usize;
    let mut collecting = true;
    let mut total_lines = 0usize;
    loop {
        buf.clear();
        if reader.read_until(b'\n', &mut buf)? == 0 {
            break;
        }
        let idx = total_lines;
        total_lines += 1;
        if !collecting || idx < start_idx || end_line.is_some_and(|end| idx >= end) {
            continue;
        }
        if buf.last() == Some(&b'\n') {
            buf.pop();
        }
        if buf.last() == Some(&b'\r') {
            buf.pop();
        }
        let line = String::from_utf8_lossy(&buf);
        let text = truncate_line(&line);
        lower_len += idx.to_string().len() + 1 + text.len() + 1;
        raw.push((idx, text));
        if lower_len > MAX_RESPONSE_CHARS {
            collecting = false;
        }
    }
    Ok(Scan { total_lines, raw })
}
