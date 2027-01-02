# @oir/sdk

oir loopback 只读 HTTP+SSE 观察 API 的 TypeScript SDK：`OirClient` 封装 `GET /api/health`、`/api/version`、`/api/sessions`、`/api/sessions/{id}/jobs` 与 `/api/stream`（SSE），带 wasm 核心解析与纯 TS 回退、统一错误模型与 token 脱敏。

包名 `@oir/sdk`，**private，未发布到 npm**；本仓库内以 bun workspace 依赖消费。

## 安装

仓库内 workspace 依赖（唯一支持方式；不发布 npm）：

```json
{
  "dependencies": {
    "@oir/sdk": "workspace:*"
  }
}
```

- 仓库内两个真实消费者：`packages/sdk-example`（quickstart）与 `packages/sdk-contract`（对真实 daemon 的契约测试），均以 `"@oir/sdk": "workspace:*"` 引用；根 `package.json` 的 workspaces 覆盖 `packages/*`，`bun install` 后即可 `import { OirClient } from "@oir/sdk"`。
- 仓库外/独立 checkout 只能以路径或 git 依赖引用本仓（`file:` / git URL），SDK 自身不会进入 npm registry。
- 每个包自带 `biome check .` lint script（被根 `bun run lint` / turbo lint 覆盖）、`tsc --noEmit` typecheck（sdk/sdk-example/sdk-contract）与 `bun test`（sdk）。
- WASM 产物 `packages/sdk/wasm/oir_sdk_core.wasm` 已提交进仓库；改 `crates/oir-sdk` 后用 `cd packages/sdk && bun run build:wasm` 重建（需要 `rust-src` + `wasm32-unknown-unknown`，脚本自带 `RUSTC_BOOTSTRAP=1`，产物写到 `packages/sdk/wasm/oir_sdk_core.wasm`）。

## 发现 daemon：端口与 token

daemon 的 loopback HTTP 面绑定 `127.0.0.1:0`（OS 选端口），端口与 bearer token 写在两个文件里（路径口径见 [配置目录与 Schema](../../apps/site/src/content/docs/config-location.md)）：

- **当前 profile 的配置目录 `daemon.json`**：`~/.oir/profile/<profile>/daemon.json`（所有 profile 都在 `~/.oir/profile/<profile>` 下，默认 profile 是 `default`，即 `~/.oir/profile/default/daemon.json`）。字段：`addr`（`127.0.0.1:<port>`）、`port`、`token`、`pid`；优雅停止时删除。
- **全局注册表**：`~/.oir/daemon.json`（`$HOME/.oir/daemon.json`）。字段：`pid`、`port`、`token`、`socket`、`version`、`started_at`；多 profile 并存时保存最近启动者，daemon 退出只删 pid 与自己一致的条目。

```bash
# 默认 profile 的 daemon 入口（推荐；profile 由 --profile / OIR_PROFILE / default 决定）
PORT=$(jq -r .port ~/.oir/profile/default/daemon.json)
TOKEN=$(jq -r .token ~/.oir/profile/default/daemon.json)

# 或全局注册表（最近启动的 daemon；注意多 profile 时可能不是你要的那个）
PORT=$(jq -r .port ~/.oir/daemon.json)
TOKEN=$(jq -r .token ~/.oir/daemon.json)
```

`OIR_API_TOKEN` 非空时 daemon 用它做 token，否则每次启动随机生成。daemon 未运行时先 `oir serve start`（或带 `ui` feature 的 `oir ui`，它会按当前 profile 拉起 daemon）。

## 快速开始

```ts
import { OirClient, OirError } from "@oir/sdk";

const client = new OirClient({
  baseUrl: `http://127.0.0.1:${port}`, // 也可省略 http:// 与末尾斜杠
  token,
});

const health = await client.health(); // { status: "ok", version: "0.0.16" }
const version = await client.version(); // { version: "0.0.16" }
const sessions = await client.sessions.list(); // 默认 limit 1000（= CLI session list）
const jobs = await client.sessions.jobs(sessions.sessions[0]!.id);

