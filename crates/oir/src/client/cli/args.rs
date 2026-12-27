use std::path::PathBuf;

use crate::kernel::config::CliOverrides;

mod types;

pub use types::{Command, Effort, OutputFormat, ServeAction, SessionCommand};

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

pub fn help_text() -> String {
    "oir \u{2014} a Rust-native coding agent runtime\n\nUsage: oir [OPTIONS] [PROMPT]\n       oir session <COMMAND>\n       oir serve <ACTION>\n       oir init\n       oir setup\n\nCommands:\n  init                         Generate a template config to fill in\n  setup                        Guided setup of the first provider and model\n  session new [PROMPT]             Create a session (runs PROMPT when given)\n  session continue [<ID>] [PROMPT] Resume a session or the latest in cwd\n  session list                     List sessions\n  session show <ID>                Show one session\n  session steer <ID> <TEXT...>     Inject into the running turn\n  session queue <ID> <TEXT...>     Run after the current turn ends\n  session stop <ID>                Cancel the running turn\n  serve <start|stop|restart|status> Control the local daemon\n\nOptions:\n  -m, --model <MODEL>           Model id (must name a configured model)\n  -s, --session <ID>            Session id for a new session\n      --prompt-file <PATH>      Read the prompt from a file (- reads stdin)\n      --output-format <FORMAT>  text, json, or stream-json\n      --effort <EFFORT>         low, medium, high, xhigh, or max\n      --fast                    Fast mode\n  -h, --help                    Print help\n  -v, --version                 Print version\n".to_owned()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Cli {
    pub command: Option<Command>,
    pub prompt: Option<String>,
    pub model: Option<String>,
    pub session: Option<String>,
    pub prompt_file: Option<PathBuf>,
    pub output_format: Option<OutputFormat>,
    pub effort: Option<Effort>,
    pub fast: bool,
}

fn unexpected(arg: &str) -> ParseError {
    ParseError::Message(format!("unexpected argument '{arg}' found"))
}

fn missing(what: &str) -> ParseError {
    ParseError::Message(format!("missing required {what}"))
}

fn take_value(argv: &[String], i: &mut usize, flag: &str) -> PResult<String> {
    if *i + 1 >= argv.len() {
        return Err(ParseError::Message(format!(
            "a value is required for '{flag}' but none was supplied"
        )));
    }
    *i += 1;
    Ok(argv[*i].clone())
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
            "session" => self.session = Some(take_inline(inline, argv, i, "--session")?),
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
        let pos = 0usize;
        match chars[pos] {
            'h' => return Err(ParseError::Help),
            'v' => return Err(ParseError::Version),
            ch @ ('m' | 's') => {
                let rest: String = chars[pos + 1..].iter().collect();
                let value = if let Some(stripped) = rest.strip_prefix('=') {
                    stripped.to_owned()
                } else if !rest.is_empty() {
                    rest
                } else {
                    take_value(argv, i, &format!("-{ch}"))?
                };
                if ch == 'm' {
                    self.model = Some(value);
                } else {
                    self.session = Some(value);
                }
            }
            other => return Err(unexpected(&format!("-{other}"))),
        }
        Ok(())
    }

    fn apply_positionals(&mut self, pos: &[String]) -> PResult<()> {
        if pos.is_empty() {
            return Ok(());
        }
        match pos[0].as_str() {
            "init" | "setup" => {
                if pos.len() > 1 {
                    return Err(unexpected(&pos[1]));
                }
                self.command = Some(if pos[0] == "init" {
                    Command::Init
                } else {
                    Command::Setup
                });
                Ok(())
            }
            "serve" => {
                if pos.len() < 2 {
                    return Err(missing("serve action (start|stop|restart|status)"));
                }
                if pos.len() > 2 {
                    return Err(unexpected(&pos[2]));
                }
                let action = match pos[1].as_str() {
                    "start" => ServeAction::Start,
                    "stop" => ServeAction::Stop,
                    "restart" => ServeAction::Restart,
                    "status" => ServeAction::Status,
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
            return Err(missing(
                "session command (new|continue|list|show|steer|queue|stop)",
            ));
        };
        let rest = &args[1..];
        let cmd = match action.as_str() {
            "new" => {
                if !rest.is_empty() {
                    self.prompt = Some(rest.join(" "));
                }
                SessionCommand::New
            }
            "continue" => {
                let id = rest.first().cloned();
                if rest.len() > 1 {
                    self.prompt = Some(rest[1..].join(" "));
                }
                SessionCommand::Continue { id }
            }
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
            model: self.model.clone(),
            session: self.session.clone(),
            continue_last: false,
            effort: self.effort.map(|e| e.as_str().to_string()),
            fast: self.fast,
            output_format: self.output_format.map(|f| f.as_str().to_string()),
        }
    }
}

fn enum_value<T>(raw: &str, flag: &str, want: &str, parse: fn(&str) -> Option<T>) -> PResult<T> {
    let msg = format!("invalid value '{raw}' for '{flag}' (expected {want})");
    parse(raw).ok_or(ParseError::Message(msg))
}

fn take_inline(v: Option<String>, argv: &[String], i: &mut usize, flag: &str) -> PResult<String> {
    match v {
        Some(value) => Ok(value),
        None => take_value(argv, i, flag),
    }
}

pub(super) fn validate_cli_conflicts(cli: &Cli) -> Result<(), String> {
    let serve_bad = matches!(cli.command, Some(Command::Serve { .. }))
        && (cli.prompt.is_some() || cli.prompt_file.is_some());
    let init_bad =
        matches!(cli.command, Some(Command::Init | Command::Setup)) && cli.prompt_file.is_some();
    let both_bad = cli.prompt.is_some() && cli.prompt_file.is_some();
    match (serve_bad, init_bad, both_bad) {
        (true, _, _) => Err("serve cannot be used with a prompt or --prompt-file".to_string()),
        (_, true, _) => Err("init/setup cannot be used with --prompt-file".to_string()),
        (_, _, true) => Err("cannot use both a prompt and --prompt-file".to_string()),
        _ => Ok(()),
    }
}
