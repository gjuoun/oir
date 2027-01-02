---

title: HTTP 与 SSE 只读 API
description: daemon 本机 loopback 只读 HTTP+SSE API：axum 传输、路由（含 health/version）、bearer token、daemon.json 发现、SSE 续传与心跳、@oir/sdk。
order: 14
section: internals
---

# HTTP 与 SSE 只读 API

daemon 除了本地 socket，还在 `127.0.0.1` 上开一个只读 HTTP+SSE 观察 API：端口由操作系统分配（bind `127.0.0.1:0`），全部路由只收 `GET`/`HEAD`、没有写操作、没有 TLS，只供本机程序（脚本、状态页、嵌入式 UI、SDK）读取会话与事件。HTTP 面由 **axum 0.8** Router 承载（`default-features = false`，只开 `http1` + `tokio`，取代旧的手写传输），线上语义不变：同路由、同方法/状态码、同错误 JSON、SSE payload 逐字节不变；另外新增 `GET /api/health` 与 `GET /api/version` 两条元数据路由。daemon 的生命周期见 [CLI 参考](/zh/docs/cli/) 的 Daemon 模式，整体结构见 [工作原理](/zh/docs/architecture/)。

## 发现 daemon：daemon.json

daemon 启动时把自己的入口写到两个文件里，客户端从中读端口与 token 后即可调用：

- 配置目录里的 `daemon.json`（`~/.oir/profile/<profile>/daemon.json`）：字段有 `addr`（`127.0.0.1:<port>`）、`port`、`token` 与 `pid`，优雅停止时删除，只描述当前配置目录对应的那个 daemon。**默认 profile 的路径是 `~/.oir/profile/default/daemon.json`**（所有 profile 都在 `~/.oir/profile/<profile>` 下，profile 由 `--profile` / `$OIR_PROFILE` / `default` 选择，见 [配置目录与 Schema](/zh/docs/config-location/)）。
- 全局注册表 `~/.oir/daemon.json`（`$HOME/.oir/daemon.json`）：本机所有 daemon 的发现入口，字段有 `pid`、`port`（HTTP 端口，HTTP 面绑定失败时为 `0`）、`token`（HTTP 面不可用时为空）、`socket`（Unix socket 路径，Windows 上是命名管道名）、`version` 与 `started_at`（启动时刻的 Unix 秒）。多个 profile 各有自己的 daemon 时，这个文件保存**最近启动者**的那一条；daemon 退出时只删除 pid 与自己一致的条目，旧 daemon 不会删掉新 daemon 的记录。文件以 `0600` 原子写入（临时文件加 rename）。

示例（全局注册表，字段值以本机实际为准）：

```text
{"pid":12345,"port":54321,"token":"…","socket":"~/.oir/profile/default/daemon.sock","version":"0.0.16","started_at":1767000000}
```

## 鉴权：bearer token

除预检外，所有路由都要求 `Authorization: Bearer <token>` 头，token 不对或缺失时返回 `401` 并带 `WWW-Authenticate: Bearer`（鉴权先于方法检查：无 token 的 POST 仍是 401，带 token 的非 GET/HEAD 才是 405）。token 的来源：环境变量 `OIR_API_TOKEN` 非空时用它，否则 daemon 每次启动随机生成一个。浏览器跨源访问只放行 loopback 来源（`localhost` / `127.0.0.1` / `::1`，含 IPv6 loopback `[::1]` / `::1` 现在也会被反射），`OPTIONS` 预检不要求 token。

```bash
# 从默认 profile 的配置目录读 token（示例用 jq；也可以按下面的 daemon.json 字段自行解析）
TOKEN=$(jq -r .token ~/.oir/profile/default/daemon.json)
PORT=$(jq -r .port ~/.oir/profile/default/daemon.json)

# 或从全局注册表读（最近启动的 daemon）
# TOKEN=$(jq -r .token ~/.oir/daemon.json)
# PORT=$(jq -r .port ~/.oir/daemon.json)

# 无 token：401
curl -i "http://127.0.0.1:$PORT/api/sessions"

# 带 token：200，返回 sessions JSON
curl -s -H "Authorization: Bearer $TOKEN" "http://127.0.0.1:$PORT/api/sessions"
```

## 路由

