#![allow(
    clippy::bool_to_int_with_if,
    clippy::cast_possible_wrap,
    clippy::chunks_exact_to_as_chunks,
    clippy::collapsible_if,
    clippy::needless_range_loop,
    clippy::option_option,
    clippy::trivially_copy_pass_by_ref
)]
#![allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::manual_div_ceil,
    clippy::many_single_char_names,
    clippy::similar_names
)]
//! VP8L lossless WebP decoder (color cache, LZ77, transforms).

use super::image_rgba::Rgba;
use super::image_webp_bits::Bits;
use super::image_webp_dist::plane_distance;
use super::image_webp_huff::{Huff, read_huffman_code};
use super::image_webp_xform::{
    Xform, apply_color, apply_index, apply_predictor, apply_subtract_green,
};

const ALPHABET: [usize; 5] = [280, 256, 256, 256, 40];

fn subsample(size: u16, bits: u8) -> u16 {
    ((u32::from(size) + (1u32 << bits) - 1) >> bits) as u16
}

struct Cache {
    bits: u8,
    table: Vec<[u8; 4]>,
}

impl Cache {
    fn new(bits: u8) -> Self {
        Self {
            bits,
            table: vec![[0; 4]; 1 << bits],
        }
    }

    fn insert(&mut self, c: [u8; 4]) {
        let v = (u32::from(c[0]) << 16)
            | (u32::from(c[1]) << 8)
            | u32::from(c[2])
            | (u32::from(c[3]) << 24);
        let idx = (0x1E35_A7BDu32.wrapping_mul(v)) >> (32 - self.bits);
        if let Some(slot) = self.table.get_mut(idx as usize) {
            *slot = c;
        }
    }

    fn get(&self, idx: usize) -> Option<[u8; 4]> {
        self.table.get(idx).copied()
    }
}

struct HuffInfo {
    groups: Vec<Vec<Huff>>,
    meta_bits: u8,
    meta_x: u16,
    meta: Vec<u16>,
}

fn read_cache_bits(br: &mut Bits<'_>) -> Option<Option<u8>> {
    if br.read_bit()? == 1 {
        let bits = br.read_bits(4)? as u8;
        if !(1..=11).contains(&bits) {
            return None;
        }
        Some(Some(bits))
    } else {
        Some(None)
    }
}

fn read_huffman_codes(
    br: &mut Bits<'_>,
    read_meta: bool,
    xsize: u16,
    ysize: u16,
    cache_bits: Option<u8>,
) -> Option<HuffInfo> {
    let mut num_groups = 1usize;
    let mut meta_bits = 0u8;
    let mut meta_x = 1u16;
    let mut meta = Vec::new();
    if read_meta && br.read_bit()? == 1 {
        meta_bits = br.read_bits(3)? as u8 + 2;
        meta_x = subsample(xsize, meta_bits);
        let meta_y = subsample(ysize, meta_bits);
        let data = decode_image_stream(br, meta_x, meta_y, false)?;
        let mut max_code = 0u32;
        for p in data.chunks_exact(4) {
            let code = (u16::from(p[0]) << 8) | u16::from(p[1]);
            max_code = max_code.max(u32::from(code));
            meta.push(code);
        }
        num_groups = max_code as usize + 1;
        if num_groups > 4096 {
            return None;
        }
    }
    let mut groups = Vec::with_capacity(num_groups);
    for _ in 0..num_groups {
        let mut group = Vec::with_capacity(5);
        for (j, &base) in ALPHABET.iter().enumerate() {
            let mut alphabet = base;
            if j == 0 {
                if let Some(bits) = cache_bits {
                    alphabet += 1 << bits;
                }
            }
            group.push(read_huffman_code(br, alphabet)?);
        }
        groups.push(group);
    }
    Some(HuffInfo {
        groups,
        meta_bits,
        meta_x,
        meta,
    })
}

fn copy_distance(br: &mut Bits<'_>, prefix: u16) -> Option<usize> {
    if prefix < 4 {
        return Some(usize::from(prefix) + 1);
    }
    let extra = u8::try_from((prefix - 2) >> 1).ok()?;
    let offset = (2 + (usize::from(prefix) & 1)) << extra;
    let bits = br.peek(extra)? as usize;
    br.consume(extra);
    Some(offset + bits + 1)
}

