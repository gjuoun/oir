use super::layout;
#[test]
#[allow(clippy::type_complexity)]
fn layout_cases() {
    // (case, prefix, text, cursor, cols, rows, cursor_row, cursor_col);
    // rows = None means only the cursor position is asserted (rows pinned
    // by the neighbouring case with the same input).
    let __t12 = "phantom-row";
    let __t13 = "abcdefg";
    let __t11 = "midline-before-boundary";
    let __t3 = "multiline-cursor-first-line";
    let __t2 = "wide-char-boundary";
    let __t0 = "prompt-wider-than-cols";
    let __t1 = "12345";
    let cases: &[(
        &str,
        &str,
        &str,
        usize,
        usize,
        Option<&[&str]>,
        usize,
        usize,
    )] = &[
        ("short-line", "P: ", "abc", 3, 80, Some(&["P: abc"]), 0, 6),
        (
            "long-line-wraps",
            "P: ",
            "abcdefghij",
            10,
            10,
            Some(&["P: abcdefg", "hij"]),
            1,
            3,
        ),
        (__t12, "P: ", __t13, 7, 10, Some(&["P: abcdefg"]), 1, 0),
        ("at-boundary-minus-one", "P: ", "abcdef", 6, 10, None, 0, 9),
        ("midline-boundary", "P: ", "abcdefghij", 7, 10, None, 1, 0),
        (__t11, "P: ", "abcdefghij", 6, 10, None, 0, 9),
        (
            "multiline-wrap",
            "› ",
            "ab\ncdefgh",
            9,
            6,
            Some(&["› ab", "  cdef", "gh"]),
            2,
            2,
        ),
        (__t3, "› ", "ab\ncdefgh", 2, 6, None, 0, 4),
        (__t2, "", "abcd漢x", 6, 5, Some(&["abcd", "漢x"]), 1, 3),
        (__t0, __t1, "ab", 2, 3, Some(&["123", "45a", "b"]), 2, 1),
    ];
    for (case, prefix, text, cursor, cols, rows, row, col) in cases {
        let l = layout(prefix, text, *cursor, *cols);
        if let Some(want) = rows {
            assert_eq!(l.rows, *want, "{case}");
        }
        assert_eq!((l.cursor_row, l.cursor_col), (*row, *col), "{case}");
    }
}
