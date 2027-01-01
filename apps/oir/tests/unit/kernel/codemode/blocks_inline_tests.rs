use super::*;
fn tmp_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("oir-blocks-{tag}-{}", std::process::id()))
}
#[test]
fn strip_lifts_single_block_and_materialize_writes_it() {
    let dir = tmp_dir("single");
    let _ = std::fs::remove_dir_all(&dir);
    let code = "const x = 1;\n// __block.body\nraw `ticks` $VAR\n// __end__\nlog(x);";
    let (out, blocks, warnings) = strip(code, &dir);
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(blocks.len(), 1);
    let block = &blocks[0];
    assert_eq!(block.name, "body");
    assert_eq!(block.text, "raw `ticks` $VAR");
    assert_eq!(block.path, dir.join("body").to_string_lossy());
    assert!(!out.contains("__block"));
    assert_eq!(out, "const x = 1;\nlog(x);");
    let globals = materialize(&blocks);
    let __a = std::fs::read_to_string(dir.join("body")).unwrap();
    assert_eq!(__a, "raw `ticks` $VAR");
    assert!(globals.starts_with("const blocks = {"), "{globals}");
    assert!(globals.contains("\"path\""), "{globals}");
    let _ = std::fs::remove_dir_all(&dir);
    let dir = tmp_dir("dup");
    let code = "// __block.a\nfirst\n// __end__\n// __block.a\nsecond\n// __end__";
    let (out, blocks, warnings) = strip(code, &dir);
    assert_eq!(out, "");
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].text, "second");
    let __a = &warnings;
    let __b = &vec!["block \"a\" declared twice — later wins".to_owned()];
    assert_eq!(__a, __b);
}
#[test]
fn strip_passthrough_cases() {
    let __t1 = "// __block.x\ncontent\nlog(1);";
    let __t0 = "const s = '// __block.x';\n// __block.y trailing\nlog(s);";
    let cases: [(&str, &str, &str); 3] = [
        ("open without close", "open", __t1),
        ("non-own-line markers", "inline", __t0),
        ("no blocks", "none", "const x = 1;"),
    ];
    for (case, tag, code) in cases {
        let (out, blocks, warnings) = strip(code, &tmp_dir(tag));
        assert_eq!(out, code, "{case}");
        assert_eq!(blocks, Vec::<Block>::new(), "{case}");
        assert_eq!(warnings, Vec::<String>::new(), "{case}");
        assert_eq!(materialize(&blocks), "", "{case}");
    }
    let dir = std::env::temp_dir();
    assert_eq!(dir_for("abc-1.2"), dir.join("oir-blocks-abc-1.2"));
    assert_eq!(dir_for(""), dir.join("oir-blocks-default"));
    let escaped = dir_for("../a/b");
    assert_eq!(escaped.parent(), Some(dir.as_path()));
    let __a = escaped.file_name().and_then(|n| n.to_str());
    assert_eq!(__a, Some("oir-blocks-.._a_b"));
}
