//! 能力门（capability gate）：每次工具调用在真正执行前的唯一权限决策点。
//!
//! 公开 API：
//!
//! * `GateCtx { cwd, home, mode, rules, write_roots }` 与 `GateCtx::new(cwd, mode)`：
//!   构造调用上下文；写根默认是 cwd，home 读取 `$HOME`（缺失时退化为 cwd）。
//! * `check(ctx, class, name, input) -> Verdict`：按“硬限制 → 规则（deny > ask > allow）
//!   → 权限模式”产出 allow / ask / deny / review。
//! * `by_mode`、`is_protected`、`is_sensitive`、`canonical_path`、`has_path_prefix`：
//!   模式和路径判断的公共辅助函数。
//!
//! wave 2 调用方式：`dispatch` 在每次工具执行前同步调用
//! `check(&ctx, class, name, &input)`；当 verdict 为 `Decision::Ask` 时把 `summary` 与
//! `suggest` 交给审批 UI。`Decision::Review` 是 M2 reviewer 的接口：M1 没有消费者，
//! 因此 dispatch 遇到 Review 时必须按 Ask 处理（直到 M2 reviewer 落地），auto 模式
//! 不会静默放行高风险调用。
//!
//! 路径比较一律先走 `canonical_path`（展开 `~/`、相对 cwd、解析最长存在前缀的
//! symlink），避免 `ln -s /etc x; write x/passwd` 逃逸写根。M1 不实现 OS sandbox、
//! bash `write_paths` 额外写根或 reviewer；这些属于后续卡。

mod check;
mod ctx;
mod paths;
#[cfg(test)]
mod tests;

pub use check::check;
pub use ctx::{GateCtx, by_mode};
pub use paths::{canonical_path, has_path_prefix, is_protected, is_sensitive};
