use super::super::project_context::{
    ContextFile, load_project_context_files, render_project_context,
};
use super::*;
#[test]
fn project_context_collects_cwd_and_ancestors() {
    let root = temp_dir("pc-ancestors");
    let child = root.join("a").join("b");
    std::fs::create_dir_all(&child).expect("child dirs");
    std::fs::write(root.join("AGENTS.md"), "PARENT RULES").expect("parent file");
    std::fs::write(child.join("AGENTS.md"), "CWD RULES").expect("cwd file");
    let rendered =
        render_project_context(&load_project_context_files(&child, None)).expect("section");
    assert!(
        rendered
            .starts_with("<project_context>\nProject-specific instructions and guidelines:\n\n")
    );
    let parent_at = rendered.find("PARENT RULES").expect("parent content");
    let cwd_at = rendered.find("CWD RULES").expect("cwd content");
    assert!(parent_at < cwd_at);
    assert!(rendered.contains(&format!(
        "<project_instructions path=\"{}\">\nPARENT RULES\n</project_instructions>",
        root.join("AGENTS.md").display()
    )));
    assert!(rendered.ends_with("</project_context>"));
    let _ = std::fs::remove_dir_all(&root);
}
#[test]
fn project_context_override_and_candidate_precedence() {
    let root = temp_dir("pc-override");
    let sub = root.join("sub");
    std::fs::create_dir_all(&sub).expect("sub dir");
    std::fs::write(sub.join("AGENTS.md"), "PLAIN").expect("plain");
    std::fs::write(sub.join("CLAUDE.md"), "CLAUDE").expect("claude");
    std::fs::write(sub.join("AGENTS.override.md"), "\u{feff}OVERRIDE").expect("override");
    let rendered =
        render_project_context(&load_project_context_files(&sub, None)).expect("section");
    has(&rendered, "OVERRIDE");
    lacks(&rendered, "PLAIN");
    lacks(&rendered, "CLAUDE");
    assert!(!rendered.contains('\u{feff}'));
    std::fs::remove_file(sub.join("AGENTS.override.md")).expect("remove override");
    let rendered =
        render_project_context(&load_project_context_files(&sub, None)).expect("section");
    has(&rendered, "PLAIN");
    lacks(&rendered, "CLAUDE");
    let _ = std::fs::remove_dir_all(&root);
}
#[test]
fn project_context_absent_when_no_files() {
    let root = temp_dir("pc-absent");
    let files = load_project_context_files(&root, None);
    assert_eq!(files.len(), 0);
    assert_eq!(render_project_context(&files), None);
    let _ = std::fs::remove_dir_all(&root);
}
#[test]
fn project_context_global_file_comes_first() {
    let root = temp_dir("pc-global");
    let agent_dir = root.join("agent");
    let work = root.join("work");
    std::fs::create_dir_all(&agent_dir).expect("agent dir");
    std::fs::create_dir_all(&work).expect("work dir");
    std::fs::write(agent_dir.join("AGENTS.md"), "GLOBAL RULES").expect("global");
    std::fs::write(work.join("AGENTS.md"), "LOCAL RULES").expect("local");
    let files = load_project_context_files(&work, Some(&agent_dir));
    assert_eq!(files.len(), 2);
    let rendered = render_project_context(&files).expect("section");
    let global_at = rendered.find("GLOBAL RULES").expect("global content");
    let local_at = rendered.find("LOCAL RULES").expect("local content");
    assert!(global_at < local_at);
    let _ = std::fs::remove_dir_all(&root);
}
fn git(cwd: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run git");
    assert!(out.status.success());
}
#[test]
fn project_context_worktree_shadow_skips_main_repo() {
    let main = temp_dir("pc-wt");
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
    has(&rendered, "WORKTREE RULES");
    lacks(&rendered, "MAIN REPO RULES");
    assert_eq!(files.len(), 1);
    let _ = std::fs::remove_dir_all(&main);
}
