use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use crate::kernel::config::{self, CliOverrides, Config};

use super::args::{Cli, Command, ParseError, help_text, validate_cli_conflicts, version_text};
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

    match &cli.command {
        Some(Command::Serve { action }) => {
            return serve::run_serve(*action, cli.profile.as_deref());
        }
        Some(Command::Ui) => return super::ui::run_ui(cli.profile.as_deref()),
        _ => {}
    }

    let base = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(err) => {
            eprintln!("oir: failed to determine current directory: {err}");
            return ExitCode::from(2);
        }
    };

    let cwd = match &cli.work_dir {
        Some(raw) => match resolve_work_dir(&base, raw) {
            Ok(dir) => dir,
            Err(code) => return code,
        },
        None => base,
    };

    if matches!(cli.command, Some(Command::Init)) {
        let env: BTreeMap<String, String> = std::env::vars().collect();
        return run_init_with(&cwd, &env, cli.profile.as_deref());
    }

    let env: BTreeMap<String, String> = std::env::vars().collect();
    // Cold one-shot overlap: spawn the daemon before the config load/runtime.
    let prespawned = session::prespawn_daemon(&cli, &env);
    let mut overrides = cli.overrides();
    // Session-targeted runs carry no `--profile` (OIR-191): resolve the
    // profile recorded on the session (or latest for `-c`) for config+daemon.
    if overrides.profile.is_none() {
        let (session_id, cont_cwd): (Option<String>, Option<std::path::PathBuf>) =
            match &cli.command {
                Some(Command::Session(cmd)) => {
                    use super::args::SessionCommand;
                    let id = match cmd {
                        SessionCommand::List => None,
                        SessionCommand::Show { id }
                        | SessionCommand::Steer { id, .. }
                        | SessionCommand::Queue { id, .. }
                        | SessionCommand::Stop { id } => Some(id.clone()),
                    };
                    (id, None)
                }
                None if cli.continue_last => (None, Some(cwd.clone())),
                None => (cli.session.clone(), None),
                Some(_) => (None, None),
            };
        if session_id.is_some() || cont_cwd.is_some() {
            overrides.profile = Some(super::session_profile::resolve_session_profile(
                &env,
                None,
                session_id.as_deref(),
                cont_cwd.as_deref(),
            ));
        }
    }
    let cfg = match config::load_with(&cwd, &overrides, &env) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("oir: {err}");
            return ExitCode::from(2);
        }
    };
    if matches!(cli.command, Some(Command::Peers)) {
        print!("{}", render_peers(&cfg));
        return ExitCode::SUCCESS;
    }
    if let Err(code) = ensure_configured(&cli, &cfg) {
        return code;
    }

    match &cli.command {
        Some(Command::Session(cmd)) => session::run_session_command(cmd, &cfg),
        Some(Command::Serve { .. } | Command::Init | Command::Peers | Command::Ui) => {
            ExitCode::from(2)
        }
        None => session::run_top(&cli, &cfg, &env, prespawned),
    }
}

/// Replace control/bidi separators so a template field cannot forge lines.
const FORBIDDEN_RANGES: &[(u32, u32)] = &[
    (0x061c, 0x061c),
    (0x200e, 0x200f),
    (0x2028, 0x2029),
    (0x202a, 0x202e),
    (0x2066, 0x2069),
];

fn single_line(text: &str) -> String {
    text.chars()
        .map(|c| {
            let cp = c as u32;
            let forbidden = FORBIDDEN_RANGES
                .iter()
                .any(|(lo, hi)| cp >= *lo && cp <= *hi);
            if c.is_control() || forbidden { ' ' } else { c }
        })
        .collect()
}

/// Render peers: a row per valid template, an ERROR row per failed one.
pub(super) fn render_peers(cfg: &Config) -> String {
    let mut out = String::new();
    let mut templates: Vec<&crate::kernel::peer::PeerTemplate> =
        cfg.peer_templates.iter().collect();
    templates.sort_by(|a, b| a.name.cmp(&b.name));
    for t in templates {
        let mut row = format!("{} | {}", single_line(&t.name), t.kind.as_str());
        if !t.command.is_empty() {
            row.push_str(&format!(" | cmd: {}", single_line(&t.command.join(" "))));
        }
        row.push_str(&format!(" | desc: {}", single_line(&t.description)));
        for (label, value) in [
            ("model", t.model.as_deref()),
            ("effort", t.effort.as_deref()),
        ] {
            if let Some(value) = value {
                row.push_str(&format!(" | {label}: {}", single_line(value)));
            }
        }
        out.push_str(&row);
        out.push('\n');
    }
    let mut errors: Vec<&crate::kernel::peer::PeerLoadError> = cfg.peer_errors.iter().collect();
    errors.sort_by(|a, b| a.name.cmp(&b.name));
    for e in errors {
        out.push_str(&format!(
            "{} ERROR {}\n",
            single_line(&e.name),
            single_line(&e.message)
        ));
    }
    if out.is_empty() {
        out.push_str("(no peers configured)\n");
    }
    out
}

/// Resolves `--work-dir`; errors on missing/non-directory paths.
pub(super) fn resolve_work_dir(base: &Path, raw: &Path) -> Result<std::path::PathBuf, ExitCode> {
    let path = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        base.join(raw)
    };
    match std::fs::metadata(&path) {
        Ok(meta) if meta.is_dir() => Ok(path),
        Ok(_) => {
            eprintln!("oir: --work-dir {}: not a directory", raw.display());
            Err(ExitCode::from(2))
        }
        Err(_) => {
            eprintln!(
                "oir: --work-dir {}: directory does not exist",
                raw.display()
            );
            Err(ExitCode::from(2))
        }
    }
}

pub(super) fn config_path(
    env: &BTreeMap<String, String>,
    profile: Option<&str>,
) -> Result<std::path::PathBuf, ExitCode> {
    onboard::config_path_for(env, profile).ok_or_else(|| {
        eprintln!("oir: cannot determine the config directory; set OIR_CONFIG_DIR or HOME");
        ExitCode::from(2)
    })
}

fn load_for_init(
    cwd: &Path,
    path: &Path,
    env: &BTreeMap<String, String>,
    profile: Option<&str>,
) -> Result<Config, ExitCode> {
    if let Some(parent) = path.parent()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        eprintln!("oir: failed to create {}: {err}", parent.display());
        return Err(ExitCode::from(2));
    }
    let overrides = CliOverrides {
        profile: profile.map(str::to_owned),
        ..CliOverrides::default()
    };
    match config::load_with(cwd, &overrides, env) {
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

/// `oir init` (agent path): write the placeholder template, never
/// prompt. Takes an explicit env map + effective profile (tests pin
/// a temp HOME here, never the process env / real HOME).
pub(super) fn run_init_with(
    cwd: &Path,
    env: &BTreeMap<String, String>,
    profile: Option<&str>,
) -> ExitCode {
    let path = match config_path(env, profile) {
        Ok(path) => path,
        Err(code) => return code,
    };
    let cfg = match load_for_init(cwd, &path, env, profile) {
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

/// First-run gate for turn commands: guidance only, never interactive.
/// Point at `oir init` and the config docs; never prompt interactively.
fn ensure_configured(cli: &Cli, cfg: &Config) -> Result<(), ExitCode> {
    if !onboard::will_run_turn(cli) || !onboard::needs_onboarding(cfg) {
        return Ok(());
    }
    // Guidance path follows the loaded config's effective profile.
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let path = config_path(&env, Some(&cfg.profile))?;
    eprint!("{}", onboard::guidance(&path));
    Err(ExitCode::from(2))
}
