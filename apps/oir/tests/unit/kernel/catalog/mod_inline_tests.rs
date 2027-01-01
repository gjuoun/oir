use super::{CatalogError, FastMode, WireApi};
#[test]
fn wire_api_parse_accepts_only_canonical_names() {
    for (input, expected) in [
        ("openai-compatible", Some(WireApi::Completions)),
        (" Anthropic ", Some(WireApi::Anthropic)),
        ("responses", Some(WireApi::Responses)),
        ("gemini", Some(WireApi::Gemini)),
        ("completions", None),
        ("openai", None),
        ("bogus", None),
    ] {
        assert_eq!(WireApi::parse(input), expected, "{input:?}");
    }
    assert_eq!(WireApi::Completions.as_str(), "openai-compatible");
    let err = CatalogError::UnknownWireApi("bogus".to_owned()).to_string();
    for needle in ["openai-compatible", "anthropic", "responses", "gemini"] {
        assert!(err.contains(needle), "{needle}: {err}");
    }
    for (input, expected) in [
        ("speed", Some(FastMode::Speed)),
        ("service_tier", Some(FastMode::ServiceTier)),
        ("none", Some(FastMode::None)),
        ("bogus", None),
    ] {
        assert_eq!(FastMode::parse(input), expected, "{input:?}");
    }
    let err = CatalogError::UnknownModel {
        id: "bogus-model".to_owned(),
        known: vec!["group/flash".to_owned(), "gpt-5".to_owned()],
    }
    .to_string();
    for needle in ["bogus-model", "group/flash", "gpt-5"] {
        assert!(err.contains(needle), "{needle}: {err}");
    }
}
