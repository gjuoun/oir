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
    clippy::manual_midpoint,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::too_many_arguments
)]
//! VP8L reverse transforms: predictor, color, subtract-green, color-index.

pub(crate) enum Xform {
    Predictor { bits: u8, data: Vec<u8> },
    Color { bits: u8, data: Vec<u8> },
    SubtractGreen,
    Index { table_size: u16, data: Vec<u8> },
}

fn subsample(size: usize, bits: u8) -> usize {
    (size + (1usize << bits) - 1) >> bits
}

fn avg(a: u8, b: u8) -> u8 {
    ((u16::from(a) + u16::from(b)) / 2) as u8
}

fn clamp_full(a: i16, b: i16, c: i16) -> u8 {
    (a + b - c).clamp(0, 255) as u8
}

fn clamp_half(a: i16, b: i16) -> u8 {
    (a + (a - b) / 2).clamp(0, 255) as u8
}

fn add_pixel(data: &mut [u8], base: usize, pred: &[u8; 4]) {
    for c in 0..4 {
        if let Some(p) = data.get_mut(base + c) {
            *p = p.wrapping_add(pred[c]);
        }
    }
}

fn predict_pixel(data: &mut [u8], p: usize, w: usize, mode: u8) {
    let base = p * 4;
    let (l0, t0, tl0, tr0) = (base - 4, base - w * 4, base - w * 4 - 4, base - w * 4 + 4);
    if mode == 11 {
        let mut left = [0u8; 4];
        let mut top = [0u8; 4];
        let mut el = 0i16;
        let mut et = 0i16;
        for c in 0..4 {
            left[c] = data.get(l0 + c).copied().unwrap_or(0);
            top[c] = data.get(t0 + c).copied().unwrap_or(0);
            let tl = i16::from(data.get(tl0 + c).copied().unwrap_or(0));
            let pred = i16::from(left[c]) + i16::from(top[c]) - tl;
            el += (pred - i16::from(left[c])).abs();
            et += (pred - i16::from(top[c])).abs();
        }
        add_pixel(data, base, if el < et { &left } else { &top });
        return;
    }
    let mut out = [0u8; 4];
    for c in 0..4 {
        let left = data.get(l0 + c).copied().unwrap_or(0);
        let top = data.get(t0 + c).copied().unwrap_or(0);
        let tl = data.get(tl0 + c).copied().unwrap_or(0);
        let tr = data.get(tr0 + c).copied().unwrap_or(0);
        out[c] = match mode {
            0 => {
                if c == 3 {
                    255
                } else {
                    0
                }
            }
            1 => left,
            2 => top,
            3 => tr,
            4 => tl,
            5 => avg(avg(left, tr), top),
            6 => avg(left, tl),
            7 => avg(left, top),
            8 => avg(tl, top),
            9 => avg(top, tr),
            10 => avg(avg(left, tl), avg(top, tr)),
            12 => clamp_full(i16::from(left), i16::from(top), i16::from(tl)),
            13 => clamp_half((i16::from(left) + i16::from(top)) / 2, i16::from(tl)),
            _ => 0,
        };
    }
    add_pixel(data, base, &out);
}

pub(crate) fn apply_predictor(
    data: &mut [u8],
    w: usize,
    h: usize,
    bits: u8,
    pred: &[u8],
) -> Option<()> {
    if w == 0 || h == 0 || data.len() < w * h * 4 {
        return None;
    }
    data[3] = data[3].wrapping_add(255);
    for x in 1..w {
        let base = x * 4;
        let l = base - 4;
        for c in 0..4 {
            data[base + c] = data[base + c].wrapping_add(data[l + c]);
        }
    }
    for y in 1..h {
        let base = y * w * 4;
        let t = base - w * 4;
        for c in 0..4 {
            data[base + c] = data[base + c].wrapping_add(data[t + c]);
        }
    }
    let bw = subsample(w, bits);
    for y in 1..h {
        let row_block = (y >> bits) * bw;
        for bx in 0..bw {
            let block = row_block + bx;
            let mode = *pred.get(block * 4 + 1)?;
            if mode > 13 {
                continue;
            }
            let start = (bx << bits).max(1);
            let end = ((bx + 1) << bits).min(w);
            for x in start..end {
                predict_pixel(data, y * w + x, w, mode);
            }
        }
    }
    Some(())
}

