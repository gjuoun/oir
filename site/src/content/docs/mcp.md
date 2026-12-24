---

title: MCP
description: stdio/HTTP transport、mcp.json 配置、mcp__ 工具命名、resources 与 prompts。
order: 8
section: capabilities
---

# MCP

oir 内置 MCP 客户端：启动时连接配置的 server，把它们的工具并入本次会话的工具面。

## 配置

server 定义来自两个文件，项目配置追加在用户配置之后（`crates/oir/src/kernel/config/load.rs`）：

1. `<config dir>/mcp.json`
2. `<cwd>/.oir/mcp.json`

文件是 JSON 对象，顶层键为 `servers`（也接受 `mcpServers`）；server 名只能使用 `[A-Za-z0-9-]`。每个 server 二选一（`crates/oir/src/kernel/mcp/config.rs`）：

| transport       | 字段                     | 说明                                                      |
| --------------- | ------------------------ | --------------------------------------------------------- |
| stdio           | `command`、`args`、`env` | 启动子进程，stdin/stdout 走 JSON-RPC。                    |
| streamable HTTP | `url`、`headers`         | 直接向 URL 发请求；旧式 HTTP+SSE（`type: "sse"`）不支持。 |

## 工具与资源

- MCP server 的工具以 `mcp__<server>__<tool>` 命名暴露；调用时按 `ToolClass::Remote` 过权限 gate。
- 资源工具：`list_mcp_resources`（`server` 可选，默认列出所有声明 resources 能力的 server）与 `read_mcp_resource`（`server` 与 `uri` 必填）；两者按 `ToolClass::Meta` 过 gate。
- MCP prompts 只有 supervisor API（`list_prompts` / `get_prompt`），当前没有面向模型的工具（partial）。
- 连接成功后在启动时固定工具 catalog 快照（`crates/oir/src/kernel/mcp/supervisor.rs`）；连接失败的 server 在 stderr 打一行 warning 并跳过。未连接的 server 不会贡献工具，未知 `mcp__` 名称返回带可用名称列表的错误。

## 相关配置

`mcp.json` 属于 [配置](/docs/configuration/) 的 6 个配置文件之一；工具分发与 gate 见 [权限](/docs/permissions/)。