- `GET /api/health`：daemon 元数据，返回 `{"status":"ok","version":"0.0.16"}`（版本 = `CARGO_PKG_VERSION`，与 `oir --version` 的后半段一致）。
- `GET /api/version`：daemon 元数据，返回 `{"version":"0.0.16"}`。
- `GET /api/sessions?limit=<n>`：会话摘要列表，返回 `sessions` 数组与 `count`。`limit` 默认 `100`，钳制到 `1`–`1000`；非无符号整数（如 `-1`）返回 `400 {"error":"invalid query"}`。
- `GET /api/sessions/{id}`：单个会话摘要；未知 id 返回 `404`。
- `GET /api/sessions/{id}/events?since_seq=<seq>&limit=<n>`：单个会话的事件分页（按 per-session `seq` 升序，`seq > since_seq`），返回 `session_id`、`since_seq`、`events`、`next_since_seq` 与 `has_more`；`limit` 默认 `100`、钳制到 `1`–`1000`；未知会话返回 `404`（不是空页）。
- `GET /api/sessions/{id}/jobs`：以该会话为根的 job 树，返回 `root_session`、`root`、`sessions`、`jobs` 与 `tree`；未知会话返回 `404`。
- `GET /api/stream`：全局 SSE 事件流（见下节）。

所有路由都支持 `HEAD`（无 body）；`/api/health` 与 `/api/version` 与其余 `/api/*` 走同一套鉴权/方法/CORS 规则。错误响应统一是 JSON 对象 `{"error": "<message>"}`，例如未知会话：

```http
HTTP/1.1 404 Not Found
content-type: application/json

{"error":"unknown session: s_nope"}
```

## 传输层：axum

HTTP 面由 axum 0.8 Router 承载（`apps/oir/src/client/daemon/http.rs` / `http_route.rs` / `http_meta.rs` / `http_stream.rs` / `http_wire.rs` / `http_server.rs`）：`default-features = false`，只启用 `http1` + `tokio`（JSON/query 解析仍走仓库既有 serde_json 与 query 解析，不开 axum 的 json/query extractor）。迁移前后线上语义一致，测试用 characterization 用例钉住：

- 路由表与方法：同旧实现的 `/api/sessions*`、`/api/stream`，加 `GET /api/health` 与 `GET /api/version`；带尾随段的老路径（`/api/sessions/{id}/events/extra`）仍解析到对应路由。
- 鉴权/方法/预检顺序：`OPTIONS` 预检 → Bearer 鉴权（401 + `WWW-Authenticate: Bearer`）→ GET/HEAD（否则 405 `method not allowed`）。
- 错误体：400 `invalid query` / `invalid Last-Event-ID header` / 裸 `since_seq` 原文、401 `unauthorized`、404 `unknown session: <id>` / `not found`、405 `method not allowed`、500 store 错误，都是 `{"error":"…"}`。
- CORS：只反射 loopback 来源（`localhost` / `127.0.0.1` / `::1`，含 IPv6 loopback），永不回落 `*`；带 userinfo（`@`）或畸形方括号的 authority 被拒绝。
- SSE：**payload 逐字节不变**（帧格式与 `: heartbeat` 心跳不变），但**分帧方式变为 chunked transfer-encoding + keep-alive**（hyper 还会加 `date` 头，并对畸形请求头回自己的空 400 而不是旧的静默断开）；浏览器/fetch 透明解 chunked，panel 与 SDK 无破坏。`HEAD /api/stream` 返回 200、`content-type: text/event-stream`、`cache-control: no-cache`、`content-length: 0`、空 body。
- 体积：axum 地基增量 164352 B + CORS/HEAD 加固 192 B = 164544 B（CLI release 3437896 B → 3602440 B，Linux 门限 4707436 B），完整记账见仓库 `docs/sdk-size.md`。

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

## SDK：`@oir/sdk`

仓库内提供 TypeScript SDK `@oir/sdk`（`packages/sdk/`，private，未发布 npm；以 workspace 依赖 `"@oir/sdk": "workspace:*"` 接入），封装上面的只读 HTTP+SSE 面；完整 API 参考、错误模型、wasm 说明与 CLI→HTTP→SDK 映射表见仓库 `packages/sdk/README.md`。

### 接入说明

- 发现 daemon：读当前 profile 配置目录的 `daemon.json`——`~/.oir/profile/<profile>/daemon.json`，**默认 profile 是 `~/.oir/profile/default/daemon.json`**（字段 `addr` / `port` / `token` / `pid`）；或读全局注册表 `~/.oir/daemon.json`（字段 `pid` / `port` / `token` / `socket` / `version` / `started_at`，多 profile 时是最近启动者）。
- 安装：在仓库 workspace 成员里声明依赖 `"@oir/sdk": "workspace:*"`（`packages/sdk-example` 与 `packages/sdk-contract` 是两个真实消费者）。
- 构造 `OirClient({ baseUrl, token?, fetch?, wasm? })`；`baseUrl` 缺省补 `http://`、去末尾斜杠、丢弃 query/fragment（token 不会进 URL）。

```ts
import { OirClient } from "@oir/sdk";

const client = new OirClient({
  baseUrl: `http://127.0.0.1:${port}`, // 来自 ~/.oir/profile/default/daemon.json 或 ~/.oir/daemon.json
  token,
});

