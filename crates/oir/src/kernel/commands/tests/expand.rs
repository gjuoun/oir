use super::*;

#[test]
fn expand_matches_and_renders() {
    let set = CommandSet {
        list: vec![Command {
            name: "foo".to_owned(),
            description: String::new(),
            argument_hint: String::new(),
            model: "group/pinned".to_owned(),
            template: "FOO $1 [$ARGUMENTS]".to_owned(),
            source: PathBuf::from("foo.md"),
        }],
        warnings: Vec::new(),
    };
    let out = expand(&set, "/foo bar baz").expect("expands");
    assert_eq!(out.text, "FOO bar [bar baz]");
    assert_eq!(out.command, "/foo bar baz");
    assert_eq!(out.model, "group/pinned");
}

#[test]
fn expand_none_for_double_slash() {
    let (_t, set) = foo_set();
    assert!(expand(&set, "//foo bar").is_none());
}

#[test]
fn expand_none_for_slash_space() {
    let (_t, set) = foo_set();
    assert!(expand(&set, "/ foo bar").is_none());
}

#[test]
fn expand_none_for_unknown_name() {
    let (_t, set) = foo_set();
    assert!(expand(&set, "/nope keep me").is_none());
    assert!(expand(&set, "plain prompt").is_none());
    assert!(expand(&set, "/").is_none());
}

#[test]
fn expand_trims_surrounding_whitespace() {
    let (_t, set) = foo_set();
    let out = expand(&set, "  /foo bar  ").expect("expands");
    assert_eq!(out.text, "FOO [bar]");
    assert_eq!(out.command, "/foo bar");
}
