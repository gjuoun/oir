use super::*;
#[test]
fn scope_parent_cancel_reaches_child() {
    let root = Scope::root();
    let child = root.child();
    let grandchild_token = child.child_token();
    assert!(!child.is_cancelled());
    root.cancel();
    assert!(child.is_cancelled(), "child sees parent cancel");
    let __a = grandchild_token.is_cancelled();
    assert!(__a, "grandchild sees parent cancel");
}
#[test]
fn scope_child_cancel_leaves_parent() {
    let root = Scope::root();
    let child = root.child();
    child.cancel();
    assert!(child.is_cancelled());
    assert!(!root.is_cancelled(), "parent unaffected by child cancel");
    let sibling = root.child();
    let __a = !sibling.is_cancelled();
    assert!(__a, "sibling unaffected by child cancel");
}
