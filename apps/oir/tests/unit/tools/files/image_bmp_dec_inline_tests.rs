use super::*;
use image::ImageFormat;

fn check(bytes: &[u8]) {
    let decoded = decode(bytes).expect("decode bmp");
    let img = image::load_from_memory_with_format(bytes, ImageFormat::Bmp).expect("oracle bmp");
    let rgba = img.to_rgba8();
    assert_eq!(decoded.dimensions(), (rgba.width(), rgba.height()));
    assert_eq!(decoded.px, rgba.into_raw());
}

struct Spec<'a> {
    dib: u32,
    width: i32,
    height: i32,
    bpp: u16,
    compression: u32,
    colors_used: u32,
    palette: &'a [u8],
    masks: &'a [u32],
    pixels: &'a [u8],
}

fn build(s: &Spec) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&s.dib.to_le_bytes());
    if s.dib == 12 {
        body.extend_from_slice(&(s.width as u16).to_le_bytes());
        body.extend_from_slice(&(s.height as u16).to_le_bytes());
        body.extend_from_slice(&1u16.to_le_bytes());
        body.extend_from_slice(&s.bpp.to_le_bytes());
    } else {
        body.extend_from_slice(&s.width.to_le_bytes());
        body.extend_from_slice(&s.height.to_le_bytes());
        body.extend_from_slice(&1u16.to_le_bytes());
        body.extend_from_slice(&s.bpp.to_le_bytes());
        body.extend_from_slice(&s.compression.to_le_bytes());
        body.extend_from_slice(&[0u8; 12]);
        body.extend_from_slice(&s.colors_used.to_le_bytes());
        body.extend_from_slice(&0u32.to_le_bytes());
        for m in s.masks {
            body.extend_from_slice(&m.to_le_bytes());
        }
        while body.len() < s.dib as usize {
            body.push(0);
        }
    }
    let data_offset = 14 + body.len() + s.palette.len();
    let total = data_offset + s.pixels.len();
    let mut out = b"BM".to_vec();
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(data_offset as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out.extend_from_slice(s.palette);
    out.extend_from_slice(s.pixels);
    out
}

fn palette4(entries: &[[u8; 3]]) -> Vec<u8> {
    let mut out = Vec::new();
    for c in entries {
        out.extend_from_slice(&[c[0], c[1], c[2], 0]);
    }
    out
}

#[test]
fn bmp_matches_oracle_encoded_rgb_and_rgba() {
    let mut rgb = image::RgbImage::new(7, 3);
    for (x, y, p) in rgb.enumerate_pixels_mut() {
        *p = image::Rgb([
            u8::try_from(x * 31 % 256).unwrap_or(0),
            u8::try_from(y * 77 % 256).unwrap_or(0),
            90,
        ]);
    }
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgb8(rgb)
        .write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::Bmp)
        .unwrap();
    check(&bytes);
    let mut rgba = image::RgbaImage::new(5, 4);
    for (x, y, p) in rgba.enumerate_pixels_mut() {
        let a = u8::try_from(40 + (x * 13 + y * 29) % 216).unwrap_or(255);
        *p = image::Rgba([200, u8::try_from(x * 9).unwrap_or(0), 30, a]);
    }
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(rgba)
        .write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::Bmp)
        .unwrap();
    check(&bytes);
}

#[test]
fn bmp_matches_oracle_palette_and_core_headers() {
    let mut pal3 = Vec::new();
    for i in 0..256u32 {
        pal3.extend_from_slice(&[(i * 7) as u8, (i * 13) as u8, (i * 29) as u8]);
    }
    let core = build(&Spec {
        dib: 12,
        width: 4,
        height: 2,
        bpp: 8,
        compression: 0,
        colors_used: 0,
        palette: &pal3,
        masks: &[],
        pixels: &[0, 1, 2, 3, 9, 8, 7, 6],
    });
    check(&core);
    let pal1 = palette4(&[[10, 20, 30], [200, 100, 50]]);
    let one = build(&Spec {
        dib: 40,
        width: 5,
        height: 2,
        bpp: 1,
        compression: 0,
        colors_used: 2,
        palette: &pal1,
        masks: &[],
        pixels: &[0b1011_0000, 0, 0, 0, 0b0100_1000, 0, 0, 0],
    });
    check(&one);
    let pal4 = palette4(&[[1, 2, 3], [4, 5, 6], [7, 8, 9], [250, 240, 230]]);
    let four = build(&Spec {
        dib: 40,
        width: 3,
        height: 2,
        bpp: 4,
        compression: 0,
        colors_used: 4,
        palette: &pal4,
        masks: &[],
        pixels: &[0x92, 0x30, 0, 0, 0x01, 0x23, 0, 0],
    });
    check(&four);
}

