//! Template config and first-run guidance for `oir init` (W-23).

use std::path::Path;

use crate::kernel::catalog::Credential;

pub(super) const SCHEMA_URL: &str = "https://oir.qqntt.com/schema/config.schema.json";

pub(crate) const CONFIG_DOCS_URL: &str = "https://oir.qqntt.com/docs/configuration/";

/// Guidance when nothing is configured: config path, example, and next steps.
pub(crate) fn guidance(path: &Path) -> String {
    let example = serde_json::to_string_pretty(&serde_json::json!({
        "$schema": SCHEMA_URL,
        "model": "gpt-5",
        "providers": { "openai": {
            "api": "openai-compatible",
            "base_url": "https://api.openai.com/v1",
            "api_key": "${OPENAI_API_KEY}",
        } },
        "models": { "gpt-5": { "provider": "openai" } },
    }))
    .unwrap_or_default();
    format!(
        "oir: no provider or model is configured yet, so there is nothing to run.\nCreate {} with a provider, a model, and a credential, for example:\n\n{example}\n\nThe config directory is $OIR_CONFIG_DIR when set, else ~/.oir/profile/<profile> (profile from --profile or $OIR_PROFILE, default `default`; a legacy ~/.config/oir migrates to ~/.oir/profile/default on first use).\nRun `oir init` to generate a template config at that path, fill in your provider, model, and credential per {CONFIG_DOCS_URL}, or write config.json yourself.\n",
        path.display()
    )
}

fn template_answers() -> super::Answers {
    super::Answers {
        api: "openai-compatible".to_owned(),
        provider: "openai".to_owned(),
        base_url: "https://api.openai.com/v1".to_owned(),
        credential: Credential::ApiKey("YOUR_API_KEY".to_owned()),
        models: vec!["gpt-5".to_owned()],
    }
}

/// Non-interactive `oir init`: merge the placeholder template into config.
pub(crate) fn write_template(path: &Path) -> Result<(), String> {
    let existing = super::read_existing(path)?;
    let value = super::build_config(existing, &template_answers());
    super::write_config(path, &value)
}
