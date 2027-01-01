//! Config-layer fingerprinting shared by the daemon caches: metadata
//! fingerprints of the config files and template dirs, and the env hash.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub(super) fn file_fp(path: &Path) -> String {
    match std::fs::metadata(path) {
        Ok(m) => {
            let __c1 = m.modified();
            let __c2 = __c1.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
            let ns = __c2.map_or(0, |d| d.as_nanos());
            format!("{}:{}:{};", path.display(), m.len(), ns)
        }
        Err(_) => format!("{}:missing;", path.display()),
    }
}

pub(super) fn config_fp(cwd: &Path, env: &BTreeMap<String, String>) -> String {
    let config_dir = crate::kernel::config::config_dir_from(env);
    let user = config_dir.as_ref().map(|d| d.join("config.json"));
    let mut fp = String::new();
    if let Some(p) = &user {
        let meta = file_fp(p);
        fp.push_str(&meta);
        super::bundle::append_file_fp(p, &meta, &mut fp);
    }
    let project = cwd.join(".oir").join("config.json");
    let meta = file_fp(&project);
    fp.push_str(&meta);
    super::bundle::append_file_fp(&project, &meta, &mut fp);
    // Sub-agent and peer template dirs are config too: an edited
    // agents/*.md or peers/*.md rebuilds (global + project each).
    let mut template_dirs: Vec<PathBuf> = vec![
        cwd.join(".oir").join("agents"),
        cwd.join(".oir").join("peers"),
    ];
    if let Some(dir) = &config_dir {
        template_dirs.push(dir.join("agents"));
        template_dirs.push(dir.join("peers"));
    }
    for dir in &template_dirs {
        fp.push_str(&super::bundle::agents_dir_fp(dir));
    }
    fp
}

/// Order-independent hash of the env map (part of the config cache key).
pub(super) fn env_hash(env: &BTreeMap<String, String>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for (k, v) in env {
        k.hash(&mut hasher);
        v.hash(&mut hasher);
    }
    hasher.finish()
}
