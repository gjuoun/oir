//! Argument shaping for `tools.<name>(input)` and `tools.agent(input)`: a bare
//! value for a tool whose schema has exactly one required string property
//! becomes `{ <key>: value }`. Any other non-object value is an error that
//! names the expected shape, returned to the script as the tool's result.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use serde_json::{Map, Value as Json};

type ArgSchemaCache = Mutex<HashMap<String, Arc<HashMap<String, Json>>>>;

/// Memoized `arg_schemas` results, keyed by the exact payload string.
/// Tool sets are process-static (builtins, plus any MCP catalog), so the
/// parse-and-clone happens once per distinct payload, not per execute.
/// Bounded: a full cache is cleared rather than growing without limit.
fn arg_schema_cache() -> &'static ArgSchemaCache {
    static CACHE: OnceLock<ArgSchemaCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Tool name to input schema, read from the `ALL_TOOLS` payload of one execute.
pub(super) fn arg_schemas(tools_json: &str) -> Arc<HashMap<String, Json>> {
    let cache = arg_schema_cache();
    {
        let guard = cache.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(hit) = guard.get(tools_json) {
            return Arc::clone(hit);
        }
    }
    let list: Vec<Json> = serde_json::from_str(tools_json).unwrap_or_default();
    let built: Arc<HashMap<String, Json>> = Arc::new(
        list.into_iter()
            .filter_map(|tool| {
                let name = tool.get("name")?.as_str()?.to_owned();
                Some((name, tool.get("input_schema")?.clone()))
            })
            .collect(),
    );
    let mut guard = cache.lock().unwrap_or_else(PoisonError::into_inner);
    if guard.len() >= 16 {
        guard.clear();
    }
    guard.insert(tools_json.to_owned(), Arc::clone(&built));
    built
}

/// The input to pass to the tool, or the message to return to the script.
/// Tools missing from `schemas` pass through so the tool layer reports them.
pub(super) fn shape_input(
    schemas: &HashMap<String, Json>,
    name: &str,
    input: Json,
) -> Result<Json, String> {
    if input.is_object() {
        return Ok(input);
    }
    let Some(schema) = schemas.get(name) else {
        return Ok(input);
    };
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Json::as_array)
        .map_or_default(|keys| keys.iter().filter_map(Json::as_str).collect());
    if let [key] = required.as_slice() {
        let is_string = schema
            .get("properties")
            .and_then(|props| props.get(*key))
            .and_then(|prop| prop.get("type"))
            .and_then(Json::as_str)
            == Some("string");
        if is_string {
            let mut map = Map::new();
            map.insert((*key).to_owned(), input);
            return Ok(Json::Object(map));
        }
    }
    let got = json_type(&input);
    Err(match required.first() {
        Some(key) => format!("{name} expects an object like {{\"{key}\": ...}}; got {got}"),
        None => format!("{name} expects an object; got {got}"),
    })
}

fn json_type(value: &Json) -> &'static str {
    match value {
        Json::Null => "null",
        Json::Bool(_) => "boolean",
        Json::Number(_) => "number",
        Json::String(_) => "string",
        Json::Array(_) => "array",
        Json::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn schemas() -> HashMap<String, Json> {
        HashMap::from([
            (
                "read".to_owned(),
                json!({"type": "object", "properties": {"path": {"type": "string"}, "start_line": {"type": "integer"}}, "required": ["path"]}),
            ),
            (
                "edit".to_owned(),
                json!({"type": "object", "properties": {"path": {"type": "string"}, "edits": {"type": "array"}}, "required": ["path", "edits"]}),
            ),
            (
                "count".to_owned(),
                json!({"type": "object", "properties": {"n": {"type": "integer"}}, "required": ["n"]}),
            ),
        ])
    }

    #[test]
    fn codemode_input_shape_wraps_string_into_single_required_key() {
        let out = shape_input(&schemas(), "read", json!("a.txt")).unwrap();
        assert_eq!(out, json!({"path": "a.txt"}));
    }

    #[test]
    fn codemode_input_shape_errors_without_single_string_key() {
        let err = shape_input(&schemas(), "edit", json!("x")).unwrap_err();
        assert_eq!(
            err,
            "edit expects an object like {\"path\": ...}; got string"
        );
        let err = shape_input(&schemas(), "count", json!("3")).unwrap_err();
        assert_eq!(err, "count expects an object like {\"n\": ...}; got string");
    }

    #[test]
    fn codemode_input_shape_passes_objects_and_unknown_tools() {
        let obj = json!({"path": "a"});
        assert_eq!(shape_input(&schemas(), "read", obj.clone()).unwrap(), obj);
        assert_eq!(
            shape_input(&schemas(), "nope", json!("x")).unwrap(),
            json!("x")
        );
    }

    #[test]
    fn codemode_arg_schemas_reads_all_tools_payload() {
        let map = arg_schemas(
            r#"[{"name":"read","description":"d","input_schema":{"type":"object"}},{"name":"x","description":"d"}]"#,
        );
        assert_eq!(map.len(), 1);
        assert!(map.contains_key("read"));
    }
}
