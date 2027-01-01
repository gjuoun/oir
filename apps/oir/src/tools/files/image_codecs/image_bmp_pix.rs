//! BMP row decoders for uncompressed pixel data (palettized, 16/24/32-bit).

use super::image_bmp_bits::{Bitfields, Cursor};

fn row_mut(px: &mut [u8], w: usize, h: usize, top_down: bool, r: usize) -> Option<&mut [u8]> {
    let y = if top_down {
        r
    } else {
        h.checked_sub(1)?.checked_sub(r)?
    };
    let start = y.checked_mul(w)?.checked_mul(4)?;
    let end = start.checked_add(w.checked_mul(4)?)?;
    px.get_mut(start..end)
}

pub(super) fn decode_palette(
    data: &[u8],
    offset: usize,
    w: u32,
    h: u32,
    top_down: bool,
    bit_count: u16,
    palette: &[[u8; 3]; 256],
    px: &mut [u8],
) -> Option<()> {
    let wu = w as usize;
    let hu = h as usize;
    let row_bytes = ((usize::from(bit_count) * wu + 31) / 32) * 4;
    let mut cur = Cursor { data, pos: offset };
    for r in 0..hu {
        let idx = cur.bytes(row_bytes)?;
        let row = row_mut(px, wu, hu, top_down, r)?;
        super::image_bmp_bits::unpack_row(idx, bit_count, palette, row)?;
    }
    Some(())
}

pub(super) fn decode_16(
    data: &[u8],
    offset: usize,
    w: u32,
    h: u32,
    top_down: bool,
    bf: &Bitfields,
    px: &mut [u8],
) -> Option<()> {
    let wu = w as usize;
    let hu = h as usize;
    let pad = (wu % 2) * 2;
    let mut cur = Cursor { data, pos: offset };
    for r in 0..hu {
        let row = row_mut(px, wu, hu, top_down, r)?;
        for p in row.chunks_exact_mut(4) {
            let v = u32::from(cur.u16()?);
            let c = bf.read(v);
            p.copy_from_slice(&c);
        }
        cur.skip(pad)?;
    }
    Some(())
}

pub(super) fn decode_24(
    data: &[u8],
    offset: usize,
    w: u32,
    h: u32,
    top_down: bool,
    px: &mut [u8],
) -> Option<()> {
    let wu = w as usize;
    let hu = h as usize;
    let pad = (4 - (wu * 3) % 4) % 4;
    let mut cur = Cursor { data, pos: offset };
    for r in 0..hu {
        let row = row_mut(px, wu, hu, top_down, r)?;
        for p in row.chunks_exact_mut(4) {
            let b = cur.bytes(3)?;
            p[0] = b[2];
            p[1] = b[1];
            p[2] = b[0];
        }
        cur.skip(pad)?;
    }
    Some(())
}

pub(super) fn decode_32_plain(
    data: &[u8],
    offset: usize,
    w: u32,
    h: u32,
    top_down: bool,
    px: &mut [u8],
) -> Option<()> {
    let wu = w as usize;
    let hu = h as usize;
    let mut cur = Cursor { data, pos: offset };
    for r in 0..hu {
        let row = row_mut(px, wu, hu, top_down, r)?;
        for p in row.chunks_exact_mut(4) {
            let b = cur.bytes(4)?;
            p[0] = b[2];
            p[1] = b[1];
            p[2] = b[0];
        }
    }
    Some(())
}

pub(super) fn decode_32_888(
    data: &[u8],
    offset: usize,
    w: u32,
    h: u32,
    top_down: bool,
    px: &mut [u8],
) -> Option<()> {
    let wu = w as usize;
    let hu = h as usize;
    let mut cur = Cursor { data, pos: offset };
    for r in 0..hu {
        let row = row_mut(px, wu, hu, top_down, r)?;
        for p in row.chunks_exact_mut(4) {
            cur.skip(1)?;
            let b = cur.bytes(3)?;
            p[0] = b[2];
            p[1] = b[1];
            p[2] = b[0];
        }
    }
    Some(())
}

pub(super) fn decode_32_rgba888(
    data: &[u8],
    offset: usize,
    w: u32,
    h: u32,
    top_down: bool,
    px: &mut [u8],
) -> Option<()> {
    let wu = w as usize;
    let hu = h as usize;
    let mut cur = Cursor { data, pos: offset };
    for r in 0..hu {
        let row = row_mut(px, wu, hu, top_down, r)?;
        for p in row.chunks_exact_mut(4) {
            let b = cur.bytes(3)?;
            p[0] = b[2];
            p[1] = b[1];
            p[2] = b[0];
            p[3] = cur.u8()?;
        }
    }
    Some(())
}

pub(super) fn decode_32_bf(
    data: &[u8],
    offset: usize,
    w: u32,
    h: u32,
    top_down: bool,
    bf: &Bitfields,
    px: &mut [u8],
) -> Option<()> {
    let wu = w as usize;
    let hu = h as usize;
    let mut cur = Cursor { data, pos: offset };
    for r in 0..hu {
        let row = row_mut(px, wu, hu, top_down, r)?;
        for p in row.chunks_exact_mut(4) {
            let v = cur.u32()?;
            let c = bf.read(v);
            p.copy_from_slice(&c);
        }
    }
    Some(())
}
