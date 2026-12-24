//! Image files read through the `read` tool: magic-byte sniffing, header
//! dimensions, the 5 MiB cap and the base64 image block the model sees
//! (owner: OIR-68, shapes follow oi `src/media.zig`).

use crate::tools::types::{ImageBlock, ToolOutput};

/// The largest image accepted (decoded bytes), the strictest provider limit.
pub(crate) const MAX_BYTES: u64 = 5 * 1024 * 1024;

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
    fn media_type(self) -> &'static str {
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
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Format::Png)
    } else if data.starts_with(b"\xff\xd8\xff") {
        Some(Format::Jpeg)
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

/// The tool result for an image file: the `[image/... image <path>, <N>
/// bytes, <W>x<H>]` text line plus the base64 image block. Dimensions are
/// omitted when the header is too short to read them.
pub(crate) fn output(p: &str, format: Format, data: &[u8]) -> ToolOutput {
    let dims = dimensions(format, data);
    let dims_text = match dims {
        Some((w, h)) => format!(", {w}x{h}"),
        None => String::new(),
    };
    ToolOutput {
        content: format!(
            "[{} image {}, {} bytes{}]",
            format.media_type(),
            p,
            data.len(),
            dims_text
        ),
        is_error: false,
        change: None,
        images: vec![ImageBlock {
            media_type: format.media_type().to_owned(),
            data: base64(data),
        }],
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

/// Pixel dimensions from the image header, when they can be read.
fn dimensions(format: Format, d: &[u8]) -> Option<(u32, u32)> {
    match format {
        Format::Png => {
            if d.len() < 24 {
                return None;
            }
            Some((be32(&d[16..20]), be32(&d[20..24])))
        }
        Format::Gif => {
            if d.len() < 10 {
                return None;
            }
            Some((u32::from(le16(&d[6..8])), u32::from(le16(&d[8..10]))))
        }
        Format::Jpeg => jpeg_dimensions(d),
        Format::Webp => webp_dimensions(d),
        Format::Bmp => {
            if d.len() < 26 {
                return None;
            }
            if le32(&d[14..18]) == 12 {
                // BITMAPCOREHEADER: two u16 fields
                Some((u32::from(le16(&d[18..20])), u32::from(le16(&d[20..22]))))
            } else {
                let height = i32::from_le_bytes([d[22], d[23], d[24], d[25]]);
                Some((le32(&d[18..22]), height.unsigned_abs()))
            }
        }
    }
}

fn jpeg_dimensions(d: &[u8]) -> Option<(u32, u32)> {
    // Walk the marker segments to the first start-of-frame.
    let mut i = 2usize;
    while i + 4 <= d.len() {
        if d[i] != 0xFF {
            return None;
        }
        let marker = d[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            i += 2;
            continue;
        }
        let len = u32::from(be16(&d[i + 2..i + 4]));
        let sof = (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if sof {
            if i + 9 > d.len() {
                return None;
            }
            return Some((
                u32::from(be16(&d[i + 7..i + 9])),
                u32::from(be16(&d[i + 5..i + 7])),
            ));
        }
        if len < 2 {
            return None;
        }
        i += 2 + len as usize;
    }
    None
}

fn webp_dimensions(d: &[u8]) -> Option<(u32, u32)> {
    if d.len() < 30 {
        return None;
    }
    match &d[12..16] {
        b"VP8X" => {
            let w = 1 + (u32::from(d[24]) | u32::from(d[25]) << 8 | u32::from(d[26]) << 16);
            let h = 1 + (u32::from(d[27]) | u32::from(d[28]) << 8 | u32::from(d[29]) << 16);
            Some((w, h))
        }
        b"VP8 " => Some((
            u32::from(le16(&d[26..28]) & 0x3FFF),
            u32::from(le16(&d[28..30]) & 0x3FFF),
        )),
        b"VP8L" => {
            let b = &d[21..25];
            let w = 1 + (u32::from(b[0]) | u32::from(b[1] & 0x3F) << 8);
            let h =
                1 + (u32::from(b[1] >> 6) | u32::from(b[2]) << 2 | u32::from(b[3] & 0x0F) << 10);
            Some((w, h))
        }
        _ => None,
    }
}

fn be16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn le16(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// Standard base64 with padding (RFC 4648).
fn base64(data: &[u8]) -> String {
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
