use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use super::providers::{ModelConfig, ProviderConfig};

use crate::kernel::hooks::HookSpec;
use crate::kernel::mcp::McpServerConfig;
use crate::kernel::types::PermissionMode;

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

/// Skill discovery settings (`skills` key; oi SkillsConfig).
#[derive(Debug, Clone, PartialEq)]
pub struct SkillsConfig {
    /// Scan shared `.agents/skills` roots. Untrusted project config may
    /// disable this but cannot re-enable it after a trusted layer disabled it.
    pub shared_roots: bool,
    /// Skill names to suppress across all roots; accumulates across layers.
    pub exclude: Vec<String>,
    /// Additional skill root directories, scanned after the built-in roots.
    pub roots: Vec<SkillRoot>,
}

impl Default for SkillsConfig {
    fn default() -> Self {
        SkillsConfig {
            shared_roots: true,
            exclude: Vec::new(),
            roots: Vec::new(),
        }
    }
}

impl SkillsConfig {
    pub fn is_excluded(&self, name: &str) -> bool {
        self.exclude.iter().any(|x| x == name)
    }
}

/// One configured skill root directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRoot {
    pub path: String,
    /// From a trusted user layer; untrusted project roots are confined to cwd.
    pub trusted: bool,
}

/// Resolved runtime configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Working directory the session runs in.
    pub cwd: PathBuf,
    /// Model id, if configured.
    pub model: Option<String>,
    /// SQLite store path.
    pub db: PathBuf,
    /// Permission mode.
    pub mode: PermissionMode,
    /// Session id, if pinned.
    pub session: Option<String>,
    /// Continue the most recent session.
    pub continue_last: bool,
    pub max_steps: u32,
    pub max_tokens: u32,
    pub bash_timeout_ms: u32,
    pub write_roots: Vec<PathBuf>,
    pub effort: String,
    pub fast: bool,
    pub no_save: bool,
    pub output_format: String,
    /// Configured providers (providers key), merged key-by-key across layers.
    pub providers: BTreeMap<String, ProviderConfig>,
    /// Configured models (models key), merged key-by-key across layers.
    pub models: BTreeMap<String, ModelConfig>,
    pub prompt_cache: PromptCache,
    /// Sub-agent spawning (`subagents` key; oi default `on`).
    pub subagents: Subagents,
    /// Max sub-agents running at once (`subagent_max_parallel`, default 20).
    pub subagent_max_parallel: u32,
    /// Max sub-agent nesting depth (`subagent_max_depth`, default 1).
    pub subagent_max_depth: u8,
    /// MCP servers from the config.json mcp key (user layer, then project).
    pub mcp_servers: Vec<McpServerConfig>,
    /// Shell lifecycle hooks (`hooks` key), accumulated across layers.
    pub hooks: Vec<HookSpec>,
    /// Skill discovery settings (`skills` key).
    pub skills: SkillsConfig,
    /// Text appended verbatim to the root session's system prompt
    /// (`append_system_prompt` inline or `append_system_prompt_file`
    /// content); None = nothing appended. Never passed to subagents.
    pub append_system_prompt: Option<String>,
}

/// Whether the model may start sub-agents (oi `Subagents`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Subagents {
    /// Spawn freely (bounded by the depth/parallel limits).
    #[default]
    On,
    /// Spawn only when the user explicitly asks for delegation.
    Explicit,
    /// Never spawn; the `agent` tool is hidden.
    Off,
}

impl Subagents {
    pub fn parse(s: &str) -> Option<Subagents> {
        match s {
            "on" => Some(Subagents::On),
            "explicit" => Some(Subagents::Explicit),
            "off" => Some(Subagents::Off),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Subagents::On => "on",
            Subagents::Explicit => "explicit",
            Subagents::Off => "off",
        }
    }
}

/// CLI flags that override configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliOverrides {
    pub model: Option<String>,
    pub session: Option<String>,
    pub continue_last: bool,
    pub mode: Option<PermissionMode>,
    pub effort: Option<String>,
    pub fast: bool,
    pub no_save: bool,
    pub output_format: Option<String>,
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