const health = await client.health(); // { status: "ok", version: "0.0.16" }
const version = await client.version(); // { version: "0.0.16" }
const sessions = await client.sessions.list(); // 默认 limit 1000（= CLI session list）
const jobs = await client.sessions.jobs(sessions.sessions[0]!.id);
for await (const ev of client.events.subscribe({ resume: { lastEventId: 0 } })) {
  console.log(ev.id, ev.event, ev.data);
}
```

### 方法与参数

| 方法                            | HTTP                          | 参数 / 默认值 / 钳制                                                                                                                                                                                                                                                                                                                   |
| ------------------------------- | ----------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `sessions.list({ limit? })`     | `GET /api/sessions?limit=`    | 缺省 **1000**（`DEFAULT_SESSIONS_LIMIT`，对齐 CLI `session list`）且总是显式发送；daemon 钳制 `1..1000`（缺省参数时 daemon 默认 100）；非法（如 `-1`）→ 400 `invalid query`                                                                                                                                                            |
| `sessions.jobs(id)`             | `GET /api/sessions/{id}/jobs` | `id` 作为路径段编码；未知会话 404 `unknown session: <id>`                                                                                                                                                                                                                                                                              |
| `events.subscribe({ resume? })` | `GET /api/stream`             | `AsyncIterable<StreamEvent>`；`resume` 字段 `{ lastEventId?, sinceId?, sessionId?, sinceSeq? }`；全局游标发 `since_id` + `Last-Event-ID` 头（服务端优先用头）；`sessionId`+`sinceSeq` 发 `session_id`/`since_seq`；**裸 `sinceSeq` 在发包前抛 `OirError(400,"invalid")`**，消息与 daemon 400 原文一致；心跳丢弃、EOF 不 flush 截断尾帧 |
| `health()`                      | `GET /api/health`             | `{ status: "ok", version }`                                                                                                                                                                                                                                                                                                            |
| `version()`                     | `GET /api/version`            | `{ version }`                                                                                                                                                                                                                                                                                                                          |

### 错误模型

失败统一抛 `OirError`：`status`（HTTP 状态码，传输/本地错误为 0）、`code`（`bad_request` 400 / `unauthorized` 401 / `not_found` 404 / `method_not_allowed` 405 / `server_error` ≥500 / `http_error` 其它 / `network`、`invalid` 于 status 0）、`message`（含 daemon `{"error":…}` 原文，形如 `"<code> (<status>): <text>"`）、`unauthorized` getter。token 脱敏：配置的 token 与任何 `Bearer <cred>` 都替换为 `[redacted]` / `Bearer [redacted]`。

### wasm 解析

默认用已提交的 `packages/sdk/wasm/oir_sdk_core.wasm`（149987 B raw / 66338 B gzip，由 `crates/oir-sdk` 编译）做 SSE/JSON 解析，任何加载失败回退纯 TS 解析器且输出逐帧一致；`client.parserKind` / `await client.ready()` 可证明实际使用的解析器（`"wasm"` | `"ts"`）；重建命令 `cd packages/sdk && bun run build:wasm`。SSE 在 axum 下 payload 逐字节不变、分帧改为 chunked + keep-alive（见上节）。

## Web panel：`oir ui`

带 `ui` feature 的二进制（release 里的 `oir-ui-*` 资产，或源码 `cargo build -p oir --features ui`）在上面这套只读 HTTP API 之外还托管一个浏览器 panel：

- 启动：运行 `oir ui`。它先按当前 profile 定位配置目录的 `daemon.json`，daemon 没在跑就自动拉起（等价于 `oir serve start`），再打印 `http://127.0.0.1:<port>/#token=<token>` 并用系统默认浏览器打开。没有 `ui` feature 的普通二进制运行 `oir ui` 会报告缺少该 feature 并以退出码 1 结束。
- 页面与子资源走无鉴权的静态回退（根路径 `/` 与嵌入的静态文件），但所有 `/api/*` 路由仍要求 bearer token；token 只通过 URL 片段 `#token=` 到达浏览器，页面加载后 panel 会把片段从地址栏抹掉，不会写进服务端日志。未知路径（包括未知 `/api/*`）返回 404，不做 SPA 回退。
- 不想用片段也可以手填：打开 `http://127.0.0.1:<port>/` 后，在 panel 的 Daemon 连接表单里填 daemon URL 与 token，点「Add & connect daemon」即可连接同一 daemon。
- panel 是只读的：会话列表、详情与事件全部走 GET，实时更新走上面的 `/api/stream` SSE；没有任何写操作。HTTP 面只绑定 `127.0.0.1`，CORS 只放行 loopback 来源，不要把它暴露到局域网或公网。

配置目录与各 profile 的隔离见 [配置目录与 Schema](/zh/docs/config-location/)。
