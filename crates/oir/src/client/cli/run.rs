use std::collections::BTreeMap;
use std::io::IsTerminal;
use std::path::Path;
use std::process::ExitCode;

use crate::kernel::config::{self, CliOverrides, Config};

use super::args::{
    Cli, Command, ParseError, SessionCommand, help_text, validate_cli_conflicts, version_text,
};
use super::onboard;
use super::serve;
use super::session;

/// Parses flags, loads config and dispatches subcommands or a prompt run.
pub fn run() -> ExitCode {
    // Internal daemon entry: checked before parsing so no command surface changes.
    if std::env::args().nth(1).as_deref() == Some("__daemon") {
        return crate::client::daemon::server::serve();
    }
    let cli = match Cli::try_parse_from(std::env::args().collect::<Vec<_>>()) {
        Ok(cli) => cli,
        Err(ParseError::Help) => {
            print!("{}", help_text());
            return ExitCode::SUCCESS;
        }
        Err(ParseError::Version) => {
            println!("{}", version_text());
            return ExitCode::SUCCESS;
        }
        Err(ParseError::Message(msg)) => {
            eprintln!("error: {msg}");
            eprintln!();
            eprintln!("Usage: oir [OPTIONS] [PROMPT]");
            eprintln!("For more information, try '--help'.");
            return ExitCode::from(2);
        }
    };

    if let Err(msg) = validate_cli_conflicts(&cli) {
        eprintln!("oir: {msg}");
        return ExitCode::from(2);
    }

    if let Some(Command::Serve { action }) = &cli.command {
        return serve::run_serve(*action);
    }

    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(err) => {
            eprintln!("oir: failed to determine current directory: {err}");
            return ExitCode::from(2);
        }
    };

    if matches!(cli.command, Some(Command::Init)) {
        return run_init(&cwd);
    }
    if matches!(cli.command, Some(Command::Setup)) {
        return run_setup(&cwd);
    }

    let mut overrides = cli.overrides();
    if let Some(Command::Session(SessionCommand::Continue { id })) = &cli.command {
        if let Some(id) = id {
            overrides.session = Some(id.clone());
            overrides.continue_last = false;
        } else if overrides.session.is_none() {
            overrides.continue_last = true;
        }
    }
    let cfg = match config::load(&cwd, &overrides) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("oir: {err}");
            return ExitCode::from(2);
        }
    };
    if let Err(code) = ensure_configured(&cli, &cfg) {
        return code;
    }

    match &cli.command {
        Some(Command::Session(cmd)) => session::run_session_command(cmd, &cli, &cfg),
        Some(Command::Serve { .. } | Command::Init | Command::Setup) => ExitCode::from(2),
        None => session::run_top(&cli, &cfg),
    }
}

fn config_path() -> Result<std::path::PathBuf, ExitCode> {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    onboard::config_path_from_env(&env).ok_or_else(|| {
        eprintln!("oir: cannot determine the config directory; set OIR_CONFIG_DIR or HOME");
        ExitCode::from(2)
    })
}

fn load_for_setup(cwd: &Path, path: &Path) -> Result<Config, ExitCode> {
    if let Some(parent) = path.parent()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        eprintln!("oir: failed to create {}: {err}", parent.display());
        return Err(ExitCode::from(2));
    }
    match config::load(cwd, &CliOverrides::default()) {
        Ok(cfg) => Ok(cfg),
        Err(err) => {
            eprintln!("oir: {err}");
            Err(ExitCode::from(2))
        }
    }
}

fn already_configured(path: &Path) -> ExitCode {
    println!(
        "oir: already configured in {}; nothing to do",
        path.display()
    );
    ExitCode::SUCCESS
}

/// `oir init` (agent path): write the placeholder template, never prompt.
fn run_init(cwd: &Path) -> ExitCode {
    let path = match config_path() {
        Ok(path) => path,
        Err(code) => return code,
    };
    let cfg = match load_for_setup(cwd, &path) {
        Ok(cfg) => cfg,
        Err(code) => return code,
    };
    if !onboard::needs_onboarding(&cfg) {
        return already_configured(&path);
    }
    match onboard::write_template(&path) {
        Ok(()) => {
            println!(
                "oir: wrote template config to {}\nFill in your API key and model; see {}",
                path.display(),
                onboard::CONFIG_DOCS_URL
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("oir: {err}");
            ExitCode::from(2)
        }
    }
}

/// `oir setup` (human path): guided interactive first-provider setup.
fn run_setup(cwd: &Path) -> ExitCode {
    let path = match config_path() {
        Ok(path) => path,
        Err(code) => return code,
    };
    let cfg = match load_for_setup(cwd, &path) {
        Ok(cfg) => cfg,
        Err(code) => return code,
    };
    if !onboard::needs_onboarding(&cfg) {
        return already_configured(&path);
    }
    if !std::io::stdin().is_terminal() {
        eprint!("{}", onboard::guidance(&path));
        return ExitCode::from(2);
    }
    match onboard::run_real(&path) {
        Ok(_) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("oir: {err}");
            ExitCode::from(2)
        }
    }
}

/// First-run gate for turn commands: guidance only, never interactive.
/// Humans run `oir setup`; agents run `oir init` and read the docs.
fn ensure_configured(cli: &Cli, cfg: &Config) -> Result<(), ExitCode> {
    if !onboard::will_run_turn(cli) || !onboard::needs_onboarding(cfg) {
        return Ok(());
    }
    let path = config_path()?;
    eprint!("{}", onboard::guidance(&path));
    Err(ExitCode::from(2))
}
