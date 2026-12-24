use std::fs::File;
use std::io::Read;

use serde_json::Value;

use super::path::resolve_path;
use super::write::list_dir;
use crate::tools::{MAX_OUTPUT, ToolCtx, ToolOutput};

const READ_DEFAULT_LIMIT: usize = 2000;

const READ_BUDGET: usize = MAX_OUTPUT - 1024;

const BINARY_PROBE: usize = 8192;

const MAX_LINE_BYTES: usize = 2000;

const LINE_CACHE_BYTES: usize = 2048;

pub(crate) fn read(input: &Value, ctx: &ToolCtx) -> ToolOutput {
    let p = input.get("path").and_then(Value::as_str).unwrap_or("");
    if p.is_empty() {
        return ToolOutput::err("path is required");
    }
    let abs = resolve_path(&ctx.cwd, p);
    let meta = match std::fs::metadata(&abs) {
        Ok(meta) => meta,
        Err(err) => return ToolOutput::err(format!("cannot read {p}: {err}")),
    };
    if meta.is_dir() {
        return list_dir(p, &abs);
    }
    let size = meta.len();
    let mut file = match File::open(&abs) {
        Ok(file) => file,
        Err(err) => return ToolOutput::err(format!("cannot read {p}: {err}")),
    };
    let mut probe = [0u8; BINARY_PROBE];
    let mut probe_len = 0usize;
    while probe_len < probe.len() {
        match file.read(&mut probe[probe_len..]) {
            Ok(0) => break,
            Ok(n) => probe_len += n,
            Err(err) => return ToolOutput::err(format!("cannot read {p}: {err}")),
        }
    }
    // Images are sniffed before the binary probe so a png reaches the model
    // as an image block instead of a binary-file error.
    if let Some(format) = super::image::sniff(&probe[..probe_len]) {
        // Loose raw-size guard (OIR-72): oversized files are omitted as
        // text without reading the body; the pixel guard lives in
        // image_resize::process, before decode.
        if size > super::image::MAX_RAW_BYTES {
            return super::image::omitted(p, format, super::image_resize::OmitReason::Resize);
        }
        let mut data = probe[..probe_len].to_vec();
        if file.read_to_end(&mut data).is_err() {
            return ToolOutput::err(format!("cannot read {p}"));
        }
        return super::image::output(p, format, &data);
    }
    if probe[..probe_len].contains(&0) {
        return ToolOutput::err(format!(
            "{p} looks like a binary file ({size} bytes); not shown"
        ));
    }

    let offset = usize::try_from(
        input
            .get("offset")
            .and_then(Value::as_i64)
            .unwrap_or(1)
            .max(1),
    )
    .unwrap_or(usize::MAX);
    let limit = match input.get("limit").and_then(Value::as_i64).unwrap_or(2000) {
        n if n <= 0 => READ_DEFAULT_LIMIT,
        n => usize::try_from(n).unwrap_or(usize::MAX),
    };

    let mut out = String::new();
    let mut cur_line: Vec<u8> = Vec::new();
    let mut line_no = 0usize;
    let mut shown = 0usize;
    let mut total = 0usize;
    let mut last_byte: Option<u8> = None;
    let mut collecting = true;

    let mut reader = (&probe[..probe_len]).chain(file);
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let n = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) => return ToolOutput::err(format!("cannot read {p}: {err}")),
        };
        let data = &chunk[..n];
        last_byte = data.last().copied();
        if !collecting {
            total += data.split(|&b| b == b'\n').count() - 1;
            continue;
        }
        let mut pos = 0usize;
        while let Some(rel) = data[pos..].iter().position(|&b| b == b'\n') {
            let nl = pos + rel;
            total += 1;
            line_no += 1;
            if cur_line.is_empty() {
                emit_line(
                    &mut out,
                    line_no,
                    &data[pos..nl],
                    offset,
                    limit,
                    &mut shown,
                    &mut collecting,
                );
            } else {
                let take = (nl - pos).min(LINE_CACHE_BYTES - cur_line.len());
                cur_line.extend_from_slice(&data[pos..pos + take]);
                emit_line(
                    &mut out,
                    line_no,
                    &cur_line,
                    offset,
                    limit,
                    &mut shown,
                    &mut collecting,
                );
                cur_line.clear();
            }
            pos = nl + 1;
            if !collecting {
                total += data[pos..].split(|&b| b == b'\n').count() - 1;
                break;
            }
        }
        if collecting && pos < data.len() && cur_line.len() < LINE_CACHE_BYTES {
            let rem = &data[pos..];
            let take = rem.len().min(LINE_CACHE_BYTES - cur_line.len());
            cur_line.extend_from_slice(&rem[..take]);
        }
    }
    if last_byte.is_some_and(|b| b != b'\n') {
        total += 1;
        if collecting {
            line_no += 1;
            emit_line(
                &mut out,
                line_no,
                &cur_line,
                offset,
                limit,
                &mut shown,
                &mut collecting,
            );
        }
    }

    if total > offset.saturating_sub(1) + shown {
        let last = (offset + shown).saturating_sub(1);
        out.push_str(&format!(
            "[showing lines {offset}-{last} of {total}; continue with offset={}]\n",
            offset + shown
        ));
    }
    if total == 0 {
        out.push_str("[empty file]\n");
    }
    ToolOutput::ok(out)
}

fn emit_line(
    out: &mut String,
    line_no: usize,
    raw: &[u8],
    offset: usize,
    limit: usize,
    shown: &mut usize,
    collecting: &mut bool,
) {
    if !*collecting {
        return;
    }
    if line_no < offset {
        return;
    }
    if *shown >= limit {
        *collecting = false;
        return;
    }
    let mut line = raw;
    while line.last() == Some(&b'\r') {
        line = &line[..line.len() - 1];
    }
    let cut = line.len() > MAX_LINE_BYTES;
    let capped = &line[..line.len().min(LINE_CACHE_BYTES)];
    let lossy = String::from_utf8_lossy(capped);
    let shown_line = if cut {
        cut_utf8(&lossy, MAX_LINE_BYTES)
    } else {
        &lossy
    };
    if *shown > 0 && out.len() + shown_line.len() + 32 > READ_BUDGET {
        *collecting = false;
        return;
    }
    out.push_str(&format!("{line_no: >6}\t{shown_line}"));
    if cut {
        out.push_str("… [line truncated]");
    }
    out.push('\n');
    *shown += 1;
}

fn cut_utf8(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}
