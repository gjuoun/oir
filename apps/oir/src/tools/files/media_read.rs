//! media_read data half (OIR-108): sniff + process an image file into the
//! block a fresh model request carries. The model call itself lives in
//! the turn loop (kernel/turn/media_read.rs); tools::execute here only
//! loads the image (plus non-image errors) and never calls a model.

use crate::kernel::wire::json::sval;
use std::io::Read;

use serde_json::Value;

use crate::tools::{ToolCtx, ToolOutput};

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
    let p = sval(input, "path");
    if p.is_empty() {
        return ToolOutput::err("path is required");
    }
    let (abs, meta) = match super::path::stat_path(&ctx.cwd, p) {
        Ok(found) => found,
        Err(msg) => return ToolOutput::err(msg),
    };
    if meta.is_dir() {
        return unsupported(p);
    }
    let size = meta.len();
    let (mut file, mut data) = match super::path::open_probe(&abs, p) {
        Ok(found) => found,
        Err(msg) => return ToolOutput::err(msg),
    };
    let Some(format) = super::image::sniff(&data) else {
        return unsupported(p);
    };
    if size > super::image::MAX_RAW_BYTES {
        return omitted_err(p, format, super::image_resize::OmitReason::Resize);
    }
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
