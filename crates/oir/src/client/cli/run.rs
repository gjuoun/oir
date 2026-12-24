use clap::Parser as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use crate::kernel::config::{self, Config};
use crate::kernel::skills::{self, Skills};

use super::args::{Cli, validate_cli_conflicts};
use super::prompt::{PromptParts, assemble_prompt_parts};
use super::turn::run_turn_cli;

/// Parses flags, loads config and dispatches one-shot or interactive mode.
pub fn run() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => {
            let _ = err.print();
            return if err.use_stderr() {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            };
        }
    };

    if let Err(msg) = validate_cli_conflicts(&cli) {
        eprintln!("oir: {msg}");
        return ExitCode::from(2);
    }

    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(err) => {
            eprintln!("oir: failed to determine current directory: {err}");
            return ExitCode::from(2);
        }
    };

    let cfg = match config::load(&cwd, &cli.overrides()) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("oir: {err}");
            return ExitCode::from(2);
        }
    };

    let prompt_text: Option<PromptParts> = if cli.prompt.is_some() || cli.prompt_file.is_some() {
        match assemble_prompt_parts(&cli) {
            Ok(prompt) => Some(prompt),
            Err(msg) => {
                eprintln!("oir: {msg}");
                return ExitCode::from(2);
            }
        }
    } else {
        None
    };

    // Headless /skills: list without opening the store or calling the model.
    // Built-in /skills wins over a same-named custom command (answers Q1):
    // this branch runs before command expansion.
    if let Some(prompt) = &prompt_text
        && prompt.base.trim() == "/skills"
    {
        let reg = load_skills(&cfg);
        print!("{}", skills::list_text(&reg));
        let _ = std::io::stdout().flush();
        return ExitCode::SUCCESS;
    }

    if let Some(prompt) = prompt_text.as_ref() {
        match run_once(&cfg, prompt) {
            Ok(()) => ExitCode::SUCCESS,
            Err(msg) => {
                if cfg.output_format == "text" {
                    eprintln!("oir: {msg}");
                }
                ExitCode::from(1)
            }
        }
    } else {
        eprintln!("oir: interactive mode not wired yet (use -p <prompt>)");
        ExitCode::from(2)
    }
}

/// One-shot `-p` execution on a current_thread runtime wired to the
/// real kernel Turn (M1-T5).
fn run_once(cfg: &Config, prompt: &PromptParts) -> Result<(), String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("failed to start runtime: {e}"))?;
    rt.block_on(run_turn_cli(cfg, prompt))
}

/// Load the skills registry once, as kernel open would (oi skills.load).
pub(super) fn load_skills(cfg: &Config) -> Skills {
    let env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
    Skills::load(&cfg.skills, &cfg.cwd, &env)
}

pub(super) fn prompt_section_for(cfg: &Config, reg: &Skills) -> String {
    let home = std::env::var_os("HOME").map_or_default(PathBuf::from);
    reg.prompt_section(&cfg.cwd, &home)
}
