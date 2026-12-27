//! Default API kinds for onboarding prompts (W-23).

use std::path::Path;

use crate::kernel::catalog::{Credential, WireApi};

pub(super) const SCHEMA_URL: &str = "https://oir.qqntt.com/schema/config.schema.json";

pub(super) struct ApiKind {
    pub(super) api: WireApi,
    pub(super) provider: &'static str,
    pub(super) base_url: &'static str,
    pub(super) model: &'static str,
    pub(super) env: &'static str,
}

const fn kind(
    api: WireApi,
    provider: &'static str,
    base_url: &'static str,
    model: &'static str,
    env: &'static str,
) -> ApiKind {
    ApiKind {
        api,
        provider,
        base_url,
        model,
        env,
    }
}

pub(super) const KINDS: [ApiKind; 4] = [
    kind(
        WireApi::Completions,
        "openai",
        "https://api.openai.com/v1",
        "gpt-5",
        "OPENAI_API_KEY",
    ),
    kind(
        WireApi::Anthropic,
        "anthropic",
        "https://api.anthropic.com/v1",
        "claude-sonnet-4-5",
        "ANTHROPIC_API_KEY",
    ),
    kind(
        WireApi::Responses,
        "openai",
        "https://api.openai.com/v1",
        "gpt-5",
        "OPENAI_API_KEY",
    ),
    kind(
        WireApi::Gemini,
        "gemini",
        "https://generativelanguage.googleapis.com/v1beta",
        "gemini-2.5-pro",
        "GEMINI_API_KEY",
    ),
];

pub(crate) const CONFIG_DOCS_URL: &str = "https://oir.qqntt.com/docs/configuration/";

/// Guidance when nothing is configured: config path, example, both setup paths.
pub(crate) fn guidance(path: &Path) -> String {
    let example = serde_json::to_string_pretty(&serde_json::json!({
        "$schema": SCHEMA_URL,
        "model": "gpt-5",
        "providers": { "openai": {
            "api": "openai-compatible",
            "base_url": "https://api.openai.com/v1",
            "api_key_env": "OPENAI_API_KEY",
        } },
        "models": { "gpt-5": { "provider": "openai" } },
    }))
    .unwrap_or_default();
    format!(
        "oir: no provider or model is configured yet, so there is nothing to run.\nCreate {} with a provider, a model, and a credential, for example:\n\n{example}\n\nThe config directory is $OIR_CONFIG_DIR when set, else $XDG_CONFIG_HOME/oir, else ~/.config/oir.\nSet up your first provider: humans run `oir setup` in a terminal for guided setup; agents run `oir init` to generate a template config to fill in per {CONFIG_DOCS_URL}.\n",
        path.display()
    )
}

fn template_answers() -> super::Answers {
    super::Answers {
        api: "openai-compatible".to_owned(),
        provider: "openai".to_owned(),
        base_url: "https://api.openai.com/v1".to_owned(),
        credential: Credential::ApiKey("YOUR_API_KEY".to_owned()),
        model: "gpt-5".to_owned(),
    }
}

/// Non-interactive `oir init`: merge the placeholder template into config.
pub(crate) fn write_template(path: &Path) -> Result<(), String> {
    let existing = super::read_existing(path)?;
    let value = super::build_config(existing, &template_answers());
    super::write_config(path, &value)
}
