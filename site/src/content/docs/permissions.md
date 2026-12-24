---

title: 权限
description: 权限模式 ask / auto / yolo / read-only、allow/ask/deny 规则、shell 复合命令、write_roots 与路径保护。
order: 12
section: config
---

# 权限

所有工具调用在分发前经过唯一的权限决策点 `crates/oir/src/kernel/gate/check.rs`：硬限制 → 规则（`deny > ask > allow`）→ 权限模式。

## 权限模式

| 模式        | 读                       | 写                                                              | shell / MCP                            |
| ----------- | ------------------------ | --------------------------------------------------------------- | -------------------------------------- |
| `ask`       | 自动允许，但仍受规则约束 | 需询问（headless 直接返回错误 tool_result）                     | 需询问                                 |
| `auto`      | 自动允许                 | 写根内且非 protected 路径自动允许；写根外或 protected 需 Review | 返回 Review（无 reviewer，按错误处理） |
| `yolo`      | 放行                     | 放行（硬限制与 deny 规则仍生效）                                | 放行（硬限制与 deny 规则仍生效）       |
| `read-only` | 允许                     | 一律拒绝                                                        | 一律拒绝                               |

headless 没有 prompter / reviewer，Ask 与 Review 都变成带原因的错误 tool_result。

## 规则写法

`permissions` 是含 `allow` / `ask` / `deny` 三个列表的对象，规则写作 `tool` 或 `tool(spec)`（`crates/oir/src/kernel/rules/mod.rs`）：

- `tool` 可用 `*` 通配（如 `mcp__github__*`）。
- 路径工具 `read` / `write` / `edit`：`spec` 是相对 cwd 展开的 globset 模式（支持绝对路径与 `~/`）；`*` 不跨 `/`。
- `bash`：`spec` 是命令模式，`*` 匹配任意字符，尾部 ` *` 也匹配裸前缀；复合命令（`&&`、`||`、`;`、`|`、换行）拆成逐段检查，allow 必须覆盖每一段，任一段命中 deny 则整条拒绝；含命令替换（`$(...)`、反引号、`<(...)`）的命令不会被 allow 放行（但仍可被 deny）。
- `web_fetch`：`domain:host`（含子域）；其他工具直接写工具名。
- 判定顺序 `deny > ask > allow`，高于权限模式的默认决策；规则不会放宽 read-only 模式的硬限制。Auto 模式会忽略过宽的 shell allow 规则（`decide_reviewed`）。

## 路径保护与写根

- **write_roots**：写根默认只有 cwd；配置键 `write_roots` 追加目录（相对根按 cwd 解析）。写根外的写按权限模式决策（auto 下需 Review）。
- **规范化路径**：路径先展开 `~/`、相对 cwd，解析最长存在前缀的 realpath 后再比较，防止符号链接与 `..` 逃逸。
- **sensitive**：`~/.ssh`、`~/.aws`、`~/.gnupg`、`~/.config/gh`、`~/.docker`、`~/.kube`、`~/.password-store`、`~/.local/share/keyrings`，以及 `id_rsa` / `id_ed25519` 与私钥 `.pem` 文件：读写都拒绝，yolo 也不能绕过。
- **protected**：`.git` 路径、`~/.config/oi`、`~/.config/fish` 以及 `~/.bashrc`、`~/.zshrc`、`~/.gitconfig` 等 shell / git 配置文件：auto 模式下即使位于写根内也要 Review。

## 快捷 flags

- `--read-only`：只读模式，与 `-y` / `--yolo` 互斥。
- `-y, --yes`：auto 模式（审批与 auto reviewer 未实现，Review 按拒绝处理），与 `--read-only` / `--yolo` 互斥。
- `--yolo`：yolo 模式，跳过审批，但硬限制与 deny 规则仍然生效；与 `--read-only` / `-y` 互斥。

权限相关的配置键与合并顺序见 [配置指南](/docs/configuration/)，flag 全表见 [CLI 参考](/docs/cli/)。
