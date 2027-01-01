//! Hand-rolled BMP decoder matching the `image` crate BmpDecoder
//! semantics: core/info/V2-V5 headers, 1/2/4/8/16/24/32-bit, bitfields and
//! alpha mask, RLE8/RLE4, top-down/bottom-up, 3- or 4-byte palette entries.

use super::image::le32;
use super::image_bmp_bits::{Bitfields, Cursor, R5G5B5};
use super::image_rgba::Rgba;

#[derive(Clone, Copy, PartialEq, Eq)]
enum HeaderType {
    Core,
    Info,
    V2,
    V3,
    V4,
    V5,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ImageType {
    Palette,
    Rgb16,
    Rgb24,
    Rgb32,
    Rle8,
    Rle4,
    Bitfields16,
    Bitfields32,
}

struct Header {
    width: u32,
    height: u32,
    top_down: bool,
    bit_count: u16,
    header_type: HeaderType,
    image_type: ImageType,
    colors_used: u32,
    palette_start: usize,
    bitfields: Option<Bitfields>,
}

fn parse_core(
    cur: &mut Cursor<'_>,
    header_type: HeaderType,
    palette_start: usize,
) -> Option<Header> {
    let width = u32::from(cur.u16()?);
    let height = u32::from(cur.u16()?);
    if width == 0 || height == 0 || cur.u16()? != 1 {
        return None;
    }
    let bit_count = cur.u16()?;
    let image_type = match bit_count {
        1 | 4 | 8 => ImageType::Palette,
        24 => ImageType::Rgb24,
        _ => return None,
    };
    Some(Header {
        width,
        height,
        top_down: false,
        bit_count,
        header_type,
        image_type,
        colors_used: 0,
        palette_start,
        bitfields: None,
    })
}

fn parse_info(
    cur: &mut Cursor<'_>,
    header_type: HeaderType,
    palette_start: usize,
) -> Option<Header> {
    let width = cur.i32le()?;
    let raw_height = cur.i32le()?;
    if !(0..=0xFFFF).contains(&width) || raw_height > 0xFFFF || raw_height == i32::MIN {
        return None;
    }
    let (top_down, height) = if raw_height < 0 {
        (true, -raw_height)
    } else {
        (false, raw_height)
    };
    if width == 0 || height == 0 || cur.u16()? != 1 {
        return None;
    }
    let bit_count = cur.u16()?;
    let compression = cur.u32()?;
    if top_down && compression != 0 && compression != 3 {
        return None;
    }
    let image_type = match compression {
        0 => match bit_count {
            1 | 2 | 4 | 8 => ImageType::Palette,
            16 => ImageType::Rgb16,
            24 => ImageType::Rgb24,
            32 => ImageType::Rgb32,
            _ => return None,
        },
        1 if bit_count == 8 => ImageType::Rle8,
        2 if bit_count == 4 => ImageType::Rle4,
        3 => match bit_count {
            16 => ImageType::Bitfields16,
            32 => ImageType::Bitfields32,
            _ => return None,
        },
        _ => return None,
    };
    cur.skip(12)?;
    let colors_used = cur.u32()?;
    cur.skip(4)?;
    let mut bitfields = None;
    if matches!(image_type, ImageType::Bitfields16 | ImageType::Bitfields32) {
        let r = cur.u32()?;
        let g = cur.u32()?;
        let b = cur.u32()?;
        let a = if matches!(
            header_type,
            HeaderType::V3 | HeaderType::V4 | HeaderType::V5
        ) {
            cur.u32()?
        } else {
            0
        };
        let max_len = if image_type == ImageType::Bitfields16 {
            16
        } else {
            32
        };
        bitfields = Some(Bitfields::from_mask(r, g, b, a, max_len)?);
    }
    Some(Header {
        width: width as u32,
        height: height as u32,
        top_down,
        bit_count,
        header_type,
        image_type,
        colors_used,
        palette_start,
        bitfields,
    })
}

fn read_palette(data: &[u8], hdr: &Header) -> Option<[[u8; 3]; 256]> {
    let mut palette = [[0u8; 3]; 256];
    let __i1 = !matches!(
        hdr.image_type,
        ImageType::Palette | ImageType::Rle4 | ImageType::Rle8
    );
    if __i1 {
        return Some(palette);
    }
    let bpc = if hdr.header_type == HeaderType::Core {
        3usize
    } else {
        4usize
    };
    let max_index = 1u32 << u32::from(hdr.bit_count);
    let pal_size = if hdr.colors_used == 0 {
        usize::try_from(max_index).ok()?
    } else {
        if hdr.colors_used > max_index {
            return None;
        }
        usize::try_from(hdr.colors_used).ok()?
    };
    let length = pal_size.checked_mul(bpc)?;
    let max_length = 256 * bpc;
    let read_len = length.min(max_length);
    let end = hdr.palette_start.checked_add(read_len)?;
    let raw = data.get(hdr.palette_start..end)?;
    let mut buf = vec![0u8; max_length];
    buf.get_mut(..read_len)?.copy_from_slice(raw);
    for i in 0..256 {
        let off = bpc * i;
        palette[i] = [buf[off + 2], buf[off + 1], buf[off]];
    }
    Some(palette)
}

pub(crate) fn decode(data: &[u8]) -> Option<Rgba> {
    if data.get(0..2)? != b"BM" {
        return None;
    }
    let data_offset = usize::try_from(le32(data.get(10..14)?)).ok()?;
    let header_size = le32(data.get(14..18)?);
    let palette_start = 14usize.checked_add(usize::try_from(header_size).ok()?)?;
    let header_type = match header_size {
        12 => HeaderType::Core,
        40 => HeaderType::Info,
        52 => HeaderType::V2,
        56 => HeaderType::V3,
        108 => HeaderType::V4,
        124 => HeaderType::V5,
        _ => return None,
    };
    let mut cur = Cursor { data, pos: 18 };
    let hdr = if header_type == HeaderType::Core {
        parse_core(&mut cur, header_type, palette_start)?
    } else {
        parse_info(&mut cur, header_type, palette_start)?
    };
    let palette = read_palette(data, &hdr)?;
    let w = hdr.width;
    let h = hdr.height;
    let wu = w as usize;
    let hu = h as usize;
    let total = wu.checked_mul(hu)?.checked_mul(4)?;
    let mut px = vec![0u8; total];
    for chunk in px.chunks_exact_mut(4) {
        chunk[3] = 255;
    }
    let top_down = hdr.top_down;
    match hdr.image_type {
        ImageType::Palette => super::image_bmp_pix::decode_palette(
            data,
            data_offset,
            w,
            h,
            top_down,
            hdr.bit_count,
            &palette,
            &mut px,
        )?,
        ImageType::Rle8 => super::image_bmp_rle::decode(
            data,
            data_offset,
            w,
            h,
            top_down,
            &palette,
            false,
            &mut px,
        )?,
        ImageType::Rle4 => super::image_bmp_rle::decode(
            data,
            data_offset,
            w,
            h,
            top_down,
            &palette,
            true,
            &mut px,
        )?,
        ImageType::Rgb16 => {
            super::image_bmp_pix::decode_16(data, data_offset, w, h, top_down, &R5G5B5, &mut px)?;
        }
        ImageType::Bitfields16 => {
            let bf = hdr.bitfields.as_ref()?;
            super::image_bmp_pix::decode_16(data, data_offset, w, h, top_down, bf, &mut px)?;
        }
        ImageType::Rgb24 => {
            super::image_bmp_pix::decode_24(data, data_offset, w, h, top_down, &mut px)?;
        }
        ImageType::Rgb32 => {
            super::image_bmp_pix::decode_32_plain(data, data_offset, w, h, top_down, &mut px)?;
        }
        ImageType::Bitfields32 => {
            let bf = hdr.bitfields.as_ref()?;
            if bf.is_rgb888() {
                super::image_bmp_pix::decode_32_888(data, data_offset, w, h, top_down, &mut px)?;
            } else if bf.is_rgba888() {
                super::image_bmp_pix::decode_32_rgba888(
                    data,
                    data_offset,
                    w,
                    h,
                    top_down,
                    &mut px,
                )?;
            } else {
                super::image_bmp_pix::decode_32_bf(data, data_offset, w, h, top_down, bf, &mut px)?;
            }
        }
    }
    Rgba::new(w, h, px)
}

#[cfg(test)]
#[path = "../../../../tests/unit/tools/files/image_bmp_dec_inline_tests.rs"]
mod tests;
