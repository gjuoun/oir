use super::{WireKind, select};
use crate::kernel::catalog::{ModelSpec, WireApi};
use crate::kernel::llm::StreamDelta;
use crate::kernel::mcp::tests::fixtures::model_spec;
use serde_json::Value;
pub(crate) const ALL_SESSION_HEADERS: [&str; 5] = [
    "session_id",
    "session-id",
    "x-client-request-id",
    "x-session-affinity",
    "x-session-id",
];
pub(crate) fn veq(g: &Value, w: &Value, case: &str) {
    assert_eq!(g, w, "{case}");
}
pub(crate) fn delta_text(deltas: &[StreamDelta]) -> String {
    deltas
        .iter()
        .filter_map(|d| match d {
            StreamDelta::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}
pub(crate) fn delta_thinking(deltas: &[StreamDelta]) -> String {
    deltas
        .iter()
        .filter_map(|d| match d {
            StreamDelta::Thinking(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}
fn spec(id: &str, wire: WireApi) -> ModelSpec {
    model_spec(id, wire, "", "")
}
#[test]
fn wire_select_maps_each_catalog_wire() {
    for (id, wire, want) in [
        ("claude-sonnet-4-5", WireApi::Anthropic, WireKind::Anthropic),
        ("group/flash", WireApi::Completions, WireKind::Completions),
        ("gpt-5", WireApi::Responses, WireKind::Responses),
        ("gemini-2.5-pro", WireApi::Gemini, WireKind::Gemini),
        ("gpt-5", WireApi::Completions, WireKind::Completions),
        (
            "devin/gpt-6-2-astra",
            WireApi::Completions,
            WireKind::Completions,
        ),
        (
            "devin/gpt-6-2-astra",
            WireApi::Responses,
            WireKind::Responses,
        ),
    ] {
        assert_eq!(select(&spec(id, wire)), want, "{id}");
    }
}
#[test]
fn config_bind_catalog_caps() {
    use super::{fast_tier, resolve_effort};
    use crate::kernel::catalog::{FastMode, ModelCaps};
    use crate::kernel::mcp::tests::fixtures::model_spec_caps;
    fn with_caps(id: &str, caps: ModelCaps) -> ModelSpec {
        model_spec_caps(id, WireApi::Completions, "", "", caps)
    }
    fn caps(fast: FastMode, efforts: &[&str]) -> ModelCaps {
        ModelCaps {
            reasoning: true,
            efforts: efforts.iter().map(|s| (*s).to_owned()).collect(),
            fast,
            fast_tier: "priority".to_owned(),
            ..ModelCaps::default()
        }
    }
    let d = ModelCaps::default();
    assert!(!d.reasoning);
    assert_eq!(d.efforts, [] as [String; 0]);
    assert_eq!(d.fast, FastMode::None);
    assert_eq!(d.fast_tier, "");
    let claude = with_caps("claude-sonnet-4-5", caps(FastMode::Speed, &[]));
    assert!(claude.caps.reasoning);
    assert_eq!(claude.caps.efforts, [] as [String; 0]);
    assert_eq!(claude.caps.fast, FastMode::Speed);
    let acme = with_caps("group/flash", caps(FastMode::None, &[]));
    assert!(acme.caps.reasoning);
    assert_eq!(acme.caps.fast, FastMode::None, "acme must not send fast");
    let gpt = with_caps("gpt-5", caps(FastMode::ServiceTier, &[]));
    assert!(gpt.caps.reasoning);
    assert_eq!(gpt.caps.fast, FastMode::ServiceTier);
    assert_eq!(fast_tier(&gpt), "priority");
    let gemini3 = with_caps(
        "gemini-3.1-pro",
        caps(FastMode::None, &["low", "medium", "high"]),
    );
    assert!(gemini3.caps.reasoning);
    assert_eq!(gemini3.caps.efforts, ["low", "medium", "high"]);
    assert_eq!(gemini3.caps.fast, FastMode::None);
    assert_eq!(resolve_effort(&gemini3, "medium"), "medium");
    assert_eq!(resolve_effort(&gemini3, "max"), "high");
    assert_eq!(resolve_effort(&gemini3, "bogus"), "low");
    let gemini25 = with_caps("gemini-2.5-pro", caps(FastMode::None, &[]));
    assert!(gemini25.caps.reasoning);
    assert_eq!(gemini25.caps.efforts, [] as [String; 0]);
    assert_eq!(resolve_effort(&gemini25, "low"), "low");
}
#[path = "images_tests.rs"]
mod images;
#[path = "suites_tests.rs"]
mod suites;
#[path = "suites_completions_tests.rs"]
mod suites_completions;
#[path = "suites_responses_tests.rs"]
mod suites_responses;
