//! Helpers extracted from `session_turn` for the 300-line gate:
//! the production model resolver for subagent template `model:`
//! overrides (OIR-174) and the report-file path.

use std::sync::Arc;

use crate::client::cli::turn_max_tokens;
use crate::kernel::catalog::{ModelResolver, ResolvedModel};
use crate::kernel::config::Config;

/// Resolves a model id against this turn's config snapshot (CLI
/// overrides already applied by the caller), applying the same
/// caps-derived limits as the parent turn: `max_tokens` follows
/// `turn_max_tokens`, `context_window` is the model's own window.
pub(super) fn model_resolver(cfg: &Config) -> ModelResolver {
    let cfg = Arc::new(cfg.clone());
    Arc::new(move |id: &str| {
        let spec = cfg.resolve_model(id).map_err(|e| e.to_string())?;
        Ok(ResolvedModel {
            max_tokens: turn_max_tokens(&cfg, &spec.caps),
            context_window: spec.caps.context_window,
            spec,
        })
    })
}

/// Report files are only consumed by JSON/stream-json results; text mode
/// skips the write so each text turn saves the mkdir + file write.
pub(super) fn report_path(is_text: bool, text: &str) -> String {
    if is_text {
        String::new()
    } else {
        crate::kernel::subagent::write_report(text).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::report_path;

    #[test]
    fn text_mode_skips_report_path() {
        assert_eq!(report_path(true, "hello"), "");
    }
}
