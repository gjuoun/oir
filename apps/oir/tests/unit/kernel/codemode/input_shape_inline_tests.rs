use super::*;
use serde_json::json;
fn schema(properties: &Json, required: &[&str]) -> Json {
    json!({"type": "object", "properties": properties, "required": required})
}
fn schemas() -> HashMap<String, Json> {
    HashMap::from([
        (
            "read".to_owned(),
            schema(
                &json!({"path": {"type": "string"}, "start_line": {"type": "integer"}}),
                &["path"],
            ),
        ),
        (
            "edit".to_owned(),
            schema(
                &json!({"path": {"type": "string"}, "edits": {"type": "array"}}),
                &["path", "edits"],
            ),
        ),
        (
            "count".to_owned(),
            schema(&json!({"n": {"type": "integer"}}), &["n"]),
        ),
    ])
}
#[test]
fn codemode_input_shape_cases() {
    let obj = json!({"path": "a"});
    let __t3 = "wraps string into single required key";
    let __t2 = Err("edit expects an object like {\"path\": ...}; got string");
    let __t1 = Err("count expects an object like {\"n\": ...}; got string");
    let __t0 = "passes unknown tools through";
    let cases: [(
        &str,
        &str,
        serde_json::Value,
        Result<serde_json::Value, &str>,
    ); 5] = [
        (__t3, "read", json!("a.txt"), Ok(json!({"path": "a.txt"}))),
        ("errors for edit string", "edit", json!("x"), __t2),
        ("errors for count string", "count", json!("3"), __t1),
        ("passes objects through", "read", obj.clone(), Ok(obj)),
        (__t0, "nope", json!("x"), Ok(json!("x"))),
    ];
    for (case, tool, input, expected) in cases {
        let __a = shape_input(&schemas(), tool, input);
        assert_eq!(__a, expected.map_err(str::to_owned), "{case}");
    }
    let defs = vec![
        crate::kernel::llm::ToolDef::new("read", "d", json!({"type": "object"})),
        crate::kernel::llm::ToolDef::new("codemode", "d", json!({"type": "object"})),
    ];
    let map = arg_schemas(&defs);
    assert_eq!(map.len(), 1);
    assert!(map.contains_key("read"));
    assert!(!map.contains_key("codemode"));
    assert_eq!(map.get("read"), Some(&json!({"type": "object"})));
}
