use super::{asset_key, content_type};
#[test]
fn asset_key_and_content_type_cases() {
    for (input, want) in [
        ("/", Some("index.html")),
        ("/index.html", Some("index.html")),
        ("/nsh.js", Some("nsh.js")),
        ("/../daemon.json", None),
        ("/a/%2e%2e/b", None),
        ("/a\\b", None),
    ] {
        assert_eq!(asset_key(input), want, "asset_key({input:?})");
    }
    for (name, prefix) in [
        ("index.html", "text/html"),
        ("app.js", "text/javascript"),
        ("x.css", "text/css"),
        ("x.wasm", "application/wasm"),
    ] {
        let __a = content_type(name).starts_with(prefix);
        assert!(__a, "content_type({name})");
    }
    assert_eq!(content_type("x.bin"), "application/octet-stream");
}
