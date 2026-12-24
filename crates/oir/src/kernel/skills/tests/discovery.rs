use super::*;
use crate::kernel::config::SkillRoot;

#[test]
fn skills_discovery_order_override_exclude_and_prompt() {
    let l = layout("order");
    write_skill(
        &l.home.join(".agents").join("skills"),
        "shared-user",
        &skill_md("shared-user", "from home shared root", "SHARED-BODY"),
    );
    write_skill(
        &l.home.join(".agents").join("skills"),
        "home-only",
        &skill_md("home-only", "only home", "HOME-BODY"),
    );
    write_skill(
        &l.cfg_dir.join("skills"),
        "user-skill",
        &skill_md("user-skill", "from config dir", "CFG-BODY"),
    );
    write_skill(
        &l.cwd.join(".agents").join("skills"),
        "shared-proj",
        &skill_md("shared-proj", "from project shared", "PROJ-BODY"),
    );
    write_skill(
        &l.cwd.join(".oir").join("skills"),
        "local-skill",
        &skill_md("local-skill", "from project .oir skills", "LOCAL-BODY"),
    );
    write_skill(
        &l.cwd.join(".oir").join("skills"),
        "shared-user",
        &skill_md("shared-user", "overridden shared-user", "OVERRIDE-BODY"),
    );
    write_skill(
        &l.cwd.join(".oir").join("skills"),
        "excluded-skill",
        &skill_md("excluded-skill", "should be excluded", "EXC-BODY"),
    );
    write_skill(
        &l.cwd.join(".oir").join("skills"),
        "bad-name",
        &skill_md("BadName", "invalid uppercase", "BAD-BODY"),
    );
    let cfg = SkillsConfig {
        exclude: vec!["excluded-skill".to_owned()],
        ..SkillsConfig::default()
    };
    let reg = Skills::load(&cfg, &l.cwd, &l.env);
    assert_eq!(
        names(&reg),
        [
            "home-only",
            "local-skill",
            "shared-proj",
            "shared-user",
            "user-skill"
        ]
    );
    assert_eq!(
        reg.find("shared-user").unwrap().description,
        "overridden shared-user"
    );
    let section = reg.prompt_section(&l.cwd, &l.home);
    assert!(
        section.starts_with("\n\n<skills>\nSkills are folders of instructions"),
        "{section}"
    );
    assert!(
        section
            .contains("- local-skill: from project .oir skills (.oir/skills/local-skill/SKILL.md)"),
        "{section}"
    );
    assert!(
        section
            .contains("- shared-proj: from project shared (.agents/skills/shared-proj/SKILL.md)"),
        "{section}"
    );
    assert!(
        section.contains("- home-only: only home (~/.agents/skills/home-only/SKILL.md)"),
        "{section}"
    );
    assert!(
        section
            .contains("- shared-user: overridden shared-user (.oir/skills/shared-user/SKILL.md)"),
        "{section}"
    );
    assert!(
        section.contains(&format!(
            "- user-skill: from config dir ({})",
            l.cfg_dir.join("skills/user-skill/SKILL.md").display()
        )),
        "config-dir skill absolute path missing: {section}"
    );
    assert!(!section.contains("from home shared root"), "{section}");
    assert!(!section.contains("excluded-skill"), "{section}");
    assert!(!section.contains("BadName"), "{section}");
    for marker in [
        "LOCAL-BODY",
        "CFG-BODY",
        "PROJ-BODY",
        "OVERRIDE-BODY",
        "HOME-BODY",
    ] {
        assert!(!section.contains(marker), "body leaked {marker}: {section}");
    }
    assert!(section.ends_with("</skills>"));
    assert!(
        reg.issues.iter().any(|i| i.detail.contains("invalid name")),
        "{:?}",
        reg.issues
    );
}

#[test]
fn skills_shared_roots_false_skips_agents() {
    let l = layout("shared-off");
    write_skill(
        &l.home.join(".agents").join("skills"),
        "home-only",
        &skill_md("home-only", "home", "B"),
    );
    write_skill(
        &l.cwd.join(".agents").join("skills"),
        "shared-proj",
        &skill_md("shared-proj", "proj", "B"),
    );
    write_skill(
        &l.cwd.join(".oir").join("skills"),
        "local-skill",
        &skill_md("local-skill", "local", "B"),
    );
    let cfg = SkillsConfig {
        shared_roots: false,
        ..SkillsConfig::default()
    };
    let reg = Skills::load(&cfg, &l.cwd, &l.env);
    assert_eq!(names(&reg), ["local-skill"]);
}

#[test]
fn skills_extra_roots_trusted_and_untrusted() {
    let l = layout("roots");
    write_skill(
        &l.home.join("extra"),
        "custom-home",
        &skill_md("custom-home", "extra root", "CUSTOM-BODY"),
    );
    write_skill(
        &l.cwd.join("local-extra"),
        "oi-local",
        &skill_md("oi-local", "local extra", "LOCAL-EXTRA-BODY"),
    );
    write_skill(
        &l.tmp.0.join("outside-skills"),
        "escape",
        &skill_md("escape", "outside", "ESC-BODY"),
    );
    let cfg = SkillsConfig {
        roots: vec![
            SkillRoot {
                path: "~/extra".to_owned(),
                trusted: true,
            },
            SkillRoot {
                path: "local-extra".to_owned(),
                trusted: false,
            },
            SkillRoot {
                path: "/tmp/outside-skills".to_owned(),
                trusted: false,
            },
            SkillRoot {
                path: "../outside-skills".to_owned(),
                trusted: false,
            },
        ],
        ..SkillsConfig::default()
    };
    let reg = Skills::load(&cfg, &l.cwd, &l.env);
    assert_eq!(names(&reg), ["custom-home", "oi-local"]);
    let section = reg.prompt_section(&l.cwd, &l.home);
    assert!(
        section.contains("- custom-home: extra root (~/extra/custom-home/SKILL.md)"),
        "{section}"
    );
    assert!(
        section.contains("- oi-local: local extra (local-extra/oi-local/SKILL.md)"),
        "{section}"
    );
    assert!(
        reg.issues
            .iter()
            .filter(|i| i.detail.contains("outside project"))
            .count()
            >= 2,
        "{:?}",
        reg.issues
    );
}

#[cfg(unix)]
#[test]
fn skills_untrusted_symlink_escape_skipped() {
    let l = layout("symlink-escape");
    let outside_root = l.tmp.0.join("outside-root");
    write_skill(
        &outside_root,
        "escape",
        &skill_md("escape", "escaped", "ESC-BODY"),
    );
    std::os::unix::fs::symlink(&outside_root, l.cwd.join("link-root")).unwrap();
    let cfg = SkillsConfig {
        roots: vec![SkillRoot {
            path: "link-root".to_owned(),
            trusted: false,
        }],
        ..SkillsConfig::default()
    };
    let reg = Skills::load(&cfg, &l.cwd, &l.env);
    assert!(
        reg.find("escape").is_none(),
        "symlink escape must be skipped: {:?}",
        names(&reg)
    );
    assert!(
        reg.issues
            .iter()
            .any(|i| i.detail.contains("outside project")),
        "{:?}",
        reg.issues
    );
}
