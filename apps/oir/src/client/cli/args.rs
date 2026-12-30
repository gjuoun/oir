use std::path::PathBuf;

use crate::kernel::config::CliOverrides;

mod help;
mod types;
mod validate;

pub use help::help_text;
pub use types::{Command, Effort, OutputFormat, ServeAction, SessionCommand};
use types::{enum_value, missing, take_inline, take_optional_value, take_value, unexpected};
pub(super) use validate::validate_cli_conflicts;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    Help,
    Version,
    Message(String),
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseError::Help => f.write_str(&help_text()),
            ParseError::Version => f.write_str(&version_text()),
            ParseError::Message(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for ParseError {}

type PResult<T> = Result<T, ParseError>;

pub fn version_text() -> String {
    format!("oir {}", env!("CARGO_PKG_VERSION"))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Cli {
    pub command: Option<Command>,
    /// `--profile` (launch only): config-root profile selection.
    pub profile: Option<String>,
    pub prompt: Option<String>,
    pub model: Option<String>,
    pub session: Option<String>,
    pub session_flag: bool,
    pub continue_last: bool,
    pub print: bool,
    pub work_dir: Option<PathBuf>,
    pub prompt_file: Option<PathBuf>,
    pub output_format: Option<OutputFormat>,
    pub effort: Option<Effort>,
    pub fast: bool,
}

impl Cli {
    pub fn try_parse_from(items: impl IntoIterator<Item = impl AsRef<str>>) -> PResult<Cli> {
        let argv: Vec<String> = items
            .into_iter()
            .map(|arg| arg.as_ref().to_owned())
            .collect();
        let mut cli = Cli::default();
        let mut pos: Vec<String> = Vec::new();
        let mut literal = false;
        let mut i = 1usize;
        while i < argv.len() {
            let arg = argv[i].clone();
            if literal {
                pos.push(arg);
                i += 1;
                continue;
            }
            if arg == "--" {
                literal = true;
            } else if let Some(long) = arg.strip_prefix("--") {
                let (name, inline) = match long.split_once('=') {
                    Some((name, value)) => (name, Some(value.to_owned())),
                    None => (long, None),
                };
                cli.set_long(name, inline, &argv, &mut i)?;
            } else if arg.starts_with('-') && arg.len() > 1 && arg != "-" {
                cli.set_shorts(&arg, &argv, &mut i)?;
            } else {
                pos.push(arg);
            }
            i += 1;
        }
        cli.apply_positionals(&pos)?;
        Ok(cli)
    }

    fn set_long(
        &mut self,
        name: &str,
        inline: Option<String>,
        argv: &[String],
        i: &mut usize,
    ) -> PResult<()> {
        match name {
            "help" => return Err(ParseError::Help),
            "version" => return Err(ParseError::Version),
            "model" => self.model = Some(take_inline(inline, argv, i, "--model")?),
            "profile" => {
                let raw = take_inline(inline, argv, i, "--profile")?;
                self.profile = Some(
                    crate::kernel::config::normalize_profile(&raw).map_err(ParseError::Message)?,
                );
            }
            "session" => {
                self.session_flag = true;
                self.session = match inline {
                    Some(value) if !value.is_empty() => Some(value),
                    Some(_) => None,
                    None => take_optional_value(argv, i),
                };
            }
            "continue" => self.continue_last = true,
            "print" => self.print = true,
            "work-dir" => {
                self.work_dir = Some(PathBuf::from(take_inline(inline, argv, i, "--work-dir")?));
            }
            "prompt-file" => {
                let path = PathBuf::from(take_inline(inline, argv, i, "--prompt-file")?);
                self.prompt_file = Some(path);
            }
            "output-format" => {
                let raw = take_inline(inline, argv, i, "--output-format")?;
                self.output_format = Some(enum_value(
                    &raw,
                    "--output-format <FORMAT>",
                    "text, json, or stream-json",
                    OutputFormat::parse,
                )?);
            }
            "effort" => {
                let raw = take_inline(inline, argv, i, "--effort")?;
                self.effort = Some(enum_value(
                    &raw,
                    "--effort <EFFORT>",
                    "low, medium, high, xhigh, or max",
                    Effort::parse,
                )?);
            }
            "fast" => self.fast = true,
            other => return Err(unexpected(&format!("--{other}"))),
        }
        Ok(())
    }

    fn set_shorts(&mut self, arg: &str, argv: &[String], i: &mut usize) -> PResult<()> {
        let chars: Vec<char> = arg[1..].chars().collect();
        let mut pos = 0usize;
        while pos < chars.len() {
            match chars[pos] {
                'h' => return Err(ParseError::Help),
                'v' => return Err(ParseError::Version),
                'p' => {
                    self.print = true;
                    pos += 1;
                }
                'c' => {
                    self.continue_last = true;
                    pos += 1;
                }
                ch @ ('m' | 's') => {
                    let rest: String = chars[pos + 1..].iter().collect();
                    let value = if let Some(stripped) = rest.strip_prefix('=') {
                        if stripped.is_empty() && ch == 's' {
                            None
                        } else {
                            Some(stripped.to_owned())
                        }
                    } else if !rest.is_empty() {
                        Some(rest)
                    } else if ch == 's' {
                        take_optional_value(argv, i)
                    } else {
                        Some(take_value(argv, i, &format!("-{ch}"))?)
                    };
                    if ch == 'm' {
                        self.model = value;
                    } else {
                        self.session_flag = true;
                        self.session = value;
                    }
                    break;
                }
                other => return Err(unexpected(&format!("-{other}"))),
            }
        }
        Ok(())
    }

    fn apply_positionals(&mut self, pos: &[String]) -> PResult<()> {
        if pos.is_empty() {
            return Ok(());
        }
        match pos[0].as_str() {
            "init" => {
                if pos.len() > 1 {
                    return Err(unexpected(&pos[1]));
                }
                self.command = Some(Command::Init);
                Ok(())
            }
            "ui" => {
                if pos.len() > 1 {
                    return Err(unexpected(&pos[1]));
                }
                self.command = Some(Command::Ui);
                Ok(())
            }
            "peers" => {
                if pos.len() > 1 {
                    return Err(unexpected(&pos[1]));
                }
                self.command = Some(Command::Peers);
                Ok(())
            }
            "serve" => {
                if pos.len() < 2 {
                    return Err(missing("serve action (start|stop|restart|status|list)"));
                }
                if pos.len() > 2 {
                    return Err(unexpected(&pos[2]));
                }
                let action = match pos[1].as_str() {
                    "start" => ServeAction::Start,
                    "stop" => ServeAction::Stop,
                    "restart" => ServeAction::Restart,
                    "status" => ServeAction::Status,
                    "list" => ServeAction::List,
                    other => return Err(unexpected(other)),
                };
                self.command = Some(Command::Serve { action });
                Ok(())
            }
            "session" => self.apply_session(&pos[1..]),
            _ => {
                self.prompt = Some(pos.join(" "));
                Ok(())
            }
        }
    }

    fn apply_session(&mut self, args: &[String]) -> PResult<()> {
        let Some(action) = args.first() else {
            return Err(missing("session command (list|show|steer|queue|stop)"));
        };
        let rest = &args[1..];
        let cmd = match action.as_str() {
            "list" => {
                if let Some(extra) = rest.first() {
                    return Err(unexpected(extra));
                }
                SessionCommand::List
            }
            "show" => SessionCommand::Show {
                id: rest.first().cloned().ok_or_else(|| missing("<ID>"))?,
            },
            "stop" => SessionCommand::Stop {
                id: rest.first().cloned().ok_or_else(|| missing("<ID>"))?,
            },
            "steer" | "queue" => {
                if rest.len() < 2 {
                    return Err(missing("<ID> <TEXT...>"));
                }
                let id = rest[0].clone();
                let text = rest[1..].join(" ");
                if action == "steer" {
                    SessionCommand::Steer { id, text }
                } else {
                    SessionCommand::Queue { id, text }
                }
            }
            other => return Err(unexpected(other)),
        };
        self.command = Some(Command::Session(cmd));
        Ok(())
    }

    pub(super) fn overrides(&self) -> CliOverrides {
        CliOverrides {
            profile: self.profile.clone(),
            model: self.model.clone(),
            session: self.session.clone(),
            continue_last: self.continue_last,
            effort: self.effort.map(|e| e.as_str().to_string()),
            fast: self.fast,
            output_format: self.output_format.map(|f| f.as_str().to_string()),
            interactive: self.command.is_none() && !self.print,
        }
    }
}
