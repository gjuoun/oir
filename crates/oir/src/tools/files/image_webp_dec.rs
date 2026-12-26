#![allow(
    clippy::bool_to_int_with_if,
    clippy::cast_possible_wrap,
    clippy::chunks_exact_to_as_chunks,
    clippy::collapsible_if,
    clippy::needless_range_loop,
    clippy::option_option,
    clippy::trivially_copy_pass_by_ref
)]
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
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    #[allow(clippy::many_single_char_names)]
    fn webp_lossless_roundtrip_pattern_and_alpha() {
        let (w, h) = (37u32, 23u32);
        let mut img = image::RgbaImage::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let r = u8::try_from((x * 7 + y * 3) % 256).unwrap_or(0);
                let g = u8::try_from((x * 2 + y * 11) % 256).unwrap_or(0);
                let b = u8::try_from((x * x + y * 5) % 256).unwrap_or(0);
                let a = if (x + y) % 5 == 0 { 128 } else { 255 };
                img.put_pixel(x, y, image::Rgba([r, g, b, a]));
            }
        }
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(img.clone())
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::WebP)
            .unwrap();
        let decoded = decode(&bytes).expect("decode webp");
        assert_eq!(decoded.dimensions(), (w, h));
        assert_eq!(decoded.px, img.into_raw());
    }
}
