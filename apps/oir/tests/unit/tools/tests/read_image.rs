use super::{TempDir, exec, png_bytes};
use serde_json::json;
#[tokio::test]
async fn tools_read_image_and_binary_cases() {
    // (case, file, bytes, is_error, needle in content)
    let __t4 = "pic.png is an image file; use media_read";
    let __t5 = "png-points-to-media-read";
    let __t3 = "looks like a binary file (3 bytes); not shown";
    let __t1 = vec![0xFF, 0xD8, 0xFF, 0xF7, 0, 1, 2, 3];
    let __t2 = "looks like a binary file";
    let __t0 = b"BMX bikes are fun, fast and loud\n".to_vec();
    let cases: &[(&str, &str, Vec<u8>, bool, &str)] = &[
        (__t5, "pic.png", png_bytes(2, 1), true, __t4),
        ("binary-bin", "b.bin", vec![b'a', 0, b'b'], true, __t3),
        ("jpeg-f7-is-binary", "x.jpg", __t1, true, __t2),
        ("bm-text-unchanged", "bm.txt", __t0, false, "BMX bikes"),
    ];
    for (name, file, bytes, is_error, needle) in cases {
        let tmp = TempDir::new(name);
        std::fs::write(tmp.path().join(file), bytes).unwrap();
        let out = exec(&tmp.ctx(), "read", json!({"path": file})).await;
        assert_eq!(out.is_error, *is_error, "{name}: {}", out.content);
        if *name == "png-points-to-media-read" {
            assert_eq!(out.content, *needle, "{name}");
        } else {
            assert!(out.content.contains(needle), "{name}: {}", out.content);
        }
        if *is_error {
            assert_eq!(out.images, Vec::new(), "{name}");
        }
    }
}
