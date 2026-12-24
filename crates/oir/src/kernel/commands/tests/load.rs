use super::*;

#[test]
fn valid_name_accepts_simple() {
    assert!(valid_name("foo"));
    assert!(valid_name("git:commit"));
    assert!(valid_name("a_b-c9"));
    assert!(valid_name("x"));
}

#[test]
fn valid_name_rejects_too_long_and_empty() {
    assert!(!valid_name(""));
    assert!(!valid_name(&"a".repeat(65)));
    assert!(valid_name(&"a".repeat(64)));
}

#[test]
fn valid_name_rejects_uppercase_and_symbols() {
    assert!(!valid_name("Bad"));
    assert!(!valid_name("FOO"));
    assert!(!valid_name("a.b"));
    assert!(!valid_name("a/b"));
    assert!(!valid_name("a b"));
}

#[test]
fn valid_name_rejects_leading_or_trailing_colon() {
    assert!(!valid_name(":foo"));
    assert!(!valid_name("foo:"));
    assert!(valid_name("a:b:c"));
}

#[test]
fn load_nested_file_becomes_colon_name() {
    let t = TempTree::new("nested");
    t.write("cfg/commands/git/commit.md", "Commit it\n");
    let set = t.load();
    let cmd = set.find("git:commit").expect("nested command");
    assert_eq!(cmd.template, "Commit it");
    assert_eq!(set.list.len(), 1);
}

#[test]
fn load_project_layer_overrides_user() {
    let t = TempTree::new("precedence");
    t.write("cfg/commands/foo.md", "USER-FOO\n");
    t.write("work/.oir/commands/foo.md", "PROJECT-FOO\n");
    let set = t.load();
    assert_eq!(set.list.len(), 1);
    assert_eq!(set.find("foo").expect("foo").template, "PROJECT-FOO");
}

#[test]
fn load_user_layer_available_when_not_overridden() {
    let t = TempTree::new("user-layer");
    t.write("cfg/commands/only-user.md", "USER-ONLY\n");
    let set = t.load();
    assert_eq!(
        set.find("only-user").expect("user cmd").template,
        "USER-ONLY"
    );
}

#[test]
fn load_reserved_and_invalid_names_skipped_others_load() {
    let t = TempTree::new("reserved");
    t.write("cfg/commands/compact.md", "nope\n");
    t.write("cfg/commands/skills.md", "nope\n");
    t.write("cfg/commands/Bad.md", "nope\n");
    t.write("cfg/commands/good.md", "GOOD\n");
    let set = t.load();
    assert_eq!(set.list.len(), 1);
    assert!(set.find("good").is_some());
    assert!(set.find("compact").is_none());
    assert!(set.find("skills").is_none());
    assert_eq!(set.warnings.len(), 3, "warnings: {:?}", set.warnings);
}

#[test]
fn load_skips_oversize_file() {
    let t = TempTree::new("oversize");
    let big = "x".repeat(usize::try_from(MAX_COMMAND_BYTES).unwrap_or(usize::MAX) + 1);
    t.write("cfg/commands/big.md", &big);
    t.write("cfg/commands/small.md", "SMALL\n");
    let set = t.load();
    assert!(set.find("big").is_none());
    assert!(set.find("small").is_some());
}

#[test]
fn load_skips_unterminated_frontmatter() {
    let t = TempTree::new("unterminated");
    t.write("cfg/commands/bad.md", "---\nname: x\n");
    t.write("cfg/commands/good.md", "GOOD\n");
    let set = t.load();
    assert!(set.find("bad").is_none(), "list: {:?}", set.list);
    assert!(set.find("good").is_some());
    assert_eq!(set.warnings.len(), 1);
}

#[test]
fn load_skips_dotfiles_and_non_md() {
    let t = TempTree::new("dotfiles");
    t.write("cfg/commands/.hidden.md", "HIDDEN\n");
    t.write("cfg/commands/notes.txt", "TEXT\n");
    t.write("cfg/commands/visible.md", "VIS\n");
    let set = t.load();
    assert_eq!(set.list.len(), 1);
    assert!(set.find("visible").is_some());
}

#[test]
fn load_frontmatter_fields_parsed() {
    let t = TempTree::new("frontmatter");
    t.write(
        "cfg/commands/foo.md",
        "---\ndescription: Do a thing\nargument-hint: <a> [b]\nmodel: group/flash\n---\nBody text\n",
    );
    let set = t.load();
    let cmd = set.find("foo").expect("foo");
    assert_eq!(cmd.description, "Do a thing");
    assert_eq!(cmd.argument_hint, "<a> [b]");
    assert_eq!(cmd.model, "group/flash");
    assert_eq!(cmd.template, "Body text");
}

#[test]
fn load_description_defaults_from_first_line() {
    let t = TempTree::new("description-default");
    t.write("cfg/commands/foo.md", "First line here\nsecond line\n");
    let set = t.load();
    let cmd = set.find("foo").expect("foo");
    assert_eq!(cmd.description, "First line here");
    assert_eq!(cmd.argument_hint, "");
    assert_eq!(cmd.model, "");
}

#[test]
fn load_description_default_truncated_to_80_bytes() {
    let t = TempTree::new("description-trunc");
    let body = format!("{}\nrest\n", "a".repeat(100));
    t.write("cfg/commands/foo.md", &body);
    let set = t.load();
    let cmd = set.find("foo").expect("foo");
    assert_eq!(cmd.description.len(), 80);
}

#[test]
fn load_no_config_dir_still_loads_project() {
    let t = TempTree::new("no-config");
    t.write("work/.oir/commands/foo.md", "PROJ\n");
    let (_cfg, cwd) = t.cfg_and_cwd();
    let set = CommandSet::load(None, &cwd);
    assert!(set.find("foo").is_some());
}
