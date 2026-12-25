---

title: 权限
description: 权限模式 ask / auto / yolo / read-only、allow/ask/deny 规则、shell 复合命令、write_roots 与路径保护。
order: 12
section: config
---

# 权限

所有工具调用在分发前经过唯一的权限决策点：硬限制 → 规则（`deny > ask > allow`）→ 权限模式。

## 权限模式

| 模式        | 读                       | 写                                                     | shell / MCP                              |
| ----------- | ------------------------ | ------------------------------------------------------ | ---------------------------------------- |
| `ask`       | 自动允许，但仍受规则约束 | 拒绝（无交互确认，返回错误 tool result）               | 拒绝（无交互确认，返回错误 tool result） |
| `auto`      | 自动允许                 | 写根内且非 protected 路径放行；写根外或 protected 拒绝 | 拒绝（Review，无 reviewer）              |
| `yolo`      | 放行                     | 放行（硬限制与 deny 规则仍生效）                       | 放行（硬限制与 deny 规则仍生效）         |
| `read-only` | 允许                     | 一律拒绝                                               | 一律拒绝                                 |

**oir 只有打印模式（`-p`），没有交互审批和 auto reviewer。** Ask 与 Review 都不会停下来询问用户，而是直接返回带原因的错误工具结果，例如 `tool call blocked by the permission gate (ask): write out.txt`。

## 规则写法

`permissions` 是含 `allow` / `ask` / `deny` 三个列表的对象，规则写作 `tool` 或 `tool(spec)`：

- `tool` 可用 `*` 通配（如 `mcp__github__*`）。
- 路径工具 `read` / `write` / `edit`：`spec` 是相对 cwd 展开的 glob 模式（支持绝对路径与 `~/`）；`*` 不跨 `/`。
- `bash`：`spec` 是命令模式，`*` 匹配任意字符，尾部 ` *` 也匹配裸前缀；复合命令（`&&`、`||`、`;`、`|`、换行）拆成逐段检查，allow 必须覆盖每一段，任一段命中 deny 则整条拒绝；含命令替换（`$(...)`、反引号、`<(...)`）的命令不会被 allow 放行（但仍可被 deny）。
- `web_fetch`：`domain:host`（含子域）；该工具未实现（M2 dropped），权限 gate 只保留规则名；其他工具直接写工具名。
- 判定顺序 `deny > ask > allow`，高于权限模式的默认决策；规则不会放宽 read-only 模式的硬限制。Auto 模式会忽略过宽的 shell allow 规则。

## 路径保护与写根

- **write_roots**：写根默认只有 cwd；配置键 `write_roots` 追加目录（相对根按 cwd 解析）。写根外的写按权限模式决策（auto 下同样是 Review 拒绝）。
- **规范化路径**：路径先展开 `~/`、相对 cwd，解析最长存在前缀的 realpath 后再比较，防止符号链接与 `..` 逃逸。
- **sensitive**：`~/.ssh`、`~/.aws`、`~/.gnupg`、`~/.config/gh`、`~/.docker`、`~/.kube`、`~/.password-store`、`~/.local/share/keyrings`，以及 `id_rsa` / `id_ed25519` 与私钥 `.pem` 文件：读写都拒绝，yolo 也不能绕过。
- **protected**：`.git` / `.oi` / `.oir` 路径组件、`~/.config/oi`、`~/.config/oir`、`~/.config/fish`、`OIR_CONFIG_DIR` 指向的配置目录，以及 `~/.bashrc`、`~/.zshrc`、`~/.gitconfig` 等 shell / git 配置文件：auto 模式下即使位于写根内也 Review（按错误工具结果拒绝，无 reviewer）。

## 快捷 flags

- `--read-only`：只读模式，拒绝写、shell 与 MCP；与 `-y` / `--yolo` 互斥。
- `-y, --yes`：auto 模式（不是交互审批：写根内且非 protected 的写放行，写根外、protected、shell 与 MCP 返回 Review 错误）；与 `--read-only` / `--yolo` 互斥。
- `--yolo`：yolo 模式，放行写、shell 与 MCP，但硬限制（sensitive 路径等）与 deny 规则仍然生效；与 `--read-only` / `-y` 互斥。

权限相关的配置键与合并顺序见 [配置指南](/zh/docs/configuration/)，flag 全表见 [CLI 参考](/zh/docs/cli/)。
