//! The `<codemode>` types block: one `declare const tools` object whose members
//! carry multi-line JSDoc descriptions and take one object argument that
//! resolves to `string`. Argument types come from each tool's JSON schema,
//! rendered recursively up to `MAX_DEPTH` levels; deeper levels, `$ref` and
//! `allOf` render as `any`.

use serde_json::Value;

use crate::kernel::llm::ToolDef;

use super::declare::jsdoc;

/// Object and array nesting rendered before a type collapses to `any`.
const MAX_DEPTH: usize = 3;

#[cfg(test)]
const PROSE: &str = "- **Tool types**";

#[cfg(test)]
const BLOCKS_DECL: &str =
    "declare const blocks: Record<string, { name: string; text: string; path: string }>;";

#[cfg(test)]
const LOG_DECL: &str = "declare function log(...values: unknown[]): void;";

#[cfg(test)]
const PRELUDE: &str = "declare const tools: {
";

/// The prose line and one ts fence holding the blocks type and one member
/// per tool in `defs` order (test-only; the prompt no longer inlines it).
#[cfg(test)]
pub(crate) fn types_block<'a>(defs: impl IntoIterator<Item = &'a ToolDef>) -> String {
    let members: Vec<String> = defs.into_iter().map(tool_line).collect();
    let mut out = format!("{PROSE}\n```ts\n{BLOCKS_DECL}\n{LOG_DECL}\n{PRELUDE}");
    if !members.is_empty() {
        out.push_str(&members.join("\n\n"));
        out.push('\n');
    }
    out.push_str("};\n```");
    out
}

/// One indented member with its JSDoc description and aligned field comments.
pub(crate) fn tool_line(def: &ToolDef) -> String {
    format!(
        "{}\n  {}: (args: {}) => Promise<string>;",
        jsdoc(&def.description, 2),
        member_key(&def.name),
        object_type(&def.input_schema, 0, 2)
    )
}

/// `{ ... }` for an object schema with properties, `object` otherwise.
/// Required keys keep their array order; optional keys follow alphabetically.
fn object_type(schema: &Value, depth: usize, indent: usize) -> String {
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
    let mut fields: Vec<(&str, &Value, bool)> = Vec::new();
    for &key in &required {
        if let Some(prop) = props.get(key) {
            fields.push((key, prop, false));
        }
    }
    let mut optional: Vec<(&String, &Value)> = props
        .iter()
        .filter(|(key, _)| !required.contains(&key.as_str()))
        .collect();
    optional.sort_by(|a, b| a.0.cmp(b.0));
    for (key, prop) in optional {
        fields.push((key.as_str(), prop, true));
    }
    render_fields(&fields, depth, indent)
}

fn render_fields(fields: &[(&str, &Value, bool)], depth: usize, indent: usize) -> String {
    let inner = indent + 2;
    let mut rendered: Vec<(String, String, Option<String>, bool)> = Vec::new();
    for (key, prop, optional) in fields {
        let ty = type_of(prop, depth + 1, inner);
        let (first, tail, multiline) = match ty.split_once('\n') {
            Some((first, rest)) => (first.to_owned(), format!("\n{rest}"), true),
            None => (ty, String::new(), false),
        };
        let mark = if *optional { "?" } else { "" };
        let name = member_key(key);
        let header = if multiline {
            format!("{name}{mark}: {first}")
        } else {
            format!("{name}{mark}: {first};")
        };
        rendered.push((header, tail, description(prop), multiline));
    }
    let width = rendered
        .iter()
        .filter(|(_, _, comment, _)| comment.is_some())
        .map(|(header, _, _, _)| header.chars().count())
        .max()
        .unwrap_or(0);
    let pad = " ".repeat(inner);
    let lines: Vec<String> = rendered
        .into_iter()
        .map(|(header, tail, comment, multiline)| {
            let mut line = format!("{pad}{header}");
            if let Some(comment) = comment {
                let spaces = width + 1 - header.chars().count();
                line.push_str(&" ".repeat(spaces));
                line.push_str("// ");
                line.push_str(&comment);
            }
            if multiline {
                line.push_str(&tail);
                line.push(';');
            }
            line
        })
        .collect();
    format!("{{\n{}\n{}}}", lines.join("\n"), " ".repeat(indent))
}

fn description(prop: &Value) -> Option<String> {
    let raw = prop.get("description")?.as_str()?;
    let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// The TS type of one schema at nesting `depth`.
fn type_of(schema: &Value, depth: usize, indent: usize) -> String {
    if depth > MAX_DEPTH || schema.get("$ref").is_some() || schema.get("allOf").is_some() {
        return "any".to_owned();
    }
    if let Some(values) = schema.get("enum").and_then(Value::as_array)
        && !values.is_empty()
    {
        return values.iter().map(literal).collect::<Vec<_>>().join(" | ");
    }
    match schema.get("type") {
        Some(Value::String(name)) => named(name, schema, depth, indent),
        Some(Value::Array(names)) => {
            let types: Vec<String> = names
                .iter()
                .filter_map(Value::as_str)
                .map(|name| named(name, schema, depth, indent))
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

fn named(name: &str, schema: &Value, depth: usize, indent: usize) -> String {
    match name {
        "string" => "string".to_owned(),
        "integer" | "number" => "number".to_owned(),
        "boolean" => "boolean".to_owned(),
        "null" => "null".to_owned(),
        "array" => {
            let items = schema.get("items").map_or_else(
                || "any".to_owned(),
                |items| type_of(items, depth + 1, indent),
            );
            format!("Array<{items}>")
        }
        "object" => object_type(schema, depth, indent),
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
