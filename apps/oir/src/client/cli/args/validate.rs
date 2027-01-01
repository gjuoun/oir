use super::Cli;
use super::types::{Command, OutputFormat, SessionCommand};
use crate::NamedEnum;

pub(crate) fn validate_cli_conflicts(cli: &Cli) -> Result<(), String> {
    let prompt_run = cli.command.is_none();
    let serve = matches!(cli.command, Some(Command::Serve { .. }));
    if serve && (cli.prompt.is_some() || cli.prompt_file.is_some()) {
        return Err("serve cannot be used with a prompt or --prompt-file".to_string());
    }
    if matches!(cli.command, Some(Command::Ui)) && cli.prompt_file.is_some() {
        return Err("ui cannot be used with --prompt-file".to_string());
    }
    if matches!(cli.command, Some(Command::Init)) && cli.prompt_file.is_some() {
        return Err("init cannot be used with --prompt-file".to_string());
    }
    if cli.prompt.is_some() && cli.prompt_file.is_some() {
        return Err("cannot use both a prompt and --prompt-file".to_string());
    }
    if !prompt_run {
        if cli.print {
            return Err("--print can only be used with a prompt run".to_string());
        }
        if cli.continue_last {
            return Err("--continue can only be used with a prompt run".to_string());
        }
        if cli.session_flag {
            return Err("--session can only be used with a prompt run".to_string());
        }
        if cli.work_dir.is_some() {
            return Err("--work-dir can only be used with a prompt run".to_string());
        }
    }
    // `--profile` selects the config root at launch only (OIR-191):
    // continue/steer/queue/stop/show take the profile recorded on the
    // session row instead of a flag.
    if cli.profile.is_some() && cli.continue_last {
        return Err(
            "--profile can only be used when starting a new session; --continue takes the profile recorded on the session"
                .to_string(),
        );
    }
    if cli.profile.is_some()
        && matches!(
            cli.command,
            Some(Command::Session(
                SessionCommand::Steer { .. }
                    | SessionCommand::Queue { .. }
                    | SessionCommand::Stop { .. }
                    | SessionCommand::Show { .. }
            ))
        )
    {
        return Err(
            "--profile can only be used when starting a new session; session steer/queue/stop/show take the profile recorded on the session"
                .to_string(),
        );
    }
    if cli.continue_last && cli.session_flag {
        return Err("--continue cannot be used with --session".to_string());
    }
    if prompt_run
        && !cli.print
        && !matches!(
            cli.output_format.unwrap_or(OutputFormat::Text),
            OutputFormat::Text
        )
    {
        return Err(format!(
            "--output-format {} requires --print",
            cli.output_format.unwrap_or(OutputFormat::Text).as_str()
        ));
    }
    Ok(())
}
