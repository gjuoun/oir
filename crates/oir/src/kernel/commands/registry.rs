use std::fs;
use std::path::{Path, PathBuf};

use super::expand::{first_line, valid_name};
use super::parse::parse_document;

/// Max command file size (oi readFile limit 1 MiB).
pub const MAX_COMMAND_BYTES: u64 = 1 << 20;
/// Max recursion depth when walking a commands directory (oi depth > 4 stops).
pub const MAX_DEPTH: usize = 4;

/// Names the kernel/M4 handles itself; files cannot shadow them.
pub const RESERVED: [&str; 2] = ["compact", "skills"];

pub fn is_reserved(name: &str) -> bool {
    RESERVED.contains(&name)
}

/// One loaded command template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    pub description: String,
    pub argument_hint: String,
    /// "" = the session's model.
    pub model: String,
    pub template: String,
    pub source: PathBuf,
}

/// All commands loaded from the user and project layers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandSet {
    pub list: Vec<Command>,
    /// Non-fatal load problems (invalid/reserved name, oversize file,
    /// unterminated frontmatter, unreadable file). Never abort the load.
    pub warnings: Vec<String>,
}

impl CommandSet {
    /// Load <config_dir>/commands first, then <cwd>/.oir/commands.
    /// A later layer replaces an earlier one of the same name (oi put),
    /// so the project layer wins.
    pub fn load(config_dir: Option<&Path>, cwd: &Path) -> Self {
        let mut set = CommandSet::default();
        if let Some(dir) = config_dir {
            set.load_dir(&dir.join("commands"), "", 0);
        }
        set.load_dir(&cwd.join(".oir").join("commands"), "", 0);
        set.list.sort_by(|a, b| a.name.cmp(&b.name));
        set
    }

    pub fn find(&self, name: &str) -> Option<&Command> {
        self.list.iter().find(|c| c.name == name)
    }

    fn put(&mut self, cmd: Command) {
        for x in &mut self.list {
            if x.name == cmd.name {
                *x = cmd;
                return;
            }
        }
        self.list.push(cmd);
    }

    fn load_dir(&mut self, dir: &Path, prefix: &str, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let Ok(read) = fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<fs::DirEntry> = read.filter_map(std::result::Result::ok).collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let file_name = entry.file_name();
            let Some(name_os) = file_name.to_str() else {
                continue;
            };
            if name_os.is_empty() || name_os.starts_with('.') {
                continue;
            }
            let path = entry.path();
            let kind = entry.file_type().ok();
            if kind.is_some_and(|k| k.is_dir()) {
                let p = format!("{prefix}{name_os}:");
                self.load_dir(&path, &p, depth + 1);
                continue;
            }
            if let Some(stem) = name_os.strip_suffix(".md") {
                self.load_file(&path, &format!("{prefix}{stem}"));
            }
        }
    }

    fn load_file(&mut self, path: &Path, name: &str) {
        if !valid_name(name) || is_reserved(name) {
            self.warnings.push(format!(
                "command {}: invalid or reserved name \"{name}\" (use [a-z0-9_-], subfolders give dir:name)",
                path.display()
            ));
            return;
        }
        let meta = match fs::metadata(path) {
            Ok(m) => m,
            Err(e) => {
                self.warnings
                    .push(format!("command {}: {e}", path.display()));
                return;
            }
        };
        if meta.len() > MAX_COMMAND_BYTES {
            self.warnings.push(format!(
                "command {}: skipped (larger than 1 MiB)",
                path.display()
            ));
            return;
        }
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.warnings
                    .push(format!("command {}: {e}", path.display()));
                return;
            }
        };
        let Ok(text) = String::from_utf8(bytes) else {
            self.warnings
                .push(format!("command {}: not valid UTF-8", path.display()));
            return;
        };
        let Ok(doc) = parse_document(&text) else {
            self.warnings.push(format!(
                "command {}: unterminated frontmatter",
                path.display()
            ));
            return;
        };
        let get = |key: &str| {
            doc.fields
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
        };
        let description = get("description").unwrap_or_else(|| first_line(&doc.body, 80));
        self.put(Command {
            name: name.to_owned(),
            description,
            argument_hint: get("argument-hint").unwrap_or_default(),
            model: get("model").unwrap_or_default(),
            template: doc.body,
            source: path.to_path_buf(),
        });
    }
}
