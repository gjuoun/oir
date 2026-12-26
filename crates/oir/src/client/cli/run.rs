use std::process::ExitCode;

use crate::kernel::config;

use super::args::{
    Cli, Command, ParseError, SessionCommand, help_text, validate_cli_conflicts, version_text,
};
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

    match &cli.command {
        Some(Command::Session(cmd)) => session::run_session_command(cmd, &cli, &cfg),
        Some(Command::Serve { .. }) => ExitCode::from(2),
        None => session::run_top(&cli, &cfg),
    }
}
