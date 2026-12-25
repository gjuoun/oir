use serde_json::Value;

use crate::kernel::llm::ToolDef;

/// The `blocks` global note + declaration rendered once in the `<codemode>`
/// section (it is not a tool: the script itself declares the blocks).
pub(crate) const BLOCKS_NOTE: &str = "Raw text blocks: wrap lines between `// __block.<name>` and `// __end__` (each on its own line). Each block is lifted out of the script into a temp file and exposed as `blocks.<name>`; read the file at `blocks.<name>.path` (`name` and `text` are there too).
```ts
declare const blocks: Record<string, { name: string; text: string; path: string }>;
```";

/// Render every tool in declaration order, in pi's per-tool shape.
pub(crate) fn documented_declarations(defs: &[ToolDef]) -> Vec<String> {
    defs.iter().map(documented_declaration).collect()
}

/// Render one tool as a heading, its description, and a fenced
/// `declare const tools: { ... };` block (pi's `<codemode>` section shape).
pub(crate) fn documented_declaration(def: &ToolDef) -> String {
    let name = def.name.replace('`', "'");
    let description = def.description.trim();
    let mut out = format!("### `{name}`\n");
    if !description.is_empty() {
        out.push_str(description);
        out.push_str("\n\n");
    }
    out.push_str("codemode tool declaration:\n```ts\ndeclare const tools: { ");
    out.push_str(&ts_declaration(&name, &def.input_schema));
    out.push_str("; };\n```");
    out
}

/// Render one tool as `name(params): Promise<string>`.
pub(crate) fn ts_declaration(name: &str, schema: &Value) -> String {
    format!("{name}({}): Promise<string>", params(schema))
}

fn params(schema: &Value) -> String {
    let Some(obj) = schema.as_object() else {
        return "input: object".to_owned();
    };
    if obj.get("type").and_then(Value::as_str) != Some("object") {
        return "input: object".to_owned();
    }
    let Some(props) = obj.get("properties").and_then(Value::as_object) else {
        return "input: object".to_owned();
    };
    if props.is_empty() {
        return "input: object".to_owned();
    }
    let required: Vec<String> = obj
        .get("required")
        .and_then(Value::as_array)
        .map_or_default(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .filter(|key| props.contains_key(*key))
                .map(str::to_owned)
                .collect()
        });
    let mut parts = Vec::new();
    for key in &required {
        if let Some(schema) = props.get(key) {
            parts.push(format!("{}: {}", js_ident(key), type_of(schema)));
        }
    }
    let mut optional: Vec<&String> = props
        .keys()
        .filter(|key| !required.iter().any(|req| req == *key))
        .collect();
    optional.sort();
    for key in optional {
        if let Some(schema) = props.get(key) {
            parts.push(format!("{}?: {}", js_ident(key), type_of(schema)));
        }
    }
    parts.join(", ")
}

/// Replace characters that cannot appear in a JS identifier with `_`;
/// `_` and `$` (MCP wire names such as `$name`) are preserved.
fn js_ident(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for (idx, ch) in name.chars().enumerate() {
        let valid = if idx == 0 {
            ch.is_ascii_alphabetic() || ch == '_' || ch == '$'
        } else {
            ch.is_ascii_alphanumeric() || ch == '_' || ch == '$'
        };
        out.push(if valid { ch } else { '_' });
    }
    if out.is_empty() { "_".to_owned() } else { out }
}

fn type_of(schema: &Value) -> String {
    if let Some(values) = schema.get("enum").and_then(Value::as_array)
        && !values.is_empty()
    {
        return values.iter().map(literal).collect::<Vec<_>>().join("|");
    }
    match schema.get("type") {
        Some(Value::String(name)) => primitive(name).to_owned(),
        Some(Value::Array(names)) => {
            let types: Vec<&str> = names
                .iter()
                .filter_map(Value::as_str)
                .map(primitive)
                .collect();
            if types.is_empty() {
                "any".to_owned()
            } else {
                types.join("|")
            }
        }
        _ => "any".to_owned(),
    }
}

fn primitive(name: &str) -> &str {
    match name {
        "string" => "string",
        "integer" | "number" => "number",
        "boolean" => "boolean",
        "array" => "array",
        "object" => "object",
        "null" => "null",
        _ => "any",
    }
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
    use crate::kernel::llm::ToolDef;

    fn builtins() -> Vec<ToolDef> {
        crate::tools::specs()
            .into_iter()
            .map(|spec| ToolDef::new(spec.name, spec.description, spec.schema))
            .collect()
    }

    #[test]
    fn declare_builtin_specs_render() {
        let blocks = documented_declarations(&builtins());
        let lines: Vec<&str> = blocks
            .iter()
            .map(|block| {
                block
                    .lines()
                    .find(|line| line.contains("declare const tools:"))
                    .expect("declaration line")
                    .trim()
            })
            .collect();
        assert_eq!(
            lines,
            [
                "declare const tools: { read(path: string, end_line?: number, start_line?: number): Promise<string>; };",
                "declare const tools: { media_read(path: string, query?: string): Promise<string>; };",
                "declare const tools: { write(path: string, content: string): Promise<string>; };",
                "declare const tools: { edit(path: string, edits: array): Promise<string>; };",
                "declare const tools: { bash(command: string, background?: boolean, timeout_ms?: number, write_paths?: array): Promise<string>; };",
                "declare const tools: { process(action: \"list\"|\"status\"|\"kill\", job_id?: string, tail_lines?: number): Promise<string>; };",
                "declare const tools: { agent(task: string, background?: boolean, context?: \"fresh\"|\"fork\", description?: string, isolation?: \"none\"|\"worktree\", output_schema?: object): Promise<string>; };",
                "declare const tools: { codemode(code: string): Promise<string>; };",
            ]
        );
        let first = &blocks[0];
        assert!(first.starts_with("### `read`\n"), "{first}");
        assert!(first.contains("Read a text file"), "{first}");
        assert!(
            first.contains("codemode tool declaration:\n```ts\ndeclare const tools: { read("),
            "{first}"
        );
        assert!(first.ends_with("; };\n```"), "{first}");
    }

    #[test]
    fn declare_enum_union() {
        let schema = json!({
            "type": "object",
            "properties": {
                "mode": {"type": "string", "enum": ["a", "b"]},
                "count": {"type": "integer"}
            },
            "required": ["mode"]
        });
        assert_eq!(
            ts_declaration("pick", &schema),
            "pick(mode: \"a\"|\"b\", count?: number): Promise<string>"
        );
    }

    #[test]
    fn declare_non_object_schema() {
        assert_eq!(
            ts_declaration("scalar", &json!({"type": "string"})),
            "scalar(input: object): Promise<string>"
        );
        assert_eq!(
            ts_declaration("empty", &json!({})),
            "empty(input: object): Promise<string>"
        );
    }

    #[test]
    fn declare_sanitizes_parameter_names_and_orders_optional() {
        let schema = json!({
            "type": "object",
            "properties": {
                "foo-bar": {"type": "string"},
                "$name": {"type": "string"},
                "alpha": {},
                "zulu": {"type": "boolean"}
            },
            "required": ["foo-bar"]
        });
        assert_eq!(
            ts_declaration("weird", &schema),
            "weird(foo_bar: string, $name?: string, alpha?: any, zulu?: boolean): Promise<string>"
        );
    }
}
