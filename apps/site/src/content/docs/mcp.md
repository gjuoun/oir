---

title: MCP
description: stdio、streamable HTTP 与 legacy HTTP+SSE 三种 transport、config.json 的 mcp 键配置、mcp__ 工具命名与 prompts。
order: 6
section: capabilities
---

# MCP

oir 内置 MCP 客户端：会话启动时连接配置的 server，把它们的工具并入本次会话的工具面。

## 配置

server 定义来自配置的 `mcp` 键，用户层与项目层的 server 累加。`type` 选择 transport：`stdio`（本地子进程）、`http`（streamable HTTP）或 `sse`（legacy HTTP+SSE）。

```json
{
  "mcp": {
    "servers": {
      "local": {
        "type": "stdio",
        "command": "npx",
        "args": ["-y", "@modelcontextprotocol/server-filesystem", "/tmp"],
        "env": { "LOG_LEVEL": "info", "API_KEY": "${MY_API_KEY}" }
      },
      "remote": {
        "type": "http",
        "url": "https://mcp.example.com/mcp",
        "headers": { "Authorization": "Bearer ${MCP_TOKEN}" }
      }
    }
  }
}
```

每种 transport 的字段规则，以及 `env` / `headers` 的取值与错误情况，见 [配置指南](/zh/docs/configuration/)：字符串值按字面量、变量插值 `"${NAME}"` 或 `!command` 三段规则解析，对象形式的值已删除。

## 工具

- MCP server 的工具以 `mcp__<server>__<tool>` 命名暴露，在 codemode 脚本里用 `tools.mcp__<server>__<tool>({ ... })` 调用。
- 调用直接分发，没有权限 gate。
- MCP prompts 目前只有内部查询接口，尚未提供面向模型的工具（partial）。
- 超时、协议版本与结果截断规则见 [工作原理](/zh/docs/architecture/)。

## 相关配置

`mcp` 键属于 [配置指南](/zh/docs/configuration/) 中的 `config.json`；配置位置与层见 [配置目录与 Schema](/zh/docs/config-location/)。
