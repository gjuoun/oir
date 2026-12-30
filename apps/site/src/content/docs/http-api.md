---

title: HTTP 与 SSE 只读 API
description: daemon 本机 loopback 只读 HTTP+SSE API：路由、bearer token、daemon.json 发现、SSE 续传与心跳。
order: 14
section: internals
---

# HTTP 与 SSE 只读 API

daemon 除了本地 socket，还在 `127.0.0.1` 上开一个只读 HTTP+SSE 观察 API：端口由操作系统分配（bind `127.0.0.1:0`），全部路由只收 `GET`、没有写操作、没有 TLS，只供本机程序（脚本、状态页、嵌入式 UI）读取会话与事件。daemon 的生命周期见 [CLI 参考](/zh/docs/cli/) 的 Daemon 模式，整体结构见 [工作原理](/zh/docs/architecture/)。

## 发现 daemon：daemon.json

daemon 启动时把自己的入口写到两个文件里，客户端从中读端口与 token 后即可调用：

- 全局注册表 `~/.oir/daemon.json`（`$HOME/.oir/daemon.json`）：本机所有 daemon 的发现入口，字段有 `pid`、`port`（HTTP 端口，HTTP 面绑定失败时为 `0`）、`token`（HTTP 面不可用时为空）、`socket`（Unix socket 路径，Windows 上是命名管道名）、`version` 与 `started_at`（启动时刻的 Unix 秒）。多个 profile 各有自己的 daemon 时，这个文件保存**最近启动者**的那一条；daemon 退出时只删除 pid 与自己一致的条目，旧 daemon 不会删掉新 daemon 的记录。文件以 `0600` 原子写入（临时文件加 rename）。
- 配置目录里的 `daemon.json`（`~/.oir/profile/<profile>/daemon.json`）：字段有 `addr`（`127.0.0.1:<port>`）、`port`、`token` 与 `pid`，优雅停止时删除，只描述当前配置目录对应的那个 daemon。

示例（全局注册表，字段值以本机实际为准）：

```text
{"pid":12345,"port":54321,"token":"…","socket":"~/.oir/profile/default/daemon.sock","version":"0.0.16","started_at":1767000000}
```

## 鉴权：bearer token

除预检外，所有路由都要求 `Authorization: Bearer <token>` 头，token 不对或缺失时返回 `401` 并带 `WWW-Authenticate: Bearer`。token 的来源：环境变量 `OIR_API_TOKEN` 非空时用它，否则 daemon 每次启动随机生成一个。浏览器跨源访问只放行 loopback 来源（`localhost` / `127.0.0.1` / `::1`），`OPTIONS` 预检不要求 token。

```bash
# 从全局注册表读 token（示例用 jq；也可以按下面的 daemon.json 字段自行解析）
TOKEN=$(jq -r .token ~/.oir/daemon.json)
PORT=$(jq -r .port ~/.oir/daemon.json)

# 无 token：401
curl -i "http://127.0.0.1:$PORT/api/sessions"

# 带 token：200，返回 sessions JSON
curl -s -H "Authorization: Bearer $TOKEN" "http://127.0.0.1:$PORT/api/sessions"
```

## 路由

- `GET /api/sessions?limit=<n>`：会话摘要列表，返回 `sessions` 数组与 `count`。`limit` 默认 `100`，钳制到 `1`–`1000`。
- `GET /api/sessions/{id}`：单个会话摘要；未知 id 返回 `404`。
- `GET /api/sessions/{id}/events?since_seq=<seq>&limit=<n>`：单个会话的事件分页（按 per-session `seq` 升序，`seq > since_seq`），返回 `session_id`、`since_seq`、`events`、`next_since_seq` 与 `has_more`；`limit` 默认 `100`、钳制到 `1`–`1000`；未知会话返回 `404`（不是空页）。
- `GET /api/sessions/{id}/jobs`：以该会话为根的 job 树，返回 `root_session`、`root`、`sessions`、`jobs` 与 `tree`；未知会话返回 `404`。
- `GET /api/stream`：全局 SSE 事件流（见下节）。

