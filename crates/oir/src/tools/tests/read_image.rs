use serde_json::json;

use super::super::execute;
use super::TempDir;

/// A png with a {w}x{h} IHDR: sniffing reads the magic, dimensions the header.
fn png_bytes(w: u32, h: u32) -> Vec<u8> {
    let mut d = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
    d.extend_from_slice(&[0u8; 8]);
    d.extend_from_slice(&w.to_be_bytes());
    d.extend_from_slice(&h.to_be_bytes());
    d
}

#[test]
fn tools_read_png_returns_image_block() {
    let tmp = TempDir::new("read-png");
    let ctx = tmp.ctx();
    let bytes = png_bytes(2, 1);
    std::fs::write(tmp.path().join("pic.png"), &bytes).unwrap();
    let out = execute("read", &json!({ "path": "pic.png" }), &ctx);
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(out.content, "[image/png image pic.png, 24 bytes, 2x1]");
    assert_eq!(out.images.len(), 1);
    assert_eq!(out.images[0].media_type, "image/png");
    assert_eq!(out.images[0].data, "iVBORw0KGgoAAAAAAAAAAAAAAAIAAAAB");
}

#[test]
fn tools_read_jpeg_gif_webp_bmp() {
    let tmp = TempDir::new("read-formats");
    let ctx = tmp.ctx();
    // jpeg: SOI + SOF0 (height 16, width 32)
    let jpeg: Vec<u8> = vec![
        0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0x10, 0x00, 0x20,
    ];
    // gif: header + logical screen 5x7
    let mut gif: Vec<u8> = b"GIF89a".to_vec();
    gif.extend_from_slice(&5u16.to_le_bytes());
    gif.extend_from_slice(&7u16.to_le_bytes());
    // webp: RIFF + WEBP + VP8X chunk, canvas 8x6 (w-1 / h-1 as u24 LE)
    let mut webp: Vec<u8> = b"RIFF".to_vec();
    webp.extend_from_slice(&[0, 0, 0, 0]);
    webp.extend_from_slice(b"WEBP");
    webp.extend_from_slice(b"VP8X");
    webp.extend_from_slice(&[10, 0, 0, 0]);
    webp.extend_from_slice(&[0u8; 4]);
    webp.extend_from_slice(&[7, 0, 0]);
    webp.extend_from_slice(&[5, 0, 0]);
    // bmp: BITMAPINFOHEADER (dib 40), pixel data at 54, 3x2, 24 bpp
    let mut bmp: Vec<u8> = b"BM".to_vec();
    bmp.extend_from_slice(&62u32.to_le_bytes());
    bmp.extend_from_slice(&[0u8; 4]);
    bmp.extend_from_slice(&54u32.to_le_bytes());
    bmp.extend_from_slice(&40u32.to_le_bytes());
    bmp.extend_from_slice(&3u32.to_le_bytes());
    bmp.extend_from_slice(&2u32.to_le_bytes());
    bmp.extend_from_slice(&1u16.to_le_bytes());
    bmp.extend_from_slice(&24u16.to_le_bytes());

    let cases = [
        (
            "x.jpg",
            jpeg,
            "image/jpeg",
            "[image/jpeg image x.jpg, 11 bytes, 32x16]",
        ),
        (
            "x.gif",
            gif,
            "image/gif",
            "[image/gif image x.gif, 10 bytes, 5x7]",
        ),
        (
            "x.webp",
            webp,
            "image/webp",
            "[image/webp image x.webp, 30 bytes, 8x6]",
        ),
        (
            "x.bmp",
            bmp,
            "image/bmp",
            "[image/bmp image x.bmp, 30 bytes, 3x2]",
        ),
    ];
    for (name, bytes, media_type, expected) in cases {
        std::fs::write(tmp.path().join(name), &bytes).unwrap();
        let out = execute("read", &json!({ "path": name }), &ctx);
        assert!(!out.is_error, "{name}: {}", out.content);
        assert_eq!(out.content, expected);
        assert_eq!(out.images.len(), 1, "{name}");
        assert_eq!(out.images[0].media_type, media_type, "{name}");
    }
}

#[test]
fn tools_read_image_over_5mib() {
    let tmp = TempDir::new("read-big");
    let ctx = tmp.ctx();
    let mut bytes = png_bytes(2, 1);
    bytes.resize(5 * 1024 * 1024 + 1, 0);
    std::fs::write(tmp.path().join("big.png"), &bytes).unwrap();
    let out = execute("read", &json!({ "path": "big.png" }), &ctx);
    assert!(out.is_error, "{}", out.content);
    assert!(out.content.contains("5 MiB"), "{}", out.content);
    assert_eq!(out.images, Vec::new());
}

#[test]
fn tools_read_binary_non_image_rejected() {
    let tmp = TempDir::new("read-binary");
    let ctx = tmp.ctx();
    std::fs::write(tmp.path().join("b.bin"), [b'a', 0, b'b']).unwrap();
    let out = execute("read", &json!({ "path": "b.bin" }), &ctx);
    assert!(out.is_error, "{}", out.content);
    assert!(
        out.content.contains("looks like a binary file"),
        "{}",
        out.content
    );
    assert_eq!(out.images, Vec::new());
}

#[test]
fn tools_read_png_without_dimensions() {
    let tmp = TempDir::new("read-short-png");
    let ctx = tmp.ctx();
    let mut short = png_bytes(2, 1);
    short.truncate(16);
    std::fs::write(tmp.path().join("short.png"), &short).unwrap();
    let out = execute("read", &json!({ "path": "short.png" }), &ctx);
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(out.content, "[image/png image short.png, 16 bytes]");
    assert_eq!(out.images.len(), 1);
}

#[test]
fn tools_read_text_starting_with_bm_is_text() {
    let tmp = TempDir::new("read-bm");
    let ctx = tmp.ctx();
    std::fs::write(
        tmp.path().join("bm.txt"),
        "BMX bikes are fun, fast and loud\n",
    )
    .unwrap();
    let out = execute("read", &json!({ "path": "bm.txt" }), &ctx);
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("BMX bikes"), "{}", out.content);
    assert_eq!(out.images, Vec::new());
}
