use super::report_path;
#[test]
fn text_mode_skips_report_path() {
    assert_eq!(report_path(true, "hello"), "");
}
