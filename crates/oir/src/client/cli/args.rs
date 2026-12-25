use std::path::PathBuf;

use crate::kernel::config::CliOverrides;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutputFormat {
    #[default]
    Text,
    Json,
    StreamJson,
}

impl OutputFormat {
    const NAMES: [&'static str; 3] = ["text", "json", "stream-json"];

    pub fn as_str(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    pub fn parse(s: &str) -> Option<OutputFormat> {
        Self::NAMES
            .iter()
            .position(|name| *name == s)
            .map(|i| [Self::Text, Self::Json, Self::StreamJson][i])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effort {
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

impl Effort {
    const NAMES: [&'static str; 5] = ["low", "medium", "high", "xhigh", "max"];

    pub fn as_str(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    pub fn parse(s: &str) -> Option<Effort> {
        Self::NAMES
            .iter()
            .position(|name| *name == s)
            .map(|i| [Self::Low, Self::Medium, Self::High, Self::XHigh, Self::Max][i])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Control the local daemon (start, stop, restart, status)
    Serve { action: ServeAction },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServeAction {
    Start,
    Stop,
    Restart,
    Status,
}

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
    "oir \u{2014} a Rust-native coding agent runtime\n\nUsage: oir [OPTIONS] [COMMAND]\n\nCommands:\n  serve  Control the local daemon (start|stop|restart|status)\n\nOptions:\n  -p, --print <PROMPT>          Run one prompt non-interactively and exit\n  -m, --model <MODEL>           Model id (must name a configured model)\n  -s, --session <ID>            Session id to resume or create\n  -c, --continue                Continue the most recent session\n      --prompt-file <PATH>      Read the prompt from a file (- reads stdin)\n      --output-format <FORMAT>  text, json, or stream-json\n      --file <FILE>             Attach a text file (repeatable)\n      --no-save                 Do not persist the session (in-memory store)\n      --effort <EFFORT>         low, medium, high, xhigh, or max\n      --fast                    Fast mode\n  -h, --help                    Print help\n  -v, --version                 Print version\n".to_owned()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Cli {
    pub command: Option<Command>,
    pub prompt: Option<String>,
    pub model: Option<String>,
    pub session: Option<String>,
    pub continue_last: bool,
    pub prompt_file: Option<PathBuf>,
    pub output_format: Option<OutputFormat>,
    pub file: Vec<PathBuf>,
    pub no_save: bool,
    pub effort: Option<Effort>,
    pub fast: bool,
}

fn unexpected(arg: &str) -> ParseError {
    ParseError::Message(format!("unexpected argument '{arg}' found"))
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
    /// Parses argv (first item is the program name).
    pub fn try_parse_from(items: impl IntoIterator<Item = impl AsRef<str>>) -> PResult<Cli> {
        let argv: Vec<String> = items
            .into_iter()
            .map(|arg| arg.as_ref().to_owned())
            .collect();
        let mut cli = Cli::default();
        let mut i = 1usize;
        while i < argv.len() {
            let arg = argv[i].clone();
            if arg == "serve" {
                if cli.command.is_some() {
                    return Err(unexpected(&arg));
                }
                let action = take_value(&argv, &mut i, "serve <ACTION>")?;
                let parsed = match action.as_str() {
                    "start" => ServeAction::Start,
                    "stop" => ServeAction::Stop,
                    "restart" => ServeAction::Restart,
                    "status" => ServeAction::Status,
                    other => return Err(unexpected(other)),
                };
                cli.command = Some(Command::Serve { action: parsed });
            } else if arg == "--" {
                if i + 1 < argv.len() {
                    return Err(unexpected(&argv[i + 1]));
                }
            } else if let Some(long) = arg.strip_prefix("--") {
                let (name, inline) = match long.split_once('=') {
                    Some((name, value)) => (name, Some(value.to_owned())),
                    None => (long, None),
                };
                cli.set_long(name, inline, &argv, &mut i)?;
            } else if arg.starts_with('-') && arg.len() > 1 {
                cli.set_shorts(&arg, &argv, &mut i)?;
            } else {
                return Err(unexpected(&arg));
            }
            i += 1;
        }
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
            "print" => self.prompt = Some(take_inline(inline, argv, i, "--print")?),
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
            "file" => {
                let path = PathBuf::from(take_inline(inline, argv, i, "--file")?);
                self.file.push(path);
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
            "continue" => self.continue_last = true,
            "no-save" => self.no_save = true,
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
                'c' => {
                    self.continue_last = true;
                    pos += 1;
                }
                'h' => return Err(ParseError::Help),
                'v' => return Err(ParseError::Version),
                ch @ ('p' | 'm' | 's') => {
                    let rest: String = chars[pos + 1..].iter().collect();
                    let value = if let Some(stripped) = rest.strip_prefix('=') {
                        stripped.to_owned()
                    } else if !rest.is_empty() {
                        rest
                    } else {
                        take_value(argv, i, &format!("-{ch}"))?
                    };
                    match ch {
                        'p' => self.prompt = Some(value),
                        'm' => self.model = Some(value),
                        _ => self.session = Some(value),
                    }
                    return Ok(());
                }
                other => return Err(unexpected(&format!("-{other}"))),
            }
        }
        Ok(())
    }

    pub(super) fn overrides(&self) -> CliOverrides {
        CliOverrides {
            model: self.model.clone(),
            session: self.session.clone(),
            continue_last: self.continue_last,
            effort: self.effort.map(|e| e.as_str().to_string()),
            fast: self.fast,
            no_save: self.no_save,
            output_format: self.output_format.map(|f| f.as_str().to_string()),
        }
    }
}

fn enum_value<T>(raw: &str, flag: &str, want: &str, parse: fn(&str) -> Option<T>) -> PResult<T> {
    parse(raw).ok_or_else(|| {
        ParseError::Message(format!(
            "invalid value '{raw}' for '{flag}' (expected {want})"
        ))
    })
}

fn take_inline(v: Option<String>, argv: &[String], i: &mut usize, flag: &str) -> PResult<String> {
    match v {
        Some(value) => Ok(value),
        None => take_value(argv, i, flag),
    }
}

pub(super) fn validate_cli_conflicts(cli: &Cli) -> Result<(), String> {
    if cli.command.is_some() && (cli.prompt.is_some() || cli.prompt_file.is_some()) {
        return Err("serve cannot be used with -p or --prompt-file".to_string());
    }
    if cli.prompt.is_some() && cli.prompt_file.is_some() {
        return Err("cannot use both -p and --prompt-file".to_string());
    }
    if cli.no_save && cli.continue_last {
        return Err("--no-save cannot be used with --continue (-c)".to_string());
    }
    if cli.no_save && cli.session.is_some() {
        return Err("--no-save cannot be used with --session (-s)".to_string());
    }
    if !cli.file.is_empty() && cli.prompt.is_none() && cli.prompt_file.is_none() {
        return Err("--file needs a prompt (-p or --prompt-file)".to_string());
    }
    Ok(())
}
