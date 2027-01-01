//! OIR-72 Step 4 resize-loop tests, split from read_image.rs for the
//! 300-line gate.
use super::{TempDir, decoded_dims, exec_ok, noise_encoded, noise_png};
use image::ImageFormat;
use serde_json::json;
const MAX_B64: usize = 4 * 1024 * 1024 + 512 * 1024;
#[allow(clippy::type_complexity)]
#[tokio::test]
async fn tools_read_oversize_images_resized() {
    // (case, file, bytes, dims, required content needle or "")
    let __t3 = "[Image: original 3000x200, displayed at 2000x133. Multiply coordinates by 1.50 to map to original image.]";
    let __t4 = noise_png(3000, 200);
    let __t2 = noise_encoded(3000, 200, ImageFormat::WebP);
    let __t0 = "[Image: original 1200x1000, displayed at 1200x1000. Multiply coordinates by 1.00 to map to original image.]";
    let __t1 = "base64-cap-same-dims";
    let cases: &[(&str, &str, Vec<u8>, (u32, u32), &str)] = &[
        ("oversize-png", "big.png", __t4, (2000, 133), __t3),
        ("oversize-webp", "big.webp", __t2, (2000, 133), ""),
        (__t1, "cap.png", noise_png(1200, 1000), (1200, 1000), __t0),
    ];
    for (name, file, bytes, dims, needle) in cases {
        let tmp = TempDir::new(name);
        std::fs::write(tmp.path().join(file), bytes).unwrap();
        let out = exec_ok(&tmp.ctx(), "media_read", json!({"path": file})).await;
        assert_eq!(out.images.len(), 1, "{name}: {}", out.content);
        let __a = out.images[0].data.len() < MAX_B64;
        assert!(__a, "{name}: b64 len {}", out.images[0].data.len());
        assert_eq!(decoded_dims(&out.images[0].data), *dims, "{name}");
        if !needle.is_empty() {
            assert!(out.content.contains(needle), "{name}: {}", out.content);
        }
    }
}