// SSE：AsyncIterable<StreamEvent>，可 resume，可外部取消
const ac = new AbortController();
for await (const ev of client.events.subscribe({
  resume: { lastEventId: 0 },
  signal: ac.signal, // 外部取消：ac.abort() 后 pending next() 1s 内以 { done: true } 结束
})) {
  console.log(ev.id, ev.event, ev.data);
  if (ev.globalId && ev.globalId > 100) break; // break / return() 同样会取消 reader 与 fetch
}
```

可注入 fetch（测试或自定义传输）：

```ts
const client = new OirClient({ baseUrl, token, fetch: myFetch });
```

`baseUrl` 规范化（`normalizeBaseUrl`）：缺省补 `http://`、去末尾斜杠、**丢弃 query 与 fragment**（`?token=…` / `#…` 永不会带进请求 URL；path 保留）；空串或不可解析抛 `OirError(0, "invalid")`。`token` 为空/未设时不发 `Authorization` 头；token 存在 `#private` 字段，不出现在可枚举属性里。

## API 参考

构造：`new OirClient({ baseUrl, token?, fetch?, wasm? })`；只读属性 `client.baseUrl`；`client.sessions`（`list` / `jobs`）、`client.events`（`subscribe`）、`client.health()`、`client.version()`；解析器证明面 `client.parserKind`（初始 `"ts"`，wasm 载入后 `"wasm"`）与 `await client.ready()`（返回 `"wasm"` | `"ts"`）。

| 方法                      | 请求                                              | 参数 / 默认值 / 钳制                                                                                                                                                                                                                     | 响应                                                                |
| ------------------------- | ------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------- |
| `sessions.list(opts?)`    | `GET /api/sessions?limit=<n>`                     | `opts.limit` 缺省 **1000**（`DEFAULT_SESSIONS_LIMIT`，对齐 CLI `session list`），**总是显式发送** `limit=`；daemon 侧钳制 `1..1000`（缺省参数时 daemon 自己的默认是 100）；非无符号整数/负数（如 `-1`）→ `400 {"error":"invalid query"}` | `{ sessions: SessionSummary[], count: number }`                     |
| `sessions.jobs(id)`       | `GET /api/sessions/{encodeURIComponent(id)}/jobs` | `id` 作为单个路径段编码（`/`、空格等转义）；未知会话 `404 {"error":"unknown session: <id>"}`                                                                                                                                             | `{ root_session, root, sessions, jobs, tree }`                      |
| `events.subscribe(opts?)` | `GET /api/stream`（SSE）                          | `opts.resume?: { lastEventId?, sinceId?, sessionId?, sinceSeq? }`；`opts.signal?: AbortSignal`（外部取消，见下）                                                                                                                         | `AsyncIterable<StreamEvent>`                                        |
| `health()`                | `GET /api/health`                                 | 无参数                                                                                                                                                                                                                                   | `{ status: "ok", version: "<CARGO_PKG_VERSION>" }`（当前 `0.0.16`） |
| `version()`               | `GET /api/version`                                | 无参数                                                                                                                                                                                                                                   | `{ version: "<CARGO_PKG_VERSION>" }`（当前 `0.0.16`）               |

所有路由只收 `GET`/`HEAD`，都要 `Authorization: Bearer <token>`（缺失/错误 → `401 {"error":"unauthorized"}` + `WWW-Authenticate: Bearer`）；非 GET/HEAD → `405 {"error":"method not allowed"}`（鉴权先于方法检查：无 token 的 POST 仍是 401）；`OPTIONS` 预检不需要 token，只对 loopback 来源（`localhost` / `127.0.0.1` / `::1`，含 IPv6 loopback）回 CORS 头。响应 `Accept: application/json`；SSE 请求 `Accept: text/event-stream`。

### `sessions.list` 响应类型

`SessionSummary` 字段与 daemon JSON 完全一致（snake_case）：`id`、`created_ns`、`updated_ns`、`head`、`head_seq`、`cwd`、`title`、`n_events`、`parent_session`（根会话为空串，不是 null）、`root_session`、`spawn_event`、`agent`、`name`、`model`、`effort`、`tokens_in_total`、`tokens_out_total`、`cost_micro_total`。**没有 `state` 字段**（`running`/`idle` 是 CLI 侧由 live registry 派生的，见 F3）。

### `events.subscribe` 续传语义

`StreamResume`：

- `lastEventId?: number | string`：全局游标（`Last-Event-ID` 头语义，优先拼写）。
- `sinceId?: number | string`：同一个全局游标；`lastEventId ?? sinceId` 生效（两者都给时 `lastEventId` 胜）。
- `sessionId?: string` + `sinceSeq?: number`：per-session 游标模式（`?session_id=<id>&since_seq=<seq>`）；只给 `sessionId` 不带 `sinceSeq` 时请求只有 `session_id`，daemon 把 `since_seq` 缺省为 0。

请求构造（`buildStreamRequest`）：

