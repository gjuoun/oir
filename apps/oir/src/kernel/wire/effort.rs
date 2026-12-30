//! Effort resolution (OIR-67): `thinkingLevelMap` first, `efforts` fallback.
//!
//! pi semantics: a non-empty `thinkingLevelMap` wins. low/medium/high are
//! identity-available when absent; xhigh/max are available only when mapped
//! to a string; a null entry hides the level. An unavailable selection
//! clamps down to the nearest available level, else the lowest available,
//! else nothing is sent. `off`/`minimal` keys parse but do not participate.

use crate::kernel::catalog::ModelSpec;

const ORDER: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
const OIR_LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// Clamp the configured effort to what the model accepts (oi
/// `Model.effort`): "" means do not send the field.
pub fn resolve_effort<'a>(model: &'a ModelSpec, want: &'a str) -> &'a str {
    if !model.caps.reasoning {
        return "";
    }
    if !model.caps.thinking_level_map.is_empty() {
        return resolve_from_map(model, want);
    }
    resolve_from_efforts(model, want)
}

fn resolve_from_map<'a>(model: &'a ModelSpec, want: &'a str) -> &'a str {
    let map = &model.caps.thinking_level_map;
    // Fixed-size stack array: no Vec allocation on the request path (C-1).
    let mut available: [(&'static str, &'a str); OIR_LEVELS.len()] = [("", ""); OIR_LEVELS.len()];
    let mut count = 0usize;
    for level in OIR_LEVELS {
        let value: Option<&'a str> = match map.get(level) {
            Some(Some(v)) => Some(v.as_str()),
            None if matches!(level, "low" | "medium" | "high") => Some(level),
            Some(None) | None => None,
        };
        if let Some(v) = value {
            available[count] = (level, v);
            count += 1;
        }
    }
    let available = &available[..count];
    if available.is_empty() {
        return "";
    }
    if let Some((_, value)) = available.iter().find(|(level, _)| *level == want) {
        return value;
    }
    let want_rank = ORDER.iter().position(|o| *o == want);
    let mut best: Option<&'a str> = None;
    for (level, value) in available {
        let rank = ORDER.iter().position(|o| o == level);
        let within = match (want_rank, rank) {
            (Some(w), Some(r)) => r <= w,
            _ => false,
        };
        if within {
            best = Some(value);
        }
    }
    best.unwrap_or(available[0].1)
}

fn resolve_from_efforts<'a>(model: &'a ModelSpec, want: &'a str) -> &'a str {
    if model.caps.efforts.is_empty() {
        return want;
    }
    if model.caps.efforts.iter().any(|e| e == want) {
        return want;
    }
    let rank = |s: &str| ORDER.iter().position(|o| *o == s);
    let want_rank = rank(want);
    let mut best: Option<&str> = None;
    let mut best_rank: Option<usize> = None;
    for effort in &model.caps.efforts {
        let Some(r) = rank(effort) else { continue };
        let within = want_rank.is_some_and(|w| r <= w);
        if within && best_rank.is_none_or(|b| r > b) {
            best = Some(effort.as_str());
            best_rank = Some(r);
        }
    }
    best.unwrap_or(&model.caps.efforts[0])
}

#[cfg(test)]
mod tests {
    use super::resolve_effort;
    use crate::kernel::catalog::{Credential, ModelCaps, ModelSpec, ThinkingLevelMap, WireApi};
    use std::collections::BTreeMap;

    fn spec(map: &[(&str, Option<&str>)], efforts: &[&str]) -> ModelSpec {
        let levels: BTreeMap<String, Option<String>> = map
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.map(str::to_owned)))
            .collect();
        ModelSpec {
            id: "m".to_owned(),
            wire: WireApi::Completions,
            base_url: String::new(),
            credential: Credential::ApiKey(String::new()),
            caps: ModelCaps {
                reasoning: true,
                efforts: efforts.iter().map(|s| (*s).to_owned()).collect(),
                thinking_level_map: ThinkingLevelMap { levels },
                ..ModelCaps::default()
            },
        }
    }

    #[test]
    fn config_bind_thinking_level_map() {
        let m = spec(
            &[
                ("low", Some("low")),
                ("medium", Some("high")),
                ("high", None),
                ("xhigh", Some("max")),
            ],
            &["low"],
        );
        // Mapped value is sent as-is.
        assert_eq!(resolve_effort(&m, "medium"), "high");
        assert_eq!(resolve_effort(&m, "low"), "low");
        // null hides high; clamps down to medium -> "high".
        assert_eq!(resolve_effort(&m, "high"), "high");
        // max is unset (unsupported); clamps down to xhigh -> "max".
        assert_eq!(resolve_effort(&m, "max"), "max");
        // Map wins over efforts (efforts only lists low).
        assert_eq!(resolve_effort(&m, "medium"), "high");

        // xhigh/max are unavailable unless explicitly mapped: they clamp
        // down to the highest available level (identity high here).
        let no_high = spec(&[("low", Some("low"))], &[]);
        assert_eq!(resolve_effort(&no_high, "xhigh"), "high");
        assert_eq!(resolve_effort(&no_high, "max"), "high");
        // low/medium/high default to identity when absent.
        assert_eq!(resolve_effort(&no_high, "medium"), "medium");
        assert_eq!(resolve_effort(&no_high, "high"), "high");
        // With medium/high hidden, xhigh/max clamp down to low.
        let only_low = spec(
            &[("low", Some("low")), ("medium", None), ("high", None)],
            &[],
        );
        assert_eq!(resolve_effort(&only_low, "xhigh"), "low");
        assert_eq!(resolve_effort(&only_low, "max"), "low");

        // Every level hidden -> nothing sent.
        let hidden = spec(
            &[
                ("low", None),
                ("medium", None),
                ("high", None),
                ("xhigh", None),
                ("max", None),
            ],
            &[],
        );
        assert_eq!(resolve_effort(&hidden, "medium"), "");

        // off/minimal keys do not participate in oir levels.
        let extra = spec(&[("off", Some("none")), ("minimal", Some("min"))], &[]);
        assert_eq!(resolve_effort(&extra, "low"), "low");

        // reasoning=false disables effort entirely.
        let mut off = m.clone();
        off.caps.reasoning = false;
        assert_eq!(resolve_effort(&off, "medium"), "");
    }
}
