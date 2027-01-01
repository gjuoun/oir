//! pi-parity `<project_context>` section (OIR-116): per-directory context
//! files discovered from cwd up to the filesystem root plus the global
//! config-dir file, with linked-worktree shadowing skipped, rendered verbatim
//! as pi's `renderProjectContext`.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

pub(super) const CANDIDATES: [&str; 5] = [
    "AGENTS.override.md",
    "AGENTS.md",
    "AGENTS.MD",
    "CLAUDE.md",
    "CLAUDE.MD",
];

/// One discovered context file (absolute path + stripped UTF-8 content).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ContextFile {
    pub(crate) path: String,
    pub(crate) content: String,
}

fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub(super) fn resolve_abs(path: &Path) -> PathBuf {
    if path.is_absolute() {
        normalize(path)
    } else {
        normalize(&std::env::current_dir().unwrap_or_default().join(path))
    }
}

fn resolve_path(base: &Path, input: &str) -> PathBuf {
    let p = Path::new(input);
    if p.is_absolute() {
        normalize(p)
    } else {
        normalize(&base.join(p))
    }
}

fn canonicalize_path(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn path_key(path: &Path) -> String {
    let s = path.to_string_lossy().into_owned();
    if cfg!(windows) { s.to_lowercase() } else { s }
}

fn paths_equal(left: &Path, right: &Path) -> bool {
    path_key(left) == path_key(right)
}

fn is_path_within(parent: &Path, child: &Path) -> bool {
    let p = path_key(parent);
    let c = path_key(child);
    if c == p {
        return true;
    }
    let sep = std::path::MAIN_SEPARATOR;
    let prefix = if p.ends_with(sep) {
        p
    } else {
        format!("{p}{sep}")
    };
    c.starts_with(&prefix)
}

/// Metadata fingerprint (path + len + mtime_ns) of one context-file candidate.
pub(super) fn push_meta_fp(fp: &mut String, path: &Path, meta: Option<&std::fs::Metadata>) {
    let Some(m) = meta else {
        fp.push_str(&format!("{}:missing;", path.display()));
        return;
    };
    let ns = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    fp.push_str(&format!("{}:{}:{};", path.display(), m.len(), ns));
}

struct GitPaths {
    repo_dir: PathBuf,
    common_git_dir: PathBuf,
}

/// pi `findGitPaths`: walk up from cwd to the repo root (directory `.git`
/// or worktree `.git` file).
fn find_git_paths(cwd: &Path) -> Option<GitPaths> {
    let mut dir = cwd.to_path_buf();
    loop {
        let git_path = dir.join(".git");
        if git_path.exists() {
            let Ok(meta) = std::fs::metadata(&git_path) else {
                return None;
            };
            if meta.is_file() {
                let Ok(content) = std::fs::read_to_string(&git_path) else {
                    return None;
                };
                let content = content.trim();
                if let Some(rest) = content.strip_prefix("gitdir: ") {
                    let git_dir = resolve_path(&dir, rest.trim());
                    if !git_dir.join("HEAD").exists() {
                        return None;
                    }
                    let common_path = git_dir.join("commondir");
                    let common_git_dir = if common_path.exists() {
                        std::fs::read_to_string(&common_path)
                            .map_or_else(|_| git_dir.clone(), |t| resolve_path(&git_dir, t.trim()))
                    } else {
                        git_dir
                    };
                    return Some(GitPaths {
                        repo_dir: dir,
                        common_git_dir,
                    });
                }
            } else if meta.is_dir() {
                if !git_path.join("HEAD").exists() {
                    return None;
                }
                return Some(GitPaths {
                    repo_dir: dir,
                    common_git_dir: git_path,
                });
            }
        }
        let parent = dir.parent()?;
        if parent == dir {
            return None;
        }
        dir = parent.to_path_buf();
    }
}

/// pi `findShadowedContextFile`: the main repo's context file shadowed by a
/// nested linked worktree's own copy (same logical repo scope).
fn find_shadowed_context_file(
    cwd: &Path,
    walked: &[(PathBuf, Option<ContextFile>)],
) -> Option<PathBuf> {
    let git = find_git_paths(cwd)?;
    let common_git_dir = canonicalize_path(&git.common_git_dir);
    let worktree_root = canonicalize_path(&git.repo_dir);
    let main_repo_root = common_git_dir.parent()?.to_path_buf();
    if !is_path_within(&main_repo_root, &worktree_root)
        || paths_equal(&worktree_root, &main_repo_root)
    {
        return None;
    }
    if !paths_equal(
        &canonicalize_path(&main_repo_root.join(".git")),
        &common_git_dir,
    ) {
        return None;
    }
    let file = walked
        .iter()
        .find(|(dir, _)| paths_equal(&canonicalize_path(dir), &worktree_root))
        .and_then(|(_, file)| file.as_ref())?;
    let name = Path::new(&file.path).file_name()?;
    Some(main_repo_root.join(name))
}

/// pi `loadContextFileFromDir` + `loadProjectContextFiles` + the candidate
/// metadata fingerprint in one directory walk: global file (when an agent dir
/// is given) first, then ancestors from the root down to cwd. The
/// fingerprint (path + len + mtime_ns of every candidate in the global config
/// dir and from cwd up to the filesystem root) means editing AGENTS.md /
/// CLAUDE.md misses the daemon's cached bundle exactly like an edited
/// config.json does.
pub(crate) fn load_with_fingerprint(
    cwd: &Path,
    agent_dir: Option<&Path>,
) -> (Vec<ContextFile>, String) {
    let resolved_cwd = resolve_abs(cwd);
    let mut dirs: Vec<PathBuf> = Vec::new();
    dirs.extend(agent_dir.map(resolve_abs));
    let mut current = resolved_cwd.clone();
    loop {
        dirs.push(current.clone());
        let Some(parent) = current.parent() else {
            break;
        };
        if parent == current {
            break;
        }
        current = parent.to_path_buf();
    }
    let mut fp = String::new();
    let mut walked: Vec<(PathBuf, Option<ContextFile>)> = Vec::with_capacity(dirs.len());
    for dir in dirs {
        let mut found: Option<ContextFile> = None;
        for filename in CANDIDATES {
            let file_path = dir.join(filename);
            let meta = std::fs::metadata(&file_path).ok();
            push_meta_fp(&mut fp, &file_path, meta.as_ref());
            if found.is_some() {
                continue;
            }
            let Some(meta) = meta else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let Ok(bytes) = std::fs::read(&file_path) else {
                continue;
            };
            let Ok(text) = String::from_utf8(bytes) else {
                continue;
            };
            found = Some(ContextFile {
                path: file_path.to_string_lossy().into_owned(),
                content: strip_bom(&text).to_owned(),
            });
        }
        walked.push((dir, found));
    }
    let shadowed = find_shadowed_context_file(&resolved_cwd, &walked);
    let mut files: Vec<ContextFile> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let start = usize::from(agent_dir.is_some());
    if let Some(global) = walked[..start].first().and_then(|(_, f)| f.clone()) {
        seen.push(global.path.clone());
        files.push(global);
    }
    let mut ancestors: Vec<ContextFile> = Vec::new();
    for (dir, file) in &walked[start..] {
        let Some(file) = file else {
            continue;
        };
        let is_shadowed = shadowed.as_ref().is_some_and(|s| {
            let name = Path::new(&file.path).file_name().unwrap_or_default();
            paths_equal(&canonicalize_path(dir).join(name), s)
        });
        if !is_shadowed && !seen.contains(&file.path) {
            seen.push(file.path.clone());
            ancestors.insert(0, file.clone());
        }
    }
    files.append(&mut ancestors);
    (files, fp)
}
/// pi `loadProjectContextFiles`: global file (when an agent dir is given)
/// first, then ancestors from the root down to cwd.
pub(crate) fn load_project_context_files(cwd: &Path, agent_dir: Option<&Path>) -> Vec<ContextFile> {
    load_with_fingerprint(cwd, agent_dir).0
}
/// pi `renderProjectContext` wrapped in the `<project_context>` section;
/// None when no files were found (the section is omitted).
pub(crate) fn render_project_context(files: &[ContextFile]) -> Option<String> {
    if files.is_empty() {
        return None;
    }
    let mut parts: Vec<String> = vec!["Project-specific instructions and guidelines:".to_owned()];
    for file in files {
        parts.push(format!(
            "<project_instructions path=\"{}\">\n{}\n</project_instructions>",
            file.path, file.content
        ));
    }
    Some(format!(
        "<project_context>\n{}\n</project_context>",
        parts.join("\n\n")
    ))
}
/// Root section for `cwd` using an explicit env map's config dir.
pub(crate) fn section_in(cwd: &Path, env: &BTreeMap<String, String>) -> Option<String> {
    let agent_dir = crate::kernel::config::config_dir_from(env);
    let files = load_project_context_files(cwd, agent_dir.as_deref());
    render_project_context(&files)
}
/// Root section for `cwd` using the process env's config dir as agent dir.
pub(crate) fn section(cwd: &Path) -> Option<String> {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    section_in(cwd, &env)
}
