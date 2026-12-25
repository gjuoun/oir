//! The `<codemode>` types block: one `declare const tools` object whose members
//! take one object argument and resolve to `ToolResult` (a string). Argument
//! types come from each tool's JSON schema, rendered recursively up to
//! `MAX_DEPTH` levels; deeper levels, `$ref` and `allOf` render as `any`.

use serde_json::Value;

use crate::kernel::llm::ToolDef;

/// Object and array nesting rendered before a type collapses to `any`.
const MAX_DEPTH: usize = 3;

const PROSE: &str =
    "Tool argument types. Call each tool with one object argument, `tools.<name>({ ... })`:";

const PRELUDE: &str = "type JsonValue = string | number | boolean | null | JsonValue[] | { [key: string]: JsonValue };
type ToolResult = string;
declare const tools: {
";

/// The prose line, a ts fence holding the type aliases, and one member per
/// tool in `defs` order.
pub(crate) fn types_block<'a>(defs: impl IntoIterator<Item = &'a ToolDef>) -> String {
    let mut out = format!("{PROSE}\n```ts\n{PRELUDE}");
    for def in defs {
        out.push_str(&tool_line(def));
    }
    out.push_str("};\n```");
    out
}

/// One indented member, `  name: (args: { ... }) => Promise<ToolResult>;`.
pub(crate) fn tool_line(def: &ToolDef) -> String {
    format!(
        "  {}: (args: {}) => Promise<ToolResult>;\n",
        member_key(&def.name),
        object_type(&def.input_schema, 0)
    )
}

/// `{ k: T; ... }` for an object schema with properties, `object` otherwise.
/// Required keys keep their array order; optional keys follow alphabetically.
fn object_type(schema: &Value, depth: usize) -> String {
    let Some(props) = schema
        .get("properties")
        .and_then(Value::as_object)
        .filter(|props| !props.is_empty())
    else {
        return "object".to_owned();
    };
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map_or_default(|keys| keys.iter().filter_map(Value::as_str).collect());
    let mut fields = Vec::new();
    for key in &required {
        if let Some(prop) = props.get(*key) {
            fields.push(field(key, prop, false, depth));
        }
    }
    let mut optional: Vec<(&String, &Value)> = props
        .iter()
        .filter(|(key, _)| !required.contains(&key.as_str()))
        .collect();
    optional.sort_by(|a, b| a.0.cmp(b.0));
    for (key, prop) in optional {
        fields.push(field(key, prop, true, depth));
    }
    format!("{{ {} }}", fields.join("; "))
}

fn field(key: &str, prop: &Value, optional: bool, depth: usize) -> String {
    let mark = if optional { "?" } else { "" };
    format!("{}{mark}: {}", member_key(key), type_of(prop, depth + 1))
}

/// The TS type of one schema at nesting `depth`.
fn type_of(schema: &Value, depth: usize) -> String {
    if depth > MAX_DEPTH || schema.get("$ref").is_some() || schema.get("allOf").is_some() {
        return "any".to_owned();
    }
    if let Some(values) = schema.get("enum").and_then(Value::as_array)
        && !values.is_empty()
    {
        return values.iter().map(literal).collect::<Vec<_>>().join(" | ");
    }
    match schema.get("type") {
        Some(Value::String(name)) => named(name, schema, depth),
        Some(Value::Array(names)) => {
            let types: Vec<String> = names
                .iter()
                .filter_map(Value::as_str)
                .map(|name| named(name, schema, depth))
                .collect();
            if types.is_empty() {
                "any".to_owned()
            } else {
                types.join(" | ")
            }
        }
        _ => "any".to_owned(),
    }
}

fn named(name: &str, schema: &Value, depth: usize) -> String {
    match name {
        "string" => "string".to_owned(),
        "integer" | "number" => "number".to_owned(),
        "boolean" => "boolean".to_owned(),
        "null" => "null".to_owned(),
        "array" => {
            let items = schema
                .get("items")
                .map_or_else(|| "any".to_owned(), |items| type_of(items, depth + 1));
            format!("Array<{items}>")
        }
        "object" => object_type(schema, depth),
        _ => "any".to_owned(),
    }
}

/// A property name as a TS member key: bare when it is an identifier,
/// JSON-quoted otherwise (MCP names such as `foo-bar`).
fn member_key(name: &str) -> String {
    if is_ident(name) {
        name.to_owned()
    } else {
        serde_json::to_string(name).unwrap_or_else(|_| format!("\"{name}\""))
    }
}

