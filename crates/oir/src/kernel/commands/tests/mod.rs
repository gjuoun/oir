use super::*;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempTree {
    root: PathBuf,
}

impl TempTree {
    fn new(test: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "oir-commands-test-{}-{test}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("temp root");
        Self { root }
    }

    fn write(&self, rel: &str, content: &str) -> PathBuf {
        let path = self.root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("parent");
        }
        fs::write(&path, content).expect("write fixture");
        path
    }

    fn cfg_and_cwd(&self) -> (PathBuf, PathBuf) {
        let cfg = self.root.join("cfg");
        let cwd = self.root.join("work");
        fs::create_dir_all(&cfg).expect("cfg");
        fs::create_dir_all(&cwd).expect("work");
        (cfg, cwd)
    }

    fn load(&self) -> CommandSet {
        let (cfg, cwd) = self.cfg_and_cwd();
        CommandSet::load(Some(&cfg), &cwd)
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn foo_set() -> (TempTree, CommandSet) {
    let t = TempTree::new("set");
    t.write("cfg/commands/foo.md", "FOO [$ARGUMENTS]\n");
    let set = t.load();
    (t, set)
}

mod expand;
mod load;
mod render;