fn color_delta(t: i8, c: i8) -> u32 {
    ((i32::from(t) * i32::from(c)) >> 5) as u32
}

pub(crate) fn apply_color(data: &mut [u8], w: usize, h: usize, bits: u8, tf: &[u8]) -> Option<()> {
    let bw = subsample(w, bits);
    let step = 1usize << bits;
    for y in 0..h {
        let row_block = (y >> bits) * bw;
        for x0 in (0..w).step_by(step) {
            let t = tf.get((row_block + (x0 >> bits)) * 4..(row_block + (x0 >> bits)) * 4 + 3)?;
            let rb = t[0] as i8;
            let gb = t[1] as i8;
            let gr = t[2] as i8;
            let end = (x0 + step).min(w);
            for x in x0..end {
                let base = (y * w + x) * 4;
                let green = data[base + 1] as i8;
                let tr = u32::from(data[base]).wrapping_add(color_delta(gr, green));
                let mut tb = u32::from(data[base + 2]).wrapping_add(color_delta(gb, green));
                tb = tb.wrapping_add(color_delta(rb, tr as i8));
                data[base] = (tr & 0xFF) as u8;
                data[base + 2] = (tb & 0xFF) as u8;
            }
        }
    }
    Some(())
}

pub(crate) fn apply_subtract_green(data: &mut [u8]) {
    for p in data.chunks_exact_mut(4) {
        let g = p[1];
        p[0] = p[0].wrapping_add(g);
        p[2] = p[2].wrapping_add(g);
    }
}

fn table_color(table: &[u8], table_size: u16, idx: usize) -> [u8; 4] {
    if idx < usize::from(table_size) {
        if let Some(c) = table.get(idx * 4..idx * 4 + 4) {
            return [c[0], c[1], c[2], c[3]];
        }
    }
    [0, 0, 0, 0]
}

pub(crate) fn apply_index(
    input: &[u8],
    cur_w: usize,
    h: usize,
    orig_w: usize,
    table_size: u16,
    table: &[u8],
) -> Option<Vec<u8>> {
    let mut out = vec![0u8; orig_w.checked_mul(h)?.checked_mul(4)?];
    if table_size > 16 {
        if cur_w != orig_w || input.len() < cur_w * h * 4 {
            return None;
        }
        for y in 0..h {
            for x in 0..orig_w {
                let idx = usize::from(*input.get((y * cur_w + x) * 4 + 1)?);
                let c = table_color(table, table_size, idx);
                out.get_mut((y * orig_w + x) * 4..(y * orig_w + x) * 4 + 4)?
                    .copy_from_slice(&c);
            }
        }
        return Some(out);
    }
    let (ppb, bits) = if table_size <= 2 {
        (8usize, 1u8)
    } else if table_size <= 4 {
        (4usize, 2u8)
    } else {
        (2usize, 4u8)
    };
    let mask = (1u8 << bits) - 1;
    let packed_w = orig_w.div_ceil(ppb);
    if cur_w != packed_w || input.len() < packed_w * h * 4 {
        return None;
    }
    for y in 0..h {
        for bx in 0..packed_w {
            let packed = *input.get((y * cur_w + bx) * 4 + 1)?;
            for sub in 0..ppb {
                let x = bx * ppb + sub;
                if x >= orig_w {
                    break;
                }
                let idx = usize::from((packed >> (sub as u8 * bits)) & mask);
                let c = table_color(table, table_size, idx);
                let o = (y * orig_w + x) * 4;
                out.get_mut(o..o + 4)?.copy_from_slice(&c);
            }
        }
    }
    Some(out)
}
