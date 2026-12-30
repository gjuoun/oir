//! Image header metadata: dimensions from headers, plus EXIF
//! orientation parsing ported from pi exif-orientation.js (OIR-72).
//! The image crate does not expose stored EXIF orientation (Step 1 probe:
//! an orientation-6 jpeg decodes at its stored dimensions), so the TIFF
//! walk is ours. Orientation 1 means "as stored"; unreadable metadata
//! also yields 1, matching pi.

use super::image::{Format, be16, be32, le16, le32};

/// The stored EXIF orientation (1-8) for jpeg/webp data, else 1.
pub(crate) fn orientation(format: Format, data: &[u8]) -> u8 {
    match format {
        Format::Jpeg => match find_jpeg_tiff_offset(data) {
            Some(start) => read_orientation_from_tiff(data, start),
            None => 1,
        },
        Format::Webp => match find_webp_tiff_offset(data) {
            Some(start) => read_orientation_from_tiff(data, start),
            None => 1,
        },
        _ => 1,
    }
}

fn read_orientation_from_tiff(bytes: &[u8], start: usize) -> u8 {
    let Some(order) = bytes.get(start..start + 2) else {
        return 1;
    };
    let le = order == b"II";
    let read16 = |pos: usize| -> Option<u16> {
        let b = bytes.get(pos..pos + 2)?;
        Some(if le {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        })
    };
    let read32 = |pos: usize| -> Option<u32> {
        let b = bytes.get(pos..pos + 4)?;
        Some(if le {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        })
    };
    let Some(ifd_offset) = read32(start + 4) else {
        return 1;
    };
    let Some(ifd_start) = start.checked_add(ifd_offset as usize) else {
        return 1;
    };
    let Some(entry_count) = read16(ifd_start) else {
        return 1;
    };
    for i in 0..entry_count {
        let Some(entry_pos) = ifd_start
            .checked_add(2)
            .and_then(|v| v.checked_add(i as usize * 12))
        else {
            return 1;
        };
        let Some(tag) = read16(entry_pos) else {
            return 1;
        };
        if tag == 0x0112 {
            return match read16(entry_pos + 8) {
                Some(v @ 1..=8) => u8::try_from(v).unwrap_or(1),
                _ => 1,
            };
        }
    }
    1
}

fn has_exif_header(bytes: &[u8], offset: usize) -> bool {
    bytes.get(offset..offset + 6) == Some(b"Exif\0\0".as_slice())
}

fn find_jpeg_tiff_offset(bytes: &[u8]) -> Option<usize> {
    let mut offset = 2usize;
    while offset + 1 < bytes.len() {
        if bytes[offset] != 0xFF {
            return None;
        }
        let marker = bytes[offset + 1];
        if marker == 0xFF {
            offset += 1;
            continue;
        }
        if marker == 0xE1 {
            let segment_start = offset + 4;
            if has_exif_header(bytes, segment_start) {
                return Some(segment_start + 6);
            }
        }
        let len_bytes = bytes.get(offset + 2..offset + 4)?;
        let len = usize::from(u16::from_be_bytes([len_bytes[0], len_bytes[1]]));
        offset = offset.checked_add(2)?.checked_add(len)?;
    }
    None
}

fn find_webp_tiff_offset(bytes: &[u8]) -> Option<usize> {
    let mut offset = 12usize;
    while offset + 8 <= bytes.len() {
        let chunk_size = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        let data_start = offset + 8;
        if &bytes[offset..offset + 4] == b"EXIF" {
            if data_start.checked_add(chunk_size)? > bytes.len() {
                let _ = chunk_size;
                return None;
            }
            if chunk_size >= 6 && has_exif_header(bytes, data_start) {
                return Some(data_start + 6);
            }
            return Some(data_start);
        }
        offset = data_start
            .checked_add(chunk_size)?
            .checked_add(chunk_size % 2)?;
    }
    None
}

/// Pixel dimensions from the image header, when they can be read.
pub(crate) fn dimensions(format: Format, d: &[u8]) -> Option<(u32, u32)> {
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

/// True when the JPEG headers declare a progressive (SOF2) frame.
pub(crate) fn progressive_jpeg(d: &[u8]) -> bool {
    if d.len() < 4 || d[0] != 0xFF || d[1] != 0xD8 {
        return false;
    }
    let mut i = 2usize;
    while i + 4 <= d.len() {
        if d[i] != 0xFF {
            return false;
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
        if marker == 0xC2 {
            return true;
        }
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            return false;
        }
        if len < 2 {
            return false;
        }
        i = match i.checked_add(2).and_then(|v| v.checked_add(len as usize)) {
            Some(n) => n,
            None => return false,
        };
    }
    false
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
