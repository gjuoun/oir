//! Local prompt assembly helpers for the CLI.

use super::args::Cli;
use super::prompt::{PromptParts, assemble_prompt_parts};

pub(super) fn prompt_parts(cli: &Cli) -> Result<Option<PromptParts>, String> {
    if cli.prompt.is_none() && cli.prompt_file.is_none() {
        return Ok(None);
    }
    assemble_prompt_parts(cli).map(Some)
}
