mod suite {
    use super::super::ev;
    use crate::kernel::subagent::{last_report, write_report};

    #[test]
    fn subagent_last_report() {
        let events = vec![
            ev(
                "parent",
                "assistant",
                r#"{"content":[{"type":"text","text":"parent history"}]}"#,
            ),
            ev("child", "user", r#"{"text":"task"}"#),
            ev(
                "child",
                "assistant",
                r#"{"content":[{"type":"text","text":"child "},{"type":"text","text":"report"}]}"#,
            ),
        ];
        assert_eq!(last_report(&events, "child"), "child \nreport");
        let fork = vec![
            ev("parent", "user", r#"{"text":"hi"}"#),
            ev(
                "parent",
                "assistant",
                r#"{"content":[{"type":"text","text":"inherited"}]}"#,
            ),
            ev(
                "child",
                "tool_result",
                r#"{"tool_use_id":"c1","content":"seed","is_error":false}"#,
            ),
        ];
        assert_eq!(last_report(&fork, "child"), "");
    }

    #[test]
    fn subagent_report_file_path_shape_and_unique_tags() {
        let a = write_report("first report").expect("path a");
        let b = write_report("second report").expect("path b");
        assert_ne!(a, b, "two tags differ");
        for p in [&a, &b] {
            let path = std::path::Path::new(p);
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            assert!(
                name.starts_with("agent-") && name.ends_with("-report.md"),
                "{p}"
            );
            let tag = &name["agent-".len()..name.len() - "-report.md".len()];
            assert_eq!(tag.len(), 8, "{p}");
            assert!(tag.chars().all(|c| c.is_ascii_hexdigit()), "{p}");
            assert_eq!(
                path.parent()
                    .and_then(|d| d.file_name())
                    .and_then(|d| d.to_str()),
                Some("oir"),
                "{p}"
            );
        }
        assert_eq!(std::fs::read_to_string(&a).expect("read a"), "first report");
        assert_eq!(write_report(""), None);
        let _ = std::fs::remove_file(&a);
        let _ = std::fs::remove_file(&b);
    }
}
