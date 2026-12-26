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

//! Minimal baseline JPEG encoder (4:4:4, quality-scaled ITU tables).

use super::image_jpeg_huff::{
    CHROMA_AC_LEN, CHROMA_AC_LUT, CHROMA_AC_VAL, CHROMA_DC_LEN, CHROMA_DC_LUT, CHROMA_DC_VAL,
    LUMA_AC_LEN, LUMA_AC_LUT, LUMA_AC_VAL, LUMA_DC_LEN, LUMA_DC_LUT, LUMA_DC_VAL,
};
use super::image_jpeg_tables::{CHROMA_Q, LUMA_Q, ZIGZAG, dct_basis};
use super::image_rgba::Rgba;

type Lut = [(u8, u16); 256];

struct BitWriter {
    out: Vec<u8>,
    acc: u32,
    nbits: u8,
}

impl BitWriter {
    fn write_bits(&mut self, bits: u16, size: u8) {
        if size == 0 {
            return;
        }
        self.nbits += size;
        self.acc |= u32::from(bits) << (32 - self.nbits as usize);
        while self.nbits >= 8 {
            let byte = (self.acc >> 24) as u8;
            self.out.push(byte);
            if byte == 0xFF {
                self.out.push(0);
            }
            self.nbits -= 8;
            self.acc <<= 8;
        }
    }

    fn pad(&mut self) {
        if self.nbits > 0 {
            let pad = 8 - self.nbits;
            let bits = ((1u32 << pad) - 1) as u16;
            self.write_bits(bits, pad);
        }
    }

    fn huff(&mut self, val: u8, table: &Lut) {
        let (size, code) = table[val as usize];
        self.write_bits(code, size);
    }

    fn write_block(&mut self, block: &[i32; 64], prevdc: i32, dc: &Lut, ac: &Lut) -> i32 {
        let dcval = block[0];
        let (size, val) = encode_coefficient(dcval - prevdc);
        self.huff(size, dc);
        self.write_bits(val, size);
        let mut zero_run = 0u8;
        for k in 1..64 {
            let v = block[ZIGZAG[k] as usize];
            if v == 0 {
                zero_run += 1;
            } else {
                while zero_run > 15 {
                    self.huff(0xF0, ac);
                    zero_run -= 16;
                }
                let (size, val) = encode_coefficient(v);
                self.huff((zero_run << 4) | size, ac);
                self.write_bits(val, size);
                zero_run = 0;
            }
        }
        if block[ZIGZAG[63] as usize] == 0 {
            self.huff(0x00, ac);
        }
        dcval
    }
}

fn encode_coefficient(coefficient: i32) -> (u8, u16) {
    let mut magnitude = coefficient.unsigned_abs();
    let mut size = 0u8;
    while magnitude > 0 {
        magnitude >>= 1;
        size += 1;
    }
    let mask = (1u32 << size) - 1;
    let val = if coefficient < 0 {
        (coefficient - 1) as u32 & mask
    } else {
        coefficient as u32 & mask
    };
    (size, val as u16)
}

fn rgb_to_ycbcr(r: u8, g: u8, b: u8) -> (u8, u8, u8) {
    let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
    let y = (19595 * r + 38469 * g + 7471 * b + 32767) >> 16;
    let cb = (-11059 * r - 21709 * g + 32768 * b + 8_421_119) >> 16;
    let cr = (32768 * r - 27439 * g - 5329 * b + 8_421_119) >> 16;
    (y as u8, cb as u8, cr as u8)
}

fn blocks(img: &Rgba, x0: u32, y0: u32) -> ([u8; 64], [u8; 64], [u8; 64]) {
    let (mut yb, mut cb, mut cr) = ([0u8; 64], [0u8; 64], [0u8; 64]);
    for y in 0..8u32 {
        for x in 0..8u32 {
            let sx = (x0 + x).min(img.w - 1);
            let sy = (y0 + y).min(img.h - 1);
            let i = ((sy as usize * img.w as usize) + sx as usize) * 4;
            let p = img.px.get(i..i + 4).unwrap_or(&[0, 0, 0, 255]);
            let (yy, cbb, crr) = rgb_to_ycbcr(p[0], p[1], p[2]);
            let k = (y * 8 + x) as usize;
            yb[k] = yy;
            cb[k] = cbb;
            cr[k] = crr;
        }
    }
    (yb, cb, cr)
}

