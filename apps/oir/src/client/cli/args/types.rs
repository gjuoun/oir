#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum OutputFormat {
    #[default]
    Text,
    Json,
    #[strum(serialize = "stream-json")]
    StreamJson,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Non-interactive: generate a default config template (`oir init`).
    Init,
    /// Control the local daemon (start, stop, restart, status)
    Serve { action: ServeAction },
    /// Session lifecycle and control subcommands.
    Session(SessionCommand),
    /// List configured peer templates (`oir peers`).
    Peers,
    /// Open the embedded web UI (`oir ui`).
    Ui,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionCommand {
    List,
    Show { id: String },
    Steer { id: String, text: String },
    Queue { id: String, text: String },
    Stop { id: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServeAction {
    Start,
    Stop,
    Restart,
    Status,
    List,
}

use super::ParseError;

type PResult<T> = Result<T, ParseError>;

pub(super) fn unexpected(arg: &str) -> ParseError {
    ParseError::Message(format!("unexpected argument '{arg}' found"))
}

pub(super) fn missing(what: &str) -> ParseError {
    ParseError::Message(format!("missing required {what}"))
}

pub(super) fn take_value(argv: &[String], i: &mut usize, flag: &str) -> PResult<String> {
    if *i + 1 >= argv.len() {
        return Err(ParseError::Message(format!(
            "a value is required for '{flag}' but none was supplied"
        )));
    }
    *i += 1;
    Ok(argv[*i].clone())
}

/// Optional value for `--session`/`-s`: consume the next argv token as the
/// session id only when it does not look like another flag.
pub(super) fn take_optional_value(argv: &[String], i: &mut usize) -> Option<String> {
    let next = argv.get(*i + 1)?;
    if next.starts_with('-') && next != "-" {
        return None;
    }
    *i += 1;
    Some(argv[*i].clone())
}

pub(super) fn take_inline(
    v: Option<String>,
    argv: &[String],
    i: &mut usize,
    flag: &str,
) -> PResult<String> {
    match v {
        Some(value) => Ok(value),
        None => take_value(argv, i, flag),
    }
}

pub(super) fn enum_value<T>(
    raw: &str,
    flag: &str,
    want: &str,
    parse: fn(&str) -> Option<T>,
) -> PResult<T> {
    let msg = format!("invalid value '{raw}' for '{flag}' (expected {want})");
    parse(raw).ok_or(ParseError::Message(msg))
}
