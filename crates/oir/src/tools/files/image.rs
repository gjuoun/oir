//! Image files read through the `read` tool: magic-byte sniffing, header
//! dimensions and the base64 image block the model sees
//! (owner: OIR-68; processing in image_resize, OIR-72).

use crate::tools::types::{ImageBlock, ToolOutput};

/// pi resize limits (OIR-72): the sent image must fit 2000x2000 with a
/// base64 body strictly below 4.5 MiB (headroom under provider caps).
#[cfg(feature = "image")]
pub(crate) const MAX_BASE64_BYTES: usize = 4 * 1024 * 1024 + 512 * 1024;
#[cfg(feature = "image")]
pub(crate) const MAX_W: u32 = 2000;
#[cfg(feature = "image")]
pub(crate) const MAX_H: u32 = 2000;
#[cfg(feature = "image")]
pub(crate) const JPEG_QUALITY: u8 = 80;
/// Loose pre-read guards (OIR-72 answers): beyond these the image is
/// omitted as text without reading or decoding it.
pub(crate) const MAX_RAW_BYTES: u64 = 32 * 1024 * 1024;
#[cfg(feature = "image")]
pub(crate) const MAX_PIXELS: u64 = 40_000_000;

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// A sniffed image format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Png,
    Jpeg,
    Gif,
    Webp,
    Bmp,
}

impl Format {
    pub(crate) fn media_type(self) -> &'static str {
        match self {
            Format::Png => "image/png",
            Format::Jpeg => "image/jpeg",
            Format::Gif => "image/gif",
            Format::Webp => "image/webp",
            Format::Bmp => "image/bmp",
        }
    }
}

/// The image format by magic bytes (png, jpeg, gif, webp, bmp), or `None`
/// when the data is not a supported image. BMP also validates its header
/// fields so plain text starting with "BM" stays text.
pub(crate) fn sniff(data: &[u8]) -> Option<Format> {
    if data.starts_with(b"\xff\xd8\xff") {
        // pi mime.js: a 0xF7 marker byte after SOI is not a supported jpeg.
        if data.get(3) == Some(&0xF7) {
            None
        } else {
            Some(Format::Jpeg)
        }
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        if is_png(data) && !is_animated_png(data) {
            Some(Format::Png)
        } else {
            None
        }
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some(Format::Gif)
    } else if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        Some(Format::Webp)
    } else if data.starts_with(b"BM") && is_bmp(data) {
        Some(Format::Bmp)
    } else {
        None
    }
}

/// pi isPng: a well-formed IHDR length/type right after the signature.
fn is_png(d: &[u8]) -> bool {
    d.len() >= 16 && be32(&d[8..12]) == 13 && &d[12..16] == b"IHDR"
}

/// pi isAnimatedPng: an acTL chunk before the first IDAT chunk. The
/// walk is bounded by the slice the caller already read (the sniff probe).
fn is_animated_png(d: &[u8]) -> bool {
    let mut offset = 8usize;
    while offset + 8 <= d.len() {
        let chunk_len = be32(&d[offset..offset + 4]) as usize;
        let chunk_type = &d[offset + 4..offset + 8];
        if chunk_type == b"acTL" {
            return true;
        }
        if chunk_type == b"IDAT" {
            return false;
        }
        let next = offset
            .checked_add(8)
            .and_then(|v| v.checked_add(chunk_len))
            .and_then(|v| v.checked_add(4));
        match next {
            Some(n) if n > offset && n <= d.len() => offset = n,
            _ => return false,
        }
    }
    false
}

/// The text-only tool result when an image is omitted (pi wording).
pub(crate) fn omitted(
    _p: &str,
    format: Format,
    reason: super::image_resize::OmitReason,
) -> ToolOutput {
    ToolOutput {
        content: format!(
            "Read image file [{}]\n{}",
            format.media_type(),
            reason.line()
        ),
        is_error: false,
        change: None,
        images: Vec::new(),
    }
}

/// The tool result for a sniffed image: process it pi-style (OIR-72) and
/// send the first line describing the sent image, plus any hint lines,
/// with the single base64 image block. Omitted images are text-only.
pub(crate) fn output(p: &str, format: Format, data: &[u8]) -> ToolOutput {
    match super::image_resize::process(format, data) {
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
            ToolOutput {
                content,
                is_error: false,
                change: None,
                images: vec![ImageBlock {
                    media_type: media_type.to_owned(),
                    data: base64(&bytes),
                }],
            }
        }
        super::image_resize::Outcome::Omit { reason } => omitted(p, format, reason),
    }
}

fn is_bmp(d: &[u8]) -> bool {
    if d.len() < 30 {
        return false;
    }
    let file_size = le32(&d[2..6]);
    let pixel_offset = le32(&d[10..14]);
    let dib = le32(&d[14..18]);
    if file_size != 0 && file_size < 26 {
        return false;
    }
    if dib != 12 && !(40..=124).contains(&dib) {
        return false;
    }
    if pixel_offset < 14 + dib {
        return false;
    }
    if file_size != 0 && pixel_offset >= file_size {
        return false;
    }
    let planes = if dib == 12 {
        le16(&d[22..24])
    } else {
        le16(&d[26..28])
    };
    let bpp = if dib == 12 {
        le16(&d[24..26])
    } else {
        le16(&d[28..30])
    };
    planes == 1 && matches!(bpp, 1 | 4 | 8 | 16 | 24 | 32)
}

#[cfg(feature = "image")]
pub(crate) fn be16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

pub(crate) fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

pub(crate) fn le16(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

pub(crate) fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// Standard base64 with padding (RFC 4648).
pub(crate) fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let mut n = u32::from(chunk[0]) << 16;
        if let Some(b) = chunk.get(1) {
            n |= u32::from(*b) << 8;
        }
        if let Some(b) = chunk.get(2) {
            n |= u32::from(*b);
        }
        out.push(char::from(B64_ALPHABET[(n >> 18) as usize]));
        out.push(char::from(B64_ALPHABET[((n >> 12) & 63) as usize]));
        let one = if chunk.len() > 1 {
            char::from(B64_ALPHABET[((n >> 6) & 63) as usize])
        } else {
            '='
        };
        let two = if chunk.len() > 2 {
            char::from(B64_ALPHABET[(n & 63) as usize])
        } else {
            '='
        };
        out.push(one);
        out.push(two);
    }
    out
}
