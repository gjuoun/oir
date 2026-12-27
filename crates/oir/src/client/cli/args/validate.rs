use super::Cli;
use super::types::{Command, OutputFormat};

pub(crate) fn validate_cli_conflicts(cli: &Cli) -> Result<(), String> {
    let prompt_run = cli.command.is_none();
    let serve = matches!(cli.command, Some(Command::Serve { .. }));
    if serve && (cli.prompt.is_some() || cli.prompt_file.is_some()) {
        return Err("serve cannot be used with a prompt or --prompt-file".to_string());
    }
    if matches!(cli.command, Some(Command::Init | Command::Setup)) && cli.prompt_file.is_some() {
        return Err("init/setup cannot be used with --prompt-file".to_string());
    }
    if cli.prompt.is_some() && cli.prompt_file.is_some() {
        return Err("cannot use both a prompt and --prompt-file".to_string());
    }
    if !prompt_run {
        if cli.interactive {
            return Err("--interactive can only be used with a prompt run".to_string());
        }
        if cli.global {
            return Err("--global can only be used with a prompt run".to_string());
        }
        if cli.new_session {
            return Err("--new can only be used with a prompt run".to_string());
        }
        if cli.work_dir.is_some() {
            return Err("--work-dir can only be used with a prompt run".to_string());
        }
    }
    if cli.global && cli.session.is_some() {
        return Err("--global cannot be used with --session".to_string());
    }
    if cli.new_session && cli.session.is_some() {
        return Err("--new cannot be used with --session".to_string());
    }
    if cli.interactive
        && !matches!(
            cli.output_format.unwrap_or(OutputFormat::Text),
            OutputFormat::Text
        )
    {
        return Err("--interactive requires --output-format text".to_string());
    }
    Ok(())
}
