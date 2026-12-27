//! Test-only temp tree: a unique directory with `cfg`/`work`/`home`
//! subdirectories, removed on drop so tests leave no `$TMPDIR` residue.

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Unique temp tree; derefs to its `cfg` directory.
pub(crate) struct TempTree {
    root: PathBuf,
    cfg: PathBuf,
    work: PathBuf,
    home: PathBuf,
}

impl TempTree {
    pub(crate) fn new(prefix: &str, name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root =
            std::env::temp_dir().join(format!("{prefix}-{name}-{}-{nanos}", std::process::id()));
        let tree = Self {
            cfg: root.join("cfg"),
            work: root.join("work"),
            home: root.join("home"),
            root,
        };
        for dir in [&tree.cfg, &tree.work, &tree.home] {
            std::fs::create_dir_all(dir).expect("create temp dir");
        }
        tree
    }

    pub(crate) fn cfg(&self) -> &Path {
        &self.cfg
    }

    pub(crate) fn work(&self) -> &Path {
        &self.work
    }

    pub(crate) fn home(&self) -> &Path {
        &self.home
    }
}

impl Deref for TempTree {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.cfg
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
