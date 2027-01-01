use super::{TempDir, exec_err, exec_ok};
use serde_json::json;
fn seed(tmp: &TempDir, name: &str, text: &str) {
    std::fs::write(tmp.path().join(name), text).expect("seed file");
}
fn read_back(tmp: &TempDir, name: &str) -> String {
    std::fs::read_to_string(tmp.path().join(name)).expect("read back")
}
fn edit_args(edits: &serde_json::Value) -> serde_json::Value {
    json!({"path": "f.txt", "edits": edits.clone()})
}
#[tokio::test]
async fn edit_success_cases() {
    // (case, seed, edits, expected content, expected file, before, after)
    let __t5 = json!([                 {"old_string": "gamma", "new_string": "G"},                 {"old_string": "alpha", "new_string": "A"}             ]);
    let __t6 = "edited f.txt — replaced 2 block(s) (+2 -2)";
    let __t7 = "multiple-blocks-out-of-order";
    let __t8 = "alpha\nbeta\ngamma\n";
    let __t9 = "alpha\nbeta\ngamma\n";
    let __t0 = json!([{"old_string": "two\n", "new_string": ""}]);
    let __t1 = "edited f.txt — replaced 1 block(s) (+0 -1)";
    let __t2 = "empty-new-string-deletes";
    let __t3 = "one\ntwo\nthree\n";
    let __t4 = "one\ntwo\nthree\n";
    let cases: &[(&str, &str, serde_json::Value, &str, &str, &str)] = &[
        (__t7, __t9, __t5, __t6, "A\nbeta\nG\n", __t8),
        (__t2, __t4, __t0, __t1, "one\nthree\n", __t3),
    ];
    for (name, seed_text, edits, expected, file, before) in cases {
        let tmp = TempDir::new(name);
        seed(&tmp, "f.txt", seed_text);
        let out = exec_ok(&tmp.ctx(), "edit", edit_args(edits)).await;
        assert_eq!(out.content, *expected, "{name}");
        assert_eq!(read_back(&tmp, "f.txt"), *file, "{name}");
        let change = out.change.expect("edit change");
        assert_eq!(change.before.as_deref(), Some(*before), "{name}");
        assert_eq!(change.after, *file, "{name}");
    }
}
#[tokio::test]
async fn edit_error_cases_leave_file_unchanged() {
    // (case, seed, edits, required needles in the error)
    let __t7 = json!([                 {"old_string": "one", "new_string": "1"},                 {"old_string": "nope\nmore", "new_string": "x"}             ]);
    let __t8 = "zero-match-names-entry-and-summary";
    let __t5 = json!([{"old_string": "x", "new_string": "y"}]);
    let __t6 = &["edit 1", "matches 3 places"];
    let __t3 = json!([                 {"old_string": "abcd", "new_string": "X"},                 {"old_string": "cdef", "new_string": "Y"}             ]);
    let __t4 = "overlapping-ranges-rejected";
    let __t2 = json!([{"old_string": "same", "new_string": "same"}]);
    let __t0 = json!([                 {"old_string": "one", "new_string": "1"},                 {"old_string": "zzz", "new_string": "x"}             ]);
    let __t1 = "atomic-when-later-entry-fails";
    let cases: &[(&str, &str, serde_json::Value, &[&str])] = &[
        (__t8, "one\ntwo\n", __t7, &["edit 2", "not found", "nope"]),
        ("multi-match-names-count", "x x x\n", __t5, __t6),
        (__t4, "abcdef\n", __t3, &["edit 2 overlaps edit 1"]),
        ("noop-rejected", "same\n", __t2, &["identical"]),
        (__t1, "one\ntwo\n", __t0, &["edit 2"]),
    ];
    for (name, seed_text, edits, needles) in cases {
        let tmp = TempDir::new(name);
        seed(&tmp, "f.txt", seed_text);
        let out = exec_err(&tmp.ctx(), "edit", edit_args(edits)).await;
        super::assert_contains_all(&out.content, needles);
        assert_eq!(read_back(&tmp, "f.txt"), *seed_text, "{name}");
        assert!(out.change.is_none(), "{name}");
    }
}
#[tokio::test]
async fn edit_requires_non_empty_edits() {
    let tmp = TempDir::new("edit-shape");
    seed(&tmp, "f.txt", "x\n");
    let ctx = tmp.ctx();
    for (case, args, needles) in [
        ("empty", edit_args(&json!([])), &["must not be empty"][..]),
        ("missing-edits", json!({"path": "f.txt"}), &["edits"][..]),
        (
            "missing-new-string",
            edit_args(&json!([{"old_string": "x"}])),
            &["edit 1", "new_string"][..],
        ),
    ] {
        let out = exec_err(&ctx, "edit", args).await;
        for needle in needles {
            assert!(out.content.contains(needle), "{case}: {}", out.content);
        }
    }
}