fn decode_image_data(
    br: &mut Bits<'_>,
    w: u16,
    h: u16,
    info: &HuffInfo,
    cache_bits: Option<u8>,
) -> Option<Vec<u8>> {
    let width = usize::from(w);
    let num_values = width.checked_mul(usize::from(h))?;
    let mut out = vec![0u8; num_values.checked_mul(4)?];
    let mut cache = cache_bits.map(Cache::new);
    let mut index = 0usize;
    while index < num_values {
        let group_idx = if info.meta_bits == 0 {
            0
        } else {
            let x = index % width;
            let y = index / width;
            let pos = (y >> info.meta_bits) * usize::from(info.meta_x) + (x >> info.meta_bits);
            usize::from(*info.meta.get(pos)?)
        };
        let g = info.groups.get(group_idx)?;
        let code = g.first()?.decode(br)?;
        if code < 256 {
            let pixel = [
                g.get(1)?.decode(br)? as u8,
                code as u8,
                g.get(2)?.decode(br)? as u8,
                g.get(3)?.decode(br)? as u8,
            ];
            out.get_mut(index * 4..index * 4 + 4)?
                .copy_from_slice(&pixel);
            if let Some(c) = cache.as_mut() {
                c.insert(pixel);
            }
            index += 1;
        } else if code < 280 {
            let length = copy_distance(br, code - 256)?;
            let dist_symbol = g.get(4)?.decode(br)?;
            let dist_plane = copy_distance(br, dist_symbol)?;
            let dist = plane_distance(width, dist_plane)?;
            if index < dist || num_values - index < length {
                return None;
            }
            for i in 0..length {
                let src = (index + i - dist) * 4;
                let dst = (index + i) * 4;
                let pixel: [u8; 4] = out.get(src..src + 4)?.try_into().ok()?;
                out.get_mut(dst..dst + 4)?.copy_from_slice(&pixel);
                if let Some(c) = cache.as_mut() {
                    c.insert(pixel);
                }
            }
            index += length;
        } else {
            let cache = cache.as_ref()?;
            let pixel = cache.get(usize::from(code - 280))?;
            out.get_mut(index * 4..index * 4 + 4)?
                .copy_from_slice(&pixel);
            index += 1;
        }
    }
    Some(out)
}

fn decode_image_stream(
    br: &mut Bits<'_>,
    xsize: u16,
    ysize: u16,
    is_argb: bool,
) -> Option<Vec<u8>> {
    let cache_bits = read_cache_bits(br)?;
    let info = read_huffman_codes(br, is_argb, xsize, ysize, cache_bits)?;
    decode_image_data(br, xsize, ysize, &info, cache_bits)
}

pub(crate) fn decode(payload: &[u8]) -> Option<Rgba> {
    let mut br = Bits::new(payload);
    if br.read_bits(8)? != 0x2F {
        return None;
    }
    let width = br.read_bits(14)? as u16 + 1;
    let height = br.read_bits(14)? as u16 + 1;
    let _alpha_used = br.read_bit()?;
    if br.read_bits(3)? != 0 {
        return None;
    }
    let mut xsize = width;
    let mut transforms: Vec<Xform> = Vec::new();
    let mut seen = [false; 4];
    while br.read_bit()? == 1 {
        let kind = br.read_bits(2)? as u8;
        if *seen.get(kind as usize)? {
            return None;
        }
        *seen.get_mut(kind as usize)? = true;
        match kind {
            0 => {
                let bits = br.read_bits(3)? as u8 + 2;
                let bw = subsample(xsize, bits);
                let bh = subsample(height, bits);
                let data = decode_image_stream(&mut br, bw, bh, false)?;
                transforms.push(Xform::Predictor { bits, data });
            }
            1 => {
                let bits = br.read_bits(3)? as u8 + 2;
                let bw = subsample(xsize, bits);
                let bh = subsample(height, bits);
                let data = decode_image_stream(&mut br, bw, bh, false)?;
                transforms.push(Xform::Color { bits, data });
            }
            2 => transforms.push(Xform::SubtractGreen),
            3 => {
                let table_size = br.read_bits(8)? as u16 + 1;
                let mut data = decode_image_stream(&mut br, table_size, 1, false)?;
                for i in 4..data.len() {
                    data[i] = data[i].wrapping_add(data[i - 4]);
                }
                let bits = if table_size <= 2 {
                    3
                } else if table_size <= 4 {
                    2
                } else if table_size <= 16 {
                    1
                } else {
                    0
                };
                xsize = subsample(xsize, bits);
                transforms.push(Xform::Index { table_size, data });
            }
            _ => return None,
        }
    }
    let mut buf = decode_image_stream(&mut br, xsize, height, true)?;
    let mut cur_w = usize::from(xsize);
    let h = usize::from(height);
    for xf in transforms.iter().rev() {
        match xf {
            Xform::Predictor { bits, data } => {
                apply_predictor(&mut buf, cur_w, h, *bits, data)?;
            }
            Xform::Color { bits, data } => {
                apply_color(&mut buf, cur_w, h, *bits, data)?;
            }
            Xform::SubtractGreen => apply_subtract_green(&mut buf),
            Xform::Index { table_size, data } => {
                let new_buf = apply_index(&buf, cur_w, h, usize::from(width), *table_size, data)?;
                buf = new_buf;
                cur_w = usize::from(width);
            }
        }
    }
    if cur_w != usize::from(width) {
        return None;
    }
    Rgba::new(u32::from(width), u32::from(height), buf)
}
