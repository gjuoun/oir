use super::*;

#[test]
fn mcp_config_parse_both_transports() {
    let cfg = parse(
        r#"{"servers":{
            "echo":{"command":"python3","args":["srv.py","-v"],"env":{"K":"v"}},
            "web":{"url":"http://127.0.0.1:8080/mcp","headers":{"X-Test":"literal"}}
        }}"#,
        &env(&[]),
    )
    .expect("parse both transports");
    assert_eq!(cfg.len(), 2);
    assert_eq!(
        cfg[0],
        McpServerConfig {
            name: "echo".into(),
            transport: McpTransport::Stdio {
                command: "python3".into(),
                args: vec!["srv.py".into(), "-v".into()],
                env: vec![("K".into(), "v".into())],
            },
        }
    );
    assert_eq!(
        cfg[1],
        McpServerConfig {
            name: "web".into(),
            transport: McpTransport::Http {
                url: "http://127.0.0.1:8080/mcp".into(),
                headers: vec![("X-Test".into(), "literal".into())],
            },
        }
    );

    // mcpServers is accepted as an alias for servers.
    let alias =
        parse(r#"{"mcpServers":{"a":{"command":"x"}}}"#, &env(&[])).expect("mcpServers alias");
    assert_eq!(alias.len(), 1);
    assert_eq!(alias[0].name, "a");
}

#[test]
fn mcp_config_env_ref_resolution() {
    let cfg = parse(
        r#"{"servers":{
            "a":{"command":"x","env":{"TOKEN":{"env":"TOKEN_VAR"}}},
            "b":{"url":"https://mcp.example/mcp","headers":{"Authorization":{"env":"API_KEY"}}}
        }}"#,
        &env(&[("TOKEN_VAR", "t0k"), ("API_KEY", "secret-1")]),
    )
    .expect("resolve env refs");
    assert_eq!(
        cfg[0].transport,
        McpTransport::Stdio {
            command: "x".into(),
            args: vec![],
            env: vec![("TOKEN".into(), "t0k".into())],
        }
    );
    assert_eq!(
        cfg[1].transport,
        McpTransport::Http {
            url: "https://mcp.example/mcp".into(),
            headers: vec![("Authorization".into(), "secret-1".into())],
        }
    );

    let err = parse(
        r#"{"servers":{"a":{"command":"x","env":{"TOKEN":{"env":"MISSING_VAR"}}}}}"#,
        &env(&[]),
    )
    .unwrap_err();
    assert!(err.contains('a'), "{err}");
    assert!(err.contains("TOKEN"), "{err}");
    assert!(err.contains("MISSING_VAR"), "{err}");

    let keychain = parse(
        r#"{"servers":{"a":{"command":"x","env":{"TOKEN":{"keychain":"tok"}}}}}"#,
        &env(&[]),
    )
    .unwrap_err();
    assert!(keychain.to_lowercase().contains("keychain"), "{keychain}");
}

#[test]
fn mcp_config_validation_errors() {
    let cases: &[(&str, &str)] = &[
        (
            r#"{"servers":{"a":{"command":"x","url":"http://127.0.0.1:1/mcp"}}}"#,
            "not both",
        ),
        (r#"{"servers":{"a":{}}}"#, "command or url is required"),
        (
            r#"{"servers":{"bad_name":{"command":"x"}}}"#,
            "[A-Za-z0-9-]",
        ),
        (r#"{"servers":{"":{"command":"x"}}}"#, "empty"),
        (
            r#"{"servers":{"a":{"url":"http://127.0.0.1:1/mcp","transport":"sse"}}}"#,
            "sse",
        ),
        (
            r#"{"servers":{"a":{"url":"https://example.com/mcp","headers":{"K":{"keychain":"x"}}}}}"#,
            "keychain",
        ),
        (
            r#"{"servers":{"a":{"url":"http://example.com/mcp"}}}"#,
            "https",
        ),
        (
            r#"{"servers":{"a":{"command":"x","headers":{"X":"y"}}}}"#,
            "headers",
        ),
        (
            r#"{"servers":{"a":{"url":"https://example.com/mcp","env":{"K":"v"}}}}"#,
            "env applies",
        ),
    ];
    for (body, needle) in cases {
        let err = parse(body, &env(&[])).expect_err(body);
        assert!(
            err.to_lowercase().contains(&needle.to_lowercase()),
            "body {body}: expected {needle:?} in {err:?}"
        );
    }

    // Plain http is allowed for loopback hosts.
    for url in [
        "http://localhost:8080/mcp",
        "http://127.0.0.1:1/mcp",
        "http://127.2.3.4/mcp",
        "http://[::1]:9/mcp",
    ] {
        let body = format!(r#"{{"servers":{{"a":{{"url":"{url}"}}}}}}"#);
        parse(&body, &env(&[])).unwrap_or_else(|e| panic!("{url}: {e}"));
    }
}

#[test]
fn mcp_config_empty_value_is_no_servers() {
    // The config.json mcp key absent/empty parses to no servers.
    let cfg = parse(r"{}", &env(&[])).expect("empty value");
    assert_eq!(cfg, []);
    let cfg = parse(r#"{"mcpServers":{}}"#, &env(&[])).expect("empty servers");
    assert_eq!(cfg, []);
}
