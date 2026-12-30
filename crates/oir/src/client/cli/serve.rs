use std::collections::BTreeMap;
use std::process::ExitCode;

use crate::client::daemon::paths::DaemonPaths;
use crate::client::daemon::proto::VERSION;
use crate::client::daemon::{client, spawn};

use super::args::ServeAction;

/// Runs a top-level subcommand (`oir serve ...`); no config is loaded.
pub(super) fn run_serve(action: ServeAction, profile: Option<&str>) -> ExitCode {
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
    let paths = DaemonPaths::from_env_for_profile(&env, profile);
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
        ServeAction::Status | ServeAction::List => {
            let state = spawn::status(paths).await;
            if state.running {
                println!(
                    "daemon running pid={} socket={socket} version={VERSION}",
                    pid_text(state.pid)
                );
            } else {
                println!("daemon not running socket={socket}");
            }
            if let Some(info) = &state.registry {
                println!(
                    "daemon.json pid={} port={} socket={} version={} started_at={} registry={}",
                    info.pid,
                    info.port,
                    info.socket,
                    info.version,
                    info.started_at,
                    paths.registry.display()
                );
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
