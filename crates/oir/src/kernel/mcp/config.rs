use std::collections::BTreeMap;
#[cfg(test)]
use std::path::Path;

use serde_json::Value;

/// One configured MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServerConfig {
    pub name: String,
    pub transport: McpTransport,
}

/// How to reach an MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpTransport {
    Stdio {
        command: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
    },
    Http {
        url: String,
        headers: Vec<(String, String)>,
    },
}

/// Parses an mcp.json document value with an explicit environment map.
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

/// Parses an mcp.json document with an explicit environment map.
#[cfg(test)]
pub(crate) fn parse_mcp_json(
    path: &Path,
    text: &str,
    env: &BTreeMap<String, String>,
) -> Result<Vec<McpServerConfig>, String> {
    let value: Value = serde_json::from_str(text)
        .map_err(|err| format!("{}: invalid JSON: {err}", path.display()))?;
    parse_mcp_value(&value, env).map_err(|message| format!("{}: {message}", path.display()))
}

/// Reads an mcp.json file; a missing file means no servers.
#[cfg(test)]
pub(crate) fn load_mcp_json(
    path: &Path,
    env: &BTreeMap<String, String>,
) -> Result<Vec<McpServerConfig>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(format!("{}: {err}", path.display())),
    };
    parse_mcp_json(path, &text, env)
}

/// Validates one server definition (oi `addServer`).
fn add_server(
    name: &str,
    sv: &Value,
    env: &BTreeMap<String, String>,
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
    let str_field = |key: &str| -> &str {
        sv.get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("")
    };
    let command = str_field("command");
    let url = str_field("url");
    let kind = if str_field("transport").is_empty() {
        str_field("type")
    } else {
        str_field("transport")
    };
    if kind == "sse" {
        return Err(
            "the legacy HTTP+SSE transport is not supported; use the server's streamable HTTP endpoint"
                .to_owned(),
        );
    }
    if !command.is_empty() && !url.is_empty() {
        return Err("use either command (stdio) or url (HTTP), not both".to_owned());
    }
    if command.is_empty() && url.is_empty() {
        return Err("command or url is required".to_owned());
    }
    if !command.is_empty() {
        if sv.get("headers").is_some_and(|v| !v.is_null()) {
            return Err("headers apply to HTTP servers (url); stdio servers take env".to_owned());
        }
        let args = match sv.get("args") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => {
                let mut args = Vec::with_capacity(items.len());
                for item in items {
                    let arg = item
                        .as_str()
                        .ok_or_else(|| "args must be an array of strings".to_owned())?;
                    args.push(arg.to_owned());
                }
                args
            }
            Some(_) => return Err("args must be an array of strings".to_owned()),
        };
        let env_refs = parse_refs(sv.get("env"), "env", env)?;
        return Ok(McpServerConfig {
            name: name.to_owned(),
            transport: McpTransport::Stdio {
                command: command.to_owned(),
                args,
                env: env_refs,
            },
        });
    }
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
    if sv.get("env").is_some_and(|v| !v.is_null()) {
        return Err("env applies to stdio servers; HTTP servers take headers".to_owned());
    }
    let headers = parse_refs(sv.get("headers"), "header", env)?;
    Ok(McpServerConfig {
        name: name.to_owned(),
        transport: McpTransport::Http {
            url: url.to_owned(),
            headers,
        },
    })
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
