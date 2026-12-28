---

title: MCP
description: stdio、streamable HTTP 与 legacy HTTP+SSE 三种 transport、config.json 的 mcp 键配置、mcp__ 工具命名与 prompts。
order: 6
section: capabilities
---

# MCP

oir 内置 MCP 客户端：会话启动时连接配置的 server，把它们的工具并入本次会话的工具面。

## 配置

server 定义来自配置的 `mcp` 键，两层累加（用户层在前，项目层在后；层的位置见 [配置目录与 Schema](/zh/docs/config-location/)）。

该键的值是 JSON 对象，顶层为 `servers`（也接受 `mcpServers`；同时存在时 `servers` 优先）；server 名只能使用 `[A-Za-z0-9-]`。支持三种 transport，由 `type` 字段选择（也接受别名 `transport`）：

- `stdio`：本地子进程。`command` 必填，`args` 是可选的字符串数组（默认空），`env` 是可选的环境变量对象（值同 headers：字面字符串或 `{"env":"VAR"}`，配置加载时按请求环境解析，缺少变量报错；变量名必须非空且不含 `=` 或 NUL）。省略 `type` 但带 `command` 时推断为 stdio。子进程走 MCP 的 newline-delimited JSON-RPC（stdin/stdout 每行一条），`stderr` 只用于报错信息；Server 被销毁时子进程会被杀掉。
- `http`：streamable HTTP（也接受拼写 `streamable-http`、`streamableHttp`；省略 `type` 时的默认）。`url` 必填，`headers` 同下。
- `sse`：legacy HTTP+SSE。先用 GET 带 `Accept: text/event-stream` 打开事件流，等 `endpoint` 事件拿到 POST 地址（相对路径按原 url 解析），之后 JSON-RPC 用 POST 发到该地址、响应从 SSE 流按 id 匹配回来。`url` 与 `headers` 的规则与 http 相同。

```json
{
  "mcp": {
    "servers": {
      "local": {
        "type": "stdio",
        "command": "npx",
        "args": ["-y", "@modelcontextprotocol/server-filesystem", "/tmp"],
        "env": { "LOG_LEVEL": "info", "API_KEY": { "env": "MY_API_KEY" } }
      },
      "remote": {
        "type": "http",
        "url": "https://mcp.example.com/mcp",
        "headers": { "Authorization": { "env": "MCP_TOKEN" } }
      },
      "legacy": {
        "type": "sse",
        "url": "https://mcp.example.com/sse"
      }
    }
  }
}
```

通用规则：

- `url` 必须是 http(s)；明文 `http://` 只允许回环地址（`localhost`、`127.x.x.x`、`::1`），远程必须 https。
- 同一个 server 不能同时给 `url` 和 `command`；未知 `type`、stdio 缺 `command`、http/sse 缺 `url`、非法的 `args`/`env` 类型都报配置错误。`headers` 只适用于 http/sse，`args`/`env` 只适用于 stdio。
- `headers` 是字符串到值的对象，值可以是字面字符串或 `{"env":"VAR"}`（在配置加载时按请求环境解析，缺少变量报错）；`{"keychain":...}` 等其他值报错。

## 工具

- MCP server 的工具以 `mcp__<server>__<tool>` 命名暴露；调用直接分发（无权限 gate），且不经过内建工具 dispatch。
- 握手发送 protocolVersion `2025-11-25`，接受 server 返回 `2025-11-25` / `2025-06-18` / `2025-03-26` 或空/缺省字段，否则报错；初始化后发 `notifications/initialized`，按 server 能力列出工具。初始化、列工具与整个连接握手超时均为 10 s，工具调用超时 120 s（三种 transport 一致）。http/sse transport 依赖默认开启的 Cargo `tls` feature（关闭 `tls` 编译时，http/sse 连接会报错）；stdio 不依赖 `tls`，lite 构建同样可用。
- JSON-RPC 错误以 `JSON-RPC error <code>: <message>` 形式返回；工具结果渲染 text blocks（或 structuredContent 的 JSON），`isError` 映射为工具错误标记；超长 MCP 工具结果按 50,000 字节上限落盘（保留头 12 KiB / 尾 4 KiB，见 [内建工具](/zh/docs/tools/)）。
- MCP prompts 目前只有内部查询接口，尚未提供面向模型的工具（partial）。
- 多个 server 并行连接并保持配置顺序；daemon 按 `(cwd, mcp_servers)` 缓存 `Supervisor`（上限 64），工具目录快照在同一缓存生命周期内跨会话复用，缓存驱逐时在途的 stdio 子进程随之被杀。连接失败的 server 在 daemon 进程内打 warning（daemon 的 `stderr` 重定向到 `Stdio::null()`，不会显示在客户端终端），在缓存失效前也不会在后续会话重试；未知 `mcp__` 名称返回带可用名称列表的错误。

## 相关配置

`mcp` 键属于 [配置指南](/zh/docs/configuration/) 中的 `config.json`；配置位置与层见 [配置目录与 Schema](/zh/docs/config-location/)。
