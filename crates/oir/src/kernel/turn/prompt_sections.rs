//! Root-only system-prompt sections: `<rules>` right after the base preamble
//! and `<cwd>` at the very end (the working directory may change, so it stays
//! out of the cached prefix).

/// Three pi-aligned rules (own wording): batch independent calls with
/// Promise.all, concise replies, show every file path read or changed.
pub(crate) const RULES: &str = "- Run codemode to batch independent calls with Promise.all, chain dependent steps, and filter large output — one script per turn instead of many small calls.
- Answer concisely.
- Show the path of every file you read or change.";

/// Render the root `<cwd>` section: the turn's working directory (absolute).
pub(crate) fn cwd_section(cwd: &str) -> String {
    format!("<cwd>\n{cwd}\n</cwd>")
}

/// Render the root `<rules>` section.
pub(crate) fn rules_section() -> String {
    format!("<rules>\n{RULES}\n</rules>")
}
