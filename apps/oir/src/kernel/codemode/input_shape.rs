//! Argument shaping for `tools.<name>(input)` and the agent tools: a bare
//! value for a tool whose schema has exactly one required string property
//! becomes `{ <key>: value }`. Any other non-object value is an error that
//! names the expected shape, returned to the script as the tool's result.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{Map, Value as Json};

/// Tool name to input schema from the non-codemode tool definitions slice.
pub(super) fn arg_schemas(defs: &[crate::kernel::llm::ToolDef]) -> Arc<HashMap<String, Json>> {
    Arc::new(
        defs.iter()
            .filter(|d| d.name != "codemode")
            .map(|d| (d.name.clone(), d.input_schema.clone()))
            .collect(),
    )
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
#[path = "../../../tests/unit/kernel/codemode/input_shape_inline_tests.rs"]
mod tests;
