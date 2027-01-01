use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::providers::{ModelConfig, ProviderConfig};

use crate::kernel::hooks::HookSpec;
use crate::kernel::mcp::McpServerConfig;
use crate::kernel::peer::{PeerLoadError, PeerTemplate};
use crate::kernel::subagent::Template;

/// Runtime prompt-cache retention (pi cacheRetention): env
/// PI_CACHE_RETENTION=long selects Long; None is only set by an
/// explicit option (compaction), never by config/env.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum CacheRetention {
    #[default]
    Short,
    Long,
    None,
}

impl CacheRetention {
    pub fn from_env_map(env: &BTreeMap<String, String>) -> Self {
        if env.get("PI_CACHE_RETENTION").map(String::as_str) == Some("long") {
            Self::Long
        } else {
            Self::Short
        }
    }
}

/// Resolved runtime configuration.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Working directory the session runs in.
    pub cwd: PathBuf,
    /// Active profile name (OIR-191): selects the config root
    /// `~/.oir/profile/<profile>` and is recorded on sessions.
    pub profile: String,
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
    pub cache_retention: CacheRetention,
    /// Per-kind media_read model overrides (`media_read` key): kind ->
    /// model id (today only `image`); empty = media_read uses the session
    /// model.
    pub media_read: BTreeMap<String, String>,
    /// Sub-agent spawning (`subagents` key; oi default `on`).
    pub subagents: Subagents,
    /// Max sub-agents running at once (`subagent_max_parallel`, default 20).
    pub subagent_max_parallel: u32,
    /// Loaded sub-agent templates from `<config dir>/agents/*.md`
    /// and `<cwd>/.oir/agents/*.md` (project wins on a name clash; no
    /// built-in template — empty hides the `agent_*` tools).
    pub subagent_templates: Arc<Vec<Template>>,
    /// Loaded peer templates (valid only; see `peer_errors`):
    /// `<config dir>/peers/*.md` plus `<cwd>/.oir/peers/*.md`
    /// (project wins). Empty = peer tools are not declared.
    pub peer_templates: Arc<Vec<PeerTemplate>>,
    /// Peer template files that failed strict parsing, collected at
    /// load time: listed by `oir peers`, excluded from the tools,
    /// and reported when named in `peer_prompt`. Never fatal.
    pub peer_errors: Arc<Vec<PeerLoadError>>,
    /// Max peers running at once (`peer_max_parallel`, default 10).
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
}

/// Whether the model may start sub-agents (oi `Subagents`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum Subagents {
    /// Spawn freely (bounded by the depth/parallel limits).
    #[default]
    On,
    /// Spawn only when the user explicitly asks for delegation.
    Explicit,
}

/// CLI flags that override configuration. Doubles as the daemon wire
/// shape (`RunOverrides`): same fields, `#[serde(default)]` for absent keys.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CliOverrides {
    /// `--profile` (launch only): config-root profile selection.
    pub profile: Option<String>,
    pub model: Option<String>,
    pub session: Option<String>,
    pub continue_last: bool,
    pub effort: Option<String>,
    pub fast: bool,
    pub output_format: Option<String>,
    pub interactive: bool,
}

/// Configuration loading error. File-related errors carry the offending path.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("failed to read config file {}: {source}", .path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid JSON in {}: {message}", .path.display())]
    InvalidJson { path: PathBuf, message: String },
    #[error("invalid config value for `{key}` in {}: expected {expected}", .path.display())]
    InvalidType {
        path: PathBuf,
        key: String,
        expected: &'static str,
    },
    #[error("invalid config value for `{key}` in {}: {message}", .path.display())]
    InvalidValue {
        path: PathBuf,
        key: String,
        message: String,
    },
}

impl ConfigError {
    /// An `InvalidType` error for `key` in the file at `path`.
    pub(super) fn invalid_type(
        path: &Path,
        key: impl Into<String>,
        expected: &'static str,
    ) -> Self {
        ConfigError::InvalidType {
            path: path.to_path_buf(),
            key: key.into(),
            expected,
        }
    }

    /// An `InvalidValue` error for `key` in the file at `path`.
    pub(super) fn invalid_value(
        path: &Path,
        key: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: key.into(),
            message: message.into(),
        }
    }
}
