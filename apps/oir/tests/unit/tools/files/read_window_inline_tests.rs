use super::*;
#[test]
fn read_window_cases() {
    // normalize: (start, end, expected)
    for (start, end, expected) in [
        (None, None, (1, None)),
        (Some(7), None, (7, None)),
        (Some(0), Some(-3), (1, Some(1))),
        (Some(2), Some(2), (2, Some(2))),
        (Some(2), Some(9), (2, Some(9))),
        (Some(3), Some(1), (1, Some(3))),
    ] {
        let __a = normalize(start, end);
        assert_eq!(__a, expected, "normalize({start:?}, {end:?})");
    }
    // clamp: (end, total, expected)
    for (end, total, expected) in [
        (None, 3, 3),
        (Some(9), 3, 3),
        (Some(2), 3, 2),
        (Some(3), 3, 3),
    ] {
        assert_eq!(clamp(end, total), expected, "clamp({end:?}, {total})");
    }
    for (total, expected) in [(9, 1), (10, 2), (100, 3)] {
        assert_eq!(width(total), expected, "width({total})");
    }
    let __a = format_success("a.txt", 1, 3, "1:one\n2:two\n3:three", 3);
    assert_eq!(__a, "a.txt#L1-3\n1:one\n2:two\n3:three");
    let __a = format_success("a.txt", 2, 2, "2:two", 3);
    assert_eq!(__a, "a.txt#L2 of 3\n2:two");
    let __a = response_truncation_marker(742, 1000);
    let __b = "... [response truncated at line 742 of 1000 — narrow start_line/end_line]";
    assert_eq!(__a, __b);
    let long = "x".repeat(2001);
    let cut = truncate_line(&long);
    let __a = cut.chars().count();
    assert_eq!(__a, MAX_LINE_LENGTH + LINE_TRUNCATION_SUFFIX.len());
    assert!(cut.ends_with("... (line truncated)"));
    assert_eq!(truncate_line("short"), "short");
    assert_eq!(render_line(8, "l8", 2), " 8:l8");
    assert_eq!(render_line(10, "l10", 2), "10:l10");
}
