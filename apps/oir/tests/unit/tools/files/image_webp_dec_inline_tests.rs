use super::*;
use std::io::Cursor;
#[test]
#[allow(clippy::many_single_char_names)]
fn webp_lossless_roundtrip_pattern_and_alpha() {
    let (w, h) = (37u32, 23u32);
    let mut img = image::RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let r = u8::try_from((x * 7 + y * 3) % 256).unwrap_or(0);
            let g = u8::try_from((x * 2 + y * 11) % 256).unwrap_or(0);
            let b = u8::try_from((x * x + y * 5) % 256).unwrap_or(0);
            let a = if (x + y) % 5 == 0 { 128 } else { 255 };
            img.put_pixel(x, y, image::Rgba([r, g, b, a]));
        }
    }
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::WebP)
        .unwrap();
    let decoded = decode(&bytes).expect("decode webp");
    assert_eq!(decoded.dimensions(), (w, h));
    assert_eq!(decoded.px, img.into_raw());
}
