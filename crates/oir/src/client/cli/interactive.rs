//! Default interactive mode: line-based REPL loop over one daemon session.

use std::io::{BufRead, IsTerminal, Write};
use std::process::ExitCode;

use crate::kernel::config::Config;

use super::args::Cli;
use super::prompt::PromptParts;
use super::session::run_turn;
use super::session_local::prompt_parts;
use super::tty_read::{ReadOutcome, read_line_tty};
use super::user_block::user_block;

/// Runs the interactive loop: optional initial prompt, then prompt lines on
/// stdin until exit, EOF, or a second Ctrl-C at an empty prompt (all exit 0),
/// reusing one session throughout.
pub(super) fn run(cli: &Cli, cfg: &Config) -> ExitCode {
    let columns = columns_from(std::env::var("COLUMNS").ok().as_deref());
    let ansi = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let mut current = cfg.clone();
    let mut had_output = false;
    match prompt_parts(cli) {
        Ok(Some(parts)) => {
            write_user_block(&parts.joined(), columns, ansi, had_output);
            let (_, session_id) = run_turn(&current, &parts, Some(columns), None);
            pin(&mut current, session_id);
            had_output = true;
        }
        Ok(None) => {}
        Err(msg) => {
            eprintln!("oir: {msg}");
            return ExitCode::from(2);
        }
    }
    let mut history: Vec<String> = Vec::new();
    while let PromptLine::Line(line) = read_prompt_line(&mut history, ansi) {
        let text = line.trim();
        if text == "exit" {
            break;
        }
        if text.is_empty() {
            continue;
        }
        let parts = PromptParts {
            prefix: String::new(),
            base: text.to_owned(),
        };
        write_user_block(&parts.base, columns, ansi, had_output);
        let (_, session_id) = run_turn(&current, &parts, Some(columns), None);
        pin(&mut current, session_id);
        had_output = true;
    }
    ExitCode::SUCCESS
}

/// Draws the submitted user-message block (ANSI only) and flushes stdout.
fn write_user_block(text: &str, columns: usize, ansi: bool, blank_before: bool) {
    let block = user_block(text, columns, ansi, blank_before);
    if block.is_empty() {
        return;
    }
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(block.as_bytes());
    let _ = out.flush();
}

enum PromptLine {
    Line(String),
    Cancelled,
    Eof,
}

/// Reads one prompt line: the raw-mode editor on a TTY (word jumps and
/// history), cooked read_line otherwise (pipes keep previous behaviour;
/// a failed raw setup also falls back here).
fn read_prompt_line(history: &mut Vec<String>, ansi: bool) -> PromptLine {
    if std::io::stdin().is_terminal()
        && let Some(outcome) = read_line_tty("\u{203a} ", history, ansi)
    {
        return match outcome {
            ReadOutcome::Line(text) => PromptLine::Line(text),
            ReadOutcome::Cancelled => PromptLine::Cancelled,
            ReadOutcome::Eof => PromptLine::Eof,
        };
    }
    {
        let mut out = std::io::stdout().lock();
        let _ = write!(out, "\u{203a} ");
        let _ = out.flush();
    }
    let mut line = String::new();
    match std::io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => {
            let _ = writeln!(std::io::stdout());
            PromptLine::Eof
        }
        Ok(_) => PromptLine::Line(line),
    }
}

/// Terminal width from COLUMNS, defaulting to 80 when unset or invalid.
pub(super) fn columns_from(value: Option<&str>) -> usize {
    value
        .and_then(|raw| raw.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(80)
}

fn pin(cfg: &mut Config, session_id: Option<String>) {
    let Some(id) = session_id else {
        return;
    };
    cfg.session = Some(id);
    cfg.continue_last = false;
}

#[cfg(test)]
mod tests {
    use super::columns_from;

    #[test]
    fn columns_default_to_80_and_read_env() {
        assert_eq!(columns_from(None), 80);
        assert_eq!(columns_from(Some(" 40 ")), 40);
        assert_eq!(columns_from(Some("0")), 80);
        assert_eq!(columns_from(Some("bogus")), 80);
    }
}
