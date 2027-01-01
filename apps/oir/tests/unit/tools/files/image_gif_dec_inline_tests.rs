use super::*;
use image::ImageFormat;
use std::io::Cursor;

fn check(bytes: &[u8]) {
    let decoded = decode(bytes).expect("decode gif");
    let img = image::load_from_memory_with_format(bytes, ImageFormat::Gif).expect("oracle gif");
    let rgba = img.to_rgba8();
    assert_eq!(decoded.dimensions(), (rgba.width(), rgba.height()));
    assert_eq!(decoded.px, rgba.into_raw());
}

fn push_subblocks(out: &mut Vec<u8>, data: &[u8]) {
    for chunk in data.chunks(255) {
        out.push(chunk.len() as u8);
        out.extend_from_slice(chunk);
    }
    out.push(0);
}

fn lzw_literals(indices: &[u8], min_code: u8) -> Vec<u8> {
    let mut bits: u64 = 0;
    let mut nbits = 0u32;
    let mut out = Vec::new();
    let size = min_code + 1;
    let clear = 1u16 << min_code;
    let end = clear + 1;
    let mut emit = |code: u16, out: &mut Vec<u8>| {
        bits |= u64::from(code) << nbits;
        nbits += u32::from(size);
        while nbits >= 8 {
            out.push(bits as u8);
            bits >>= 8;
            nbits -= 8;
        }
    };
    emit(clear, &mut out);
    let mut count = 0;
    for &idx in indices {
        emit(u16::from(idx), &mut out);
        count += 1;
        if count == 2 {
            emit(clear, &mut out);
            count = 0;
        }
    }
    emit(end, &mut out);
    if nbits > 0 {
        out.push(bits as u8);
    }
    out
}

/// Grow-one LZW stream: one literal, then codes equal to `next` so each
/// emitted string is one index longer; once the dictionary is full the
/// longest string is repeated until `need` indices are produced.
fn lzw_growing(need: usize, min_code: u8) -> Vec<u8> {
    let (clear, end) = (1u16 << min_code, (1u16 << min_code) + 1);
    let (mut bits, mut nbits) = (0u64, 0u32);
    let mut out = Vec::new();
    let mut emit = |code: u16, size: u8| {
        bits |= u64::from(code) << nbits;
        nbits += u32::from(size);
        while nbits >= 8 {
            out.push(u8::try_from(bits & 0xff).unwrap_or(0));
            bits >>= 8;
            nbits -= 8;
        }
    };
    let (mut size, mut next, mut produced) = (min_code + 1, clear + 2, 1usize);
    emit(clear, size);
    emit(0, size);
    while produced < need {
        let code = if next < 4096 { next } else { 4095 };
        produced += usize::from(code - clear);
        emit(code, size);
        if next < 4096 {
            if next >= (1u16 << size) - 1 && size < 12 {
                size += 1;
            }
            next += 1;
        }
    }
    emit(end, size);
    drop(emit);
    if nbits > 0 {
        out.push(u8::try_from(bits & 0xff).unwrap_or(0));
    }
    out
}

fn build_gif(w: u16, h: u16, gct: &[[u8; 3]], body: &[u8]) -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    if gct.is_empty() {
        out.extend_from_slice(&[0, 0, 0]);
    } else {
        let bits = gct.len().trailing_zeros() - 1;
        out.push(0x80 | (bits as u8 & 7));
        out.extend_from_slice(&[0, 0]);
        for c in gct {
            out.extend_from_slice(c);
        }
    }
    out.extend_from_slice(body);
    out
}

fn frame(
    left: u16,
    top: u16,
    w: u16,
    h: u16,
    lct: &[[u8; 3]],
    interlaced: bool,
    indices: &[u8],
    transparent: Option<u8>,
    min_code: u8,
) -> Vec<u8> {
    let mut body = Vec::new();
    if let Some(t) = transparent {
        body.extend_from_slice(&[0x21, 0xF9, 4, 0x01, 0, 0, t, 0]);
    }
    body.push(0x2C);
    body.extend_from_slice(&left.to_le_bytes());
    body.extend_from_slice(&top.to_le_bytes());
    body.extend_from_slice(&w.to_le_bytes());
    body.extend_from_slice(&h.to_le_bytes());
    let mut flags = 0u8;
    if interlaced {
        flags |= 0x40;
    }
    if !lct.is_empty() {
        let bits = lct.len().trailing_zeros() - 1;
        flags |= 0x80 | (bits as u8 & 7);
    }
    body.push(flags);
    for c in lct {
        body.extend_from_slice(c);
    }
    body.push(min_code);
    push_subblocks(&mut body, &lzw_literals(indices, min_code));
    body
}

