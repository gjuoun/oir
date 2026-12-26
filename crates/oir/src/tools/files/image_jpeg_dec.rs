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

//! Minimal baseline JPEG decoder (SOF0/SOF1, single interleaved scan).

use super::image_jpeg_bits::{Bits, Huff};
use super::image_jpeg_parse::{
    Comp, ScanComp, be16, parse_dht, parse_dqt, parse_sof, parse_sos, segment,
};
use super::image_jpeg_tables::{ZIGZAG, dct_basis};
use super::image_rgba::Rgba;

fn decode_block(
    br: &mut Bits<'_>,
    comp: &mut Comp,
    bx: usize,
    by: usize,
    dc: &Huff,
    ac: &Huff,
    q: &[u16; 64],
    pred: &mut i32,
    basis: &[f64; 64],
) -> Option<()> {
    let mut block = [0i32; 64];
    let size = dc.decode(br)?;
    *pred += br.receive(size)?;
    block[0] = *pred * i32::from(q[0]);
    let mut k = 1usize;
    while k < 64 {
        let sym = ac.decode(br)?;
        let run = usize::from(sym >> 4);
        let sz = sym & 15;
        if sz == 0 {
            if run == 15 {
                k += 16;
                continue;
            }
            break;
        }
        k += run;
        if k >= 64 {
            return None;
        }
        let val = br.receive(sz)?;
        block[ZIGZAG[k] as usize] = val * i32::from(q[k]);
        k += 1;
    }
    let mut tmp = [0f64; 64];
    for v in 0..8 {
        for x in 0..8 {
            let mut s = 0.0;
            for u in 0..8 {
                s += f64::from(block[v * 8 + u]) * basis[u * 8 + x];
            }
            tmp[v * 8 + x] = s;
        }
    }
    for y in 0..8 {
        for x in 0..8 {
            let mut s = 0.0;
            for v in 0..8 {
                s += tmp[v * 8 + x] * basis[v * 8 + y];
            }
            let byte = (s + 128.0).round().clamp(0.0, 255.0) as u8;
            let idx = (by + y) * comp.stride + (bx + x);
            if let Some(p) = comp.plane.get_mut(idx) {
                *p = byte;
            }
        }
    }
    Some(())
}

fn finish(comps: &[Comp], w: u32, h: u32) -> Option<Rgba> {
    if comps.len() != 1 && comps.len() != 3 {
        return None;
    }
    let mut out = Rgba::filled(w, h);
    let max_h = comps.iter().map(|c| c.h).max()?;
    let max_v = comps.iter().map(|c| c.v).max()?;
    for y in 0..h {
        for x in 0..w {
            let mut vals = [0u8; 4];
            for (i, c) in comps.iter().enumerate() {
                let sx = (x as usize * c.h as usize) / max_h as usize;
                let sy = (y as usize * c.v as usize) / max_v as usize;
                vals[i] = *c.plane.get(sy * c.stride + sx)?;
            }
            let px = if comps.len() == 1 {
                [vals[0], vals[0], vals[0], 255]
            } else {
                let yy = f64::from(vals[0]);
                let cb = f64::from(vals[1]) - 128.0;
                let cr = f64::from(vals[2]) - 128.0;
                [
                    (yy + 1.402 * cr).round().clamp(0.0, 255.0) as u8,
                    (yy - 0.344_136 * cb - 0.714_136 * cr)
                        .round()
                        .clamp(0.0, 255.0) as u8,
                    (yy + 1.772 * cb).round().clamp(0.0, 255.0) as u8,
                    255,
                ]
            };
            let di = (y as usize * w as usize + x as usize) * 4;
            out.px.get_mut(di..di + 4)?.copy_from_slice(&px);
        }
    }
    Some(out)
}

pub(crate) fn decode(data: &[u8]) -> Option<Rgba> {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return None;
    }
    let mut pos = 2usize;
    let mut qt = [[0u16; 64]; 4];
    let mut dc: [Option<Huff>; 4] = std::array::from_fn(|_| None);
    let mut ac: [Option<Huff>; 4] = std::array::from_fn(|_| None);
    let mut comps: Vec<Comp> = Vec::new();
    let (mut w, mut h) = (0u32, 0u32);
    let mut restart_interval = 0usize;
    loop {
        if pos >= data.len() {
            return None;
        }
        while *data.get(pos)? == 0xFF {
            pos += 1;
        }
        let marker = *data.get(pos)?;
        pos += 1;
        match marker {
            0x01 | 0xD0..=0xD7 | 0xD8 => {}
            0xD9 => return None,
            0xC0 | 0xC1 => {
                let body = segment(data, &mut pos)?;
                let (iw, ih, _, _) = parse_sof(body, &mut comps)?;
                w = iw;
                h = ih;
            }
            0xC2 | 0xC3 | 0xC5..=0xCF => return None,
            0xC4 => parse_dht(segment(data, &mut pos)?, &mut dc, &mut ac)?,
            0xDB => parse_dqt(segment(data, &mut pos)?, &mut qt)?,
            0xDD => {
                let body = segment(data, &mut pos)?;
                restart_interval = usize::from(be16(body.get(0..2)?));
            }
            0xDA => {
                let body = segment(data, &mut pos)?;
                let scan = parse_sos(body, &comps)?;
                return decode_scan(
                    &data[pos..],
                    &mut comps,
                    &scan,
                    &dc,
                    &ac,
                    &qt,
                    w,
                    h,
                    restart_interval,
                );
            }
            _ => {
                let _ = segment(data, &mut pos)?;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn decode_scan(
    data: &[u8],
    comps: &mut [Comp],
    scan: &[ScanComp],
    dc: &[Option<Huff>; 4],
    ac: &[Option<Huff>; 4],
    qt: &[[u16; 64]; 4],
    w: u32,
    h: u32,
    restart_interval: usize,
) -> Option<Rgba> {
    let max_h = comps.iter().map(|c| c.h).max()?;
    let max_v = comps.iter().map(|c| c.v).max()?;
    let mcu_cols = (w + 8 * max_h - 1) / (8 * max_h);
    let mcu_rows = (h + 8 * max_v - 1) / (8 * max_v);
    let basis = dct_basis();
    let mut br = Bits::new(data);
    let mut preds = vec![0i32; comps.len()];
    let mut count = 0usize;
    for my in 0..mcu_rows {
        for mx in 0..mcu_cols {
            if restart_interval > 0 && count > 0 && count % restart_interval == 0 {
                br.bits = 0;
                br.restart()?;
                preds.fill(0);
            }
            for sc in scan {
                let comp = comps.get_mut(sc.idx)?;
                let dct = dc.get(sc.dc)?.as_ref()?;
                let act = ac.get(sc.ac)?.as_ref()?;
                let q = qt.get(comp.tq)?;
                for by in 0..comp.v as usize {
                    for bx in 0..comp.h as usize {
                        let px = (mx as usize)
                            .checked_mul(comp.h as usize)?
                            .checked_add(bx)?;
                        let py = (my as usize)
                            .checked_mul(comp.v as usize)?
                            .checked_add(by)?;
                        decode_block(
                            &mut br,
                            comp,
                            px,
                            py,
                            dct,
                            act,
                            q,
                            &mut preds[sc.idx],
                            &basis,
                        )?;
                    }
                }
            }
            count += 1;
        }
    }
    finish(comps, w, h)
}
