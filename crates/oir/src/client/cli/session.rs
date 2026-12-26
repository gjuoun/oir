//! `oir session ...` subcommands and the daemon-backed prompt runner.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use crate::client::daemon::client;
use crate::client::daemon::paths::DaemonPaths;
use crate::client::daemon::proto::{Line, Request};
use crate::kernel::config::{CliOverrides, Config};

use super::args::{Cli, SessionCommand};
use super::prompt::{PromptParts, read_prompt_file};
use super::render::Renderer;
use super::session_local::{create_new_session, prompt_parts, session_lookup};

pub(super) fn run_session_command(cmd: &SessionCommand, cli: &Cli, cfg: &Config) -> ExitCode {
    match cmd {
        SessionCommand::New => run_new(cli, cfg),
        SessionCommand::Continue { id } => run_continue(id.as_deref(), cli, cfg),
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
pub(super) fn run_top(cli: &Cli, cfg: &Config) -> ExitCode {
    let prompt = match prompt_parts(cli, None) {
        Ok(Some(parts)) => parts,
        Ok(None) => {
            eprintln!("oir: interactive mode not wired yet (use a prompt or `oir session new`)");
            return ExitCode::from(2);
        }
        Err(msg) => {
            eprintln!("oir: {msg}");
            return ExitCode::from(2);
        }
    };
    if cfg.session.is_some()
        && let Err(msg) = create_new_session(cfg)
    {
        eprintln!("oir: {msg}");
        return ExitCode::from(1);
    }
    run_prompt(cfg, &prompt)
}

fn run_new(cli: &Cli, cfg: &Config) -> ExitCode {
    let prompt = match prompt_parts(cli, None) {
        Ok(prompt) => prompt,
        Err(msg) => {
            eprintln!("oir: {msg}");
            return ExitCode::from(2);
        }
    };
    if let Some(parts) = prompt {
        if cfg.session.is_some()
            && let Err(msg) = create_new_session(cfg)
        {
            eprintln!("oir: {msg}");
            return ExitCode::from(1);
        }
        return run_prompt(cfg, &parts);
    }
    match create_new_session(cfg) {
        Ok(sid) => {
            println!("{sid}");
            ExitCode::SUCCESS
        }
        Err(msg) => {
            eprintln!("oir: {msg}");
            ExitCode::from(1)
        }
    }
}

fn run_continue(id: Option<&str>, cli: &Cli, cfg: &Config) -> ExitCode {
    let mut cfg = cfg.clone();
    let mut prompt_override: Option<String> = None;
    if let Some(raw) = id {
        let has_prompt = cli.prompt.is_some() || cli.prompt_file.is_some();
        if raw == "-" && !has_prompt {
            cfg.session = None;
            cfg.continue_last = true;
            prompt_override = Some("-".to_owned());
        } else if !has_prompt {
            match session_lookup(&cfg, raw) {
                Ok(Some(info)) => {
                    cfg.session = Some(info.id);
                    cfg.continue_last = false;
                }
                Ok(None) => {
                    cfg.session = None;
                    cfg.continue_last = true;
                    prompt_override = Some(raw.to_owned());
                }
                Err(msg) => {
                    eprintln!("oir: {msg}");
                    return ExitCode::from(1);
                }
            }
        } else {
            cfg.session = Some(raw.to_owned());
            cfg.continue_last = false;
        }
    }
    let prompt = match prompt_parts(cli, prompt_override) {
        Ok(prompt) => prompt,
        Err(msg) => {
            eprintln!("oir: {msg}");
            return ExitCode::from(2);
        }
    };
    if let Some(parts) = prompt {
        return run_prompt(&cfg, &parts);
    }
    let mut store = match super::session_local::open_local_store(&cfg) {
        Ok(store) => store,
        Err(msg) => {
            eprintln!("oir: {msg}");
            return ExitCode::from(1);
        }
    };
    match super::turn::ensure_session(&mut store, &cfg) {
        Ok(sid) => {
            let _ = store.flush();
            println!("{sid}");
            ExitCode::SUCCESS
        }
        Err(msg) => {
            eprintln!("oir: {msg}");
            ExitCode::from(1)
        }
    }
}

/// Sends a Run request to the per-config-dir daemon and renders its lines.
fn run_prompt(cfg: &Config, prompt: &PromptParts) -> ExitCode {
    let overrides = CliOverrides {
        model: cfg.model.clone(),
        session: cfg.session.clone(),
        continue_last: cfg.continue_last,
        effort: Some(cfg.effort.clone()),
        fast: cfg.fast,
        output_format: Some(cfg.output_format.clone()),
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
            return ExitCode::from(1);
        }
    };
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let paths = DaemonPaths::from_env(&env);
    let exit = {
        let mut out = std::io::stdout().lock();
        let mut err = std::io::stderr().lock();
        let mut renderer = Renderer::new(&cfg.output_format, &mut out, &mut err);
        let result = rt.block_on(async {
            let mut on_line = |line: Line| {
                let _ = renderer.line(&line);
            };
            client::run_request(&paths, &cfg.cwd, &overrides, prompt, &env, &mut on_line).await
        });
        if let Err(msg) = result {
            renderer.report_fatal(&msg);
        }
        renderer.exit_code()
    };
    ExitCode::from(exit)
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
