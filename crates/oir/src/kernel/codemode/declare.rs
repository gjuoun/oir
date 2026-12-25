const JSDOC_COLUMNS: usize = 100;

/// Prose note for `blocks` rendered in the `<codemode>` section; the
/// `declare const blocks` type lives in the trailing types block.
pub(crate) const BLOCKS_NOTE: &str = "Raw text blocks: wrap lines between `// __block.<name>` and `// __end__` (each on its own line). Each block is lifted out of the script into a temp file and exposed as `blocks.<name>`; read the file at `blocks.<name>.path` (`name` and `text` are there too).";

/// Render a tool description as a multi-line JSDoc comment at `indent`
/// spaces, wrapping lines at about `JSDOC_COLUMNS` columns.
pub(crate) fn jsdoc(description: &str, indent: usize) -> String {
    let text = description
        .replace("*/", "*\\/")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let prefix = format!("{} * ", " ".repeat(indent));
    let width = JSDOC_COLUMNS.saturating_sub(prefix.len()).max(20);
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split(' ') {
        if current.is_empty() {
            current.push_str(word);
        } else if current.chars().count() + 1 + word.chars().count() <= width {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    let pad = " ".repeat(indent);
    let mut out = format!("{pad}/**");
    for line in lines {
        out.push('\n');
        out.push_str(prefix.trim_end_matches(' '));
        if !line.is_empty() {
            out.push(' ');
            out.push_str(&line);
        }
    }
    out.push('\n');
    out.push_str(&pad);
    out.push_str(" */");
    out
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::{Value, json};

    use crate::kernel::codemode::declare_types::{tool_line, types_block};
    use crate::kernel::llm::ToolDef;

    use super::*;

    fn builtins() -> Vec<ToolDef> {
        crate::tools::specs()
            .into_iter()
            .map(|spec| ToolDef::new(spec.name, spec.description, spec.schema))
            .collect()
    }

    fn member(schema: Value) -> String {
        let line = tool_line(&ToolDef::new("t", "d", schema));
        line.split_once(" */\n").expect("jsdoc").1.trim().to_owned()
    }

    fn field_counts(schema: &Value, counts: &mut HashMap<String, usize>) {
        let Some(props) = schema.get("properties").and_then(Value::as_object) else {
            return;
        };
        for (key, prop) in props {
            *counts.entry(key.clone()).or_default() += 1;
            if let Some(items) = prop.get("items") {
                field_counts(items, counts);
            } else if prop.get("properties").is_some() {
                field_counts(prop, counts);
            }
        }
    }

    #[test]
    fn jsdoc_wraps_description_without_headings() {
        let doc = jsdoc(&"word ".repeat(60), 2);
        assert!(doc.starts_with("  /**\n   * "), "{doc}");
        assert!(doc.ends_with("\n   */"), "{doc}");
        assert!(!doc.contains("### "), "{doc}");
        assert!(
            doc.lines()
                .all(|line| line.chars().count() <= JSDOC_COLUMNS),
            "{doc}"
        );
    }

    #[test]
    fn declare_builtin_types_block() {
        let block = types_block(&builtins());
        for needle in [
            "```ts\ndeclare const blocks: Record<string, { name: string; text: string; path: string }>;\ndeclare const tools: {\n",
            "  read: (args: {\n    path: string;        // ",
            "    end_line?: number;   // ",
            "    start_line?: number; // ",
            "  }) => Promise<string>;",
            "  edit: (args: {\n    path: string;  // ",
            "    edits: Array<{ // ",
            "      old_string: string; // ",
            "      new_string: string; // ",
            "    }>;\n  }) => Promise<string>;",
            "Promise<string>;",
        ] {
            assert!(!block.contains("type ToolResult"), "{block}");
            assert!(!block.contains("type JsonValue"), "{block}");
            assert!(block.contains(needle), "missing {needle:?} in {block}");
        }
        assert_eq!(block.matches("### ").count(), 0);
        assert_eq!(block.matches("declare const tools").count(), 1);
        assert_eq!(block.matches("```ts").count(), 1);
        assert!(block.contains("  /**\n   * Read a text file"), "{block}");
    }

    #[test]
    fn declare_every_builtin_field_has_inline_comment() {
        let mut counts = HashMap::new();
        for spec in crate::tools::specs() {
            field_counts(&spec.schema, &mut counts);
        }
        let block = types_block(&builtins());
        for (key, expected) in counts {
            let actual = block
                .lines()
                .filter(|line| {
                    let trimmed = line.trim_start();
                    (trimmed.starts_with(&format!("{key}:"))
                        || trimmed.starts_with(&format!("{key}?:")))
                        && trimmed.contains("// ")
                })
                .count();
            assert_eq!(
                actual, expected,
                "field {key} missing // comment in {block}"
            );
        }
    }

    #[test]
    fn declare_non_object_args_are_object() {
        assert_eq!(
            member(json!({"type": "string"})),
            "t: (args: object) => Promise<string>;"
        );
        assert_eq!(member(json!({})), "t: (args: object) => Promise<string>;");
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
            "t: (args: {\n    \"foo-bar\": string;\n    $name?: string;\n    alpha?: any;\n    zulu?: boolean | null;\n  }) => Promise<string>;"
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
            "t: (args: {\n    mode: \"a\" | \"b\";\n    ref: any;\n    both: any;\n  }) => Promise<string>;"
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
            "t: (args: {\n    a: {\n      b: {\n        c: {\n          d: any;\n        };\n      };\n    };\n  }) => Promise<string>;"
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
            "t: (args: {\n    xs: Array<number>;\n  }) => Promise<string>;"
        );
    }

    #[test]
    fn declare_types_block_is_fenced_prose_without_tools() {
        let block = types_block(std::iter::empty::<&ToolDef>());
        assert!(block.starts_with("Tool argument types."), "{block}");
        assert!(block.contains("declare const blocks: Record<"), "{block}");
        assert!(block.ends_with("};\n```"), "{block}");
    }
}
