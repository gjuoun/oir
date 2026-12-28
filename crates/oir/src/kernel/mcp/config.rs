use serde_json::Value;
use std::collections::BTreeMap;

/// One configured MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServerConfig {
    pub name: String,
    pub transport: McpTransport,
}

/// How to reach an MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpTransport {
    /// Streamable HTTP: JSON-RPC POSTed to `url`, responses returned inline.
    Http {
        url: String,
        headers: Vec<(String, String)>,
    },
    /// Legacy HTTP+SSE: GET opens the event stream, JSON-RPC POSTed to the
    /// `endpoint` event URL, responses delivered back over the stream.
    Sse {
        url: String,
        headers: Vec<(String, String)>,
    },
    /// Local process speaking newline-delimited JSON-RPC over stdio.
    Stdio {
        command: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
    },
}

/// Parses the config.json mcp-key value with an explicit environment map.
pub(crate) fn parse_mcp_value(
    value: &Value,
    env: &BTreeMap<String, String>,
) -> Result<Vec<McpServerConfig>, String> {
    let Some(root) = value.as_object() else {
        return Err("expected a JSON object".to_owned());
    };
    let servers = root.get("servers").or_else(|| root.get("mcpServers"));
    let Some(servers) = servers else {
        return Ok(Vec::new());
    };
    let Some(servers) = servers.as_object() else {
        return Err("servers must be an object".to_owned());
    };
    let mut out = Vec::with_capacity(servers.len());
    for (name, sv) in servers {
        let cfg =
            add_server(name, sv, env).map_err(|message| format!("server \"{name}\": {message}"))?;
        out.push(cfg);
    }
    Ok(out)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Http,
    Sse,
    Stdio,
}

/// A present, non-empty string field; a present non-string is an error.
fn str_field(sv: &serde_json::Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match sv.get(key) {
        Some(Value::String(s)) if !s.is_empty() => Ok(Some(s.clone())),
        None | Some(Value::Null | Value::String(_)) => Ok(None),
        Some(_) => Err(format!("{key} must be a string")),
    }
}

fn present(sv: &serde_json::Map<String, Value>, key: &str) -> bool {
    sv.get(key).is_some_and(|v| !v.is_null())
}

/// Validates one server definition. `type` (or its `transport` alias)
/// selects the transport; without it, `command` implies stdio and `url`
/// implies streamable HTTP.
fn add_server(
    name: &str,
    sv: &Value,
    env_map: &BTreeMap<String, String>,
) -> Result<McpServerConfig, String> {
    if name.is_empty() {
        return Err("server names may not be empty".to_owned());
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("server names may only use [A-Za-z0-9-]".to_owned());
    }
    let Some(sv) = sv.as_object() else {
        return Err("each server must be an object".to_owned());
    };
    let command = str_field(sv, "command")?;
    let url = str_field(sv, "url")?;
    let raw_kind = str_field(sv, "transport")?.or(str_field(sv, "type")?);
    let kind = match raw_kind.as_deref().map(str::to_ascii_lowercase).as_deref() {
        None => None,
        Some("http" | "streamable-http" | "streamablehttp") => Some(Kind::Http),
        Some("sse") => Some(Kind::Sse),
        Some("stdio") => Some(Kind::Stdio),
        Some(_) => {
            return Err(format!(
                "unknown transport type {:?} (expected \"stdio\", \"http\" or \"sse\")",
                raw_kind.unwrap_or_default()
            ));
        }
    };
    if command.is_some() && url.is_some() {
        return Err(
            "specify either `url` or `command`, not both (one transport per server)".to_owned(),
        );
    }
    let kind = match kind {
        Some(kind) => kind,
        None if command.is_some() => Kind::Stdio,
        None => Kind::Http,
    };
    let transport = match kind {
        Kind::Stdio => {
            if present(sv, "headers") {
                return Err("headers is only supported for http/sse transports".to_owned());
            }
            let command =
                command.ok_or_else(|| "command is required for the stdio transport".to_owned())?;
            let args = parse_args(sv)?;
            let env = parse_refs(sv.get("env"), "env", env_map)?;
            for (key, _) in &env {
                if key.is_empty() || key.contains('=') || key.contains('\0') {
                    return Err(format!(
                        "env {key:?}: invalid environment variable name (must be non-empty and contain no `=` or NUL)"
                    ));
                }
            }
            McpTransport::Stdio { command, args, env }
        }
        Kind::Http | Kind::Sse => {
            if command.is_some() {
                return Err("command is only supported for the stdio transport".to_owned());
            }
            if present(sv, "env") {
                return Err("env is only supported for the stdio transport".to_owned());
            }
            if present(sv, "args") {
                return Err("args is only supported for the stdio transport".to_owned());
            }
            let url = url.ok_or_else(|| match kind {
                Kind::Http => "url is required (HTTP transport only)".to_owned(),
                _ => "url is required for the sse transport".to_owned(),
            })?;
            validate_url(&url)?;
            let headers = parse_refs(sv.get("headers"), "header", env_map)?;
            if kind == Kind::Http {
                McpTransport::Http { url, headers }
            } else {
                McpTransport::Sse { url, headers }
            }
        }
    };
    Ok(McpServerConfig {
        name: name.to_owned(),
        transport,
    })
}

