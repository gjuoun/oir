use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use super::providers::{ModelConfig, ProviderConfig};

use crate::kernel::hooks::HookSpec;
use crate::kernel::mcp::McpServerConfig;
use crate::kernel::peer::{PeerLoadError, PeerTemplate};
use crate::kernel::subagent::Template;

/// Prompt-cache retention (oi PromptCache).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PromptCache {
    #[default]
    FiveMinutes,
    OneHour,
    Off,
}

impl PromptCache {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "5m" => Some(Self::FiveMinutes),
            "1h" => Some(Self::OneHour),
            "off" => Some(Self::Off),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FiveMinutes => "5m",
            Self::OneHour => "1h",
            Self::Off => "off",
        }
    }
}

/// Resolved runtime configuration.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Working directory the session runs in.
    pub cwd: PathBuf,
    /// Model id, if configured.
    pub model: Option<String>,
    /// SQLite store path.
    pub db: PathBuf,
    /// Session id, if pinned.
    pub session: Option<String>,
    /// Continue the most recent session.
    pub continue_last: bool,
    pub max_tokens: u32,
    pub effort: String,
    pub fast: bool,
    /// Interactive (REPL) rendering: the daemon forwards tool calls.
    pub interactive: bool,
    pub output_format: String,
    /// Configured providers (providers key), merged key-by-key across layers.
    pub providers: BTreeMap<String, ProviderConfig>,
    /// Configured models (models key), merged key-by-key across layers.
    pub models: BTreeMap<String, ModelConfig>,
    pub prompt_cache: PromptCache,
    /// Per-kind media_read model overrides (`media_read` key): kind ->
    /// model id (today only `image`); empty = media_read uses the session
    /// model.
    pub media_read: BTreeMap<String, String>,
    /// Sub-agent spawning (`subagents` key; oi default `on`).
    pub subagents: Subagents,
    /// Max sub-agents running at once (`subagent_max_parallel`, default 20).
    pub subagent_max_parallel: u32,
    /// Max sub-agent nesting depth (`subagent_max_depth`, default 1).
    pub subagent_max_depth: u8,
    /// Loaded sub-agent templates: built-in `worker` (always present;
    /// subagents cannot be disabled) plus `<config dir>/agents/*.md`
    /// and `<cwd>/.oir/agents/*.md` (project wins on a name clash).
    pub subagent_templates: Arc<Vec<Template>>,
    /// Loaded peer templates (valid only; see `peer_errors`):
    /// `<config dir>/peers/*.md` plus `<cwd>/.oir/peers/*.md`
    /// (project wins). Empty = peer tools are not declared.
    pub peer_templates: Arc<Vec<PeerTemplate>>,
    /// Peer template files that failed strict parsing, collected at
    /// load time: listed by `oir peers`, excluded from the tools,
    /// and reported when named in `peer_prompt`. Never fatal.
    pub peer_errors: Arc<Vec<PeerLoadError>>,
    /// Max peers running at once (`peer_max_parallel`, default 4).
    /// Independent of `subagent_max_parallel`.
    pub peer_max_parallel: u32,
    /// MCP servers from the config.json mcp key (user layer, then project).
    pub mcp_servers: Vec<McpServerConfig>,
    /// Shell lifecycle hooks (`hooks` key), accumulated across layers.
    pub hooks: Vec<HookSpec>,
    /// Text appended verbatim to the root session's system prompt
    /// (`append_system_prompt` inline or `append_system_prompt_file`
    /// content); None = nothing appended. Never passed to subagents.
    pub append_system_prompt: Option<String>,
    /// Experimental (`experimental_layerfs`, default false): render the
    /// root-only `<layerfs>` system prompt section (pointer + workflow when
    /// layerfs is installed, install hint otherwise).
    pub experimental_layerfs: bool,
}

/// Whether the model may start sub-agents (oi `Subagents`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Subagents {
    /// Spawn freely (bounded by the depth/parallel limits).
    #[default]
    On,
    /// Spawn only when the user explicitly asks for delegation.
    Explicit,
}

impl Subagents {
    pub fn parse(s: &str) -> Option<Subagents> {
        match s {
            "on" => Some(Subagents::On),
            "explicit" => Some(Subagents::Explicit),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Subagents::On => "on",
            Subagents::Explicit => "explicit",
        }
    }
}

/// CLI flags that override configuration.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliOverrides {
    pub model: Option<String>,
    pub session: Option<String>,
    pub continue_last: bool,
    pub effort: Option<String>,
    pub fast: bool,
    pub output_format: Option<String>,
    pub interactive: bool,
    pub host: Option<String>,
}

/// Configuration loading error. File-related errors carry the offending path.
#[derive(Debug)]
pub enum ConfigError {
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    InvalidJson {
        path: PathBuf,
        message: String,
    },
    InvalidType {
        path: PathBuf,
        key: String,
        expected: &'static str,
    },
    InvalidValue {
        path: PathBuf,
        key: String,
        message: String,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Read { path, source } => {
                write!(f, "failed to read config file {}: {source}", path.display())
            }
            ConfigError::InvalidJson { path, message } => {
                write!(f, "invalid JSON in {}: {message}", path.display())
            }
            ConfigError::InvalidType {
                path,
                key,
                expected,
            } => write!(
                f,
                "invalid config value for `{key}` in {}: expected {expected}",
                path.display()
            ),
            ConfigError::InvalidValue { path, key, message } => write!(
                f,
                "invalid config value for `{key}` in {}: {message}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ConfigError::Read { source, .. } => Some(source),
            _ => None,
        }
    }
}
