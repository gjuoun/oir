//! Verbatim agent-engine `read.tool.ts` fixtures: the same inputs and
//! outputs as `./ref_window_48976.ts` (exact copies of
//! `normalizeWindow`, `toNumberedWindow`, `formatSuccess`,
//! `responseTruncationMarker`).
use super::{TempDir, assert_contains_all, exec, exec_err};
use serde_json::{Value, json};
async fn read_file(tmp: &TempDir, name: &str, content: &str, args: Value) -> String {
    std::fs::write(tmp.path().join(name), content).unwrap();
    let mut input = json!({ "path": name });
    if let (Some(obj), Some(extra)) = (input.as_object_mut(), args.as_object()) {
        for (key, value) in extra {
            obj.insert(key.clone(), value.clone());
        }
    }
    let out = exec(&tmp.ctx(), "read", input).await;
    assert!(!out.is_error, "{}", out.content);
    out.content
}
#[tokio::test]
async fn tools_read_matches_agent_engine_fixtures() {
    let tmp = TempDir::new("read-fixtures");
    let content = "one\ntwo\nthree\n";
    let cases = [
        (json!({}), "a.txt#L1-3\n1:one\n2:two\n3:three"),
        (
            json!({"start_line": 2, "end_line": 2}),
            "a.txt#L2 of 3\n2:two",
        ),
        (
            json!({"start_line": 3, "end_line": 1}),
            "a.txt#L1-3\n1:one\n2:two\n3:three",
        ),
        (
            json!({"start_line": 2, "end_line": 9}),
            "a.txt#L2-3\n2:two\n3:three",
        ),
        (json!({"start_line": 9}), "a.txt (empty)"),
        (json!({"start_line": 2}), "a.txt#L2-3\n2:two\n3:three"),
    ];
    for (args, expected) in cases {
        let __a = &read_file(&tmp, "a.txt", content, args.clone()).await;
        let __b = &expected;
        assert_eq!(__a, __b, "{args}");
    }
    for (name, body, args, expected) in [
        ("empty.txt", "", json!({}), "empty.txt (empty)"),
        ("one.txt", "only", json!({}), "one.txt#L1\n1:only"),
        (
            "ten.txt",
            "l1\nl2\nl3\nl4\nl5\nl6\nl7\nl8\nl9\nl10\n",
            json!({"start_line": 8, "end_line": 10}),
            "ten.txt#L8-10\n 8:l8\n 9:l9\n10:l10",
        ),
        (
            "crlf.txt",
            "a\r\nb\r\n",
            json!({}),
            "crlf.txt#L1-2\n1:a\n2:b",
        ),
    ] {
        assert_eq!(read_file(&tmp, name, body, args).await, expected, "{name}");
    }
    // A line over 2000 chars is truncated with the suffix.
    let long_content = format!("{}\n", "x".repeat(2001));
    let long_expected = format!("long.txt#L1\n1:{}... (line truncated)", "x".repeat(2000));
    let __a = &read_file(&tmp, "long.txt", &long_content, json!({})).await;
    let __b = &long_expected;
    assert_eq!(__a, __b, "long-line");
}
const DOCUMENT_EXTS: [&str; 12] = [
    "pdf", "doc", "docx", "ppt", "pptx", "odp", "xls", "xlsx", "ods", "odt", "rtf", "epub",
];
#[tokio::test]
async fn tools_read_refuses_docs_oversize_and_nul() {
    use crate::tools::files::MAX_FILE_BYTES;
    let tmp = TempDir::new("read-refuses");
    let ctx = tmp.ctx();
    // Document extensions (including uppercase) are refused.
    for ext in DOCUMENT_EXTS.iter().chain(&["PDF"]) {
        let name = format!("doc.{ext}");
        std::fs::write(tmp.path().join(&name), "plain text inside\n").unwrap();
        let out = exec_err(&ctx, "read", json!({ "path": name })).await;
        let __a = out.content.contains("document file");
        assert!(__a, "{ext}: {}", out.content);
    }
    // Over the 50 MiB limit is refused; exactly at it is not "too large".
    for (name, len, needles, forbidden) in [
        (
            "big.txt",
            MAX_FILE_BYTES + 1,
            &["too large", "50.0 MB", "limit 50 MB"][..],
            &[][..],
        ),
        (
            "edge.txt",
            MAX_FILE_BYTES,
            &["binary file"][..],
            &["too large"][..],
        ),
    ] {
        let file = std::fs::File::create(tmp.path().join(name)).unwrap();
        file.set_len(len).unwrap();
        drop(file);
        let out = exec_err(&ctx, "read", json!({ "path": name })).await;
        assert_contains_all(&out.content, needles);
        for bad in forbidden {
            assert!(!out.content.contains(bad), "{name}: {}", out.content);
        }
    }
    // NUL bytes are refused as binary.
    std::fs::write(tmp.path().join("nul.txt"), b"text\0more\n").unwrap();
    let out = exec_err(&ctx, "read", json!({ "path": "nul.txt" })).await;
    let __a = out
        .content
        .contains("looks like a binary file (10 bytes); not shown");
    assert!(__a, "{}", out.content);
}
#[tokio::test]
async fn tools_read_truncates_response_at_50k_chars() {
    let tmp = TempDir::new("read-response-cap");
    let mut big = String::new();
    for i in 1..=1000 {
        big.push_str(&format!("line {i:04} {}\n", "y".repeat(50)));
    }
    let out = read_file(&tmp, "big.txt", &big, json!({})).await;
    let __a = out.starts_with("big.txt#L1-742 of 1000\n   1:line 0001 yyyyyyyyyyyyyyyyyyyyyy");
    assert!(__a, "{}", &out[..out.len().min(160)]);
    assert!(
        out.ends_with(
            "\n... [response truncated at line 742 of 1000 — narrow start_line/end_line]"
        ),
        "{}",
        &out[out.len().saturating_sub(120)..]
    );
    assert_eq!(out.lines().count(), 744);
    let __a = out.len() < crate::tools::MAX_OUTPUT;
    assert!(__a, "spilled: {}", out.len());
    assert!(!out.contains("[oir] The output above"), "{out}");
}
