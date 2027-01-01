//! WebP container > VP8L lossless decode (no lossy VP8 decode).

use super::image_rgba::Rgba;

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// True for a complete RIFF WebP carrying a lossy `VP8 ` bitstream.
pub(crate) fn is_lossy(data: &[u8]) -> bool {
    if data.len() < 20 || &data[0..4] != b"RIFF" || &data[8..12] != b"WEBP" {
        return false;
    }
    let riff_size = match usize::try_from(le32(&data[4..8]))
        .ok()
        .and_then(|n| n.checked_add(8))
    {
        Some(n) if n <= data.len() => n,
        _ => return false,
    };
    let mut pos = 12usize;
    while pos + 8 <= riff_size {
        let Some(fourcc) = data.get(pos..pos + 4) else {
            return false;
        };
        let Some(size) = usize::try_from(le32(&data[pos + 4..pos + 8])).ok() else {
            return false;
        };
        let Some(end) = pos.checked_add(8).and_then(|s| s.checked_add(size)) else {
            return false;
        };
        if end > riff_size {
            return false;
        }
        if fourcc == b"VP8L" {
            return false;
        }
        if fourcc == b"VP8 " {
            return size >= 10;
        }
        pos = match end.checked_add(size & 1) {
            Some(n) => n,
            None => return false,
        };
    }
    false
}

pub(crate) fn decode(data: &[u8]) -> Option<Rgba> {
    if data.len() < 20 || &data[0..4] != b"RIFF" || &data[8..12] != b"WEBP" {
        return None;
    }
    let mut pos = 12usize;
    while pos + 8 <= data.len() {
        let fourcc = data.get(pos..pos + 4)?;
        let size = le32(data.get(pos + 4..pos + 8)?) as usize;
        let start = pos + 8;
        let end = start.checked_add(size)?;
        let payload = data.get(start..end)?;
        if fourcc == b"VP8L" {
            return super::image_webp_vp8l::decode(payload);
        }
        pos = end.checked_add(size & 1)?;
    }
    None
}

#[cfg(test)]
#[path = "../../../../tests/unit/tools/files/image_webp_dec_inline_tests.rs"]
mod tests;
