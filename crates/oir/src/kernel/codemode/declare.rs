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

/// Render one tool as a heading and its description. Argument types are not
/// repeated here: they live in the trailing types block (see `declare_types`).
pub(crate) fn documented_declaration(def: &ToolDef) -> String {
    let name = def.name.replace('`', "'");
    let description = def.description.trim();
    format!("### `{name}`\n{description}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn builtins() -> Vec<ToolDef> {
        crate::tools::specs()
            .into_iter()
            .map(|spec| ToolDef::new(spec.name, spec.description, spec.schema))
            .collect()
    }

    #[test]
    fn declare_docs_are_heading_and_description() {
        let blocks = documented_declarations(&builtins());
        assert_eq!(blocks.len(), 8);
        assert!(
            blocks[0].starts_with("### `read`\nRead a text file"),
            "{}",
            blocks[0]
        );
        for block in &blocks {
            assert!(!block.contains("declare const"), "{block}");
            assert!(!block.contains("```"), "{block}");
        }
    }
}
