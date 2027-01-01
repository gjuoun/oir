//! Shared base64 decode + image-dimension probe for tests that inspect the
//! data-URL payload a model would see (config_bind_e2e, tools media_read).
#![allow(dead_code)]
use image::{GenericImageView, ImageReader};
use std::io::Cursor;
pub fn b64_decode(s: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let (mut acc, mut nbits) = (0u32, 0u32);
    for c in s.bytes() {
        if c == b'=' {
            break;
        }
        let val = u32::try_from(ALPHABET.iter().position(|&x| x == c).unwrap_or(0)).unwrap_or(0);
        acc = (acc << 6) | val;
        nbits += 6;
        if nbits >= 8 {
            nbits -= 8;
            out.push(u8::try_from((acc >> nbits) & 0xFF).unwrap_or(0));
            acc &= (1 << nbits) - 1;
        }
    }
    out
}
pub fn decoded_dims(b64: &str) -> (u32, u32) {
    let bytes = b64_decode(b64);
    let img = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .unwrap()
        .decode()
        .unwrap();
    img.dimensions()
}
