use super::*;
use crate::kernel::turn::layerfs::section;

fn fake_release(root: &Path) -> PathBuf {
    let release = root.join("release");
    let bin = release.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let exe = bin.join("layerfs");
    std::fs::write(&exe, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let skill_dir = release.join("skills").join("develop-in-layerfs");
    std::fs::create_dir_all(&skill_dir).unwrap();
    std::fs::write(skill_dir.join("SKILL.md"), "# skill\n").unwrap();
    release
}

#[test]
fn layerfs_section_points_at_installed_skill_and_workflow() {
    let root = temp_dir("layerfs-installed");
    let release = fake_release(&root);
    let path_env = release.join("bin");
    let text = section(Some(path_env.to_str().unwrap()), "sid123");
    let skill = release.join("skills/develop-in-layerfs/SKILL.md");
    assert!(text.starts_with("<layerfs>\n"), "{text}");
    assert!(text.trim_end().ends_with("</layerfs>"), "{text}");
    assert!(text.contains(&skill.display().to_string()), "{text}");
    assert!(text.contains("layerfs help <family> <call>"), "{text}");
    assert!(
        text.contains("git worktrees are mutually exclusive"),
        "{text}"
    );
    assert!(
        text.contains("layerfs branch fork --caller <caller> <project> <task> main"),
        "{text}"
    );
    assert!(text.contains("oir_sid123"), "{text}");
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn layerfs_section_follows_symlink_to_release() {
    let root = temp_dir("layerfs-symlink");
    let release = fake_release(&root);
    let link_dir = root.join("local-bin");
    std::fs::create_dir_all(&link_dir).unwrap();
    std::os::unix::fs::symlink(
        release.join("bin").join("layerfs"),
        link_dir.join("layerfs"),
    )
    .unwrap();
    let text = section(Some(link_dir.to_str().unwrap()), "sid-sym");
    let skill = std::fs::canonicalize(release.join("skills/develop-in-layerfs/SKILL.md")).unwrap();
    assert!(text.contains(&skill.display().to_string()), "{text}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn layerfs_section_missing_binary_asks_to_install() {
    let root = temp_dir("layerfs-missing");
    let empty = root.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    for path_env in [Some(empty.to_str().unwrap()), None, Some("")] {
        let text = section(path_env, "sid");
        assert!(text.starts_with("<layerfs>\n"), "{text}");
        assert!(text.contains("is not installed"), "{text}");
        assert!(text.contains("install.sh | sh"), "{text}");
        assert!(!text.contains("Recommended workflow"), "{text}");
    }
    // A non-executable `layerfs` file on PATH does not count as installed.
    let exe = empty.join("layerfs");
    std::fs::write(&exe, "not executable").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    let text = section(Some(empty.to_str().unwrap()), "sid");
    assert!(text.contains("is not installed"), "{text}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn layerfs_section_is_root_only_between_rules_and_codemode() {
    let root = temp_dir("layerfs-setup");
    let base: Arc<str> = Arc::from("BASE");
    let lf: Arc<str> = Arc::from("<layerfs>\nLF-MARKER\n</layerfs>");
    let setup = TurnSetup::root_with(
        Limits::default(),
        Subagents::On,
        Some(&base),
        None,
        &root,
        None,
        Some(&lf),
    );
    let sys = setup.system.as_ref();
    let at = |needle: &str| {
        sys.find(needle)
            .unwrap_or_else(|| panic!("missing {needle}"))
    };
    assert!(at("<rules>") < at("LF-MARKER"));
    assert!(at("LF-MARKER") < at("<codemode>"));
    let child = TurnSetup::worker(
        1,
        Subagents::On,
        Limits::default(),
        &setup.base_system,
        setup.cwd.clone(),
        setup.project_context.clone(),
        None,
        None,
    );
    assert!(!child.system.contains("LF-MARKER"), "{}", child.system);
    let _ = std::fs::remove_dir_all(&root);
}
