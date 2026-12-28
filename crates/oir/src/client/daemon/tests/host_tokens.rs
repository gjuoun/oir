use std::path::PathBuf;

use super::HostState;

#[test]
fn bind_get_remove_roundtrip() {
    let state = HostState::default();
    assert!(state.get("t1").is_none());
    state.bind("t1".to_owned(), "sid-1".to_owned(), PathBuf::from("/work"));
    let binding = state.get("t1").expect("bound");
    assert_eq!(binding.session_id, "sid-1");
    assert_eq!(binding.cwd, PathBuf::from("/work"));
    state.remove("t1");
    assert!(state.get("t1").is_none());
}
