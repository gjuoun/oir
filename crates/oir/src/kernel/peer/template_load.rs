//! Peer template loading: global and project `peers/` directories
//! with strict parse errors collected per name (split from template.rs
//! for the 300-line gate).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::template::{PeerKind, PeerLoad, PeerLoadError, PeerTemplate, parse_peer_template};

/// Template files larger than this are rejected instead of read.
const MAX_TEMPLATE_BYTES: u64 = 1024 * 1024;

type LayerEntry = Result<PeerTemplate, PeerLoadError>;

fn read_dir_into(dir: &Path, entries: &mut BTreeMap<String, LayerEntry>, project: bool) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
    paths.sort();
    let mut seen: BTreeMap<String, (String, PathBuf)> = BTreeMap::new();
    for path in paths {
        if path
            .extension()
            .is_none_or(|e| !e.eq_ignore_ascii_case("md"))
        {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let err = |message: String| PeerLoadError {
            name: stem.to_owned(),
            path: path.clone(),
            message,
        };
        // Case-insensitive stem: Foo.md and foo.md in one directory
        // collide on case-insensitive filesystems, so reject them
        // everywhere for the same contract.
        let key = stem.to_ascii_lowercase();
        if let Some((first_stem, first_path)) = seen.get(&key) {
            let message = format!(
                "peer template {stem:?} is defined twice in {}: {} and {}",
                dir.display(),
                first_path.display(),
                path.display()
            );
            // Reject both files: the first one was already inserted as a
            // usable template and must be removed too.
            if first_stem != stem {
                entries.insert(
                    first_stem.clone(),
                    Err(PeerLoadError {
                        name: first_stem.clone(),
                        path: first_path.clone(),
                        message: message.clone(),
                    }),
                );
            }
            entries.insert(stem.to_owned(), Err(err(message)));
            continue;
        }
        seen.insert(key, (stem.to_owned(), path.clone()));
        let entry = match read_template(&path) {
            Ok(text) => parse_peer_template(stem, &text)
                .and_then(|t| check_layer(stem, t, project))
                .map_err(err),
            Err(message) => Err(err(message)),
        };
        entries.insert(stem.to_owned(), entry);
    }
}

/// Read one template file: regular files only (symlinks resolved), with
/// a size cap so a project-provided FIFO or huge file cannot hang or
/// exhaust memory.
fn read_template(path: &Path) -> Result<String, String> {
    use std::io::Read as _;
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        // O_NONBLOCK: opening a FIFO must not hang before the type check.
        opts.custom_flags(libc::O_NONBLOCK);
    }
    let file = opts
        .open(path)
        .map_err(|e| format!("peer template cannot be read: {e}"))?;
    let meta = file
        .metadata()
        .map_err(|e| format!("peer template cannot be read: {e}"))?;
    if !meta.is_file() {
        return Err("peer template is not a regular file".to_owned());
    }
    if meta.len() > MAX_TEMPLATE_BYTES {
        return Err(format!(
            "peer template is larger than {MAX_TEMPLATE_BYTES} bytes"
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_TEMPLATE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("peer template cannot be read: {e}"))?;
    if bytes.len() as u64 > MAX_TEMPLATE_BYTES {
        return Err(format!(
            "peer template is larger than {MAX_TEMPLATE_BYTES} bytes"
        ));
    }
    String::from_utf8(bytes).map_err(|_| "peer template is not valid UTF-8".to_owned())
}

/// Project layer (`<cwd>/.oir/peers`, untrusted) only allows `type:
/// oir` templates: they are prompt-only, like project subagent
/// templates. A `type: acp` template executes an arbitrary command
/// with the daemon's environment, so it is rejected outside the user
/// config layer (mirrors the `append_system_prompt` layer rule).
fn check_layer(name: &str, template: PeerTemplate, project: bool) -> Result<PeerTemplate, String> {
    if project && template.kind == PeerKind::Acp {
        return Err(format!(
            "peer template {name:?} has type acp: acp peers run external commands and are \
             only allowed in the user config layer (project layer allows type oir only)"
        ));
    }
    Ok(template)
}

/// Load peer templates: global peers dir first, then project
/// `<cwd>/.oir/peers`. A project-layer template replaces the global
/// one of the same name whatever either layer's parse outcome (a bad
/// project template shadows a good global one: fail-closed).
#[must_use]
pub fn load_peer_templates(global_peers_dir: Option<&Path>, project_peers_dir: &Path) -> PeerLoad {
    let mut entries: BTreeMap<String, LayerEntry> = BTreeMap::new();
    if let Some(dir) = global_peers_dir {
        read_dir_into(dir, &mut entries, false);
    }
    read_dir_into(project_peers_dir, &mut entries, true);
    let mut load = PeerLoad::default();
    for (_, entry) in entries {
        match entry {
            Ok(template) => load.templates.push(template),
            Err(error) => load.errors.push(error),
        }
    }
    load
}

/// Look a template up by exact name.
#[must_use]
pub fn lookup_peer<'a>(templates: &'a [PeerTemplate], name: &str) -> Option<&'a PeerTemplate> {
    templates.iter().find(|t| t.name == name)
}
