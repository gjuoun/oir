//! 权限规则：持久化的 allow / ask / deny 列表，细化 permission mode。
//!
//! 配置中的 `permissions` 形如：
//!
//! ```json
//! {
//!   "allow": ["bash(git status *)", "edit(src/**)", "web_fetch(domain:docs.rs)", "mcp__github__*"],
//!   "ask":   ["bash(git push *)"],
//!   "deny":  ["read(.env)", "bash(rm -rf *)"]
//! }
//! ```
//!
//! 规则写作 `tool` 或 `tool(spec)`；tool 部分可以使用 `*` 通配。
//!
//! * bash：`spec` 是命令模式，`*` 匹配任意字符；以 ` *` 结尾的模式也匹配裸前缀
//!   （例如 `git status *` 匹配 `git status`）。复合命令（`&&`、`||`、`;`、`|`、换行）
//!   会被拆分：allow 规则必须覆盖每一段才生效，任一段命中 deny 则整条命令被拒。含命令替换
//!   （`$(...)`、反引号、`<(...)`）的命令不会被 allow 规则放行，但仍可被 deny。
//! * read / write / edit：`spec` 是路径 glob，相对路径按
//!   cwd 展开，也接受绝对路径与 `~/`。`edit(...)` 同时覆盖 write/edit。路径 glob
//!   使用 `literal_separator(true)`，因此 `*` 不跨
//!   `/`；已知差异是 `edit(src/**)` 不匹配 `src` 目录本身（与 oi 的 glob 实现不同）。
//! * web_fetch：`domain:example.com`（含子域）。
//! * 其他工具：直接写工具名。
//!
//! 判定顺序为 deny > ask > allow > permission mode。规则不会放宽 read-only 模式，
//! 也不会越过 OS sandbox 或写根。

mod decide;
mod parse;
mod shell;
mod suggest;
#[cfg(test)]
mod tests;
mod types;

pub use decide::absolutize;
pub use parse::{command_matches, has_file_redirect, has_substitution, parse, split_command};
pub use shell::{broad_shell, command_prefix};
pub use suggest::suggest;
pub use types::{Call, Effect, Kind, ParseError, Rule, Rules};
