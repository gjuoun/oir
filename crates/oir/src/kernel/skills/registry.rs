use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use crate::kernel::config::{SkillsConfig, config_dir_from};

use super::frontmatter::{
    MAX_SKILL_BYTES, Skill, SkillIssue, Skills, first_line, is_reserved, parse_frontmatter,
    valid_name,
};
use super::render::resolve_configured_root;

pub(super) fn normalize_path(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::RootDir => out.push("/"),
            Component::Prefix(pr) => out.push(pr.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(s) => out.push(s),
        }
    }
    out
}

pub(super) fn resolve_against(cwd: &Path, p: &Path) -> PathBuf {
    if p.is_absolute() {
        normalize_path(p)
    } else {
        normalize_path(&cwd.join(p))
    }
}

fn under_str(p: &str, dir: &str) -> bool {
    !dir.is_empty()
        && p.len() > dir.len() + 1
        && p.starts_with(dir)
        && p.as_bytes().get(dir.len()) == Some(&b'/')
}

fn short_path(p: &Path, cwd: &Path, home: &Path) -> String {
    let ps = p.to_string_lossy();
    let cwd_s = cwd.to_string_lossy().trim_end_matches('/').to_owned();
    let home_s = home.to_string_lossy().trim_end_matches('/').to_owned();
    if under_str(&ps, &cwd_s) {
        return ps[cwd_s.len() + 1..].to_owned();
    }
    if under_str(&ps, &home_s) {
        return format!("~/{}", &ps[home_s.len() + 1..]);
    }
    ps.into_owned()
}

impl Skills {
    pub fn load(cfg: &SkillsConfig, cwd: &Path, env: &BTreeMap<String, String>) -> Skills {
        fn push_root(roots: &mut Vec<PathBuf>, p: &Path) {
            let norm = normalize_path(p);
            if !norm.as_os_str().is_empty() && !roots.contains(&norm) {
                roots.push(norm);
            }
        }
        let mut reg = Skills::default();
        let home = env
            .get("HOME")
            .map(String::as_str)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let mut roots: Vec<PathBuf> = Vec::new();
        if cfg.shared_roots
            && let Some(h) = &home
        {
            push_root(&mut roots, &h.join(".agents").join("skills"));
        }
        if let Some(dir) = config_dir_from(env) {
            push_root(&mut roots, &dir.join("skills"));
        }
        if cfg.shared_roots {
            push_root(&mut roots, &cwd.join(".agents").join("skills"));
        }
        push_root(&mut roots, &cwd.join(".oir").join("skills"));
        for sr in &cfg.roots {
            if sr.path.is_empty() {
                continue;
            }
            if let Some(p) = resolve_configured_root(sr, cwd, home.as_deref(), &mut reg.issues) {
                push_root(&mut roots, &p);
            }
        }
        for root in &roots {
            reg.load_root(root, cfg);
        }
        reg.list.sort_by(|a, b| a.name.cmp(&b.name));
        reg
    }

    fn load_root(&mut self, root: &Path, cfg: &SkillsConfig) {
        let Ok(read_dir) = std::fs::read_dir(root) else {
            return;
        };
        let mut entries: Vec<PathBuf> = Vec::new();
        for ent in read_dir.flatten() {
            let name_s = ent.file_name().to_string_lossy().into_owned();
            if name_s.is_empty() || name_s.starts_with('.') {
                continue;
            }
            match ent.metadata() {
                Ok(md) if md.is_dir() => entries.push(ent.path()),
                _ => {}
            }
        }
        entries.sort();
        for dir in entries {
            let dir_name = dir
                .file_name()
                .map_or_default(|s| s.to_string_lossy().into_owned());
            let path = dir.join("SKILL.md");
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    self.issues.push(SkillIssue {
                        path: dir.clone(),
                        detail: "missing SKILL.md".to_owned(),
                    });
                    continue;
                }
                Err(e) => {
                    self.issues.push(SkillIssue {
                        path: path.clone(),
                        detail: format!("unreadable SKILL.md: {e}"),
                    });
                    continue;
                }
            };
            if bytes.len() > MAX_SKILL_BYTES {
                self.issues.push(SkillIssue {
                    path: path.clone(),
                    detail: "SKILL.md exceeds the 1 MiB size limit".to_owned(),
                });
                continue;
            }
            let Ok(text) = String::from_utf8(bytes) else {
                self.issues.push(SkillIssue {
                    path: path.clone(),
                    detail: "SKILL.md is not valid UTF-8".to_owned(),
                });
                continue;
            };
            let doc = match parse_frontmatter(&text) {
                Ok(d) => d,
                Err(detail) => {
                    self.issues.push(SkillIssue {
                        path: path.clone(),
                        detail,
                    });
                    continue;
                }
            };
            let name = doc.get("name").map_or(dir_name, str::to_owned);
            if cfg.is_excluded(&name) {
                if !self.excluded.contains(&name) {
                    self.excluded.push(name);
                }
                continue;
            }
            if !valid_name(&name) {
                self.issues.push(SkillIssue {
                    path: path.clone(),
                    detail: format!("invalid name {name:?}"),
                });
                continue;
            }
            if is_reserved(&name) {
                self.issues.push(SkillIssue {
                    path: path.clone(),
                    detail: format!("reserved name {name:?}"),
                });
                continue;
            }
            let desc = doc.get("description").unwrap_or("");
            if desc.is_empty() {
                self.issues.push(SkillIssue {
                    path: path.clone(),
                    detail: "missing description".to_owned(),
                });
                continue;
            }
            let skill = Skill {
                name: name.clone(),
                description: first_line(desc, 1024),
                dir: dir.clone(),
                path: path.clone(),
            };
            if let Some(slot) = self.list.iter_mut().find(|x| x.name == name) {
                *slot = skill;
            } else {
                self.list.push(skill);
            }
        }
    }

    pub fn find(&self, name: &str) -> Option<&Skill> {
        self.list.iter().find(|s| s.name == name)
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn prompt_section(&self, cwd: &Path, home: &Path) -> String {
        if self.list.is_empty() {
            return String::new();
        }
        let mut out = String::from(
            "\n\n<skills>\nSkills are folders of instructions for specific kinds of tasks. When the task matches a skill's description, read its SKILL.md before you start and follow it. Paths in a skill are relative to its folder.\n",
        );
        for s in &self.list {
            out.push_str(&format!(
                "- {}: {} ({})\n",
                s.name,
                s.description,
                short_path(&s.path, cwd, home)
            ));
        }
        out.push_str("</skills>");
        out
    }
}
