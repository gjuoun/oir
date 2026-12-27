//! First-run onboarding (W-23): create the first provider + model in
//! `<config dir>/config.json`. Prompts use injectable reader/writer
//! closures (unit-testable); the real reader hides the API key with
//! `stty -echo` when stdin is a TTY.

use std::collections::BTreeMap;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::args::{Cli, Command, SessionCommand};
use crate::kernel::catalog::Credential;
use crate::kernel::config::{Config, config_dir_from};
use defaults::{ApiKind, KINDS, SCHEMA_URL};

pub(super) use defaults::{CONFIG_DOCS_URL, guidance, write_template};

mod defaults;
#[cfg(test)]
mod tests;

/// Answers collected from one onboarding run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Answers {
    pub(super) api: String,
    pub(super) provider: String,
    pub(super) base_url: String,
    pub(super) credential: Credential,
    pub(super) model: String,
}

/// True when no provider and no model is configured (either layer).
pub(super) fn needs_onboarding(cfg: &Config) -> bool {
    cfg.providers.is_empty() && cfg.models.is_empty()
}

/// True when this invocation will run a turn (and therefore needs a model).
pub(super) fn will_run_turn(cli: &Cli) -> bool {
    let has_prompt = cli.prompt.is_some() || cli.prompt_file.is_some();
    match &cli.command {
        None | Some(Command::Session(SessionCommand::New)) => has_prompt,
        Some(Command::Session(SessionCommand::Continue { id })) => has_prompt || id.is_some(),
        Some(_) => false,
    }
}

/// `<config dir>/config.json` resolved from an env map, if resolvable.
pub(super) fn config_path_from_env(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    config_dir_from(env).map(|dir| dir.join("config.json"))
}

/// Line reader for prompts: `Ok(None)` means EOF (cancel).
pub(super) type LineReader<'a> = dyn FnMut(bool) -> Result<Option<String>, String> + 'a;
pub(super) type LineWriter<'a> = dyn FnMut(&str) + 'a;

fn ask(
    read: &mut LineReader,
    write: &mut LineWriter,
    prompt: &str,
    hidden: bool,
) -> Result<String, String> {
    write(prompt);
    match read(hidden)? {
        Some(line) => Ok(line),
        None => Err("cancelled: end of input, no config written".to_owned()),
    }
}

fn parse_kind(raw: &str) -> Option<&'static ApiKind> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() || s == "1" {
        return Some(&KINDS[0]);
    }
    match s.as_str() {
        "2" => Some(&KINDS[1]),
        "3" => Some(&KINDS[2]),
        "4" => Some(&KINDS[3]),
        _ => KINDS.iter().find(|k| k.api.as_str() == s),
    }
}

fn default_or(raw: &str, default: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        default.to_owned()
    } else {
        trimmed.to_owned()
    }
}
/// Runs the four prompts and returns the collected answers.
pub(super) fn prompt_answers(
    read: &mut LineReader,
    write: &mut LineWriter,
) -> Result<Answers, String> {
    write(
        "Select an API type:\n  1) openai-compatible (default)\n  2) anthropic\n  3) responses\n  4) gemini\n",
    );
    let kind = loop {
        let raw = ask(read, write, "[1/4] API type [1]: ", false)?;
        match parse_kind(&raw) {
            Some(kind) => break kind,
            None => write("unknown API type, enter 1-4 or an api name from the list\n"),
        }
    };
    let base_raw = ask(
        read,
        write,
        &format!("[2/4] base_url [{}]: ", kind.base_url),
        false,
    )?;
    let base_url = default_or(&base_raw, kind.base_url);
    let key_raw = ask(
        read,
        write,
        "[3/4] API key (hidden; Enter to use an env var instead): ",
        true,
    )?;
    let credential = if key_raw.trim().is_empty() {
        let env_raw = ask(
            read,
            write,
            &format!("env var name holding the API key [{}]: ", kind.env),
            false,
        )?;
        Credential::ApiKeyEnv(default_or(&env_raw, kind.env))
    } else {
        Credential::ApiKey(key_raw.trim().to_owned())
    };
    let model_raw = ask(
        read,
        write,
        &format!("[4/4] model id [{}]: ", kind.model),
        false,
    )?;
    Ok(Answers {
        api: kind.api.as_str().to_owned(),
        provider: kind.provider.to_owned(),
        base_url,
        credential,
        model: default_or(&model_raw, kind.model),
    })
}

/// Builds the full config object, preserving unrelated existing keys.
pub(super) fn build_config(mut existing: Map<String, Value>, answers: &Answers) -> Value {
    existing.insert("$schema".to_owned(), Value::String(SCHEMA_URL.to_owned()));
    existing.insert("model".to_owned(), Value::String(answers.model.clone()));
    let provider = match &answers.credential {
        Credential::ApiKey(key) => serde_json::json!({
            "api": answers.api, "base_url": answers.base_url, "api_key": key,
        }),
        Credential::ApiKeyEnv(var) => serde_json::json!({
            "api": answers.api, "base_url": answers.base_url, "api_key_env": var,
        }),
    };
    let mut providers = Map::new();
    providers.insert(answers.provider.clone(), provider);
    existing.insert("providers".to_owned(), Value::Object(providers));
    let mut models = Map::new();
    models.insert(
        answers.model.clone(),
        serde_json::json!({ "provider": answers.provider, "reasoning": true }),
    );
    existing.insert("models".to_owned(), Value::Object(models));
    existing
        .entry("mcp".to_owned())
        .or_insert_with(|| serde_json::json!({ "mcpServers": {} }));
    Value::Object(existing)
}

pub(super) fn read_existing(path: &Path) -> Result<Map<String, Value>, String> {
    if !path.exists() {
        return Ok(Map::new());
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| format!("invalid JSON in {}, not overwriting: {e}", path.display()))?;
    value.as_object().cloned().ok_or_else(|| {
        format!(
            "expected a JSON object in {}, not overwriting",
            path.display()
        )
    })
}

/// Writes the config with mode 0600 on unix (tightening an existing file too).
pub(super) fn write_config(path: &Path, value: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    let mut text =
        serde_json::to_string_pretty(value).map_err(|e| format!("serialize config: {e}"))?;
    text.push('\n');
    #[allow(unused_mut)]
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("failed to create {}: {e}", path.display()))?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.flush())
        .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("failed to chmod {}: {e}", path.display()))?;
    }
    Ok(())
}

/// Interactive flow: explain, prompt, merge into any existing file, write it.
pub(super) fn run_interactive(
    path: &Path,
    read: &mut LineReader,
    write: &mut LineWriter,
) -> Result<Answers, String> {
    write(&format!(
        "Welcome to oir. No provider or model is configured yet.\nThis writes {} (other settings keep their defaults).\nPress Enter to accept a default; EOF cancels without writing.\n",
        path.display()
    ));
    let answers = prompt_answers(read, write)?;
    let existing = read_existing(path)?;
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

/// Real-terminal interactive flow; prompts go to stderr.
pub(super) fn run_real(path: &Path) -> Result<Answers, String> {
    let mut read = |hidden: bool| read_line_stdin(hidden);
    let mut write = |text: &str| {
        let _ = write!(std::io::stderr(), "{text}");
        let _ = std::io::stderr().flush();
    };
    run_interactive(path, &mut read, &mut write)
}
