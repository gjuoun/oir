use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

mod append_prompt;
mod bash_timeout;
mod integrations;
mod m2_keys;
mod max_steps;
mod media_read;
mod models;
mod peers;
mod precedence;
mod profile;
mod providers;
mod resolve_value;
mod subagents;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

pub(super) struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "oir-config-test-{}-{}-{}",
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

pub(super) fn write(path: &Path, body: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
}

pub(super) fn env_with(
    home: &Path,
    xdg_config: &Path,
    xdg_data: &Path,
) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("HOME".to_string(), home.display().to_string()),
        (
            "XDG_CONFIG_HOME".to_string(),
            xdg_config.display().to_string(),
        ),
        ("XDG_DATA_HOME".to_string(), xdg_data.display().to_string()),
    ])
}
