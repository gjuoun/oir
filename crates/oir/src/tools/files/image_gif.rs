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

//! Minimal GIF decoder (first frame, LZW, transparency, interlace).

use super::image_rgba::Rgba;

fn le16(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

fn read_subblocks(data: &[u8], pos: &mut usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let sz = *data.get(*pos)? as usize;
        *pos += 1;
        if sz == 0 {
            return Some(out);
        }
        out.extend_from_slice(data.get(*pos..*pos + sz)?);
        *pos += sz;
    }
}

fn lzw_decode(min_code_size: u8, data: &[u8], expected: usize) -> Option<Vec<u8>> {
    if !(2..=8).contains(&min_code_size) {
        return None;
    }
    let clear = u16::from(min_code_size);
    let clear = 1u16 << clear;
    let end = clear + 1;
    let mut code_size = min_code_size + 1;
    let mut next = end + 1;
    let mut prefix = vec![0u16; 4096];
    let mut suffix = vec![0u8; 4096];
    let mut stack = vec![0u8; 4096];
    let mut out = Vec::with_capacity(expected);
    let mut bitpos = 0usize;
    let total = data.len() * 8;
    let mut prev: Option<u16> = None;
    let mut prev_first = 0u8;
    while out.len() < expected {
        if bitpos + usize::from(code_size) > total {
            break;
        }
        let mut code = 0u16;
        for i in 0..code_size {
            let byte = *data.get(bitpos / 8)?;
            let bit = (byte >> (bitpos % 8)) & 1;
            code |= u16::from(bit) << i;
            bitpos += 1;
        }
        if code == clear {
            code_size = min_code_size + 1;
            next = end + 1;
            prev = None;
            continue;
        }
        if code == end {
            break;
        }
        let in_code = code;
        let extra = if code < next {
            None
        } else if code == next {
            Some(prev?)
        } else {
            return None;
        };
        let mut cur = extra.unwrap_or(code);
        let mut len = 0usize;
        let first = loop {
            if cur >= clear {
                if cur < next && cur > end {
                    *stack.get_mut(len)? = *suffix.get(cur as usize)?;
                    len += 1;
                    if len >= 4096 {
                        return None;
                    }
                    cur = *prefix.get(cur as usize)?;
                    continue;
                }
                return None;
            }
            *stack.get_mut(len)? = cur as u8;
            len += 1;
            break cur as u8;
        };
        let first = if extra.is_some() { prev_first } else { first };
        output_reversed(&mut out, &stack[..len], expected);
        if extra.is_some() {
            if out.len() < expected {
                out.push(prev_first);
            }
        }
        if let Some(p) = prev {
            if next < 4096 {
                *prefix.get_mut(next as usize)? = p;
                *suffix.get_mut(next as usize)? = first;
                next += 1;
                if next == (1u16 << code_size) && code_size < 12 {
                    code_size += 1;
                }
            }
        }
        prev = Some(in_code);
        prev_first = first;
    }
    if out.len() < expected {
        return None;
    }
    Some(out)
}

fn output_reversed(out: &mut Vec<u8>, stack: &[u8], expected: usize) {
    for &b in stack.iter().rev() {
        if out.len() < expected {
            out.push(b);
        }
    }
}

fn color_table(data: &[u8], pos: usize, entries: usize) -> Option<Vec<[u8; 3]>> {
    let mut table = Vec::with_capacity(entries);
    for i in 0..entries {
        let p = pos + i * 3;
        let c = data.get(p..p + 3)?;
        table.push([c[0], c[1], c[2]]);
    }
    Some(table)
}

pub(crate) fn decode(data: &[u8]) -> Option<Rgba> {
    if data.len() < 13 || (!data.starts_with(b"GIF87a") && !data.starts_with(b"GIF89a")) {
        return None;
    }
    let w = u32::from(le16(data.get(6..8)?));
    let h = u32::from(le16(data.get(8..10)?));
    if w == 0 || h == 0 {
        return None;
    }
    let packed = *data.get(10)?;
    let mut pos = 13usize;
    let global = if packed & 0x80 != 0 {
        let entries = 2usize << (packed & 7);
        let table = color_table(data, pos, entries)?;
        pos += entries * 3;
        Some(table)
    } else {
        None
    };
    let mut transparent: Option<u8> = None;
    let mut canvas = Rgba::filled(w, h);
    loop {
        let block = *data.get(pos)?;
        pos += 1;
        match block {
            0x3B => return None,
            0x21 => {
                let label = *data.get(pos)?;
                pos += 1;
                let mut first: Option<Vec<u8>> = None;
                loop {
                    let sz = *data.get(pos)? as usize;
                    pos += 1;
                    if sz == 0 {
                        break;
                    }
                    let body = data.get(pos..pos + sz)?;
                    if label == 0xF9 && first.is_none() {
                        first = Some(body.to_vec());
                    }
                    pos += sz;
                }
                if let Some(g) = first {
                    if g.len() >= 4 && g[0] & 1 != 0 {
                        transparent = g.get(3).copied();
                    }
                }
            }
            0x2C => {
                let desc = data.get(pos..pos + 9)?;
                let left = u32::from(le16(&desc[0..2]));
                let top = u32::from(le16(&desc[2..4]));
                let iw = u32::from(le16(&desc[4..6]));
                let ih = u32::from(le16(&desc[6..8]));
                let flags = desc[8];
                pos += 9;
                if iw == 0 || ih == 0 {
                    return None;
                }
                let palette = if flags & 0x80 != 0 {
                    let entries = 2usize << (flags & 7);
                    let table = color_table(data, pos, entries)?;
                    pos += entries * 3;
                    table
                } else {
                    global.clone()?
                };
                let min_code = *data.get(pos)?;
                pos += 1;
                let compressed = read_subblocks(data, &mut pos)?;
                let expected = iw as usize * ih as usize;
                let indices = lzw_decode(min_code, &compressed, expected)?;
                let mut order = Vec::with_capacity(ih as usize);
                if flags & 0x40 != 0 {
                    for (start, step) in [(0u32, 8u32), (4, 8), (2, 4), (1, 2)] {
                        let mut row = start;
                        while row < ih {
                            order.push(row);
                            row += step;
                        }
                    }
                } else {
                    order.extend(0..ih);
                }
                for (src_row, &row) in order.iter().enumerate() {
                    for col in 0..iw {
                        let idx = usize::from(*indices.get(src_row * iw as usize + col as usize)?);
                        let c = *palette.get(idx)?;
                        let alpha = if transparent == Some(idx as u8) {
                            0
                        } else {
                            255
                        };
                        let (x, y) = (left + col, top + row);
                        if x < w && y < h {
                            let di = (y as usize * w as usize + x as usize) * 4;
                            canvas
                                .px
                                .get_mut(di..di + 4)?
                                .copy_from_slice(&[c[0], c[1], c[2], alpha]);
                        }
                    }
                }
                return Some(canvas);
            }
            _ => return None,
        }
    }
}