fn is_ident(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

fn literal(value: &Value) -> String {
    match value {
        Value::String(text) => {
            serde_json::to_string(text).unwrap_or_else(|_| format!("\"{text}\""))
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn builtins() -> Vec<ToolDef> {
        crate::tools::specs()
            .into_iter()
            .map(|spec| ToolDef::new(spec.name, spec.description, spec.schema))
            .collect()
    }

    fn member(schema: Value) -> String {
        tool_line(&ToolDef::new("t", "d", schema)).trim().to_owned()
    }

    #[test]
    fn declare_builtin_types_block() {
        let block = types_block(&builtins());
        for needle in [
            "```ts\ntype JsonValue = string | number | boolean | null | JsonValue[] | { [key: string]: JsonValue };\ntype ToolResult = string;\ndeclare const tools: {\n",
            "  read: (args: { path: string; end_line?: number; start_line?: number }) => Promise<ToolResult>;\n",
            "  edit: (args: { path: string; edits: Array<{ old_string: string; new_string: string }> }) => Promise<ToolResult>;\n",
            "  bash: (args: { command: string; background?: boolean; timeout_ms?: number; write_paths?: Array<string> }) => Promise<ToolResult>;\n",
            "  process: (args: { action: \"list\" | \"status\" | \"kill\"; job_id?: string; tail_lines?: number }) => Promise<ToolResult>;\n",
            "  agent: (args: { task: string; background?: boolean; context?: \"fresh\" | \"fork\"; description?: string; isolation?: \"none\" | \"worktree\"; output_schema?: object }) => Promise<ToolResult>;\n",
            "  codemode: (args: { code: string }) => Promise<ToolResult>;\n};\n```",
        ] {
            assert!(block.contains(needle), "missing {needle:?} in {block}");
        }
        assert_eq!(block.matches("declare const tools").count(), 1);
    }

    #[test]
    fn declare_non_object_args_are_object() {
        assert_eq!(
            member(json!({"type": "string"})),
            "t: (args: object) => Promise<ToolResult>;"
        );
        assert_eq!(
            member(json!({})),
            "t: (args: object) => Promise<ToolResult>;"
        );
    }

    #[test]
    fn declare_orders_required_then_optional_and_quotes_odd_keys() {
        let schema = json!({
            "type": "object",
            "properties": {
                "foo-bar": {"type": "string"},
                "$name": {"type": "string"},
                "alpha": {},
                "zulu": {"type": ["boolean", "null"]}
            },
            "required": ["foo-bar"]
        });
        assert_eq!(
            member(schema),
            "t: (args: { \"foo-bar\": string; $name?: string; alpha?: any; zulu?: boolean | null }) => Promise<ToolResult>;"
        );
    }

    #[test]
    fn declare_enum_union_and_untyped_fields() {
        let schema = json!({
            "type": "object",
            "properties": {
                "mode": {"type": "string", "enum": ["a", "b"]},
                "ref": {"$ref": "#/defs/x"},
                "both": {"allOf": [{"type": "string"}]}
            },
            "required": ["mode", "ref", "both"]
        });
        assert_eq!(
            member(schema),
            "t: (args: { mode: \"a\" | \"b\"; ref: any; both: any }) => Promise<ToolResult>;"
        );
    }

    #[test]
    fn declare_nesting_stops_at_depth_three() {
        let schema = json!({
            "type": "object",
            "properties": {"a": {
                "type": "object",
                "properties": {"b": {
                    "type": "object",
                    "properties": {"c": {
                        "type": "object",
                        "properties": {"d": {"type": "string"}},
                        "required": ["d"]
                    }},
                    "required": ["c"]
                }},
                "required": ["b"]
            }},
            "required": ["a"]
        });
        assert_eq!(
            member(schema),
            "t: (args: { a: { b: { c: { d: any } } } }) => Promise<ToolResult>;"
        );
    }

    #[test]
    fn declare_array_items_render_typed() {
        let schema = json!({
            "type": "object",
            "properties": {"xs": {"type": "array", "items": {"type": "integer"}}},
            "required": ["xs"]
        });
        assert_eq!(
            member(schema),
            "t: (args: { xs: Array<number> }) => Promise<ToolResult>;"
        );
    }

    #[test]
    fn declare_types_block_is_fenced_prose_without_tools() {
        let block = types_block(std::iter::empty::<&ToolDef>());
        assert!(block.starts_with("Tool argument types."), "{block}");
        assert!(block.ends_with("};\n```"), "{block}");
    }
}
