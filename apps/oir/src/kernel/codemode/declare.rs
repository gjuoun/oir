/// Prose note for `blocks` rendered in the `<codemode>` section; the
/// `declare const blocks` type lives in the trailing types block.
pub(crate) const BLOCKS_NOTE: &str = "- **Raw text blocks** — wrap lines between `// __block.<name>` and `// __end__` (each on its own line). Each block is lifted out of the script into a temp file and exposed as `blocks.<name>`: `blocks.<name>.text` is the content, `blocks.<name>.path` the file path.";

/// Render a tool description as a single-line JSDoc comment at `indent` spaces.
pub(crate) fn jsdoc(description: &str, indent: usize) -> String {
    let text = description
        .replace("*/", "*\\/")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    format!("{}/** {text} */", " ".repeat(indent))
}

#[cfg(test)]
#[path = "../../../tests/unit/kernel/codemode/declare_inline_tests.rs"]
mod tests;
