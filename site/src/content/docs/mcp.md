---

title: MCP
description: streamable HTTP transport、config.json 的 mcp 键配置、mcp__ 工具命名与 prompts。
order: 5
section: capabilities
---

# MCP

oir 内置 MCP 客户端：会话启动时连接配置的 server，把它们的工具并入本次会话的工具面。

## 配置

server 定义来自配置的 `mcp` 键，两层累加（用户层在前，项目层在后；层的位置见 [配置目录与 Schema](/zh/docs/config-location/)）。

该键的值是 JSON 对象，顶层为 `servers`（也接受 `mcpServers`；同时存在时 `servers` 优先）；server 名只能使用 `[A-Za-z0-9-]`。只支持 streamable HTTP：

- 带 `command` 或 `type` / `transport` 为 `stdio` 的定义会报配置错误（stdio transport 已在 OIR-90 删除）；旧式 HTTP+SSE（`type` 或 `transport` 为 `sse`）也不支持。
- `url` 必填且必须是 http(s)；明文 `http://` 只允许回环地址（`localhost`、`127.x.x.x`、`::1`），远程必须 https。
- `env` 键不支持。`headers` 是字符串到值的对象，值可以是字面字符串或 `{"env":"VAR"}`（在配置加载时按请求环境解析，缺少变量报错）；`{"keychain":...}` 等其他值报错。

## 工具

- MCP server 的工具以 `mcp__<server>__<tool>` 命名暴露；调用直接分发（无权限 gate），且不经过内建的 `before_tool` / `after_tool` hooks。
- 握手发送 protocolVersion `2025-11-25`，接受 server 返回 `2025-11-25` / `2025-06-18` / `2025-03-26` 或空/缺省字段，否则报错；初始化后发 `notifications/initialized`，按 server 能力列出工具。初始化、列工具与整个连接握手超时均为 10 s，工具调用超时 120 s。HTTP transport 依赖默认开启的 Cargo `tls` feature（关闭 `tls` 编译时，包括回环 `http://` 在内的 MCP 连接都会报错）。
- JSON-RPC 错误以 `JSON-RPC error <code>: <message>` 形式返回；工具结果渲染 text blocks（或 structuredContent 的 JSON），`isError` 映射为工具错误标记；超长 MCP 工具结果同样按 `FILE_POLICY` 落盘（50,000 字节上限，头 12 KiB / 尾 4 KiB，见 [工具](/zh/docs/tools/)）。
- MCP prompts 目前只有内部查询接口，尚未提供面向模型的工具（partial）。
- 多个 server 并行连接并保持配置顺序；daemon 按 `(cwd, mcp_servers)` 缓存 `Supervisor`（上限 64），工具目录快照在同一缓存生命周期内跨会话复用。连接失败的 server 在 daemon 进程内打 warning（daemon 的 `stderr` 重定向到 `Stdio::null()`，不会显示在客户端终端），在缓存失效前也不会在后续会话重试；未知 `mcp__` 名称返回带可用名称列表的错误。

## 相关配置

`mcp` 键属于 [配置指南](/zh/docs/configuration/) 中的 `config.json`；配置位置与层见 [配置目录与 Schema](/zh/docs/config-location/)。
