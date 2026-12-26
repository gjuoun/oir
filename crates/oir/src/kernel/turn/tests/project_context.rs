use super::super::project_context::{
    ContextFile, load_project_context_files, render_project_context,
};
use std::path::{Path, PathBuf};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("oir-pc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn project_context_collects_cwd_and_ancestors() {
    let root = temp_dir("ancestors");
    let child = root.join("a").join("b");
    std::fs::create_dir_all(&child).expect("child dirs");
    std::fs::write(root.join("AGENTS.md"), "PARENT RULES").expect("parent file");
    std::fs::write(child.join("AGENTS.md"), "CWD RULES").expect("cwd file");
    let files = load_project_context_files(&child, None);
    let rendered = render_project_context(&files).expect("section");
    assert!(
        rendered
            .starts_with("<project_context>\nProject-specific instructions and guidelines:\n\n"),
        "{rendered}"
    );
    let parent_at = rendered.find("PARENT RULES").expect("parent content");
    let cwd_at = rendered.find("CWD RULES").expect("cwd content");
    assert!(parent_at < cwd_at, "ancestor comes before cwd: {rendered}");
    assert!(
        rendered.contains(&format!(
            "<project_instructions path=\"{}\">\nPARENT RULES\n</project_instructions>",
            root.join("AGENTS.md").display()
        )),
        "{rendered}"
    );
    assert!(rendered.ends_with("</project_context>"), "{rendered}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn project_context_override_and_candidate_precedence() {
    let root = temp_dir("override");
    let sub = root.join("sub");
    std::fs::create_dir_all(&sub).expect("sub dir");
    std::fs::write(sub.join("AGENTS.md"), "PLAIN").expect("plain");
    std::fs::write(sub.join("CLAUDE.md"), "CLAUDE").expect("claude");
    std::fs::write(sub.join("AGENTS.override.md"), "\u{feff}OVERRIDE").expect("override");
    let files = load_project_context_files(&sub, None);
    let rendered = render_project_context(&files).expect("section");
    assert!(rendered.contains("OVERRIDE"), "{rendered}");
    assert!(!rendered.contains("PLAIN"), "{rendered}");
    assert!(!rendered.contains("CLAUDE"), "{rendered}");
    assert!(!rendered.contains('\u{feff}'), "BOM stripped: {rendered}");
    std::fs::remove_file(sub.join("AGENTS.override.md")).expect("remove override");
    let files = load_project_context_files(&sub, None);
    let rendered = render_project_context(&files).expect("section");
    assert!(rendered.contains("PLAIN"), "{rendered}");
    assert!(!rendered.contains("CLAUDE"), "{rendered}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn project_context_absent_when_no_files() {
    let root = temp_dir("absent");
    let files = load_project_context_files(&root, None);
    assert!(files.is_empty(), "{files:?}");
    assert_eq!(render_project_context(&files), None);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn project_context_global_file_comes_first() {
    let root = temp_dir("global");
    let agent_dir = root.join("agent");
    let work = root.join("work");
    std::fs::create_dir_all(&agent_dir).expect("agent dir");
    std::fs::create_dir_all(&work).expect("work dir");
    std::fs::write(agent_dir.join("AGENTS.md"), "GLOBAL RULES").expect("global");
    std::fs::write(work.join("AGENTS.md"), "LOCAL RULES").expect("local");
    let files = load_project_context_files(&work, Some(&agent_dir));
    assert_eq!(files.len(), 2, "{files:?}");
    let rendered = render_project_context(&files).expect("section");
    let global_at = rendered.find("GLOBAL RULES").expect("global content");
    let local_at = rendered.find("LOCAL RULES").expect("local content");
    assert!(global_at < local_at, "global before ancestors: {rendered}");
    let _ = std::fs::remove_dir_all(&root);
}

fn git(cwd: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn project_context_worktree_shadow_skips_main_repo() {
    let main = temp_dir("wt");
    git(&main, &["init", "-q"]);
    git(
        &main,
        &[
            "-c",
            "user.email=t@e.com",
            "-c",
            "user.name=t",
            "commit",
            "--allow-empty",
            "-q",
            "-m",
            "init",
        ],
    );
    std::fs::write(main.join("AGENTS.md"), "MAIN REPO RULES").expect("main file");
    let wt = main.join("wt");
    git(
        &main,
        &["worktree", "add", "-q", "-b", "wt", &wt.to_string_lossy()],
    );
    std::fs::write(wt.join("AGENTS.md"), "WORKTREE RULES").expect("wt file");
    let files: Vec<ContextFile> = load_project_context_files(&wt, None);
    let rendered = render_project_context(&files).expect("section");
    assert!(rendered.contains("WORKTREE RULES"), "{rendered}");
    assert!(
        !rendered.contains("MAIN REPO RULES"),
        "shadowed main repo file skipped: {rendered}"
    );
    assert!(files.len() == 1, "{files:?}");
    let _ = std::fs::remove_dir_all(&main);
}
