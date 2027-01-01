use super::resolve_effort;
use crate::kernel::catalog::{ModelSpec, ThinkingLevelMap, WireApi};
use std::collections::BTreeMap;
fn spec(map: &[(&str, Option<&str>)], efforts: &[&str]) -> ModelSpec {
    let __g0 = map.iter();
    let __g1 = __g0.map(|(k, v)| ((*k).to_owned(), v.map(str::to_owned)));
    let levels: BTreeMap<String, Option<String>> = __g1.collect();
    let mut spec =
        crate::kernel::mcp::tests::fixtures::model_spec("m", WireApi::Completions, "", "");
    spec.caps.reasoning = true;
    spec.caps.efforts = efforts.iter().map(|s| (*s).to_owned()).collect();
    spec.caps.thinking_level_map = ThinkingLevelMap { levels };
    spec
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
    for (want, input) in [("high", "medium"), ("low", "low"), ("high", "high")] {
        assert_eq!(resolve_effort(&m, input), want, "{input}");
    }
    assert_eq!(resolve_effort(&m, "max"), "max");
    assert_eq!(resolve_effort(&m, "medium"), "high");
    let no_high = spec(&[("low", Some("low"))], &[]);
    assert_eq!(resolve_effort(&no_high, "xhigh"), "high");
    assert_eq!(resolve_effort(&no_high, "max"), "high");
    assert_eq!(resolve_effort(&no_high, "medium"), "medium");
    assert_eq!(resolve_effort(&no_high, "high"), "high");
    let __a0 = &[("low", Some("low")), ("medium", None), ("high", None)];
    let only_low = spec(__a0, &[]);
    assert_eq!(resolve_effort(&only_low, "xhigh"), "low");
    assert_eq!(resolve_effort(&only_low, "max"), "low");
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
    let extra = spec(&[("off", Some("none")), ("minimal", Some("min"))], &[]);
    assert_eq!(resolve_effort(&extra, "low"), "low");
    let mut off = m.clone();
    off.caps.reasoning = false;
    assert_eq!(resolve_effort(&off, "medium"), "");
}
