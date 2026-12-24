mod suite {
    use super::super::ev;
    use crate::kernel::subagent::last_report;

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
}
