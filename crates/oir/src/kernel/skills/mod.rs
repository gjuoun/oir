//! Skills: folders of task instructions (`<dir>/SKILL.md` plus any files it
//! refers to) that the model loads on demand. Only each skill's name,
//! description and SKILL.md path sit in the system prompt; the model reads
//! the file with `read` when a task needs it (oi src/skills.zig).
//!
//! Search order, a later skill replacing an earlier one of the same name:
//! `~/.agents/skills`, `<config dir>/skills`, `<cwd>/.agents/skills`,
//! `<cwd>/.oir/skills`, followed by any extra directories in `skills.roots`.
//! Invalid/missing skills are recorded in `issues` and skipped (no stderr).

mod frontmatter;
mod registry;
mod render;
#[cfg(test)]
mod tests;

pub use frontmatter::{
    Frontmatter, MAX_SKILL_BYTES, Skill, SkillIssue, Skills, first_line, parse_frontmatter,
};
pub use render::{expand_slash, list_text, render};
