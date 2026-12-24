use std::path::Path;

use crate::kernel::commands;
use crate::kernel::config::{self, Config};

use super::args::Cli;

const MAX_PROMPT_FILE_BYTES: usize = 16 << 20;
const MAX_ATTACHED_FILE_BYTES: usize = 1 << 20;

/// Reads a prompt from a file, or from stdin when path is '-'.
/// Limits: 16 MiB; rejects empty (after trimming) prompts; strips the
/// trailing run of CR/LF.
pub(super) fn read_prompt_file(path: &Path) -> Result<String, String> {
    let from_stdin = path == Path::new("-");
    let label = || {
        if from_stdin {
            "prompt from stdin".to_string()
        } else {
            format!("prompt file {}", path.display())
        }
    };
    let bytes: Vec<u8> = if from_stdin {
        use std::io::Read as _;
        let mut buf = Vec::new();
        std::io::stdin()
            .lock()
            .read_to_end(&mut buf)
            .map_err(|e| format!("failed to read prompt from stdin: {e}"))?;
        buf
    } else {
        std::fs::read(path)
            .map_err(|e| format!("failed to read prompt file {}: {e}", path.display()))?
    };
    if bytes.len() > MAX_PROMPT_FILE_BYTES {
        return Err(format!("{} exceeds 16 MiB limit", label()));
    }
    let content =
        String::from_utf8(bytes).map_err(|_| format!("{} is not valid UTF-8", label()))?;
    let trimmed = content.trim_end_matches(['\r', '\n']);
    if trimmed.trim().is_empty() {
        return Err(format!("{} is empty", label()));
    }
    Ok(trimmed.to_string())
}

fn read_attached_file(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path)
        .map_err(|e| format!("failed to read --file {}: {e}", path.display()))?;
    if bytes.len() > MAX_ATTACHED_FILE_BYTES {
        return Err(format!("--file {} exceeds 1 MiB limit", path.display()));
    }
    if bytes.contains(&0) {
        return Err(format!(
            "--file {} looks like a binary file",
            path.display()
        ));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Effective prompt split into attachment prefix and base prompt.
/// Command expansion applies to the base only, so --file attachments
/// stay prepended next to an expanded command prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PromptParts {
    pub(super) prefix: String,
    pub(super) base: String,
    /// Number of --image attachments (validated against model input caps).
    pub(super) image_count: usize,
}

impl PromptParts {
    pub(super) fn joined(&self) -> String {
        if self.prefix.is_empty() {
            self.base.clone()
        } else {
            format!("{}\n\n{}", self.prefix, self.base)
        }
    }
}

/// Load the custom command set once for a headless run. Load problems
/// are warnings on stderr, never a hard error.
pub(super) fn load_command_set(cfg: &Config) -> commands::CommandSet {
    let env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
    let set = commands::CommandSet::load(config::config_dir_from(&env).as_deref(), &cfg.cwd);
    for warning in &set.warnings {
        eprintln!("oir: {warning}");
    }
    set
}

/// A prompt after command expansion: full text (attachments included),
/// the typed command when expanded, and its pinned model when set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PreparedCommandPrompt {
    pub(super) text: String,
    /// Command-expanded base without the attachment prefix (skills input).
    pub(super) base: String,
    pub(super) command: Option<String>,
    pub(super) model: Option<String>,
}

pub(super) fn prepare_command_prompt(
    set: &commands::CommandSet,
    parts: &PromptParts,
) -> PreparedCommandPrompt {
    let (base_text, command, model) = match commands::expand(set, &parts.base) {
        Some(expanded) => {
            let model = (!expanded.model.is_empty()).then_some(expanded.model);
            (expanded.text, Some(expanded.command), model)
        }
        None => (parts.base.clone(), None, None),
    };
    let text = PromptParts {
        prefix: parts.prefix.clone(),
        base: base_text.clone(),
        image_count: parts.image_count,
    }
    .joined();
    PreparedCommandPrompt {
        text,
        base: base_text,
        command,
        model,
    }
}

/// Pick this turn's model: the command pin when it names a configured
/// model, otherwise the session model plus a one-line warning. `None`
/// means neither is configured (caller reports no model configured).
pub(super) fn select_turn_model(
    cfg: &Config,
    pinned: Option<&str>,
) -> (Option<String>, Option<String>) {
    let Some(pinned) = pinned.map(str::trim).filter(|p| !p.is_empty()) else {
        return (cfg.model.clone(), None);
    };
    if cfg.models.contains_key(pinned) {
        (Some(pinned.to_owned()), None)
    } else {
        (
            cfg.model.clone(),
            Some(format!("oir: command model {pinned} not found")),
        )
    }
}

pub(super) fn assemble_prompt_parts(cli: &Cli) -> Result<PromptParts, String> {
    if !cli.file.is_empty() && cli.prompt.is_none() && cli.prompt_file.is_none() {
        return Err("--file needs a prompt (-p or --prompt-file)".to_string());
    }
    if !cli.image.is_empty() && cli.prompt.is_none() && cli.prompt_file.is_none() {
        return Err("--image needs a prompt (-p or --prompt-file)".to_string());
    }
    let base = match &cli.prompt_file {
        Some(path) => read_prompt_file(path)?,
        None => cli.prompt.clone().unwrap_or_default(),
    };
    let mut blocks: Vec<String> = Vec::new();
    for path in &cli.file {
        let text = read_attached_file(path)?;
        blocks.push(format!(
            "<attached file path=\"{}\">\n{}\n</attached>",
            path.display(),
            text.trim_end_matches(['\r', '\n'])
        ));
    }
    for path in &cli.image {
        match std::fs::read(path) {
            Ok(bytes) if !bytes.is_empty() => {}
            Ok(_) => return Err(format!("--image {} is empty", path.display())),
            Err(e) => return Err(format!("--image {}: {e}", path.display())),
        }
        blocks.push(format!("[image attached: {}]", path.display()));
    }
    Ok(PromptParts {
        prefix: blocks.join("\n"),
        base,
        image_count: cli.image.len(),
    })
}

/// Builds the effective prompt: --file attachments and --image placeholders
/// (in that order) are prepended to the -p / --prompt-file prompt.
#[cfg(test)]
pub(super) fn assemble_prompt(cli: &Cli) -> Result<String, String> {
    Ok(assemble_prompt_parts(cli)?.joined())
}
