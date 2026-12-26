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

//! Minimal PNG decoder (all color types, bit depths, filters and Adam7).

use super::image_rgba::Rgba;

const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const ADAM7: [(u32, u32, u32, u32); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (a, b, c) = (i16::from(a), i16::from(b), i16::from(c));
    let p = a + b - c;
    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

fn unfilter(ft: u8, prev: &[u8], src: &[u8], bpp: usize, out: &mut [u8]) -> Option<()> {
    for i in 0..src.len() {
        let x = *src.get(i)?;
        let a = if i >= bpp { *out.get(i - bpp)? } else { 0 };
        let b = *prev.get(i)?;
        let c = if i >= bpp { *prev.get(i - bpp)? } else { 0 };
        out[i] = match ft {
            0 => x,
            1 => x.wrapping_add(a),
            2 => x.wrapping_add(b),
            3 => x.wrapping_add(((u16::from(a) + u16::from(b)) / 2) as u8),
            4 => x.wrapping_add(paeth(a, b, c)),
            _ => return None,
        };
    }
    Some(())
}

fn raw_sample(row: &[u8], idx: usize, depth: u8) -> Option<u16> {
    match depth {
        16 => {
            let i = idx.checked_mul(2)?;
            Some(u16::from_be_bytes([*row.get(i)?, *row.get(i + 1)?]))
        }
        8 => Some(u16::from(*row.get(idx)?)),
        _ => {
            let bit = idx.checked_mul(usize::from(depth))?;
            let byte = *row.get(bit / 8)?;
            let shift = 8 - usize::from(depth) - (bit % 8);
            let mask = (1u16 << depth) - 1;
            Some((u16::from(byte) >> shift) & mask)
        }
    }
}

fn to8(v: u16, depth: u8) -> u8 {
    match depth {
        16 => (v >> 8) as u8,
        8 => v as u8,
        _ => {
            let max = (1u32 << depth) - 1;
            ((u32::from(v) * 255 + max / 2) / max) as u8
        }
    }
}

fn expand(row: &[u8], x: usize, ct: u8, depth: u8, ch: usize) -> Option<[u8; 4]> {
    let base = x * ch;
    match ct {
        0 => {
            let g = raw_sample(row, base, depth)?;
            Some([to8(g, depth), to8(g, depth), to8(g, depth), 255])
        }
        2 => Some([
            to8(raw_sample(row, base, depth)?, depth),
            to8(raw_sample(row, base + 1, depth)?, depth),
            to8(raw_sample(row, base + 2, depth)?, depth),
            255,
        ]),
        4 => {
            let g = to8(raw_sample(row, base, depth)?, depth);
            let a = to8(raw_sample(row, base + 1, depth)?, depth);
            Some([g, g, g, a])
        }
        6 => Some([
            to8(raw_sample(row, base, depth)?, depth),
            to8(raw_sample(row, base + 1, depth)?, depth),
            to8(raw_sample(row, base + 2, depth)?, depth),
            to8(raw_sample(row, base + 3, depth)?, depth),
        ]),
        _ => None,
    }
}

pub(crate) fn decode(data: &[u8]) -> Option<Rgba> {
    if !data.starts_with(&SIG) {
        return None;
    }
    let mut pos = 8usize;
    let (mut w, mut h, mut depth, mut ct, mut ilace) = (0u32, 0u32, 0u8, 0u8, 0u8);
    let mut palette: Vec<u8> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    let mut saw_ihdr = false;
    while pos + 12 <= data.len() {
        let len = be32(data.get(pos..pos + 4)?) as usize;
        let typ = data.get(pos + 4..pos + 8)?;
        let start = pos + 8;
        let end = start.checked_add(len)?;
        let body = data.get(start..end)?;
        if data.get(end..end + 4).is_none() {
            return None;
        }
        match typ {
            b"IHDR" => {
                if len != 13 {
                    return None;
                }
                w = be32(body.get(0..4)?);
                h = be32(body.get(4..8)?);
                depth = *body.get(8)?;
                ct = *body.get(9)?;
                ilace = *body.get(12)?;
                if body[10] != 0 || body[11] != 0 || ilace > 1 || w == 0 || h == 0 {
                    return None;
                }
                saw_ihdr = true;
            }
            b"PLTE" => palette = body.to_vec(),
            b"tRNS" => trns = body.to_vec(),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        pos = end + 4;
    }
    let channels = match ct {
        0 => 1,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => return None,
    };
    let valid = match ct {
        0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
        2 => matches!(depth, 8 | 16),
        3 => matches!(depth, 1 | 2 | 4 | 8),
        4 | 6 => matches!(depth, 8 | 16),
        _ => false,
    };
    if !saw_ihdr || !valid || idat.is_empty() {
        return None;
    }
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&idat).ok()?;
    let bpp = ((usize::from(depth) * channels) + 7) / 8;
    let mut out = Rgba::filled(w, h);
    let mut off = 0usize;
    let passes: &[(u32, u32, u32, u32)] = if ilace == 1 { &ADAM7 } else { &[(0, 0, 1, 1)] };
    for &(x0, y0, dx, dy) in passes {
        if w <= x0 || h <= y0 {
            continue;
        }
        let pw = (w - x0 + dx - 1) / dx;
        let ph = (h - y0 + dy - 1) / dy;
        let row_bytes = ((pw as usize * usize::from(depth) * channels) + 7) / 8;
        let mut prev = vec![0u8; row_bytes];
        for row in 0..ph {
            let ft = *raw.get(off)?;
            off += 1;
            let src = raw.get(off..off + row_bytes)?;
            off += row_bytes;
            let mut cur = vec![0u8; row_bytes];
            unfilter(ft, &prev, src, bpp.max(1), &mut cur)?;
            for col in 0..pw {
                let sx = x0 + col * dx;
                let sy = y0 + row * dy;
                let mut px = if ct == 3 {
                    let idx = usize::from(raw_sample(&cur, col as usize, depth)?);
                    let p = palette.get(idx * 3..idx * 3 + 3)?;
                    [p[0], p[1], p[2], *trns.get(idx).unwrap_or(&255)]
                } else {
                    expand(&cur, col as usize, ct, depth, channels)?
                };
                if ct == 0 && trns.len() >= 2 {
                    let v = raw_sample(&cur, col as usize, depth)?;
                    if v == u16::from_be_bytes([trns[0], trns[1]]) {
                        px[3] = 0;
                    }
                } else if ct == 2 && trns.len() >= 6 {
                    let b = col as usize * 3;
                    let (r, g, bl) = (
                        raw_sample(&cur, b, depth)?,
                        raw_sample(&cur, b + 1, depth)?,
                        raw_sample(&cur, b + 2, depth)?,
                    );
                    if (r, g, bl)
                        == (
                            u16::from_be_bytes([trns[0], trns[1]]),
                            u16::from_be_bytes([trns[2], trns[3]]),
                            u16::from_be_bytes([trns[4], trns[5]]),
                        )
                    {
                        px[3] = 0;
                    }
                }
                let di = ((sy as usize * w as usize) + sx as usize) * 4;
                out.px.get_mut(di..di + 4)?.copy_from_slice(&px);
            }
            prev = cur;
        }
    }
    Some(out)
}
