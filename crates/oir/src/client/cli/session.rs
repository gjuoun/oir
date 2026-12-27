//! `oir session ...` subcommands and the daemon-backed prompt runner.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use crate::client::daemon::client;
use crate::client::daemon::paths::DaemonPaths;
use crate::client::daemon::proto::{Line, Request};
use crate::kernel::config::{CliOverrides, Config};

use super::args::SessionCommand;
use super::prompt::{PromptParts, read_prompt_file};
use super::render::Renderer;
use super::session_local::prompt_parts;

pub(super) fn run_session_command(cmd: &SessionCommand, cfg: &Config) -> ExitCode {
    match cmd {
        SessionCommand::List => control(cfg, &Request::List),
        SessionCommand::Show { id } => control(
            cfg,
            &Request::Show {
                session_id: id.clone(),
            },
        ),
        SessionCommand::Stop { id } => control(
            cfg,
            &Request::Stop {
                session_id: id.clone(),
            },
        ),
        SessionCommand::Steer { id, text } => {
            let Some(text) = resolve_text(text) else {
                return ExitCode::from(2);
            };
            control(
                cfg,
                &Request::Steer {
                    session_id: id.clone(),
                    text,
                },
            )
        }
        SessionCommand::Queue { id, text } => {
            let Some(text) = resolve_text(text) else {
                return ExitCode::from(2);
            };
            control(
                cfg,
                &Request::Queue {
                    session_id: id.clone(),
                    text,
                },
            )
        }
    }
}

fn resolve_text(text: &str) -> Option<String> {
    if text == "-" {
        match read_prompt_file(Path::new("-")) {
            Ok(text) => Some(text),
            Err(msg) => {
                eprintln!("oir: {msg}");
                None
            }
        }
    } else {
        Some(text.to_owned())
    }
}

/// Top-level positional prompt (also supports --prompt-file).
pub(super) fn run_top(cli: &crate::client::cli::args::Cli, cfg: &Config) -> ExitCode {
    if cli.interactive {
        return super::interactive::run(cli, cfg);
    }
    let prompt = match prompt_parts(cli) {
        Ok(Some(parts)) => parts,
        Ok(None) => {
            eprintln!("oir: no prompt (use -i for interactive mode)");
            return ExitCode::from(2);
        }
        Err(msg) => {
            eprintln!("oir: {msg}");
            return ExitCode::from(2);
        }
    };
    run_prompt(cfg, &prompt)
}

fn run_prompt(cfg: &Config, prompt: &PromptParts) -> ExitCode {
    let (exit, _) = run_turn(cfg, prompt, None);
    ExitCode::from(exit)
}

/// Sends a Run request to the per-config-dir daemon and renders its lines,
/// returning the exit code and the resolved session id when one arrived.
pub(super) fn run_turn(
    cfg: &Config,
    prompt: &PromptParts,
    interactive: Option<usize>,
) -> (u8, Option<String>) {
    let overrides = CliOverrides {
        model: cfg.model.clone(),
        session: cfg.session.clone(),
        continue_last: cfg.continue_last,
        effort: Some(cfg.effort.clone()),
        fast: cfg.fast,
        output_format: Some(cfg.output_format.clone()),
        global_mode: cfg.global_mode,
        new_session: cfg.new_session,
        interactive: cfg.interactive,
    };
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            if cfg.output_format == "text" {
                eprintln!("oir: failed to start runtime: {e}");
            }
            return (1, None);
        }
    };
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let paths = DaemonPaths::from_env(&env);
    let (exit, session_id) = {
        let mut out = std::io::stdout().lock();
        let mut err = std::io::stderr().lock();
        let mut renderer = Renderer::new(&cfg.output_format, &mut out, &mut err);
        if let Some(columns) = interactive {
            use std::io::IsTerminal;
            let ansi = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
            renderer = renderer.interactive(columns, ansi);
        }
        let mut session_id: Option<String> = None;
        let result = rt.block_on(async {
            let mut on_line = |line: Line| {
                if let Some(sid) = line_session_id(&line) {
                    session_id = Some(sid.to_owned());
                }
                let _ = renderer.line(&line);
            };
            client::run_request(&paths, &cfg.cwd, &overrides, prompt, &env, &mut on_line).await
        });
        if let Err(msg) = result {
            renderer.report_fatal(&msg);
        }
        (renderer.exit_code(), session_id)
    };
    (exit, session_id)
}

fn line_session_id(line: &Line) -> Option<&str> {
    match line {
        Line::TextDelta { session_id, .. } | Line::Result { session_id, .. } => Some(session_id),
        _ => None,
    }
}

fn control(cfg: &Config, request: &Request) -> ExitCode {
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("oir: failed to start runtime: {e}");
            return ExitCode::from(1);
        }
    };
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let paths = DaemonPaths::from_env(&env);
    let exit = {
        let mut out = std::io::stdout().lock();
        let mut err = std::io::stderr().lock();
        let mut renderer = Renderer::new(&cfg.output_format, &mut out, &mut err);
        match rt.block_on(client::control_request(&paths, request)) {
            Ok(line) => {
                let _ = renderer.line(&line);
            }
            Err(msg) => renderer.report_fatal(&msg),
        }
        renderer.exit_code()
    };
    ExitCode::from(exit)
}
