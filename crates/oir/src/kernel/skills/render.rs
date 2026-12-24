use std::path::{Path, PathBuf};

use crate::kernel::config::SkillRoot;

use super::frontmatter::{
    MAX_SKILL_BYTES, Skill, SkillIssue, Skills, first_line, parse_frontmatter, trim_space,
};
use super::registry::{normalize_path, resolve_against};

/// Render one skill for `/<name>`: body plus folder listing.
pub fn render(skill: &Skill) -> Option<String> {
    let bytes = std::fs::read(&skill.path).ok()?;
    if bytes.len() > MAX_SKILL_BYTES {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    let body = parse_frontmatter(&text).map_or_else(|_| trim_space(&text).to_owned(), |d| d.body);
    let mut out = format!(
        "<skill name=\"{}\" dir=\"{}\">\n{body}\n</skill>",
        skill.name,
        skill.dir.display()
    );
    let mut files: Vec<String> = Vec::new();
    list_files(&skill.dir, "", &mut files, 0);
    files.sort();
    if files.len() > 1 {
        out.push_str("\nFiles in this skill's folder (read them with paths under the dir above when the instructions call for it):\n");
        for (i, f) in files.iter().enumerate() {
            if i >= 200 {
                out.push_str(&format!("\u{2026} {} more\n", files.len() - i));
                break;
            }
            out.push_str(&format!("- {f}\n"));
        }
    }
    Some(out)
}

fn list_files(dir: &Path, rel: &str, out: &mut Vec<String>, depth: u8) {
    if depth > 6 || out.len() > 1000 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().into_owned();
        if name.is_empty() || name.starts_with('.') {
            continue;
        }
        let r = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        let is_dir = ent.metadata().is_ok_and(|m| m.is_dir());
        if is_dir {
            list_files(&ent.path(), &r, out, depth + 1);
        } else {
            out.push(r);
        }
    }
}

/// Expand `/<name> [args]` against the registry; None = leave unchanged.
pub fn expand_slash(reg: &Skills, _cwd: &Path, text: &str) -> Option<String> {
    let trimmed = trim_space(text);
    let bytes = trimmed.as_bytes();
    if bytes.len() <= 1 || bytes[0] != b'/' || bytes[1] == b'/' || bytes[1] == b' ' {
        return None;
    }
    let rest = &trimmed[1..];
    let end = rest.find([' ', '\t', '\r', '\n']).unwrap_or(rest.len());
    let (name, args_raw) = rest.split_at(end);
    if name.is_empty() {
        return None;
    }
    let skill = reg.find(name)?;
    let rendered = render(skill)?;
    let args = trim_space(args_raw);
    if args.is_empty() {
        Some(format!("{rendered}\n\nUse this skill now."))
    } else {
        Some(format!("{rendered}\n\nUse this skill for: {args}"))
    }
}

/// `/skills` listing text (headless `-p "/skills"` and future REPL share it).
pub fn list_text(reg: &Skills) -> String {
    if reg.list.is_empty() {
        return "no skills installed (add folders with a SKILL.md to .oir/skills or <config dir>/skills)\n".to_owned();
    }
    let mut out = String::new();
    for s in &reg.list {
        out.push_str(&format!(
            "{}  {}\n{}\n",
            s.name,
            first_line(&s.description, 120),
            s.path.display()
        ));
    }
    out
}

pub(super) fn resolve_configured_root(
    sr: &SkillRoot,
    cwd: &Path,
    home: Option<&Path>,
    issues: &mut Vec<SkillIssue>,
) -> Option<PathBuf> {
    if sr.trusted {
        let raw = &sr.path;
        let expanded: PathBuf = if raw == "~" {
            home?.to_path_buf()
        } else if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
            home?.join(rest)
        } else {
            PathBuf::from(raw)
        };
        return Some(resolve_against(cwd, &expanded));
    }
    let raw = &sr.path;
    let raw_path = Path::new(raw);
    if raw_path.is_absolute() || raw == "~" || raw.starts_with("~/") || raw.starts_with("~\\") {
        issues.push(SkillIssue {
            path: PathBuf::from(raw),
            detail: "untrusted root outside project".to_owned(),
        });
        return None;
    }
    let resolved = resolve_against(cwd, raw_path);
    let cwd_norm = normalize_path(cwd);
    let cwd_s = cwd_norm.to_string_lossy();
    let res_s = resolved.to_string_lossy();
    let inside = resolved == cwd_norm || res_s.strip_prefix(&format!("{cwd_s}/")).is_some();
    if !inside {
        issues.push(SkillIssue {
            path: resolved,
            detail: "untrusted root outside project".to_owned(),
        });
        return None;
    }
    if let (Ok(canon_cwd), Ok(canon_root)) =
        (std::fs::canonicalize(cwd), std::fs::canonicalize(&resolved))
    {
        let cc = canon_cwd.to_string_lossy();
        let cr = canon_root.to_string_lossy();
        if !(canon_root == canon_cwd || cr.strip_prefix(&format!("{cc}/")).is_some()) {
            issues.push(SkillIssue {
                path: resolved,
                detail: "untrusted root resolves outside project".to_owned(),
            });
            return None;
        }
    }
    Some(resolved)
}