- 全局游标同时发 `?since_id=<id>` 查询参数与 `Last-Event-ID: <id>` 请求头；daemon **优先用 `Last-Event-ID` 头**，头不是整数 → `400 {"error":"invalid Last-Event-ID header"}`，`since_id` 不是整数 → `400 {"error":"invalid query"}`。
- `sessionId` + `sinceSeq` 发 `?session_id=&since_seq=`，不发 `Last-Event-ID`；未知 session → `404 {"error":"unknown session: <id>"}`。若同时给了全局游标，daemon 在按 `since_seq` 回放后再按 `id > cursor` 过滤。
- **裸 `sinceSeq`（无 `sessionId`）在发请求之前就被拒绝**：`client.events.subscribe({ resume: { sinceSeq: 5 } })` 同步抛 `OirError(400, "invalid", BARE_SINCE_SEQ_MESSAGE)`，消息与 daemon 的 400 原文逐字一致：`since_seq is a per-session cursor: pass session_id with since_seq, or resume the global stream with Last-Event-ID / since_id`（即使同时带全局游标，daemon 也一律 400）。
- 流解析：增量 SSE 解析器（wasm 或 TS 回退，输出一致）；心跳注释帧 `: heartbeat` 丢弃；CRLF 与跨 chunk 的悬挂 CR 正确处理；多行 `data:` 以 `\n` 连接；**EOF 不 flush**——未以空行终止的尾部是截断帧，不派发（避免推进续传游标）；`id:` 含 `\0` 忽略。
- `StreamEvent` 字段：`id?`（原始帧 `id` 字符串）、`globalId?`（能解析为 i64 范围内的整数时）、`event`、`data`（能 JSON 解析则解析，否则原始字符串）、`raw`（`data:` 原文）、`sessionId?`（`data.session_id` 为字符串时）、`seq?`（`data.seq` 为整数时）。

### `events.subscribe` 取消与 AbortSignal

`SubscribeOptions` 新增 `signal?: AbortSignal`（外部取消），并与 `for await ... break` / `iterator.return()` / `iterator.throw()` 统一走同一条取消路径：

```ts
const ac = new AbortController();
const it = client.events
  .subscribe({ resume: { lastEventId: 0 }, signal: ac.signal })
  [Symbol.asyncIterator]();
const pending = it.next(); // 流空闲等待新帧时处于 pending
ac.abort(); // 或 await it.return()
const res = await pending; // 1s 内 settle：{ done: true }，不会挂住
```

- **取消效果**：每次 `subscribe` 迭代器持有自己的 `AbortController`；`break` / `return()` / `throw()` 或外部 `signal` abort 都会 abort 该 controller（外部 signal 中止时通过移除式监听联动，无泄漏）。
- **贯穿传输**：内部 signal 传给 `fetch(url, { method, headers, signal })` 的 init（fetch 被 abort，无悬挂请求）；`resolveParser()`（自定义 wasm `url` 的 fetch 挂起时）、`fetch`、`responseError(resp)` 的错误响应体读取与 `reader.read()` 都与同一个 abort promise 做 `Promise.race`，因此 pending `next()` 不会卡在悬挂的 parser 加载、fetch、错误体文本读取或 `reader.read()` 上（取消路径直接以 `{ done: true }` 返回，不抛错）；`finally` 里调用 `reader.cancel()`（不 await，避免卡死的 reader 阻塞取消）并移除 abort 监听器。实现不使用任何定时器，反复取消不会累积监听器。
- **settle 语义**：任何取消路径都在 1 秒内 settle（实际为同一轮微任务/毫秒级）；外部 `signal.abort()` 与 `break`/`return()` 都是**优雅结束**——pending 的 `next()` 解析为 `{ done: true }`（不抛 `OirError`；需要区分「被取消」时检查自己的 signal.aborted）；网络/HTTP/解析错误仍照旧抛 `OirError`。若 signal 在开始迭代前已 aborted，第一次 `next()` 直接返回 `{ done: true }` 且不发 fetch。
- **resume 游标不变**：取消不会 flush 未终止的尾部帧、不会推进或改写游标语义；取消后按最后收到的 `ev.globalId` / `ev.id` 调 `events.subscribe({ resume: { lastEventId: lastSeen } })` 仍按 `?since_id=` + `Last-Event-ID` 续传，新事件无缺口。

### 类型导出