错误响应统一是 JSON 对象 `{"error": "<message>"}`，例如未知会话：

```http
HTTP/1.1 404 Not Found
content-type: application/json

{"error":"unknown session: s_nope"}
```

## SSE 流：续传与心跳

`GET /api/stream` 输出 Server-Sent Events：每帧带 `id: <全局事件 id>`、`event: <事件类型>` 与 `data: <事件 JSON>`。两种续传游标不要混用：

- **全局模式（默认）**：按全局事件 id 续传。请求头 `Last-Event-ID: <id>` 优先，其次查询参数 `?since_id=<id>`；回放该 id 之后的所有事件，再跟实时事件。
- **per-session 模式**：`?session_id=<id>&since_seq=<seq>`，按该会话的 per-session seq 回放（与 `events` 路由的 `since_seq` 同义），`since_seq` 缺省为 `0`；未知 session 返回 `404`。只给 `since_seq` 而不带 `session_id` 一律是客户端错误（`400`），即使同时带了 `Last-Event-ID` / `since_id` 全局游标也一样——seq 本身指不出全局位置；续传全局流请只用 `Last-Event-ID` / `since_id`。
- `Last-Event-ID` 不是整数时返回 `400`。
- 空闲时每 `15` 秒发一帧心跳注释 `: heartbeat`，保持长连接不被中间层掐断；客户端重连时带上最后看到的帧 `id` 作为 `Last-Event-ID` 即从断点续传。

```bash
# 跟全局流（回放从 id 0 之后的所有事件，然后实时跟）
curl -N -H "Authorization: Bearer $TOKEN" -H "Last-Event-ID: 0" "http://127.0.0.1:$PORT/api/stream"

# 断线重连：把最后看到的帧 id 作为 Last-Event-ID，不重复收旧事件
curl -N -H "Authorization: Bearer $TOKEN" -H "Last-Event-ID: 42" "http://127.0.0.1:$PORT/api/stream"

# 只看某个会话：session_id + since_seq
curl -N -H "Authorization: Bearer $TOKEN" "http://127.0.0.1:$PORT/api/stream?session_id=s_abc123&since_seq=10"
```

## Web panel：`oir ui`

带 `ui` feature 的二进制（release 里的 `oir-ui-*` 资产，或源码 `cargo build -p oir --features ui`）在上面这套只读 HTTP API 之外还托管一个浏览器 panel：

- 启动：运行 `oir ui`。它先按当前 profile 定位配置目录的 `daemon.json`，daemon 没在跑就自动拉起（等价于 `oir serve start`），再打印 `http://127.0.0.1:<port>/#token=<token>` 并用系统默认浏览器打开。没有 `ui` feature 的普通二进制运行 `oir ui` 会报告缺少该 feature 并以退出码 1 结束。
- 页面与子资源走无鉴权的静态回退（根路径 `/` 与嵌入的静态文件），但所有 `/api/*` 路由仍要求 bearer token；token 只通过 URL 片段 `#token=` 到达浏览器，页面加载后 panel 会把片段从地址栏抹掉，不会写进服务端日志。未知路径（包括未知 `/api/*`）返回 404，不做 SPA 回退。
- 不想用片段也可以手填：打开 `http://127.0.0.1:<port>/` 后，在 panel 的 Daemon 连接表单里填 daemon URL 与 token，点「Add & connect daemon」即可连接同一 daemon。
- panel 是只读的：会话列表、详情与事件全部走 GET，实时更新走上面的 `/api/stream` SSE；没有任何写操作。HTTP 面只绑定 `127.0.0.1`，CORS 只放行 loopback 来源，不要把它暴露到局域网或公网。

配置目录与各 profile 的隔离见 [配置目录与 Schema](/zh/docs/config-location/)。
