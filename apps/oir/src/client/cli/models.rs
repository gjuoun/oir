//! `oir models`: render configured models as text lines or JSON.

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

/// Render configured models: one row per model (sorted by id via
/// BTreeMap), or a `{"models":[...]}` JSON object when `json` is set.
pub(super) fn render_models(cfg: &Config, json: bool) -> String {
    if json {
        render_models_json(cfg)
    } else {
        render_models_text(cfg)
    }
}

fn render_models_text(cfg: &Config) -> String {
    if cfg.models.is_empty() {
        return "(no models configured)\n".to_owned();
    }
    let mut out = String::new();
    for (id, model) in &cfg.models {
        let caps = &model.caps;
        let mut parts = vec![
            single_line(id),
            format!("provider: {}", single_line(&model.provider)),
        ];
        if let Some(provider) = cfg.providers.get(&model.provider) {
            parts.push(format!("api: {}", provider.api.as_str()));
        }
        if let Some(name) = caps.name.as_deref().filter(|name| !name.is_empty()) {
            parts.push(format!("name: {}", single_line(name)));
        }
        parts.push(format!("context: {}", caps.context_window));
        parts.push(format!("maxTokens: {}", caps.max_tokens));
        let cost = &caps.cost;
        if cost.input != 0.0
            || cost.output != 0.0
            || cost.cache_read != 0.0
            || cost.cache_write != 0.0
        {
            let mut seg = format!("cost: in {} out {}", cost.input, cost.output);
            if cost.cache_read != 0.0 {
                seg.push_str(&format!(" cache_read {}", cost.cache_read));
            }
            if cost.cache_write != 0.0 {
                seg.push_str(&format!(" cache_write {}", cost.cache_write));
            }
            parts.push(seg);
        }
        if caps.reasoning {
            parts.push("reasoning".to_owned());
        }
        if caps.accepts_image() {
            let modalities = caps
                .input
                .iter()
                .map(|modality| modality.as_str())
                .collect::<Vec<_>>()
                .join(",");
            parts.push(format!("input: {modalities}"));
        }
        out.push_str(&parts.join(" | "));
        out.push('\n');
    }
    out
}

fn render_models_json(cfg: &Config) -> String {
    let mut models = Vec::new();
    for (id, model) in &cfg.models {
        let caps = &model.caps;
        let mut obj = serde_json::Map::new();
        obj.insert("id".to_owned(), serde_json::Value::String(id.clone()));
        obj.insert(
            "provider".to_owned(),
            serde_json::Value::String(model.provider.clone()),
        );
        if let Some(provider) = cfg.providers.get(&model.provider) {
            obj.insert(
                "api".to_owned(),
                serde_json::Value::String(provider.api.as_str().to_owned()),
            );
        }
        if let Some(name) = caps.name.as_deref().filter(|name| !name.is_empty()) {
            obj.insert(
                "name".to_owned(),
                serde_json::Value::String(name.to_owned()),
            );
        }
        obj.insert(
            "reasoning".to_owned(),
            serde_json::Value::Bool(caps.reasoning),
        );
        obj.insert(
            "contextWindow".to_owned(),
            serde_json::Value::from(caps.context_window),
        );
        obj.insert(
            "maxTokens".to_owned(),
            serde_json::Value::from(caps.max_tokens),
        );
        obj.insert(
            "input".to_owned(),
            serde_json::Value::Array(
                caps.input
                    .iter()
                    .map(|modality| serde_json::Value::String(modality.as_str().to_owned()))
                    .collect(),
            ),
        );
        let cost = &caps.cost;
        obj.insert(
            "cost".to_owned(),
            serde_json::json!({
                "input": cost.input,
                "output": cost.output,
                "cacheRead": cost.cache_read,
                "cacheWrite": cost.cache_write,
            }),
        );
        models.push(serde_json::Value::Object(obj));
    }
    let value = serde_json::json!({ "models": models });
    let mut text = serde_json::to_string(&value).unwrap_or_else(|_| "{\"models\":[]}".to_owned());
    text.push('\n');
    text
}