`src/index.ts` 导出 `OirClient`、`DEFAULT_SESSIONS_LIMIT`、`OirError`、`BARE_SINCE_SEQ_MESSAGE`、`codeForStatus`、`redactToken`、`SseParser`、`parseSseFramesTs`、`toStreamEventTs`、`buildStreamRequest`、`decodeChunk`、`normalizeBaseUrl`、`stripTrailingSlashes`、`loadParser`、`TsParser`、`WasmParser`、`parseSse(text, opts?) → { parserKind, frames }`，`SubscribeOptions`（含 `resume?` 与 `signal?: AbortSignal`），以及全部 wire 类型（`SessionSummary`、`SessionEvent`、`SessionsResponse`、`SessionEventsResponse`、`JobInfo`、`JobTreeNode`、`SessionJobsResponse`、`HealthResponse`、`VersionResponse`、`SseFrame`、`StreamEvent`、`StreamResume`、`FetchFn`、`FetchResponseLike` 等）。

## 错误模型

所有失败都是 `OirError`（`instanceof Error`，`name === "OirError"`）：

| 字段               | 类型             | 含义                                                                         |
| ------------------ | ---------------- | ---------------------------------------------------------------------------- |
| `status`           | `number`         | HTTP 状态码；传输层/本地错误为 `0`                                           |
| `code`             | `OirErrorCode`   | 见下表                                                                       |
| `message`          | `string`         | HTTP 错误形如 `"<code> (<status>): <daemon error 文本>"`；本地错误为描述文本 |
| `err.unauthorized` | `boolean` getter | `status === 401`                                                             |

`codeForStatus` 映射：`400 → "bad_request"`、`401 → "unauthorized"`、`404 → "not_found"`、`405 → "method_not_allowed"`、`>= 500 → "server_error"`、其余状态 → `"http_error"`。`status === 0` 的本地错误码：`"network"`（fetch/流读取抛错）、`"invalid"`（baseUrl 非法、响应非 JSON、流响应无 body、裸 `sinceSeq`）。

daemon 错误体统一是 `{"error":"<message>"}`，SDK 把其中的 `error` 文本原样放进 `message`（无 `error` 字段时退到原始响应体前 200 字符，再退到 `statusText`；无详情时只有 `"<code> (<status>)"`）。例如未知会话：`status 404`、`code "not_found"`、`message` 含 `unknown session: s_nope`。

**token 脱敏**（`redactToken(token, text)`）：配置的 token 字面量替换成 `[redacted]`；任何 `Bearer <credential>` 形状替换成 `Bearer [redacted]`。错误消息、网络错误文本与流错误都经过脱敏，token 不会出现在 message/日志里。

## WASM core

- 默认解析路径：`packages/sdk/wasm/oir_sdk_core.wasm`（由 `crates/oir-sdk` 以 `wasm32-unknown-unknown` 编译的 `cdylib`，无 WASI 宿主、无 import，只导出 `memory`、`oir_alloc`、`oir_free`、`oir_parse_sse`、`oir_parse_event`、`oir_parse_json`）。`loadParser()` 通过动态 `import("node:fs/promises")` 读取包内产物并 `WebAssembly.instantiate`。
- 任何加载/实例化/导出缺失失败都回退到纯 TS 解析器（`TsParser`），**输出逐帧一致**（`packages/sdk/test/sse.test.ts` 对全部 fixture 断言 wasm 与 TS 相等）。
- `WasmOptions`：`disabled?: boolean` 强制 TS；`bytes?: Uint8Array | ArrayBuffer` 直接注入；`url?: string | URL` + `fetch?: WasmFetchFn` 自行取字节（浏览器/自定义传输）。
- 解析器证明面：`client.parserKind`（初始 `"ts"`，`await client.ready()` 后为 `"wasm"`）；`parseSse(text, opts?)` 返回 `{ parserKind, frames }`；真实 daemon 契约测试断言 `await client.ready() === "wasm"` 且 `client.parserKind === "wasm"`。
- 重建：`cd packages/sdk && bun run build:wasm`（= `cargo build -p oir-sdk --target wasm32-unknown-unknown --profile wasm-release` 后拷贝到 `packages/sdk/wasm/oir_sdk_core.wasm`，脚本打印字节数）。
- **SSE 传输口径（axum）**：axum 0.8 接管 HTTP 面后 SSE **payload 逐字节不变**（帧格式 `id: <id>\nevent: <type>\ndata: <json>\n\n`、心跳 `: heartbeat\n\n` 每 15 秒），但**分帧方式变了**：从旧实现的 close 分帧变为 chunked transfer-encoding + keep-alive（axum/hyper 还会加 `date` 头，并对畸形请求头回自己的空 400 而不是旧的静默断开）。`fetch` 透明解 chunked，SDK/panel 无消费者破坏。

