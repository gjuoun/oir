//! Onboarding (W-23/W-24): write provider(s) + models into
//! `<config dir>/config.json`. Prompts use injectable reader/writer/fetcher
//! closures (unit-testable); the real reader hides the API key with
//! `stty -echo` when stdin is a TTY.

use std::collections::BTreeMap;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

use super::args::Cli;
use super::tty_read::{ReadOutcome, read_setup_line};
use crate::kernel::catalog::Credential;
use crate::kernel::config::{Config, config_dir_from};
use defaults::ApiKind;

pub(super) use config::{build_config, read_existing, write_config};
pub(super) use defaults::{CONFIG_DOCS_URL, guidance, write_template};
pub(super) use prompt::{LineReader, LineWriter, ModelFetcher, prompt_answers};

mod config;
mod defaults;
mod models;
mod prompt;
#[cfg(test)]
mod tests;

/// Answers collected from one onboarding run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Answers {
    pub(super) api: String,
    pub(super) provider: String,
    pub(super) base_url: String,
    pub(super) credential: Credential,
    pub(super) models: Vec<String>,
}

/// True when no provider and no model is configured (either layer).
pub(super) fn needs_onboarding(cfg: &Config) -> bool {
    cfg.providers.is_empty() && cfg.models.is_empty()
}

/// True when this invocation will run a turn (and therefore needs a model).
pub(super) fn will_run_turn(cli: &Cli) -> bool {
    let has_prompt = cli.prompt.is_some() || cli.prompt_file.is_some();
    match &cli.command {
        // Default interactive always enters the loop; print mode only
        // runs a turn when a prompt is present.
        None => !cli.print || has_prompt,
        Some(_) => false,
    }
}

/// `<config dir>/config.json` resolved from an env map, if resolvable.
pub(super) fn config_path_from_env(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    config_dir_from(env).map(|dir| dir.join("config.json"))
}

/// Interactive flow: read existing config, prompt, merge, write.
pub(super) fn run_interactive(
    path: &Path,
    read: &mut LineReader,
    write: &mut LineWriter,
    fetch: &mut ModelFetcher,
) -> Result<Answers, String> {
    let existing = read_existing(path)?;
    write(&format!(
        "oir setup: writing {}\nExisting providers/models and other settings are kept.\nPress Enter to accept a default; EOF cancels without writing.\n",
        path.display()
    ));
    let answers = prompt_answers(read, write, fetch, &existing)?;
    let value = build_config(existing, &answers);
    write_config(path, &value)?;
    write(&format!("wrote {}\n", path.display()));
    Ok(answers)
}

fn stty(arg: &str) {
    let _ = std::process::Command::new("stty")
        .arg(arg)
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

fn read_line_stdin(hidden: bool) -> Result<Option<String>, String> {
    let tty = std::io::stdin().is_terminal();
    if hidden && tty {
        stty("-echo");
    }
    let mut line = String::new();
    let result = std::io::stdin().lock().read_line(&mut line);
    if hidden && tty {
        stty("echo");
        eprintln!();
    }
    match result {
        Ok(0) => Ok(None),
        Ok(_) => Ok(Some(line.trim_end_matches(['\r', '\n']).to_owned())),
        Err(e) => Err(format!("failed to read input: {e}")),
    }
}

/// Real-terminal line read: the wrap-aware raw-mode editor on a TTY
/// (hidden input stays hidden), cooked read_line otherwise.
fn read_line_real(prompt: &str, hidden: bool) -> Result<Option<String>, String> {
    if std::io::stdin().is_terminal()
        && std::io::stderr().is_terminal()
        && let Some(outcome) = read_setup_line(prompt, hidden)
    {
        return Ok(match outcome {
            ReadOutcome::Line(text) => Some(text),
            ReadOutcome::Cancelled | ReadOutcome::Eof => None,
        });
    }
    {
        let mut err = std::io::stderr().lock();
        let _ = write!(err, "{prompt}");
        let _ = err.flush();
    }
    read_line_stdin(hidden)
}

/// Real-terminal interactive flow; prompts go to stderr.
pub(super) fn run_real(path: &Path) -> Result<Answers, String> {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let mut fetch = |kind: &ApiKind, base_url: &str, credential: &Credential| {
        models::fetch_models(kind.api, base_url, credential, &env)
    };
    let mut read = |prompt: &str, hidden: bool| read_line_real(prompt, hidden);
    let mut write = |text: &str| {
        let _ = write!(std::io::stderr(), "{text}");
        let _ = std::io::stderr().flush();
    };
    run_interactive(path, &mut read, &mut write, &mut fetch)
}
