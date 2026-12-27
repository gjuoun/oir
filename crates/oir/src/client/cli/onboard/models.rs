//! Model-list fetching and selection for interactive setup (W-24).
//!
//! Lists models over the existing buffered HTTP transport per wire API and
//! parses the numbered selection the user enters (or manual fallback ids).

use std::collections::BTreeMap;
use std::time::Duration;

use crate::kernel::catalog::{Credential, WireApi};
use crate::kernel::transport;

#[cfg(test)]
#[path = "models_tests.rs"]
mod tests;

const FETCH_TIMEOUT: Duration = Duration::from_secs(10);
const ANTHROPIC_VERSION: &str = "2023-06-01";

/// URL used to list models for a wire API (gemini carries the key as a query).
pub(super) fn models_url(wire: WireApi, base_url: &str, key: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    match wire {
        WireApi::Gemini => format!("{base}/models?key={key}"),
        _ => format!("{base}/models"),
    }
}

/// Safe display URL (never includes the gemini key).
pub(super) fn display_url(base_url: &str) -> String {
    format!("{}/models", base_url.trim().trim_end_matches('/'))
}

/// Auth headers per wire API.
pub(super) fn models_headers(wire: WireApi, key: &str) -> Vec<(String, String)> {
    match wire {
        WireApi::Anthropic => vec![
            ("x-api-key".to_owned(), key.to_owned()),
            ("anthropic-version".to_owned(), ANTHROPIC_VERSION.to_owned()),
        ],
        WireApi::Completions | WireApi::Responses => {
            vec![("authorization".to_owned(), format!("Bearer {key}"))]
        }
        WireApi::Gemini => Vec::new(),
    }
}

/// Resolves the API key behind a credential (env lookup for `api_key_env`).
pub(super) fn resolve_key<'a>(
    credential: &'a Credential,
    env: &'a BTreeMap<String, String>,
) -> Result<&'a str, String> {
    match credential {
        Credential::ApiKey(key) => Ok(key),
        Credential::ApiKeyEnv(var) => env
            .get(var)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| format!("environment variable {var} is not set")),
    }
}

/// Parses a `/models` response body into model ids.
pub(super) fn parse_models(wire: WireApi, body: &str) -> Result<Vec<String>, String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("invalid JSON: {e}"))?;
    let mut out = Vec::new();
    match wire {
        WireApi::Gemini => {
            if let Some(items) = value.get("models").and_then(serde_json::Value::as_array) {
                for item in items {
                    if let Some(name) = item.get("name").and_then(serde_json::Value::as_str) {
                        let id = name.strip_prefix("models/").unwrap_or(name).trim();
                        if !id.is_empty() {
                            out.push(id.to_owned());
                        }
                    }
                }
            }
        }
        _ => {
            if let Some(items) = value.get("data").and_then(serde_json::Value::as_array) {
                for item in items {
                    if let Some(id) = item.get("id").and_then(serde_json::Value::as_str) {
                        let id = id.trim();
                        if !id.is_empty() {
                            out.push(id.to_owned());
                        }
                    }
                }
            }
        }
    }
    if out.is_empty() {
        return Err("no models returned".to_owned());
    }
    Ok(out)
}

fn collect_msg(err: &transport::CollectError) -> String {
    match err {
        transport::CollectError::Timeout | transport::CollectError::ReadTimeout => {
            "timed out".to_owned()
        }
        transport::CollectError::Failed(message) | transport::CollectError::ReadFailed(message) => {
            message.clone()
        }
    }
}

/// Fetches the model id list for a provider (~10s timeout) over HTTP.
pub(super) fn fetch_models(
    wire: WireApi,
    base_url: &str,
    credential: &Credential,
    env: &BTreeMap<String, String>,
) -> Result<Vec<String>, String> {
    let key = resolve_key(credential, env)?;
    let url = models_url(wire, base_url, key);
    let headers = models_headers(wire, key);
    let shown = display_url(base_url);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("failed to start runtime: {e}"))?;
    let collected = rt
        .block_on(transport::get_buffered(&url, &headers, FETCH_TIMEOUT))
        .map_err(|e| format!("GET {shown} failed: {}", collect_msg(&e)))?;
    if !(200..300).contains(&collected.status) {
        return Err(format!("GET {shown} returned HTTP {}", collected.status));
    }
    let body = String::from_utf8_lossy(&collected.body);
    parse_models(wire, &body)
}

/// Parses comma-separated 1-based indices, requiring at least one unique pick.
pub(super) fn select_models(list: &[String], raw: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for part in raw.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let n: usize = part.parse().map_err(|_| {
            format!("invalid index '{part}' (enter numbers from the list, e.g. 1,3,5)")
        })?;
        if n == 0 || n > list.len() {
            return Err(format!("index {n} is out of range 1-{}", list.len()));
        }
        let id = &list[n - 1];
        if !out.contains(id) {
            out.push(id.clone());
        }
    }
    if out.is_empty() {
        return Err("select at least one model".to_owned());
    }
    Ok(out)
}

/// Parses the manual fallback: comma/whitespace-separated model ids.
pub(super) fn parse_model_ids(raw: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for part in raw
        .split([',', ' ', '\t'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let id = part.to_owned();
        if !out.contains(&id) {
            out.push(id);
        }
    }
    if out.is_empty() {
        return Err("enter at least one model id".to_owned());
    }
    Ok(out)
}
