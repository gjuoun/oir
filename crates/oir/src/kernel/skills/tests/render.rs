use super::*;

#[test]
fn skills_render_and_expand() {
    let l = layout("render");
    write_skill(
        &l.cwd.join(".oir").join("skills"),
        "local-skill",
        &skill_md("local-skill", "local skill", "LOCAL-BODY-42"),
    );
    let dir = l.cwd.join(".oir/skills/local-skill");
    fs::write(dir.join("reference.md"), "notes\n").unwrap();
    fs::create_dir_all(dir.join("sub")).unwrap();
    fs::write(dir.join("sub/nested.txt"), "nested\n").unwrap();
    fs::write(dir.join(".hidden"), "secret\n").unwrap();
    write_skill(
        &l.cwd.join(".oir").join("skills"),
        "solo",
        &skill_md("solo", "solo skill", "SOLO-BODY"),
    );
    let reg = Skills::load(&SkillsConfig::default(), &l.cwd, &l.env);

    let rendered = render(reg.find("local-skill").unwrap()).unwrap();
    assert!(
        rendered.starts_with(&format!(
            "<skill name=\"local-skill\" dir=\"{}\">\nLOCAL-BODY-42\n</skill>",
            dir.display()
        )),
        "{rendered}"
    );
    assert!(
        rendered.contains("Files in this skill's folder"),
        "{rendered}"
    );
    assert!(rendered.contains("- SKILL.md"), "{rendered}");
    assert!(rendered.contains("- reference.md"), "{rendered}");
    assert!(rendered.contains("- sub/nested.txt"), "{rendered}");
    assert!(!rendered.contains(".hidden"), "{rendered}");

    let solo = render(reg.find("solo").unwrap()).unwrap();
    assert!(solo.contains("SOLO-BODY"), "{solo}");
    assert!(!solo.contains("Files in this skill's folder"), "{solo}");

    let with_args = expand_slash(&reg, &l.cwd, "/local-skill fix the widget").unwrap();
    assert!(
        with_args.starts_with("<skill name=\"local-skill\""),
        "{with_args}"
    );
    assert!(
        with_args.ends_with("\n\nUse this skill for: fix the widget"),
        "{with_args}"
    );
    let no_args = expand_slash(&reg, &l.cwd, "  /solo  ").unwrap();
    assert!(no_args.ends_with("\n\nUse this skill now."), "{no_args}");
    assert_eq!(expand_slash(&reg, &l.cwd, "/no-such-skill do it"), None);
    assert_eq!(expand_slash(&reg, &l.cwd, "hello"), None);
    assert_eq!(expand_slash(&reg, &l.cwd, "//local-skill"), None);
    assert_eq!(expand_slash(&reg, &l.cwd, "/ local-skill"), None);
    assert_eq!(expand_slash(&reg, &l.cwd, "/"), None);
}

#[test]
fn skills_list_text() {
    let l = layout("list");
    assert_eq!(
        list_text(&Skills::default()),
        "no skills installed (add folders with a SKILL.md to .oir/skills or <config dir>/skills)\n"
    );
    write_skill(
        &l.cwd.join(".oir").join("skills"),
        "local-skill",
        &skill_md("local-skill", "from project .oir skills", "LOCAL-BODY"),
    );
    let reg = Skills::load(&SkillsConfig::default(), &l.cwd, &l.env);
    let text = list_text(&reg);
    let abs = l.cwd.join(".oir/skills/local-skill/SKILL.md");
    assert_eq!(
        text,
        format!("local-skill  from project .oir skills\n{}\n", abs.display())
    );
    assert!(!text.contains("LOCAL-BODY"));
}