#[test]
fn gif_matches_oracle_encoded() {
    let (w, h) = (9u32, 5u32);
    let mut img = image::RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let r = u8::try_from((x * 23 + y * 7) % 256).unwrap_or(0);
            let g = u8::try_from((x * 5 + y * 31) % 256).unwrap_or(0);
            let b = u8::try_from((x * 11 + y * 13) % 256).unwrap_or(0);
            img.put_pixel(x, y, image::Rgba([r, g, b, 255]));
        }
    }
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Gif)
        .unwrap();
    check(&bytes);
}

#[test]
fn gif_matches_oracle_offset_transparency_and_interlace() {
    let gct = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]];
    let lct = [[10, 20, 30], [40, 50, 60], [70, 80, 90], [100, 110, 120]];
    // Frame offset with clipping: 3x2 frame at (1,1) in a 4x3 screen.
    let mut body = frame(1, 1, 3, 2, &lct, false, &[0, 1, 2, 3, 2, 1], Some(1), 2);
    body.push(0x3B);
    check(&build_gif(4, 3, &gct, &body));
    // Interlaced 7x5, rows stored in pass order [0,4,2,1,3].
    let rows = [0usize, 4, 2, 1, 3];
    let mut indices = Vec::new();
    for (seq, row) in rows.iter().enumerate() {
        for _ in 0..7 {
            indices.push(u8::try_from((seq + row) % 4).unwrap_or(0));
        }
    }
    let mut body = frame(0, 0, 7, 5, &[], true, &indices, None, 2);
    body.push(0x3B);
    check(&build_gif(7, 5, &gct, &body));
    // Local palette only (no GCT), GIF87a signature, and a second frame
    // after the first (only the first frame is decoded).
    let mut body = frame(0, 0, 2, 2, &lct, false, &[0, 1, 2, 3], None, 2);
    body.extend_from_slice(&frame(0, 0, 2, 2, &lct, false, &[3, 2, 1, 0], None, 2));
    body.push(0x3B);
    let mut bytes = build_gif(2, 2, &[], &body);
    bytes[4] = b'7';
    check(&bytes);
}

#[test]
fn gif_rejects_oversized_frame_before_decode() {
    let gct = [[1, 2, 3], [4, 5, 6]];
    // 65535x65535 frame on a 1x1 screen with a tiny LZW stream: rejected
    // before the LZW decode allocates its indices buffer.
    let mut body = frame(0, 0, 65535, 65535, &[], false, &[0], None, 2);
    body.push(0x3B);
    assert!(decode(&build_gif(1, 1, &gct, &body)).is_none());
    // 6325x6325 = 40,005,625 px > MAX_PIXELS with a stream that really
    // yields fw*fh indices: the uncapped decoder would return Some, so
    // only the cap before the LZW decode rejects it (instantly).
    assert!(
        super::super::image_gif_lzw::decode(&lzw_growing(100_000, 2), 2, 100_000).is_some(),
        "lzw_growing must yield the requested indices"
    );
    let stream = lzw_growing(6325 * 6325, 2);
    let mut body = vec![0x2C, 0, 0, 0, 0];
    body.extend_from_slice(&6325u16.to_le_bytes());
    body.extend_from_slice(&6325u16.to_le_bytes());
    body.push(0);
    body.push(2);
    push_subblocks(&mut body, &stream);
    body.push(0x3B);
    assert!(decode(&build_gif(1, 1, &gct, &body)).is_none());
}

#[test]
fn gif_clips_out_of_screen_frame_like_oracle() {
    let gct = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]];
    // 6x5 frame on a 4x3 screen: the image crate clips it to the screen.
    let indices: Vec<u8> = (0..30u8).map(|i| i % 4).collect();
    let mut body = frame(0, 0, 6, 5, &[], false, &indices, None, 2);
    body.push(0x3B);
    check(&build_gif(4, 3, &gct, &body));
}

#[test]
fn gif_rejects_truncated_and_empty() {
    let gct = [[1, 2, 3], [4, 5, 6]];
    let mut body = frame(0, 0, 2, 1, &[], false, &[0, 1], None, 2);
    body.push(0x3B);
    let bytes = build_gif(2, 1, &gct, &body);
    assert!(decode(&bytes[..bytes.len() / 2]).is_none());
    let mut trailer_only = build_gif(2, 1, &gct, &[0x3B]);
    trailer_only.truncate(trailer_only.len());
    assert!(decode(&trailer_only).is_none());
}
