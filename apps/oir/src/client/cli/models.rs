//! `oir models` listing: text rows and JSON array, plus the shared
//! single-line sanitizer used by peer/model listings.

use serde_json::{Map, Value, json};

use crate::kernel::config::Config;

/// Replace control/bidi separators so a config field cannot forge lines.
pub(super) fn single_line(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control()
                || matches!(
                    c,
                    '\u{061c}'
                        | '\u{200e}'
                        | '\u{200f}'
                        | '\u{2028}'
                        | '\u{2029}'
                        | '\u{202a}'..='\u{202e}'
                        | '\u{2066}'..='\u{2069}'
                )
            {
                ' '
            } else {
                c
            }
        })
        .collect()
}

fn wire_api(cfg: &Config, provider: &str) -> Option<&'static str> {
    cfg.providers.get(provider).map(|p| p.api.as_str())
}

fn cost_nonzero(cost: &crate::kernel::catalog::Cost) -> bool {
    cost.input != 0.0 || cost.output != 0.0 || cost.cache_read != 0.0 || cost.cache_write != 0.0
}

fn input_names(caps: &crate::kernel::catalog::ModelCaps) -> Vec<&'static str> {
    caps.input.iter().map(|m| m.as_str()).collect()
}

/// Render models: one row per configured model, id ascending (BTreeMap
/// order); no models prints `(no models configured)`.
pub(super) fn render_models_text(cfg: &Config) -> String {
    if cfg.models.is_empty() {
        return "(no models configured)\n".to_owned();
    }
    let mut out = String::new();
    for (id, model) in &cfg.models {
        let caps = &model.caps;
        let provider = single_line(&model.provider);
        let wire = wire_api(cfg, &model.provider).unwrap_or("unknown");
        let mut row = format!(
            "{} | provider: {} | wireApi: {} | contextWindow: {} | maxTokens: {}",
            single_line(id),
            provider,
            wire,
            caps.context_window,
            caps.max_tokens
        );
        if let Some(name) = caps.name.as_deref() {
            row.push_str(&format!(" | name: {}", single_line(name)));
        }
        row.push_str(&format!(" | input: {}", input_names(caps).join(",")));
        if cost_nonzero(&caps.cost) {
            row.push_str(&format!(
                " | cost: input={} output={} cacheRead={} cacheWrite={}",
                caps.cost.input, caps.cost.output, caps.cost.cache_read, caps.cost.cache_write
            ));
        }
        out.push_str(&row);
        out.push('\n');
    }
    out
}

/// Render models as a serde_json JSON array, id ascending.
pub(super) fn render_models_json(cfg: &Config) -> String {
    let items: Vec<Value> = cfg
        .models
        .iter()
        .map(|(id, model)| {
            let caps = &model.caps;
            let mut obj = Map::new();
            obj.insert("id".to_owned(), json!(id));
            obj.insert("provider".to_owned(), json!(model.provider));
            obj.insert(
                "wireApi".to_owned(),
                json!(wire_api(cfg, &model.provider).unwrap_or("unknown")),
            );
            obj.insert("contextWindow".to_owned(), json!(caps.context_window));
            obj.insert("maxTokens".to_owned(), json!(caps.max_tokens));
            if let Some(name) = caps.name.as_deref() {
                obj.insert("name".to_owned(), json!(name));
            }
            obj.insert("input".to_owned(), json!(input_names(caps)));
            if cost_nonzero(&caps.cost) {
                obj.insert(
                    "cost".to_owned(),
                    json!({
                        "input": caps.cost.input,
                        "output": caps.cost.output,
                        "cacheRead": caps.cost.cache_read,
                        "cacheWrite": caps.cost.cache_write,
                    }),
                );
            }
            Value::Object(obj)
        })
        .collect();
    let body =
        serde_json::to_string_pretty(&Value::Array(items)).unwrap_or_else(|_| "[]".to_owned());
    format!("{body}\n")
}
