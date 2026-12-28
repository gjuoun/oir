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
    if cli.host.is_some() && !prompt_run {
        return Err("--host can only be used with a prompt run".to_string());
    }
    if cli.host.is_some() && !cli.print {
        return Err("--host requires --print".to_string());
    }
    if cli.host.as_deref() == Some("") {
        return Err("--host needs a peer template name".to_string());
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
