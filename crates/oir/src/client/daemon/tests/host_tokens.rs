use std::path::PathBuf;

use super::HostTokens;

#[test]
fn bind_get_remove_roundtrip() {
    let tokens = HostTokens::default();
    assert!(tokens.get("t1").is_none());
    tokens.bind("t1".to_owned(), "sid-1".to_owned(), PathBuf::from("/work"));
    let binding = tokens.get("t1").expect("bound");
    assert_eq!(binding.session_id, "sid-1");
    assert_eq!(binding.cwd, PathBuf::from("/work"));
    tokens.remove("t1");
    assert!(tokens.get("t1").is_none());
}
