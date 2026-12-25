//! Root-only system-prompt sections: `<rules>` right after the base preamble
//! and `<cwd>` at the very end (the working directory may change, so it stays
//! out of the cached prefix).

/// pi-parity rules: batch tool calls, concise replies, clear paths, read
/// instead of cat/sed.
pub(crate) const RULES: &str = "- Use codemode to batch independent tool calls (Promise.allSettled), chain them, or filter large output, instead of many separate calls.
- Be concise in your responses
- Show file paths clearly when working with files
- Use read to examine files instead of cat or sed.";

/// Render the root `<cwd>` section: the turn's working directory (absolute).
pub(crate) fn cwd_section(cwd: &str) -> String {
    format!("<cwd>\n{cwd}\n</cwd>")
}

/// Render the root `<rules>` section.
pub(crate) fn rules_section() -> String {
    format!("<rules>\n{RULES}\n</rules>")
}