## 体积

完整记账、实测数字与复现命令见 [docs/sdk-size.md](../../docs/sdk-size.md)（Linux x86_64，`-Zbuild-std=std,panic_abort`，`opt-level="z"`/`lto="fat"`）。本 README 是 `packages/sdk` 内的文件，任何 README 编辑都会改变该包的字节数，因此 **TS 包体积（文件数 / raw 字节 / `tar.gz` / 逐文件 gzip）只在 docs/sdk-size.md 记账**，这里不再重复具体数字。

- wasm 产物 `packages/sdk/wasm/oir_sdk_core.wasm`：**149987 B raw / 66338 B gzip -9**（sha256 `079ef4c8c10f5822742a8d67eab8622cd5686eb11f61dd0c152b1fa963f935b3`）。
- CLI release binary：main 基线 **3437896 B** → 当前 **3602440 B**，增量 **164544 B**（+4.79%）= t01 axum 地基 **164352 B** + t08 CORS/HEAD 加固 **192 B**；Linux 门限 **4707436 B**（余量 1104996 B）。
- **SDK 不链接进 CLI**：`cargo tree -p oir | grep -c oir-sdk` → `0`；SDK core 只在 wasm 路径单独编译（`crates/oir-sdk` 进 `Cargo.lock` 但不进 `-p oir` 依赖图，对 CLI 字节贡献 0 B）。

## CLI 参数 → HTTP API → SDK 方法映射

CLI 是语义真值；HTTP 面是只读观察面。最终 axum 代码（`apps/oir/src/client/daemon/{http.rs,http_route.rs,http_meta.rs,http_stream.rs,http_wire.rs,http_shapes.rs}`）为线上真值。

| CLI 参数 / 子命令                                                                                                                   | daemon 侧语义（CLI）                                                                                                            | HTTP API（axum 面）                                                                                                                | SDK 方法 / 选项                                                |
| ----------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------- |
| `oir session list [--profile <P>]`                                                                                                  | daemon `Request::List` → `store.list_sessions(1000)`（`session_control.rs:182`）                                                | `GET /api/sessions?limit=<n>`（HTTP 自身默认 100、钳制 1..1000、非法 400 `invalid query`，`http.rs:103-113`）                      | `sessions.list({ limit? })`，默认 1000 且总是显式发送 `limit=` |
| `oir session show <ID>`                                                                                                             | `get_session` 精确后前缀匹配；未知 → `no session <id>` 退出 1（`session_control.rs:162`）                                       | `GET /api/sessions/{id}`（未知 404 `unknown session: <id>`）                                                                       | v1 未单独暴露（只读面覆盖 list/jobs/subscribe/health/version） |
| `oir session steer\|queue\|stop`                                                                                                    | daemon 本地 socket 控制面（写操作）                                                                                             | 无对应 HTTP 路由（HTTP 面只读）                                                                                                    | 不暴露                                                         |
| （无 CLI 对应；`session show` 只打印摘要）                                                                                          | 事件分页只在 store 内                                                                                                           | `GET /api/sessions/{id}/events?since_seq=&limit=`（未知 404；limit 默认 100 钳制 1..1000）                                         | 不暴露（见 F5）                                                |
| （无 CLI 对应；`session show` 无 job 树）                                                                                           | `job_tree(id)`                                                                                                                  | `GET /api/sessions/{id}/jobs`（未知 404 `unknown session: <id>`，`http.rs:170-190`）                                               | `sessions.jobs(id)`                                            |
| （无 CLI 对应）                                                                                                                     | hub 订阅 + `events_after_id`/`events_after_seq`                                                                                 | `GET /api/stream`（SSE；`Last-Event-ID` 优先于 `since_id`；`session_id`+`since_seq` 为 per-session；裸 `since_seq` 400；心跳 15s） | `events.subscribe({ resume })`（`AsyncIterable<StreamEvent>`） |
| `oir --version` / `-v`                                                                                                              | 打印 `oir 0.0.16`（`args.rs:27-28`）                                                                                            | `GET /api/version` → `{"version":"0.0.16"}`（`http_meta.rs`，`proto.rs:17`）                                                       | `version()`                                                    |
| （daemon 存活探测）                                                                                                                 | 无 CLI 子命令                                                                                                                   | `GET /api/health` → `{"status":"ok","version":"0.0.16"}`（`http_meta.rs`）                                                         | `health()`                                                     |
| `--profile <P>` / `$OIR_PROFILE` / default                                                                                          | 选配置根 `~/.oir/profile/<profile>`，daemon 写 `<配置根>/daemon.json`（`addr`/`port`/`token`/`pid`）与全局 `~/.oir/daemon.json` | 客户端从 `daemon.json` 读 `port`/`token` 拼 baseUrl 与 bearer token                                                                | `new OirClient({ baseUrl, token })`（发现步骤在调用方）        |
| `OIR_API_TOKEN`（env）                                                                                                              | 非空即作 HTTP bearer token，否则启动随机生成（`http_server.rs` `resolve_token`）                                                | `Authorization: Bearer <token>`；失败 401 `unauthorized` + `WWW-Authenticate: Bearer`（`http_route.rs:61-65`）                     | `OirClient({ token })`（错误经 `redactToken` 脱敏）            |
| `-p/--print`、`-c/--continue`、`-s/--session`、`-m/--model`、`--effort`、`--fast`、`--work-dir`、`--prompt-file`、`--output-format` | turn/会话生命周期参数                                                                                                           | 无 HTTP 路由（不属于只读观察面）                                                                                                   | 不映射                                                         |
| `oir serve status\|list`                                                                                                            | 读全局注册表 `~/.oir/daemon.json` 展示 `pid`/`port`/`token`/`socket`/`version`/`started_at`                                     | 客户端发现字段同源（`port`/`token`）                                                                                               | 调用方自行读文件后构造 `OirClient`                             |

