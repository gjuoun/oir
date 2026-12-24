use super::*;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::kernel::config::SkillsConfig;
static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);
impl TempDir {
    fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "oir-skills-test-{}-{}-{}",
            std::process::id(),
            n,
            tag
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_skill(root: &Path, dir: &str, content: &str) {
    let d = root.join(dir);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("SKILL.md"), content).unwrap();
}

fn skill_md(name: &str, desc: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: {desc}\n---\n{body}\n")
}

struct Layout {
    tmp: TempDir,
    home: PathBuf,
    cfg_dir: PathBuf,
    cwd: PathBuf,
    env: BTreeMap<String, String>,
}

fn layout(tag: &str) -> Layout {
    let tmp = TempDir::new(tag);
    let home = tmp.0.join("home");
    let cfg_dir = tmp.0.join("config");
    let cwd = tmp.0.join("work");
    fs::create_dir_all(&cwd).unwrap();
    let env = BTreeMap::from([
        ("HOME".to_string(), home.display().to_string()),
        ("OIR_CONFIG_DIR".to_string(), cfg_dir.display().to_string()),
    ]);
    Layout {
        tmp,
        home,
        cfg_dir,
        cwd,
        env,
    }
}

fn names(reg: &Skills) -> Vec<&str> {
    reg.list.iter().map(|s| s.name.as_str()).collect()
}

mod discovery;
mod render;
mod validation;
