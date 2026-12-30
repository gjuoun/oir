//! media_read data half (OIR-108): sniff + process an image file into the
//! block a fresh model request carries. The model call itself lives in
//! the turn loop (kernel/turn/media_read.rs); tools::execute here only
//! loads the image (plus non-image errors) and never calls a model.

use std::fs::File;
use std::io::Read;

use serde_json::Value;

use super::path::resolve_path;
use crate::tools::{ToolCtx, ToolOutput};

const BINARY_PROBE: usize = 8192;

fn unsupported(p: &str) -> ToolOutput {
    ToolOutput::err(format!(
        "{p}: unsupported media type \u{2014} media_read supports images only (png, jpeg, gif, webp, bmp)"
    ))
}

fn omitted_err(
    p: &str,
    format: super::image::Format,
    reason: super::image_resize::OmitReason,
) -> ToolOutput {
    let out = super::image::omitted(p, format, reason);
    ToolOutput::err(out.content)
}

/// Loads the image at \`path\`: sniff magic bytes, run the shared resize
/// pipeline, and return the summary plus the image block. Non-images and
/// unprocessable images come back as error outputs.
pub(crate) fn media_read(input: &Value, ctx: &ToolCtx) -> ToolOutput {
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
        return unsupported(p);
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
    let Some(format) = super::image::sniff(&probe[..probe_len]) else {
        return unsupported(p);
    };
    if size > super::image::MAX_RAW_BYTES {
        return omitted_err(p, format, super::image_resize::OmitReason::Resize);
    }
    let mut data = probe[..probe_len].to_vec();
    if file.read_to_end(&mut data).is_err() {
        return ToolOutput::err(format!("cannot read {p}"));
    }
    match super::image_resize::process(format, &data) {
        super::image_resize::Outcome::Send {
            media_type,
            data: bytes,
            displayed,
            hints,
        } => {
            let (w, h) = displayed;
            let mut content = format!("[{media_type} image {p}, {} bytes, {w}x{h}]", bytes.len());
            for hint in &hints {
                content.push('\n');
                content.push_str(hint);
            }
            let mut out = ToolOutput::ok(content);
            out.images = vec![crate::tools::ImageBlock {
                media_type: media_type.to_owned(),
                data: super::image::base64(&bytes),
            }];
            out
        }
        super::image_resize::Outcome::Omit { reason } => omitted_err(p, format, reason),
    }
}
