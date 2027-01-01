//! Minimal PNG encoder (8-bit RGB/RGBA, no interlace) built on miniz_oxide.

use super::image_rgba::Rgba;

const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for part in parts {
        for &b in *part {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
    }
    !crc
}

fn chunk(out: &mut Vec<u8>, typ: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(typ);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[typ, data]).to_be_bytes());
}

pub(crate) fn encode(img: &Rgba) -> Vec<u8> {
    let alpha = img.has_alpha();
    let channels: usize = if alpha { 4 } else { 3 };
    let row_len = img.w as usize * channels;
    let mut raw = Vec::with_capacity((row_len + 1) * img.h as usize);
    for y in 0..img.h as usize {
        raw.push(0);
        for x in 0..img.w as usize {
            let i = (y * img.w as usize + x) * 4;
            if let Some(p) = img.px.get(i..i + 4) {
                raw.extend_from_slice(&p[..channels]);
            }
        }
    }
    let z = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);
    let mut out = Vec::with_capacity(z.len() + 128);
    out.extend_from_slice(&SIG);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&img.w.to_be_bytes());
    ihdr.extend_from_slice(&img.h.to_be_bytes());
    ihdr.extend_from_slice(&[8, if alpha { 6 } else { 2 }, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}
