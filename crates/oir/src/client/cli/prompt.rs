use std::path::Path;

use crate::kernel::config::Config;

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PromptParts {
    pub(crate) prefix: String,
    pub(crate) base: String,
}

impl PromptParts {
    pub(crate) fn joined(&self) -> String {
        if self.prefix.is_empty() {
            self.base.clone()
        } else {
            format!("{}\n\n{}", self.prefix, self.base)
        }
    }
}

/// Pick this turn's model: the configured model, if any. `None`
/// means no model is configured (caller reports it).
pub(crate) fn select_turn_model(cfg: &Config) -> (Option<String>, Option<String>) {
    (cfg.model.clone(), None)
}

pub(super) fn assemble_prompt_parts(cli: &Cli) -> Result<PromptParts, String> {
    if !cli.file.is_empty() && cli.prompt.is_none() && cli.prompt_file.is_none() {
        return Err("--file needs a prompt (-p or --prompt-file)".to_string());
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
    Ok(PromptParts {
        prefix: blocks.join("\n"),
        base,
    })
}

/// Builds the effective prompt: --file attachments are prepended to the
/// -p / --prompt-file prompt.
#[cfg(test)]
pub(super) fn assemble_prompt(cli: &Cli) -> Result<String, String> {
    Ok(assemble_prompt_parts(cli)?.joined())
}
