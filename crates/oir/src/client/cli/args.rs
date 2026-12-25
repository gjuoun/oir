use std::path::PathBuf;

use clap::Parser;

use crate::kernel::config::CliOverrides;
use crate::kernel::types::PermissionMode;

/// --output-format values (oi shape).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum OutputFormat {
    #[default]
    Text,
    Json,
    StreamJson,
}

impl OutputFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            OutputFormat::Text => "text",
            OutputFormat::Json => "json",
            OutputFormat::StreamJson => "stream-json",
        }
    }
}

/// --effort values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Effort {
    Low,
    Medium,
    High,
    #[value(name = "xhigh")]
    XHigh,
    Max,
}

impl Effort {
    pub fn as_str(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::XHigh => "xhigh",
            Effort::Max => "max",
        }
    }
}

/// Top-level commands beside the default prompt/flags surface.
#[derive(Debug, Clone, PartialEq, Eq, clap::Subcommand)]
pub enum Command {
    /// Control the local daemon (start, stop, restart, status)
    Serve {
        #[command(subcommand)]
        action: ServeAction,
    },
}

/// Actions for `oir serve`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::Subcommand)]
pub enum ServeAction {
    /// Spawn the daemon (reports the running one if already up)
    Start,
    /// Gracefully stop the daemon (flushes stores, waits for the socket to go)
    Stop,
    /// Stop then start the daemon
    Restart,
    /// Show daemon running state, pid, socket path and version
    Status,
}

/// Command-line flags parsed by clap.
#[derive(Debug, Parser)]
#[command(
    name = "oir",
    version,
    about = "oir — a Rust-native coding agent runtime"
)]
#[allow(clippy::struct_excessive_bools)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// Run one prompt non-interactively and exit
    #[arg(short = 'p', long = "print", value_name = "PROMPT")]
    pub prompt: Option<String>,

    /// Model id (must name a configured model; overrides config model)
    #[arg(short = 'm', long = "model", value_name = "MODEL")]
    pub model: Option<String>,

    /// Session id to resume or create
    #[arg(short = 's', long = "session", value_name = "ID")]
    pub session: Option<String>,

    /// Continue the most recent session
    #[arg(short = 'c', long = "continue")]
    pub continue_last: bool,

    /// Deny writes, shell and MCP tools
    #[arg(long = "read-only", conflicts_with_all = ["yes", "yolo"])]
    pub read_only: bool,

    /// Auto-approve safe actions (permission mode auto)
    #[arg(short = 'y', long = "yes", conflicts_with_all = ["read_only", "yolo"])]
    pub yes: bool,

    /// Approve every tool call (permission mode yolo)
    #[arg(long = "yolo", conflicts_with_all = ["read_only", "yes"])]
    pub yolo: bool,

    /// Read the prompt from a file ('-' reads stdin); cannot be used with -p
    #[arg(long = "prompt-file", value_name = "PATH")]
    pub prompt_file: Option<PathBuf>,

    /// Output format: text, json, or stream-json
    #[arg(long = "output-format", value_enum, value_name = "FORMAT")]
    pub output_format: Option<OutputFormat>,

    /// Attach a text file (repeatable)
    #[arg(long = "file", value_name = "FILE")]
    pub file: Vec<PathBuf>,

    /// Do not persist the session (in-memory store)
    #[arg(long = "no-save")]
    pub no_save: bool,

    /// Reasoning effort: low, medium, high, xhigh, or max
    #[arg(long = "effort", value_enum, value_name = "EFFORT")]
    pub effort: Option<Effort>,

    /// Fast mode
    #[arg(long = "fast")]
    pub fast: bool,
}

/// Cross-flag conflicts clap cannot phrase the oi way; checked in run().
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

impl Cli {
    pub(super) fn overrides(&self) -> CliOverrides {
        let mode = if self.yolo {
            Some(PermissionMode::Yolo)
        } else if self.yes {
            Some(PermissionMode::Auto)
        } else if self.read_only {
            Some(PermissionMode::ReadOnly)
        } else {
            None
        };
        CliOverrides {
            model: self.model.clone(),
            session: self.session.clone(),
            continue_last: self.continue_last,
            mode,
            effort: self.effort.map(|e| e.as_str().to_string()),
            fast: self.fast,
            no_save: self.no_save,
            output_format: self.output_format.map(|f| f.as_str().to_string()),
        }
    }
}