/// `args` is an optional array of strings (default empty).
fn parse_args(sv: &serde_json::Map<String, Value>) -> Result<Vec<String>, String> {
    match sv.get("args") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(s) => out.push(s.to_owned()),
                    None => return Err("args must be an array of strings".to_owned()),
                }
            }
            Ok(out)
        }
        Some(_) => Err("args must be an array of strings".to_owned()),
    }
}

fn validate_url(url: &str) -> Result<(), String> {
    let lower = url.to_ascii_lowercase();
    if !lower.starts_with("https://") && !lower.starts_with("http://") {
        return Err("url must be an http(s) URL".to_owned());
    }
    if lower.starts_with("http://") && !is_loopback_url(url) {
        return Err(
            "remote MCP servers must use https (plain http is allowed for localhost only)"
                .to_owned(),
        );
    }
    Ok(())
}

/// Parses an env / headers object: literal strings or `{"env": "VAR"}` refs.
fn parse_refs(
    value: Option<&Value>,
    what: &str,
    env: &BTreeMap<String, String>,
) -> Result<Vec<(String, String)>, String> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    if value.is_null() {
        return Ok(Vec::new());
    }
    let Some(obj) = value.as_object() else {
        return Err(format!("{what} must be an object"));
    };
    let mut out = Vec::with_capacity(obj.len());
    for (key, item) in obj {
        match item {
            Value::String(s) => out.push((key.clone(), s.clone())),
            Value::Object(refs) => {
                if let Some(var) = refs
                    .get("env")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    let resolved = env.get(var).ok_or_else(|| {
                        format!("{what} {key}: environment variable {var} is not set")
                    })?;
                    out.push((key.clone(), resolved.clone()));
                } else if refs.contains_key("keychain") {
                    return Err(format!(
                        "{what} {key}: {{\"keychain\": ...}} references are not supported yet (follow-up); use {{\"env\": \"<VAR>\"}}"
                    ));
                } else {
                    return Err(format!(
                        "{what} {key}: expected {{\"env\": ...}} or {{\"keychain\": ...}}"
                    ));
                }
            }
            _ => return Err(format!("{what} {key}: unsupported value")),
        }
    }
    Ok(out)
}

/// Plain http is allowed only for loopback hosts (oi `isLoopbackUrl`).
fn is_loopback_url(url: &str) -> bool {
    let Some(idx) = url.find("://") else {
        return false;
    };
    let rest = &url[idx + 3..];
    let rest = match rest.find('@') {
        Some(at) => &rest[at + 1..],
        None => rest,
    };
    let host = if rest.starts_with('[') {
        match rest.find(']') {
            Some(end) => &rest[..=end],
            None => return false,
        }
    } else {
        let end = rest.find(['/', ':', '?', '#']).unwrap_or(rest.len());
        &rest[..end]
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let host = host.trim_matches(|c| c == '[' || c == ']');
    let first = host.split('.').next().unwrap_or("");
    host.contains('.')
        && first.parse::<u8>().is_ok_and(|octet| octet == 127)
        && host.parse::<std::net::Ipv4Addr>().is_ok()
        || host == "::1"
}
