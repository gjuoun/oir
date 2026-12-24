---

title: commands and skills
description: Custom slash commands, SKILL.md skills, $ARGUMENTS expansion and the /skills listing.
order: 9
section: capabilities
---

# commands and skills

oir has two mechanisms for turning common instructions into reusable text: commands are Markdown templates that can take arguments, and skills are directories containing `SKILL.md`.

## commands

- **Loading**: `<config dir>/commands` loads first, `<cwd>/.oir/commands` loads afterwards and overrides same-named commands (`crates/oir/src/kernel/commands/registry.rs`).
- **Naming**: `review.md` becomes `/review`; the subdirectory `git/commit.md` becomes `/git:commit`. Command names are limited to `[a-z0-9_-]`, directory recursion depth is capped at 4, and a single file is capped at 1 MiB; `compact` and `skills` are reserved names — a file with those names prints a warning and is skipped.
- **frontmatter**: supports `description`, `argument-hint` and `model` (model pin: the command runs on the pinned model; if `catalog::resolve` rejects it, a warning is printed and it falls back to the session model).
- **Argument expansion**: `$ARGUMENTS` in the body is replaced by the whole argument string, and `$1`..`$9` by individually whitespace-split tokens (quotes group tokens); when the body has no placeholder the arguments are appended to the end automatically. Prompts from `-p` and `--prompt-file` both go through expansion, and attachment prefixes (`--file` / `--image`) are kept ahead of the expanded body.

## skills

- **Discovery**: search roots in order are `~/.agents/skills`, `<config dir>/skills`, `<cwd>/.agents/skills`, `<cwd>/.oir/skills`, and finally the directories appended via `skills.roots`; a same-named skill later in the order overrides earlier ones (`crates/oir/src/kernel/skills/registry.rs`).
- **Format**: each skill is a directory containing `SKILL.md`; `SKILL.md` is capped at 1 MiB, frontmatter `description` is required, and the directory name is used when `name` is missing. Invalid skills are recorded in issues and skipped. `skills.shared_roots=false` disables the two `.agents` roots, and `skills.exclude` blocks skills by name.
- **Injection and expansion**: the system prompt injects only each skill's name / description / SKILL.md path; `/name` expansion renders the body plus the file listing under the skill directory.
- **`/skills`**: `-p "/skills"` prints the installed skill list directly and exits without opening the store or calling a model; the built-in `/skills` takes precedence over a same-named custom command.

The directory search rules for commands and skills also appear in [Configuration](/en/docs/configuration/).
