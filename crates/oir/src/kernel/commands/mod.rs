//! Custom slash commands: Markdown prompt templates invoked as /name args.
//!
//! Port of oi src/commands.zig plus the command half of src/expand.zig,
//! minus the plugin registration half (dropped in M2). A file review.md
//! is /review; git/commit.md is /git:commit. Frontmatter keys:
//! description, argument-hint, model (the turn runs on that model).
//! The body is the prompt template; $ARGUMENTS is the whole argument
//! string and $1..$9 its whitespace-separated words (quotes group
//! words). A body without placeholders gets the arguments appended.
//!
//! expand returns None when no command matches, leaving the /<name>
//! skill lookup (OIR-35) as the caller's follow-up seam.

mod expand;
mod parse;
mod registry;
#[cfg(test)]
mod tests;

pub use expand::{Expanded, expand, render, split, split_words, valid_name};
pub use registry::{Command, CommandSet, MAX_COMMAND_BYTES, MAX_DEPTH, RESERVED, is_reserved};
