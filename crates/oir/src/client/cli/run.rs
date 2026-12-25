use clap::Parser as _;
use std::collections::BTreeMap;
use std::io::Write as _;
use std::process::ExitCode;

use crate::client::daemon::paths::DaemonPaths;
use crate::client::daemon::proto::{Line, VERSION};
use crate::client::daemon::{client, spawn};
use crate::kernel::config::{self, Config};
use crate::kernel::skills::{self, Skills};

use super::args::{Cli, Command, ServeAction, validate_cli_conflicts};
use super::prompt::{PromptParts, assemble_prompt_parts};
use super::render::Renderer;

/// Parses flags, loads config and dispatches one-shot or interactive mode.
pub fn run() -> ExitCode {
    // Internal daemon entry: checked before clap so no command surface changes.
    if std::env::args().nth(1).as_deref() == Some("__daemon") {
        return crate::client::daemon::server::serve();
    }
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

    if let Some(command) = &cli.command {
        return run_command(command);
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
        run_via_daemon(&cfg, &cli, prompt)
    } else {
        eprintln!("oir: interactive mode not wired yet (use -p <prompt>)");
        ExitCode::from(2)
    }
}

/// Runs a top-level subcommand (`oir serve ...`); no config is loaded.
fn run_command(command: &Command) -> ExitCode {
    match command {
        Command::Serve { action } => run_serve(*action),
    }
}

fn run_serve(action: ServeAction) -> ExitCode {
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
    match rt.block_on(serve_action(action, &paths)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("oir: {msg}");
            ExitCode::from(1)
        }
    }
}

fn pid_text(pid: Option<u32>) -> String {
    pid.map_or_else(|| "unknown".to_owned(), |pid| pid.to_string())
}

async fn serve_action(action: ServeAction, paths: &DaemonPaths) -> Result<(), String> {
    let socket = paths.socket.display();
    match action {
        ServeAction::Status => {
            let state = spawn::status(paths).await;
            if state.running {
                println!(
                    "daemon running pid={} socket={socket} version={VERSION}",
                    pid_text(state.pid)
                );
            } else {
                println!("daemon not running socket={socket}");
            }
        }
        ServeAction::Start => match spawn::start(paths).await? {
            spawn::StartOutcome::Started { pid } => {
                println!(
                    "daemon started pid={} socket={socket} version={VERSION}",
                    pid_text(pid)
                );
            }
            spawn::StartOutcome::AlreadyRunning { pid } => {
                println!(
                    "daemon already running pid={} socket={socket} version={VERSION}",
                    pid_text(pid)
                );
            }
        },
        ServeAction::Stop => match client::shutdown(paths).await? {
            Some(pid) => println!("daemon stopped pid={pid} socket={socket}"),
            None => println!("daemon not running socket={socket}"),
        },
        ServeAction::Restart => {
            let stopped = client::shutdown(paths).await?;
            match spawn::start(paths).await? {
                spawn::StartOutcome::Started { pid } if stopped.is_some() => {
                    println!(
                        "daemon restarted pid={} socket={socket} version={VERSION}",
                        pid_text(pid)
                    );
                }
                spawn::StartOutcome::Started { pid } => {
                    println!(
                        "daemon started pid={} socket={socket} version={VERSION}",
                        pid_text(pid)
                    );
                }
                spawn::StartOutcome::AlreadyRunning { pid } => {
                    println!(
                        "daemon already running pid={} socket={socket} version={VERSION}",
                        pid_text(pid)
                    );
                }
            }
        }
    }
    Ok(())
}

/// Sends the request to the per-config-dir daemon and renders its lines.
fn run_via_daemon(cfg: &Config, cli: &Cli, prompt: &PromptParts) -> ExitCode {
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
    let overrides = cli.overrides();
    let exit = {
        let mut out = std::io::stdout().lock();
        let mut err = std::io::stderr().lock();
        let mut renderer = Renderer::new(&cfg.output_format, &mut out, &mut err);
        let result = rt.block_on(async {
            let mut on_line = |line: Line| {
                let _ = renderer.line(&line);
            };
            crate::client::daemon::client::run_request(
                &paths,
                &cfg.cwd,
                &overrides,
                prompt,
                &env,
                &mut on_line,
            )
            .await
        });
        if let Err(msg) = result {
            renderer.report_fatal(&msg);
        }
        renderer.exit_code()
    };
    ExitCode::from(exit)
}

/// Load the skills registry once, as kernel open would (oi skills.load).
pub(crate) fn load_skills(cfg: &Config) -> Skills {
    let env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
    Skills::load(&cfg.skills, &cfg.cwd, &env)
}
