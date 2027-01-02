//! `oir session ...` subcommands and the daemon-backed prompt runner.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use crate::client::daemon::client;
use crate::client::daemon::paths::DaemonPaths;
use crate::client::daemon::proto::{Line, Request};
use crate::kernel::config::{CliOverrides, Config};

use super::args::SessionCommand;
use super::cli_runtime;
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

/// Cold one-shot overlap: spawn the daemon as soon as the env and profile
/// are known, before the config load and runtime build. Only a plain `-p`
/// prompt run with a config file spawns (no daemon for onboarding).
pub(super) fn prespawn_daemon(
    cli: &crate::client::cli::args::Cli,
    env: &BTreeMap<String, String>,
) -> bool {
    let oneshot = cli.command.is_none() && cli.print && cli.session.is_none() && !cli.continue_last;
    if !oneshot || !(cli.prompt.is_some() || cli.prompt_file.is_some()) {
        return false;
    }
    let paths = DaemonPaths::from_env_for_profile(env, cli.profile.as_deref());
    paths.dir.join("config.json").is_file()
        && crate::client::daemon::spawn::spawn_if_absent(&paths, Some(env))
}

/// Top-level prompt run: interactive by default, one-shot with `-p`.
pub(super) fn run_top(
    cli: &crate::client::cli::args::Cli,
    cfg: &Config,
    env: &BTreeMap<String, String>,
    prespawned: bool,
) -> ExitCode {
    if !cli.print {
        return super::interactive::run(cli, cfg, env);
    }
    let prompt = match prompt_parts(cli) {
        Ok(Some(parts)) => parts,
        Ok(None) => {
            eprintln!("oir: --print requires a prompt");
            return ExitCode::from(2);
        }
        Err(msg) => {
            eprintln!("oir: {msg}");
            return ExitCode::from(2);
        }
    };
    run_prompt(cfg, &prompt, prespawned, env)
}

fn run_prompt(
    cfg: &Config,
    prompt: &PromptParts,
    prespawned: bool,
    env: &BTreeMap<String, String>,
) -> ExitCode {
    let (exit, _) = run_turn(cfg, prompt, None, prespawned, env);
    ExitCode::from(exit)
}

/// Sends a Run request to the per-config-dir daemon and renders its lines,
/// returning the exit code and the resolved session id when one arrived.
pub(super) fn run_turn(
    cfg: &Config,
    prompt: &PromptParts,
    interactive: Option<usize>,
    prespawned: bool,
    env: &BTreeMap<String, String>,
) -> (u8, Option<String>) {
    let overrides = CliOverrides {
        profile: Some(cfg.profile.clone()),
        model: cfg.model.clone(),
        session: cfg.session.clone(),
        continue_last: cfg.continue_last,
        effort: Some(cfg.effort.clone()),
        fast: cfg.fast,
        output_format: Some(cfg.output_format.clone()),
        interactive: cfg.interactive,
    };
    let rt = match cli_runtime() {
        Ok(rt) => rt,
        Err(e) => {
            if cfg.output_format == "text" {
                eprintln!("oir: {e}");
            }
            return (1, None);
        }
    };
    let paths = DaemonPaths::from_env_for_profile(env, Some(&cfg.profile));
    let (exit, session_id, cancelled) = {
        let mut out = std::io::stdout().lock();
        let mut err = std::io::stderr().lock();
        let mut renderer = Renderer::new(&cfg.output_format, &mut out, &mut err);
        if let Some(columns) = interactive {
            use std::io::IsTerminal;
            let ansi = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
            renderer = renderer.interactive(columns, ansi);
        }
        let session_id = RefCell::new(None::<String>);
        let cancelable = interactive.is_some();
        let mut cancelled = false;
        let result = rt.block_on(async {
            let mut on_line = |line: Line| {
                if let Some(sid) = line_session_id(&line) {
                    *session_id.borrow_mut() = Some(sid.to_owned());
                }
                let _ = renderer.line(&line);
            };
            let request = client::run_request(
                &paths,
                &cfg.cwd,
                &overrides,
                prompt,
                env,
                prespawned,
                &mut on_line,
            );
            if !cancelable {
                return request.await;
            }
            tokio::pin!(request);
            let interrupt = tokio::signal::ctrl_c();
            tokio::pin!(interrupt);
            let mut stopped = false;
            loop {
                tokio::select! {
                    result = &mut request => break result,
                    _ = &mut interrupt, if !stopped => {
                        stopped = true;
                        cancelled = true;
                        let sid = session_id
                            .borrow()
                            .clone()
                            .or_else(|| cfg.session.clone());
                        let Some(sid) = sid else {
                            // Session id unknown: dropping the future closes the
                            // request connection and the daemon aborts the turn.
                            return Ok(());
                        };
                        let stop = Request::Stop { session_id: sid };
                        let ack = tokio::time::timeout(
                            Duration::from_secs(2),
                            client::control_request(&paths, &stop),
                        )
                        .await;
                        if !matches!(ack, Ok(Ok(_))) {
                            return Ok(());
                        }
                    }
                }
            }
        });
        if let Err(msg) = result
            && !cancelled
        {
            renderer.report_fatal(&msg);
        }
        let sid = session_id.into_inner();
        (renderer.exit_code(), sid, cancelled)
    };
    if cancelled {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "cancelled");
        let _ = out.flush();
    }
    (exit, session_id)
}

fn line_session_id(line: &Line) -> Option<&str> {
    match line {
        Line::TextDelta { session_id, .. }
        | Line::ToolCall { session_id, .. }
        | Line::InnerToolCall { session_id, .. }
        | Line::ToolResult { session_id, .. }
        | Line::TurnEnd { session_id, .. }
        | Line::Result { session_id, .. } => Some(session_id),
        _ => None,
    }
}

fn control(cfg: &Config, request: &Request) -> ExitCode {
    let rt = match cli_runtime() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("oir: {e}");
            return ExitCode::from(1);
        }
    };
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let paths = DaemonPaths::from_env_for_profile(&env, Some(&cfg.profile));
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
