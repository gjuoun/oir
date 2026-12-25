---

title: MCP
description: stdio/HTTP transport、config.json 的 mcp 键配置、mcp__ 工具命名与 prompts。
order: 8
section: capabilities
---

# MCP

oir 内置 MCP 客户端：启动时连接配置的 server，把它们的工具并入本次会话的工具面。

## 配置

server 定义来自 `config.json` 的 `mcp` 键，两层累加（用户层在前，项目层在后）：

1. `<config dir>/config.json` 的 `mcp` 键
2. `<cwd>/.oir/config.json` 的 `mcp` 键

该键的值是 JSON 对象，顶层为 `servers`（也接受 `mcpServers`）；server 名只能使用 `[A-Za-z0-9-]`。每个 server 二选一：

| transport       | 字段                     | 说明                                                      |
| --------------- | ------------------------ | --------------------------------------------------------- |
| stdio           | `command`、`args`、`env` | 启动子进程，stdin/stdout 走 JSON-RPC。                    |
| streamable HTTP | `url`、`headers`         | 直接向 URL 发请求；旧式 HTTP+SSE（`type: "sse"`）不支持。 |

## 工具

- MCP server 的工具以 `mcp__<server>__<tool>` 命名暴露；调用时按远端工具过权限 gate。
- MCP prompts 目前只有内部查询接口，尚未提供面向模型的工具（partial）。
- 连接成功后在启动时固定工具目录快照；连接失败的 server 在 stderr 打一行 warning 并跳过。未连接的 server 不会贡献工具，未知 `mcp__` 名称返回带可用名称列表的错误。

## 相关配置

`mcp` 键属于 [配置](/zh/docs/configuration/) 的单文件 `config.json`；工具分发与 gate 见 [权限](/zh/docs/permissions/)。
