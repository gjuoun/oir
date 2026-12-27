//! Interactive prompt flow for `oir setup` (W-23/W-24).

use serde_json::{Map, Value};

use super::Answers;
use super::defaults::{ApiKind, KINDS};
use super::models::{parse_model_ids, select_models};
use crate::kernel::catalog::Credential;

/// Line reader for prompts: `Ok(None)` means EOF (cancel).
pub(crate) type LineReader<'a> = dyn FnMut(bool) -> Result<Option<String>, String> + 'a;
pub(crate) type LineWriter<'a> = dyn FnMut(&str) + 'a;
/// Fetches model ids for (api kind, base_url, credential).
pub(crate) type ModelFetcher<'a> =
    dyn FnMut(&ApiKind, &str, &Credential) -> Result<Vec<String>, String> + 'a;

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

fn existing_provider(existing: &Map<String, Value>, name: &str) -> bool {
    existing
        .get("providers")
        .and_then(Value::as_object)
        .is_some_and(|p| p.contains_key(name))
}

fn prompt_provider(
    read: &mut LineReader,
    write: &mut LineWriter,
    existing: &Map<String, Value>,
    kind: &ApiKind,
) -> Result<String, String> {
    let mut conflict: Option<String> = None;
    loop {
        let raw = if let Some(name) = &conflict {
            ask(
                read,
                write,
                &format!(
                    "provider '{name}' already exists; enter a new name or 'overwrite' to replace it: "
                ),
                false,
            )?
        } else {
            ask(
                read,
                write,
                &format!("[2/5] provider name [{}]: ", kind.provider),
                false,
            )?
        };
        let trimmed = raw.trim();
        if let Some(name) = &conflict {
            if trimmed.eq_ignore_ascii_case("overwrite") {
                return Ok(name.clone());
            }
            if trimmed.is_empty() {
                continue;
            }
        }
        let name = if trimmed.is_empty() {
            kind.provider.to_owned()
        } else {
            trimmed.to_owned()
        };
        if existing_provider(existing, &name) {
            conflict = Some(name);
            continue;
        }
        return Ok(name);
    }
}

fn prompt_models(
    read: &mut LineReader,
    write: &mut LineWriter,
    fetch: &mut ModelFetcher,
    kind: &ApiKind,
    base_url: &str,
    credential: &Credential,
) -> Result<Vec<String>, String> {
    let fetched = fetch(kind, base_url, credential);
    match fetched {
        Ok(list) if !list.is_empty() => {
            write("Available models:\n");
            for (i, id) in list.iter().enumerate() {
                write(&format!("  {}) {id}\n", i + 1));
            }
            loop {
                let raw = ask(
                    read,
                    write,
                    "[5/5] select models (e.g. 1,3,5; at least one): ",
                    false,
                )?;
                match select_models(&list, &raw) {
                    Ok(picked) => return Ok(picked),
                    Err(msg) => write(&format!("{msg}\n")),
                }
            }
        }
        Ok(_) => prompt_manual_models(read, write, "no models returned"),
        Err(reason) => prompt_manual_models(read, write, &reason),
    }
}

fn prompt_manual_models(
    read: &mut LineReader,
    write: &mut LineWriter,
    reason: &str,
) -> Result<Vec<String>, String> {
    write(&format!("could not fetch models: {reason}\n"));
    loop {
        let raw = ask(read, write, "Enter model id(s) (comma-separated): ", false)?;
        match parse_model_ids(&raw) {
            Ok(ids) => return Ok(ids),
            Err(msg) => write(&format!("{msg}\n")),
        }
    }
}

/// Runs the five setup prompts and returns the collected answers.
pub(crate) fn prompt_answers(
    read: &mut LineReader,
    write: &mut LineWriter,
    fetch: &mut ModelFetcher,
    existing: &Map<String, Value>,
) -> Result<Answers, String> {
    write(
        "Select an API type:\n  1) openai-compatible (default)\n  2) anthropic\n  3) responses\n  4) gemini\n",
    );
    let kind = loop {
        let raw = ask(read, write, "[1/5] API type [1]: ", false)?;
        match parse_kind(&raw) {
            Some(kind) => break kind,
            None => write("unknown API type, enter 1-4 or an api name from the list\n"),
        }
    };
    let provider = prompt_provider(read, write, existing, kind)?;
    let base_raw = ask(
        read,
        write,
        &format!("[3/5] base_url [{}]: ", kind.base_url),
        false,
    )?;
    let base_url = default_or(&base_raw, kind.base_url);
    let key_raw = ask(
        read,
        write,
        "[4/5] API key (hidden; Enter to use an env var instead): ",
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
    let models = prompt_models(read, write, fetch, kind, &base_url, &credential)?;
    Ok(Answers {
        api: kind.api.as_str().to_owned(),
        provider,
        base_url,
        credential,
        models,
    })
}
