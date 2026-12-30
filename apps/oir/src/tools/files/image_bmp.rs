#![allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::chunks_exact_to_as_chunks,
    clippy::collapsible_if,
    clippy::comparison_chain,
    clippy::if_same_then_else,
    clippy::manual_div_ceil,
    clippy::manual_is_multiple_of,
    clippy::manual_midpoint,
    clippy::many_single_char_names,
    clippy::match_same_arms,
    clippy::never_loop,
    clippy::question_mark,
    clippy::similar_names,
    clippy::struct_field_names,
    clippy::too_many_arguments,
    clippy::trivially_copy_pass_by_ref
)]

//! Minimal BMP decoder (core/info headers, 1/4/8/16/24/32-bit, BI_RGB and
//! BI_BITFIELDS).

use super::image_rgba::Rgba;

fn le16(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn mask_channel(pixel: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let bits = mask.count_ones();
    let v = (pixel & mask) >> shift;
    if bits >= 8 {
        (v >> (bits - 8)) as u8
    } else {
        ((v * 255) / ((1u32 << bits) - 1)) as u8
    }
}

pub(crate) fn decode(data: &[u8]) -> Option<Rgba> {
    if data.len() < 26 || &data[..2] != b"BM" {
        return None;
    }
    let pixel_offset = le32(data.get(10..14)?) as usize;
    let dib = le32(data.get(14..18)?);
    let (w, h, bpp, top_down, comp, palette_at, palette_entry) = if dib == 12 {
        let w = u32::from(le16(data.get(18..20)?));
        let h = u32::from(le16(data.get(20..22)?));
        let bpp = u32::from(le16(data.get(24..26)?));
        (w, h, bpp, false, 0u32, 26usize, 3usize)
    } else if (40..=124).contains(&dib) {
        let w = le32(data.get(18..22)?);
        let raw_h = i32::from_le_bytes([data[22], data[23], data[24], data[25]]);
        let bpp = u32::from(le16(data.get(28..30)?));
        let comp = le32(data.get(30..34)?);
        let entry = 4usize;
        let pal_at = 14usize.checked_add(dib as usize)?;
        (w, raw_h.unsigned_abs(), bpp, raw_h < 0, comp, pal_at, entry)
    } else {
        return None;
    };
    if w == 0 || h == 0 || !matches!(bpp, 1 | 4 | 8 | 16 | 24 | 32) {
        return None;
    }
    let (mut rm, mut gm, mut bm, am) = match (bpp, comp) {
        (16, 0) => (0x7C00u32, 0x03E0, 0x001F, 0),
        (32, 0) => (0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0),
        (16 | 32, 3) => {
            let m = if dib >= 52 { 54 } else { 14 + 40 };
            let r = le32(data.get(m..m + 4)?);
            let g = le32(data.get(m + 4..m + 8)?);
            let b = le32(data.get(m + 8..m + 12)?);
            let a = if dib >= 56 {
                le32(data.get(m + 12..m + 16)?)
            } else {
                0
            };
            (r, g, b, a)
        }
        _ => (0, 0, 0, 0),
    };
    if comp != 0 && comp != 3 {
        return None;
    }
    if bpp == 16 && rm == 0 {
        (rm, gm, bm) = (0x7C00, 0x03E0, 0x001F);
    }
    if bpp == 32 && rm == 0 {
        (rm, gm, bm) = (0x00FF_0000, 0x0000_FF00, 0x0000_00FF);
    }
    let palette_len = if bpp <= 8 {
        let entries = if dib == 12 {
            1usize << bpp
        } else {
            let used = le32(data.get(46..50)?) as usize;
            if used == 0 || used > (1usize << bpp) {
                1usize << bpp
            } else {
                used
            }
        };
        let _ = palette_entry;
        entries.min(256)
    } else {
        0
    };
    let mut palette = Vec::new();
    if bpp <= 8 {
        let entry = palette_entry;
        for i in 0..palette_len {
            let p = palette_at + i * entry;
            let b = *data.get(p)?;
            let g = *data.get(p + 1)?;
            let r = *data.get(p + 2)?;
            palette.push([r, g, b]);
        }
    }
    let stride = (((w as usize) * (bpp as usize) + 31) / 32) * 4;
    let mut out = Rgba::filled(w, h);
    for y in 0..h as usize {
        let src_y = if top_down { y } else { h as usize - 1 - y };
        let row_start = pixel_offset.checked_add(src_y.checked_mul(stride)?)?;
        let row = data.get(row_start..row_start + stride)?;
        for x in 0..w as usize {
            let px = match bpp {
                1 | 4 | 8 => {
                    let bit = x * bpp as usize;
                    let byte = *row.get(bit / 8)?;
                    let shift = 8 - bpp as usize - (bit % 8);
                    let idx = (usize::from(byte) >> shift) & ((1usize << bpp) - 1);
                    let c = *palette.get(idx)?;
                    [c[0], c[1], c[2], 255]
                }
                16 => {
                    let v = u32::from(le16(row.get(x * 2..x * 2 + 2)?));
                    [
                        mask_channel(v, rm),
                        mask_channel(v, gm),
                        mask_channel(v, bm),
                        if am != 0 { mask_channel(v, am) } else { 255 },
                    ]
                }
                24 => {
                    let p = row.get(x * 3..x * 3 + 3)?;
                    [p[2], p[1], p[0], 255]
                }
                _ => {
                    let v = le32(row.get(x * 4..x * 4 + 4)?);
                    [
                        mask_channel(v, rm),
                        mask_channel(v, gm),
                        mask_channel(v, bm),
                        if am != 0 { mask_channel(v, am) } else { 255 },
                    ]
                }
            };
            let di = (y * w as usize + x) * 4;
            out.px.get_mut(di..di + 4)?.copy_from_slice(&px);
        }
    }
    Some(out)
}
