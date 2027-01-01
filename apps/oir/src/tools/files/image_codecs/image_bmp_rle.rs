//! BMP RLE8/RLE4 decoder matching the `image` crate BmpDecoder RLE
//! semantics: runs clamped per row, absolute/delta alignment, zero fill.

use super::image_bmp_bits::Cursor;

fn set_px(px: &mut [u8], w: usize, h: usize, top_down: bool, row: usize, x: usize, rgb: [u8; 3]) {
    if row >= h || x >= w {
        return;
    }
    let y = if top_down { row } else { h - 1 - row };
    let off = (y * w + x) * 4;
    if let Some(p) = px.get_mut(off..off + 4) {
        p[0] = rgb[0];
        p[1] = rgb[1];
        p[2] = rgb[2];
    }
}

pub(super) fn decode(
    data: &[u8],
    offset: usize,
    w: u32,
    h: u32,
    top_down: bool,
    palette: &[[u8; 3]; 256],
    is4: bool,
    px: &mut [u8],
) -> Option<()> {
    let wu = w as usize;
    let hu = h as usize;
    let mut cur = Cursor { data, pos: offset };
    let mut row = 0usize;
    let mut x = 0usize;
    while row < hu {
        let c = cur.u8()?;
        if c == 0 {
            let op = cur.u8()?;
            match op {
                0 => {
                    row += 1;
                    x = 0;
                }
                1 => return Some(()),
                2 => {
                    let xd = usize::from(cur.u8()?);
                    let yd = usize::from(cur.u8()?);
                    if yd > 0 {
                        if x + xd > wu || row + yd >= hu {
                            return None;
                        }
                        row += yd;
                    } else if xd > 0 && x + xd > wu {
                        return None;
                    }
                    x += xd;
                }
                n => {
                    let n = usize::from(n);
                    let mut blen = if is4 { n.div_ceil(2) } else { n };
                    blen += blen & 1;
                    let bytes = cur.bytes(blen)?;
                    if x + n > wu {
                        return None;
                    }
                    for i in 0..n {
                        let idx = if is4 {
                            let b = *bytes.get(i / 2)?;
                            if i % 2 == 0 { b >> 4 } else { b & 0x0f }
                        } else {
                            *bytes.get(i)?
                        };
                        set_px(px, wu, hu, top_down, row, x + i, palette[usize::from(idx)]);
                    }
                    x += n;
                }
            }
        } else {
            let idx = cur.u8()?;
            let n = usize::from(c);
            let count = if is4 {
                if x + n > wu {
                    return None;
                }
                n
            } else {
                n.min(wu.saturating_sub(x))
            };
            for i in 0..count {
                let nib = if is4 {
                    if i % 2 == 0 { idx >> 4 } else { idx & 0x0f }
                } else {
                    idx
                };
                set_px(px, wu, hu, top_down, row, x + i, palette[usize::from(nib)]);
            }
            x += n;
        }
    }
    Some(())
}