## Findings F1–F5（在最终 axum 代码上复验）

- **F1 limit 默认值**：CLI `session list` = `list_sessions(1000)`（`session_control.rs:182`）；HTTP `GET /api/sessions` 缺省参数时默认 **100**（`http.rs:113` `clamp_limit(v, 100)`，钳制 `1..1000`，非法 → 400 `invalid query`）。SDK `sessions.list()` 默认 **1000** 且总是显式发 `limit=`，因此 SDK 语义对齐 CLI；daemon 默认 100 保持不变（不破坏现有调用方，panel 也总发 1000）。契约测试覆盖默认 1000、limit 0 → 1、limit 5000 → 1000、limit -1 → 400。
- **F2 未知会话**：CLI 报 `no session <id>`（Runtime 错误，退出 1，`session_control.rs:162`）；HTTP 是 `404 {"error":"unknown session: <id>"}`（`http.rs:135,148,187`，`http_stream.rs:133`）。SDK 统一抛 `OirError(404, "not_found", …)` 且 message 保留 daemon 原文 `unknown session: <id>`；CLI 文案不变。
- **F3 会话 state**：CLI `session list`/`show` 的 `running|idle` 来自 live registry（`session_control.rs:136-143`）；HTTP `SessionSummary` 直接序列化 store 行（`http_shapes.rs:28`），**没有 state 字段**，job 状态只经 `/jobs` 提供。SDK 的 `SessionSummary` 只保留 HTTP wire 字段，不臆造 state。
- **F4 版本面**：CLI `--version` 打印 `oir 0.0.16`（`args.rs:27-28`）；axum 面新增 `GET /api/version` → `{"version":"0.0.16"}` 与 `GET /api/health` → `{"status":"ok","version":"0.0.16"}`（`http_meta.rs`，版本 = `proto::VERSION` = `CARGO_PKG_VERSION`，`proto.rs:17`；同一 auth/method/CORS 规则）。SDK `version()` / `health()` 返回对应对象，`version().version` 即 CLI 输出去掉 `oir ` 前缀的部分。
- **F5 事件分页**：CLI 没有事件分页对应（`session show` 只打印摘要）；`GET /api/sessions/{id}/events` 仍在 HTTP 面提供并写在站点 API 页，但 SDK v1 只暴露 `events.subscribe`（不提供 events page 方法）。

## 验证

```bash
cd packages/sdk && bun test                                  # 55 pass（baseurl 4 / cancel 11 / client 11 / errors 6 / sse 14 / wasm 9）
cd packages/sdk && bun run typecheck && bun run lint         # tsc --noEmit + biome check .
cd packages/sdk-example && bun run typecheck && bun run lint
cd packages/sdk-contract && OIR_BIN=<oir 二进制> bun run test:contract  # 7 个真实 daemon 契约用例
cd packages/sdk && bun run build:wasm                        # 重建 wasm 产物（需 wasm32 target + rust-src）
```