fn fdct(samples: &[u8; 64], basis: &[f64; 64]) -> [i32; 64] {
    let mut tmp = [0.0f64; 64];
    for y in 0..8 {
        for u in 0..8 {
            let mut s = 0.0;
            for x in 0..8 {
                s += (f64::from(samples[y * 8 + x]) - 128.0) * basis[u * 8 + x];
            }
            tmp[y * 8 + u] = s;
        }
    }
    let mut out = [0i32; 64];
    for v in 0..8 {
        for u in 0..8 {
            let mut s = 0.0;
            for y in 0..8 {
                s += tmp[y * 8 + u] * basis[v * 8 + y];
            }
            out[v * 8 + u] = s.round() as i32;
        }
    }
    out
}

fn quantize(dct: &[i32; 64], q: &[u8; 64]) -> [i32; 64] {
    let mut out = [0i32; 64];
    for i in 0..64 {
        let v = (f64::from(dct[i]) / f64::from(q[i])).round() as i32;
        out[i] = if i == 0 {
            v.clamp(-2047, 2047)
        } else {
            v.clamp(-1023, 1023)
        };
    }
    out
}

fn scaled(base: &[u8; 64], quality: u8) -> [u8; 64] {
    let q = u32::from(quality.clamp(1, 100));
    let scale = if q < 50 { 5000 / q } else { 200 - q * 2 };
    let mut out = [0u8; 64];
    for i in 0..64 {
        out[i] = ((u32::from(base[i]) * scale + 50) / 100).clamp(1, 255) as u8;
    }
    out
}

fn segment(out: &mut Vec<u8>, marker: u8, data: &[u8]) {
    out.push(0xFF);
    out.push(marker);
    out.extend_from_slice(&((data.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(data);
}

fn dht(out: &mut Vec<u8>, class: u8, id: u8, len: &[u8; 16], val: &[u8]) {
    let mut d = Vec::with_capacity(17 + val.len());
    d.push((class << 4) | id);
    d.extend_from_slice(len);
    d.extend_from_slice(val);
    segment(out, 0xC4, &d);
}

fn dqt(out: &mut Vec<u8>, id: u8, table: &[u8; 64]) {
    let mut d = Vec::with_capacity(65);
    d.push(id);
    for &z in &ZIGZAG {
        d.push(table[z as usize]);
    }
    segment(out, 0xDB, &d);
}

pub(crate) fn encode(img: &Rgba, quality: u8) -> Option<Vec<u8>> {
    if img.w == 0 || img.h == 0 || img.w > 65535 || img.h > 65535 {
        return None;
    }
    let lq = scaled(&LUMA_Q, quality);
    let cq = scaled(&CHROMA_Q, quality);
    let mut out = Vec::new();
    out.extend_from_slice(&[0xFF, 0xD8]);
    let jfif = [b'J', b'F', b'I', b'F', 0, 1, 2, 0, 0, 1, 0, 1, 0, 0];
    segment(&mut out, 0xE0, &jfif);
    dqt(&mut out, 0, &lq);
    dqt(&mut out, 1, &cq);
    let (w, h) = (img.w as u16, img.h as u16);
    let sof = [
        8,
        (h >> 8) as u8,
        h as u8,
        (w >> 8) as u8,
        w as u8,
        3,
        1,
        0x11,
        0,
        2,
        0x11,
        1,
        3,
        0x11,
        1,
    ];
    segment(&mut out, 0xC0, &sof);
    dht(&mut out, 0, 0, &LUMA_DC_LEN, &LUMA_DC_VAL);
    dht(&mut out, 1, 0, &LUMA_AC_LEN, &LUMA_AC_VAL);
    dht(&mut out, 0, 1, &CHROMA_DC_LEN, &CHROMA_DC_VAL);
    dht(&mut out, 1, 1, &CHROMA_AC_LEN, &CHROMA_AC_VAL);
    let sos = [3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0];
    segment(&mut out, 0xDA, &sos);
    let bw = &mut BitWriter {
        out,
        acc: 0,
        nbits: 0,
    };
    let basis = dct_basis();
    let (mut ydc, mut cbdc, mut crdc) = (0, 0, 0);
    let mut y = 0u32;
    while y < img.h {
        let mut x = 0u32;
        while x < img.w {
            let (yb, cb, cr) = blocks(img, x, y);
            let yq = quantize(&fdct(&yb, &basis), &lq);
            let cbq = quantize(&fdct(&cb, &basis), &cq);
            let crq = quantize(&fdct(&cr, &basis), &cq);
            ydc = bw.write_block(&yq, ydc, &LUMA_DC_LUT, &LUMA_AC_LUT);
            cbdc = bw.write_block(&cbq, cbdc, &CHROMA_DC_LUT, &CHROMA_AC_LUT);
            crdc = bw.write_block(&crq, crdc, &CHROMA_DC_LUT, &CHROMA_AC_LUT);
            x += 8;
        }
        y += 8;
    }
    bw.pad();
    bw.out.extend_from_slice(&[0xFF, 0xD9]);
    Some(std::mem::take(&mut bw.out))
}
