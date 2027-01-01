use super::{clip_chars, tail_lines};
#[test]
fn tail_and_clip_cases() {
    for (input, n, expected) in [
        ("a\nb", 50, "a\nb"),
        ("a\nb\nc", 3, "a\nb\nc"),
        ("a\nb\nc", 2, "b\nc"),
        ("a\nb", 0, ""),
        ("", 5, ""),
    ] {
        assert_eq!(tail_lines(input, n), expected, "tail_lines({input:?}, {n})");
    }
    assert_eq!(clip_chars("abc", 10), "abc");
    assert_eq!(clip_chars("abc", 2), "ab");
    // Multi-byte chars are never split: 3 chars clipped to 2.
    assert_eq!(clip_chars("哨兵x", 2).chars().count(), 2);
    let long = "x".repeat(7_000);
    assert_eq!(clip_chars(&long, 6_000).chars().count(), 6_000);
}
