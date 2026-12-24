use super::super::frontmatter::valid_name;
use super::*;

#[test]
fn skills_frontmatter_variants_and_validation() {
    let doc = parse_frontmatter("---\n# comment\nname: \"quoted-name\"\ndescription: >\n  Work with PDFs:\n  fill forms.\nmetadata:\n  version: 2\n---\n\n# Body\ntext\n").unwrap();
    assert_eq!(doc.get("name"), Some("quoted-name"));
    assert_eq!(doc.get("description"), Some("Work with PDFs: fill forms."));
    assert_eq!(doc.get("version"), None);
    assert_eq!(doc.body, "# Body\ntext");
    let doc =
        parse_frontmatter("---\nname: lit\ndescription: |\n  line one\n  line two\n---\nbody\n")
            .unwrap();
    assert_eq!(doc.get("description"), Some("line one\nline two\n"));
    assert_eq!(
        first_line(doc.get("description").unwrap(), 1024),
        "line one"
    );
    let doc = parse_frontmatter("just text\n").unwrap();
    assert_eq!(
        doc.fields,
        [] as [(std::string::String, std::string::String); 0]
    );
    assert_eq!(doc.body, "just text");
    assert!(parse_frontmatter("---\nname: x\n").is_err());
    assert!(valid_name("pdf-tools_2"));
    assert!(valid_name("git:commit"));
    assert!(!valid_name("Bad"));
    assert!(!valid_name(":lead"));
    assert!(!valid_name("trail:"));
    assert!(!valid_name(""));
    assert!(!valid_name(&"a".repeat(65)));
    let l = layout("validation");
    write_skill(
        &l.cwd.join(".oir").join("skills"),
        "dir-named",
        "---\ndescription: uses dir name\n---\nBODY\n",
    );
    write_skill(
        &l.cwd.join(".oir").join("skills"),
        "reserved",
        &skill_md("skills", "reserved name", "BODY"),
    );
    write_skill(
        &l.cwd.join(".oir").join("skills"),
        "compact-skill",
        &skill_md("compact", "reserved too", "BODY"),
    );
    write_skill(
        &l.cwd.join(".oir").join("skills"),
        "no-desc",
        "---\nname: no-desc\n---\nBODY\n",
    );
    write_skill(
        &l.cwd.join(".oir").join("skills"),
        "unterminated",
        "---\nname: unterminated\ndescription: x\n",
    );
    fs::create_dir_all(l.cwd.join(".oir/skills/missing-md")).unwrap();
    let reg = Skills::load(&SkillsConfig::default(), &l.cwd, &l.env);
    assert_eq!(names(&reg), ["dir-named"]);
    assert_eq!(reg.find("dir-named").unwrap().description, "uses dir name");
    assert!(
        reg.issues.iter().any(|i| i.detail.contains("reserved")),
        "{:?}",
        reg.issues
    );
    assert!(
        reg.issues
            .iter()
            .any(|i| i.detail.contains("missing description")),
        "{:?}",
        reg.issues
    );
    assert!(
        reg.issues.iter().any(|i| i.detail.contains("unterminated")),
        "{:?}",
        reg.issues
    );
    assert!(
        reg.issues
            .iter()
            .any(|i| i.detail.contains("missing SKILL.md")),
        "{:?}",
        reg.issues
    );
    let empty = Skills::default();
    assert_eq!(empty.prompt_section(&l.cwd, &l.home), "");
}
