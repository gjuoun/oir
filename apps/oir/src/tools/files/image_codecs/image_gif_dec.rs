//! Hand-rolled GIF decoder (first frame to RGBA8) matching the `image`
//! crate GifDecoder semantics: GIF87a/89a, global/local palette,
//! transparency, interlace, screen offset and clipping.

use super::image::{MAX_PIXELS, le16};
use super::image_rgba::Rgba;

struct Interlace {
    len: usize,
    next: usize,
    pass: usize,
}

impl Interlace {
    fn new(len: usize) -> Self {
        Self {
            len,
            next: 0,
            pass: 0,
        }
    }
}

impl Iterator for Interlace {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        if self.len == 0 {
            return None;
        }
        let steps = [8usize, 8, 4, 2];
        let starts = [4usize, 2, 1, 0];
        let mut next = self.next + *steps.get(self.pass)?;
        while next >= self.len {
            next = *starts.get(self.pass)?;
            self.pass += 1;
        }
        std::mem::swap(&mut next, &mut self.next);
        Some(next)
    }
}

pub(crate) fn decode(data: &[u8]) -> Option<Rgba> {
    if !data.starts_with(b"GIF87a") && !data.starts_with(b"GIF89a") {
        return None;
    }
    let desc = data.get(6..13)?;
    let width = u32::from(le16(&desc[0..2]));
    let height = u32::from(le16(&desc[2..4]));
    let flags = desc[4];
    let mut pos = 13usize;
    let gct: Option<&[u8]> = if flags & 0x80 != 0 {
        let n = 3usize << ((flags & 7) + 1);
        let end = pos.checked_add(n)?;
        let pal = data.get(pos..end)?;
        pos = end;
        Some(pal)
    } else {
        None
    };
    let mut transparent: Option<u8> = None;
    loop {
        let block = *data.get(pos)?;
        pos += 1;
        match block {
            0x21 => {
                let label = *data.get(pos)?;
                pos += 1;
                if !matches!(label, 0x01 | 0xF9 | 0xFE | 0xFF) {
                    return None;
                }
                let mut control: Vec<u8> = Vec::new();
                loop {
                    let len = usize::from(*data.get(pos)?);
                    pos += 1;
                    if len == 0 {
                        break;
                    }
                    let end = pos.checked_add(len)?;
                    let chunk = data.get(pos..end)?;
                    pos = end;
                    if label == 0xF9 {
                        control.extend_from_slice(chunk);
                    }
                }
                if label == 0xF9 {
                    if control.len() != 4 {
                        return None;
                    }
                    transparent = if control[0] & 1 != 0 {
                        Some(control[3])
                    } else {
                        None
                    };
                }
            }
            0x2C => {
                let d = data.get(pos..pos.checked_add(9)?)?;
                pos += 9;
                let left = u32::from(le16(&d[0..2]));
                let top = u32::from(le16(&d[2..4]));
                let fw = u32::from(le16(&d[4..6]));
                let fh = u32::from(le16(&d[6..8]));
                let iflags = d[8];
                // Cap the frame pixel count before any decode allocation:
                // a crafted frame can claim far more pixels than the screen.
                let frame_px = u64::from(fw) * u64::from(fh);
                if frame_px > MAX_PIXELS {
                    return None;
                }
                let interlaced = iflags & 0x40 != 0;
                let lct: Option<&[u8]> = if iflags & 0x80 != 0 {
                    let n = 3usize << ((iflags & 7) + 1);
                    let end = pos.checked_add(n)?;
                    let pal = data.get(pos..end)?;
                    pos = end;
                    Some(pal)
                } else {
                    None
                };
                let Some(palette) = lct.or(gct) else {
                    return None;
                };
                let min_code = *data.get(pos)?;
                pos += 1;
                let mut stream: Vec<u8> = Vec::new();
                loop {
                    let len = usize::from(*data.get(pos)?);
                    pos += 1;
                    if len == 0 {
                        break;
                    }
                    let end = pos.checked_add(len)?;
                    stream.extend_from_slice(data.get(pos..end)?);
                    pos = end;
                }
                if fw == 0 || fh == 0 || width == 0 || height == 0 {
                    return None;
                }
                let px_count = usize::try_from(frame_px).ok()?;
                let indices = super::image_gif_lzw::decode(&stream, min_code, px_count)?;
                let w = width as usize;
                let h = height as usize;
                let mut px = vec![0u8; w.checked_mul(h)?.checked_mul(4)?];
                let fw_usize = fw as usize;
                let rows: Vec<usize> = if interlaced {
                    Interlace::new(fh as usize).collect()
                } else {
                    (0..fh as usize).collect()
                };
                for (i, idx) in indices.iter().enumerate() {
                    let row = *rows.get(i / fw_usize)?;
                    let x = left as usize + (i % fw_usize);
                    let y = top as usize + row;
                    if x >= w || y >= h {
                        continue;
                    }
                    let off = 3 * usize::from(*idx);
                    let Some(c) = palette.get(off..off + 3) else {
                        continue;
                    };
                    let di = (y * w + x) * 4;
                    let Some(p) = px.get_mut(di..di + 4) else {
                        continue;
                    };
                    p[0] = c[0];
                    p[1] = c[1];
                    p[2] = c[2];
                    p[3] = if transparent == Some(*idx) { 0 } else { 255 };
                }
                return Rgba::new(width, height, px);
            }
            0x3B => return None,
            _ => return None,
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/tools/files/image_gif_dec_inline_tests.rs"]
mod tests;
