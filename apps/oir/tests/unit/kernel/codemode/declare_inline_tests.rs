use super::*;
use crate::kernel::codemode::declare_types::{tool_line, types_block};
use crate::kernel::llm::ToolDef;
use serde_json::{Value, json};
use std::collections::HashMap;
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
fn obj(properties: &Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": properties, "required": required})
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
fn declare_cases() {
    let doc = jsdoc(&"word ".repeat(60), 2);
    assert!(doc.starts_with("  /** word word"), "{doc}");
    assert!(doc.ends_with("word */"), "{doc}");
    assert_eq!(doc.lines().count(), 1, "{doc}");
    assert!(!doc.contains("### "), "{doc}");
    let block = types_block(&builtins());
    for needle in [
        "```ts\ndeclare const blocks: Record<string, { name: string; text: string; path: string }>;\ndeclare function log(...values: unknown[]): void;\ndeclare const tools: {\n",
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
    assert!(block.contains("  /** Read a text file"), "{block}");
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
        let __a = actual;
        assert_eq!(__a, expected, "field {key} missing // comment in {block}");
    }
    macro_rules! member_cases {
    ($( $name:expr, $schema:expr, $want:expr );+ $(;)?) => {
        $( assert_eq!(member($schema), $want, "{}", $name); )+
    };
}
    member_cases! {
        "non-object string schema", json!({"type": "string"}), "t: (args: object) => Promise<string>;";
        "empty schema", json!({}), "t: (args: object) => Promise<string>;";
        "required first and odd keys quoted", obj(&json!({"foo-bar": {"type": "string"}, "$name": {"type": "string"}, "alpha": {}, "zulu": {"type": ["boolean", "null"]}}), &["foo-bar"]), "t: (args: {\n    \"foo-bar\": string;\n    $name?: string;\n    alpha?: any;\n    zulu?: boolean | null;\n  }) => Promise<string>;";
        "enum union and untyped fields", obj(&json!({"mode": {"type": "string", "enum": ["a", "b"]}, "ref": {"$ref": "#/defs/x"}, "both": {"allOf": [{"type": "string"}]}}), &["mode", "ref", "both"]), "t: (args: {\n    mode: \"a\" | \"b\";\n    ref: any;\n    both: any;\n  }) => Promise<string>;";
        "nesting stops at depth three", obj(&json!({"a": obj(&json!({"b": obj(&json!({"c": obj(&json!({"d": {"type": "string"}}), &["d"])}), &["c"])}), &["b"])}), &["a"]), "t: (args: {\n    a: {\n      b: {\n        c: {\n          d: any;\n        };\n      };\n    };\n  }) => Promise<string>;";
        "array items render typed", obj(&json!({"xs": {"type": "array", "items": {"type": "integer"}}}), &["xs"]), "t: (args: {\n    xs: Array<number>;\n  }) => Promise<string>;"
    }
    let block = types_block(std::iter::empty::<&ToolDef>());
    assert!(block.starts_with("- **Tool types**"), "{block}");
    assert!(block.contains("declare const blocks: Record<"), "{block}");
    assert!(block.ends_with("};\n```"), "{block}");
}
