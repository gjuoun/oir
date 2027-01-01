use super::columns_from;
#[test]
fn columns_default_to_80_and_read_env() {
    assert_eq!(columns_from(None), 80);
    assert_eq!(columns_from(Some(" 40 ")), 40);
    assert_eq!(columns_from(Some("0")), 80);
    assert_eq!(columns_from(Some("bogus")), 80);
}
