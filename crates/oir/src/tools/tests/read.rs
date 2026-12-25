//! Verbatim agent-engine `read.tool.ts` fixtures: the same inputs and
//! outputs as `/tmp/jun/oir110/ref_window_48976.ts` (exact copies of
//! `normalizeWindow`, `toNumberedWindow`, `formatSuccess`,
//! `responseTruncationMarker`).

use serde_json::{Value, json};

use super::super::execute;
use super::TempDir;

async fn read_file(tmp: &TempDir, name: &str, content: &str, args: Value) -> String {
    std::fs::write(tmp.path().join(name), content).unwrap();
    let mut input = json!({ "path": name });
    if let (Some(obj), Some(extra)) = (input.as_object_mut(), args.as_object()) {
        for (key, value) in extra {
            obj.insert(key.clone(), value.clone());
        }
    }
    let out = execute("read", &input, &tmp.ctx()).await;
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
        assert_eq!(
            read_file(&tmp, "a.txt", content, args.clone()).await,
            expected,
            "{args}"
        );
    }

    assert_eq!(
        read_file(&tmp, "empty.txt", "", json!({})).await,
        "empty.txt (empty)"
    );
    assert_eq!(
        read_file(&tmp, "one.txt", "only", json!({})).await,
        "one.txt#L1\n1:only"
    );
    let ten = "l1\nl2\nl3\nl4\nl5\nl6\nl7\nl8\nl9\nl10\n";
    assert_eq!(
        read_file(
            &tmp,
            "ten.txt",
            ten,
            json!({"start_line": 8, "end_line": 10})
        )
        .await,
        "ten.txt#L8-10\n 8:l8\n 9:l9\n10:l10"
    );
    assert_eq!(
        read_file(&tmp, "crlf.txt", "a\r\nb\r\n", json!({})).await,
        "crlf.txt#L1-2\n1:a\n2:b"
    );
}

#[tokio::test]
async fn tools_read_truncates_a_line_at_2000_chars() {
    let tmp = TempDir::new("read-long-line");
    let content = format!("{}\n", "x".repeat(2001));
    let expected = format!("long.txt#L1\n1:{}... (line truncated)", "x".repeat(2000));
    assert_eq!(
        read_file(&tmp, "long.txt", &content, json!({})).await,
        expected
    );
}

const DOCUMENT_EXTS: [&str; 12] = [
    "pdf", "doc", "docx", "ppt", "pptx", "odp", "xls", "xlsx", "ods", "odt", "rtf", "epub",
];

#[tokio::test]
async fn tools_read_refuses_document_extensions() {
    let tmp = TempDir::new("read-docs");
    let ctx = tmp.ctx();
    for ext in DOCUMENT_EXTS {
        let name = format!("doc.{ext}");
        std::fs::write(tmp.path().join(&name), "plain text inside\n").unwrap();
        let out = execute("read", &json!({ "path": name }), &ctx).await;
        assert!(out.is_error, "{ext}: {}", out.content);
        assert!(
            out.content.contains("document file"),
            "{ext}: {}",
            out.content
        );
    }
    std::fs::write(tmp.path().join("UP.PDF"), "text\n").unwrap();
    let upper = execute("read", &json!({ "path": "UP.PDF" }), &ctx).await;
    assert!(upper.is_error, "{}", upper.content);
    assert!(upper.content.contains("document file"), "{}", upper.content);
}

#[tokio::test]
async fn tools_read_refuses_files_over_50_mib() {
    use crate::tools::files::MAX_FILE_BYTES;

    let tmp = TempDir::new("read-size");
    let ctx = tmp.ctx();
    let big = tmp.path().join("big.txt");
    let file = std::fs::File::create(&big).unwrap();
    file.set_len(MAX_FILE_BYTES + 1).unwrap();
    let out = execute("read", &json!({ "path": "big.txt" }), &ctx).await;
    assert!(out.is_error, "{}", out.content);
    assert!(out.content.contains("too large"), "{}", out.content);
    assert!(out.content.contains("50.0 MB"), "{}", out.content);
    assert!(out.content.contains("limit 50 MB"), "{}", out.content);

    let edge = tmp.path().join("edge.txt");
    let file = std::fs::File::create(&edge).unwrap();
    file.set_len(MAX_FILE_BYTES).unwrap();
    let out = execute("read", &json!({ "path": "edge.txt" }), &ctx).await;
    assert!(out.is_error, "{}", out.content);
    assert!(out.content.contains("binary file"), "{}", out.content);
    assert!(!out.content.contains("too large"), "{}", out.content);
}

#[tokio::test]
async fn tools_read_refuses_nul_bytes() {
    let tmp = TempDir::new("read-nul");
    std::fs::write(tmp.path().join("nul.txt"), b"text\0more\n").unwrap();
    let out = execute("read", &json!({ "path": "nul.txt" }), &tmp.ctx()).await;
    assert!(out.is_error, "{}", out.content);
    assert!(
        out.content
            .contains("looks like a binary file (10 bytes); not shown"),
        "{}",
        out.content
    );
}

#[tokio::test]
async fn tools_read_truncates_response_at_50k_chars() {
    // Fixture copied from agent-engine's toNumberedWindow with
    // MAX_RESPONSE_CHARS = MAX_OUTPUT - 1024 = 48_976
    // (/tmp/jun/oir110/ref_window_48976.ts): 1000 lines of "line NNNN " + 50 y's.
    let tmp = TempDir::new("read-response-cap");
    let mut big = String::new();
    for i in 1..=1000 {
        big.push_str(&format!("line {i:04} {}\n", "y".repeat(50)));
    }
    let out = read_file(&tmp, "big.txt", &big, json!({})).await;
    assert!(
        out.starts_with("big.txt#L1-742 of 1000\n   1:line 0001 yyyyyyyyyyyyyyyyyyyyyy"),
        "{}",
        &out[..out.len().min(160)]
    );
    assert!(
        out.ends_with(
            "\n... [response truncated at line 742 of 1000 — narrow start_line/end_line]"
        ),
        "{}",
        &out[out.len().saturating_sub(120)..]
    );
    assert_eq!(out.lines().count(), 744);
    assert!(
        out.len() < crate::tools::MAX_OUTPUT,
        "spilled: {}",
        out.len()
    );
    assert!(!out.contains("[oir] The output above"), "{}", out);
}
