use super::super::CliOverrides;
use super::super::load::load_with;
use super::{project_config, user_config, write};
#[test]
fn config_media_read_parse_merge_and_resolve() {
    let (_tmp, home, _x, _d, cwd, env) = super::tree("media-read").expect("create tree");
    let user = user_config(&home);
    let project = project_config(&cwd);
    let load = || load_with(&cwd, &CliOverrides::default(), &env).unwrap();
    let cfg = load();
    assert!(cfg.media_read.is_empty());
    write(&user, r#"{"media_read": {"image": "vision"}}"#);
    let cfg = load();
    let kind = cfg.media_read.get("image").map(String::as_str);
    assert_eq!(kind, Some("vision"));
    write(&project, r#"{"media_read": {"image": "vision-proj"}}"#);
    let cfg = load();
    let kind = cfg.media_read.get("image").map(String::as_str);
    assert_eq!(kind, Some("vision-proj"));
    let body = r#"{"providers": {"acme": {"api": "openai-compatible", "base_url": "https://x.test/v1", "api_key": "k"}}, "models": {"vision": {"provider": "acme", "input": ["text", "image"]}}, "media_read": {"image": "vision"}}"#;
    write(&project, "{}");
    write(&user, body);
    let cfg = load();
    let specs = cfg.resolve_media_read().unwrap();
    let spec = specs.get("image").expect("image spec");
    assert_eq!(spec.id, "vision");
    assert!(spec.caps.accepts_image());
    write(&user, r#"{"media_read": {"image": "nope"}}"#);
    let cfg = load();
    let err = cfg.resolve_media_read().unwrap_err();
    assert!(err.contains("media_read.image"), "{err}");
    assert!(err.contains("nope"), "{err}");
}
#[test]
fn config_media_read_rejects_bad_values() {
    let (_tmp, home, _x, _d, cwd, env) = super::tree("media-read-bad").expect("create tree");
    let user = user_config(&home);
    let none = CliOverrides::default();
    let cases: [(&str, &str); 5] = [
        ("array value", r#"{"media_read": []}"#),
        ("unknown kind", r#"{"media_read": {"pdf": "vision"}}"#),
        ("non-string id", r#"{"media_read": {"image": 7}}"#),
        ("empty id", r#"{"media_read": {"image": ""}}"#),
        ("blank id", r#"{"media_read": {"image": "   "}}"#),
    ];
    for (label, body) in cases {
        write(&user, body);
        let err = load_with(&cwd, &none, &env).unwrap_err().to_string();
        let key = err.contains("media_read");
        assert!(key, "{label}: error must name the key: {err}");
        let file = err.contains("config.json");
        assert!(file, "{label}: error must name the file: {err}");
    }
}
