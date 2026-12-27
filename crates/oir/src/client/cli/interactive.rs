//! -i/--interactive: line-based REPL loop over one daemon session.

use std::io::{BufRead, IsTerminal, Write};
use std::process::ExitCode;

use crate::kernel::config::Config;

use super::args::Cli;
use super::prompt::PromptParts;
use super::session::run_turn;
use super::session_local::prompt_parts;
use super::tty_read::{ReadOutcome, read_line_tty};

/// Runs the interactive loop: optional initial prompt, then prompt lines on
/// stdin until exit or EOF (both exit 0), reusing one session throughout.
pub(super) fn run(cli: &Cli, cfg: &Config) -> ExitCode {
    let columns = columns_from(std::env::var("COLUMNS").ok().as_deref());
    let mut current = cfg.clone();
    match prompt_parts(cli) {
        Ok(Some(parts)) => {
            let (_, session_id) = run_turn(&current, &parts, Some(columns));
            pin(&mut current, session_id);
        }
        Ok(None) => {}
        Err(msg) => {
            eprintln!("oir: {msg}");
            return ExitCode::from(2);
        }
    }
    let mut history: Vec<String> = Vec::new();
    loop {
        let line = match read_prompt_line(&mut history) {
            PromptLine::Line(line) => line,
            PromptLine::Cancelled => continue,
            PromptLine::Eof => break,
        };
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
        let (_, session_id) = run_turn(&current, &parts, Some(columns));
        pin(&mut current, session_id);
    }
    ExitCode::SUCCESS
}

enum PromptLine {
    Line(String),
    Cancelled,
    Eof,
}

/// Reads one prompt line: the raw-mode editor on a TTY (word jumps and
/// history), cooked read_line otherwise (pipes keep previous behaviour;
/// a failed raw setup also falls back here).
fn read_prompt_line(history: &mut Vec<String>) -> PromptLine {
    if std::io::stdin().is_terminal()
        && let Some(outcome) = read_line_tty("\u{203a} ", history)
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
    cfg.new_session = false;
    cfg.global_mode = false;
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