#[test]
fn bmp_matches_oracle_16_24_32_and_top_down() {
    let px16: Vec<u8> = [0x001fu16, 0x7c00, 0x03e0, 0, 0x7fff, 0x001f, 0x7c00, 0x03e0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    check(&build(&Spec {
        dib: 40,
        width: 3,
        height: 2,
        bpp: 16,
        compression: 0,
        colors_used: 0,
        palette: &[],
        masks: &[],
        pixels: &px16,
    }));
    let px24: Vec<u8> = vec![1, 2, 3, 4, 5, 6, 0, 0, 7, 8, 9, 10, 11, 12, 0, 0];
    check(&build(&Spec {
        dib: 40,
        width: 2,
        height: -2,
        bpp: 24,
        compression: 0,
        colors_used: 0,
        palette: &[],
        masks: &[],
        pixels: &px24,
    }));
    let px32: Vec<u8> = vec![
        1, 2, 3, 0xaa, 4, 5, 6, 0xbb, 7, 8, 9, 0xcc, 10, 11, 12, 0xdd,
    ];
    check(&build(&Spec {
        dib: 40,
        width: 2,
        height: 2,
        bpp: 32,
        compression: 0,
        colors_used: 0,
        palette: &[],
        masks: &[],
        pixels: &px32,
    }));
}

#[test]
fn bmp_matches_oracle_bitfields() {
    let px16: Vec<u8> = [0xf800u16, 0x07e0, 0x001f, 0xffff]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    check(&build(&Spec {
        dib: 56,
        width: 2,
        height: 2,
        bpp: 16,
        compression: 3,
        colors_used: 0,
        palette: &[],
        masks: &[0xf800, 0x07e0, 0x001f, 0],
        pixels: &px16,
    }));
    let px888: Vec<u8> = vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
    check(&build(&Spec {
        dib: 40,
        width: 2,
        height: 1,
        bpp: 32,
        compression: 3,
        colors_used: 0,
        palette: &[],
        masks: &[0xff00_0000, 0x00ff_0000, 0x0000_ff00],
        pixels: &px888,
    }));
    let pxrgba: Vec<u8> = vec![1, 2, 3, 4, 5, 6, 7, 8];
    check(&build(&Spec {
        dib: 108,
        width: 2,
        height: 1,
        bpp: 32,
        compression: 3,
        colors_used: 0,
        palette: &[],
        masks: &[0x00ff_0000, 0x0000_ff00, 0xff, 0xff00_0000],
        pixels: &pxrgba,
    }));
    let pxbf: Vec<u8> = vec![1, 2, 3, 4, 5, 6, 7, 8];
    check(&build(&Spec {
        dib: 40,
        width: 2,
        height: 1,
        bpp: 32,
        compression: 3,
        colors_used: 0,
        palette: &[],
        masks: &[0xff, 0xff00, 0xff_0000],
        pixels: &pxbf,
    }));
}

#[test]
fn bmp_matches_oracle_rle8_and_rle4() {
    let mut pal8 = Vec::new();
    for i in 0..256u32 {
        pal8.extend_from_slice(&[(i * 5) as u8, (i * 11) as u8, (i * 17) as u8, 0]);
    }
    let rle8 = [2u8, 1, 2, 2, 0, 0, 0, 2, 1, 1, 0, 0, 0, 1];
    check(&build(&Spec {
        dib: 40,
        width: 4,
        height: 4,
        bpp: 8,
        compression: 1,
        colors_used: 0,
        palette: &pal8,
        masks: &[],
        pixels: &rle8,
    }));
    let mut pal4 = Vec::new();
    for i in 0..16u32 {
        pal4.extend_from_slice(&[(i * 9) as u8, (i * 3) as u8, (i * 21) as u8, 0]);
    }
    let rle4 = [3u8, 2, 2, 5, 0, 0, 0, 3, 0x12, 0x30, 2, 7, 0, 0];
    check(&build(&Spec {
        dib: 40,
        width: 5,
        height: 2,
        bpp: 4,
        compression: 2,
        colors_used: 0,
        palette: &pal4,
        masks: &[],
        pixels: &rle4,
    }));
}
