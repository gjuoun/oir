// docs/features/areas/api.ts — 「api」7 行（OIR-216 t06）：axum HTTP 地基 + SDK core/TS/消费者/契约/体积/文档。
// 线上真值 = apps/oir/src/client/daemon/http*.rs 的 axum Router；SDK 不编译进 CLI（cargo tree -p oir 无 oir-sdk）。
import { makeDsl } from "@gjuoun/domain-ts";
import type { OirFields } from "../map.ts";

const { area, feature } = makeDsl<OirFields>();

export const api = area("api", {
	"axum-foundation": feature({
		status: "done",
		does: "axum 0.8 地基（Jun 2027-01-01 决定，先于 SDK leg）：apps/oir/Cargo.toml 的 axum = { version = \"0.8\", default-features = false, features = [\"http1\", \"tokio\"] }（只开 http1+tokio，json/query/form/matched-path 等默认 feature 全关）Router 取代手写 HTTP 传输（http_wire.rs 请求头解析 + http_server.rs serve 循环 + http.rs 路由/分发）；同路由/方法/状态码/错误 JSON/SSE payload 语义不变（characterization 测试钉住 error JSON、CORS、鉴权先于方法、尾随段、HEAD、idle SSE 有界停机），新增 GET /api/health（{\"status\":\"ok\",\"version\":\"0.0.16\"}）与 GET /api/version（{\"version\":\"0.0.16\"}），CORS 只反射 loopback 来源并含 IPv6 loopback（[::1]/::1，拒绝带 @ 的 authority 与畸形方括号），HTTP 在独立线程 current_thread runtime 上 axum::serve（随 shutdown 取消连接、不拖 daemon 退出）",
		entry: "apps/oir/src/client/daemon/http.rs",
		ui: [
			"apps/oir/src/client/daemon/http_route.rs",
			"apps/oir/src/client/daemon/http_meta.rs",
			"apps/oir/src/client/daemon/http_stream.rs",
			"apps/oir/src/client/daemon/http_wire.rs",
			"apps/oir/src/client/daemon/http_server.rs",
			"apps/oir/tests/unit/client/daemon/tests/http_contract.rs",
			"apps/oir/tests/unit/client/daemon/tests/http_meta.rs",
		],
		api: "/api/health",
		verify: "apps/oir/tests/unit/client/daemon/tests/http_contract.rs",
		dependsOn: ["cli-daemon-http", "cli-http-sse"],
		gaps: [
			"L4：SSE 只是 payload 逐字节不变，分帧从 close 改为 chunked transfer-encoding + keep-alive（hyper 另加 date 头，畸形请求头回 axum 自己的空 400 而不是旧的静默断开）；panel fetch 透明解 chunked、无消费者破坏，但 panel e2e 未在本次 features/guardrail/lint 门禁内复跑（e2e 为 opt-in panel-e2e stage）",
			"L2：axum 默认 feature 保持关闭（无 tower-http/ws/multipart/json/query extractor），JSON/query 仍走仓库 serde_json 与手写 parse_query；引入的 axum/http1 栈 crate 计入 Cargo.lock（112 → 132，+20）与 release 体积记账（docs/sdk-size.md）",
		],
		expect: "cargo test -p oir client::daemon::http → 无 token 401/各路由 JSON 形状/since_seq 分页/SSE Last-Event-ID + heartbeat/CORS/characterization 用例绿（含 /api/health 与 /api/version 的 401/200/HEAD/POST 405）；cargo test -p oir --test daemon_e2e http → 真 binary 经 daemon.json 端口/token 验证 health/version 200 + 401 绿；release 3602440 B <= 4707436 B，增量 164544 B = axum 164352 + t08 CORS/HEAD 192",
	}),
	"sdk-core": feature({
		status: "done",
		does: "Rust SDK core crate crates/oir-sdk（wasm-ready、独立编译、从不链接进 CLI）：wire 类型与 daemon HTTP JSON 逐字段一致（types.rs）、serde_json codec（codec.rs）、与 panel/SDK TS 同语义的增量 SSE 解析器（sse.rs）、resume 游标算术与 /api/stream 请求构造（cursor.rs，含裸 since_seq 的 BARE_SINCE_SEQ_MESSAGE）、wasm32-unknown-unknown 的 cdylib C-ABI 导出（ffi.rs：oir_alloc/oir_free/oir_parse_sse/oir_parse_event/oir_parse_json）；零 process/socket/fs/network，依赖仅 serde + serde_json",
		entry: "crates/oir-sdk/src/lib.rs",
		ui: [
			"crates/oir-sdk/src/types.rs",
			"crates/oir-sdk/src/codec.rs",
			"crates/oir-sdk/src/sse.rs",
			"crates/oir-sdk/src/cursor.rs",
			"crates/oir-sdk/src/ffi.rs",
			"crates/oir-sdk/Cargo.toml",
		],
		api: "BARE_SINCE_SEQ_MESSAGE",
		verify: "crates/oir-sdk/src/cursor/tests.rs",
		dependsOn: ["api-axum-foundation"],
		gaps: [
			"L4：FFI 每次调用返回 JSON 字符串（alloc/free 一次一帧），不是零拷贝/批量路径，无 fuzz 或 property 测试——当前由 34 个原生单测 + wasm 与 TS 全 fixture 等价断言覆盖",
		],
		expect: "cargo test -p oir-sdk → 34 passed；cargo tree -p oir | grep -c oir-sdk → 0；cd packages/sdk && bun run build:wasm → 写 packages/sdk/wasm/oir_sdk_core.wasm 149987 bytes",
	}),
	"sdk-ts": feature({
		status: "done",
		does: "@oir/sdk TypeScript 客户端（packages/sdk，private、未发布 npm、workspace 依赖）：OirClient({baseUrl,token?,fetch?,wasm?}) 封装 sessions.list（默认 limit 1000 = CLI session list，总是显式发送；daemon 钳制 1..1000、非法 400）/ sessions.jobs(id)（路径段编码）/ events.subscribe（AsyncIterable<StreamEvent>，resume {lastEventId,sinceId,sessionId,sinceSeq}，Last-Event-ID 头与 since_id 同发且服务端优先用头，裸 sinceSeq 在发包前抛 OirError(400,\"invalid\") 用 daemon 原文）/ health / version；baseUrl 规范化（补 http://、去尾斜杠、丢 query/fragment）；OirError{status,code,message,unauthorized} + codeForStatus + token 脱敏；wasm 解析默认加载 packages/sdk/wasm/oir_sdk_core.wasm，失败回退纯 TS 且输出逐帧一致，parserKind/ready() 可证明；44 个 bun 单测",
		entry: "packages/sdk/src/index.ts",
		ui: [
			"packages/sdk/src/client.ts",
			"packages/sdk/src/errors.ts",
			"packages/sdk/src/sse.ts",
			"packages/sdk/src/wasm.ts",
			"packages/sdk/src/types.ts",
			"packages/sdk/wasm/oir_sdk_core.wasm",
			"packages/sdk/package.json",
		],
		api: "DEFAULT_SESSIONS_LIMIT",
		verify: "packages/sdk/test/client.test.ts",
		dependsOn: ["api-sdk-core", "cli-daemon-http"],
		gaps: [
			"L3：SDK v1 只暴露 list/jobs/subscribe/health/version——无单会话摘要（GET /api/sessions/{id}）与事件分页（GET /api/sessions/{id}/events）方法（F5 登记），只读面无写操作",
		],
		expect: "cd packages/sdk && bun test → 44 pass 0 fail（baseurl 4 / client 11 / errors 6 / sse 14 / wasm 9，含 wasm 默认 parserKind 证明与 TS 回退等价）；bun run typecheck（tsc --noEmit）与 bun run lint（biome check .）干净",
	}),
	"sdk-example": feature({
		status: "done",
		does: "workspace 消费者 packages/sdk-example（@oir/sdk-example）：quickstart 示例，以 \"@oir/sdk\": \"workspace:*\" 依赖 SDK，打印 version/health/sessions.list 摘要 JSON；无参时按 README 口径从 ~/.oir/profile/<profile>/daemon.json（默认 default，$OIR_PROFILE 覆盖）或全局 ~/.oir/daemon.json 发现 port/token（daemon 绑 127.0.0.1:0，写死端口是错的），找不到则报清晰用法错误退出 1；显式 <baseUrl> <token>（或 OIR_BASE_URL/OIR_TOKEN）优先；自带 biome check . lint script（被根 bun run lint / turbo lint 覆盖）与 tsc --noEmit typecheck，无 test script（turbo test 不会为它生成任务）",
		entry: "packages/sdk-example/src/index.ts",
		ui: ["packages/sdk-example/package.json", "packages/sdk-example/biome.json", "packages/sdk-example/tsconfig.json"],
		api: "@oir/sdk",
		dependsOn: ["api-sdk-ts"],
		expect: "cd packages/sdk-example && bun run src/index.ts <baseUrl> <token> → 打印 {version,health,count,sessions} JSON；无参且无 daemon.json 时 stderr 打 usage 错误退出 1（不再默认 127.0.0.1:8787）；bun run typecheck 与 bun run lint 退出 0；根 bun run lint 的 turbo 任务覆盖本包",
	}),
	"sdk-contract": feature({
		status: "done",
		does: "真实 daemon 契约测试 packages/sdk-contract（@oir/sdk-contract，test script 名 test:contract 故 turbo test 不需要预建 OIR_BIN）：临时 HOME 下起真 oir 二进制，5 个用例覆盖 sessions.list 默认 1000/钳制 1/钳制 5000/非法 -1→400、sessions.jobs 形状与 404、events.subscribe 全局续传/断线续传/per-session/裸 sinceSeq 400（SDK 与裸 HTTP 双验）、health/version 与 oir --version 一致 + 401/404、默认 wasm parser 激活",
		entry: "packages/sdk-contract/test/contract.test.ts",
		ui: ["packages/sdk-contract/test/support.ts", "packages/sdk-contract/package.json", "packages/sdk-contract/biome.json"],
		api: "withContract",
		verify: "packages/sdk-contract/test/contract.test.ts",
		dependsOn: ["api-sdk-ts", "api-axum-foundation"],
		gaps: [
			"L4：契约测试需 OIR_BIN 指向已构建的 oir 二进制（bun run test:contract 不进默认 check.sh/turbo 面），是 lead verify 的集成面而非每次 lint/features 门禁的一部分",
		],
		expect: "cd packages/sdk-contract && OIR_BIN=<oir 二进制> bun run test:contract → 5 pass 0 fail；bun run typecheck 与 bun run lint 退出 0",
	}),
	"sdk-size": feature({
		status: "done",
		does: "体积记账 docs/sdk-size.md（OIR-216 t05）：SDK 独立编译不打包进 CLI（cargo tree -p oir | grep -c oir-sdk → 0）；wasm 产物 packages/sdk/wasm/oir_sdk_core.wasm 149987 B raw / 66338 B gzip（sha256 079ef4c8…）；TS 包 raw/tar.gz（sdk 18 文件 230445/89940、sdk-example 4 文件 4492/1980、sdk-contract 5 文件 19207/5683）；CLI release binary main 基线 3437896 B → pre-merge dev head 3602440 B，增量 164544 B = t01 axum 164352 + t08 CORS/HEAD 192；合并 main codemode 提交 32346205 后 head 3606312 B，增量 168416 B = 164544 + 3872，Linux 门限 4707436 B（pre-merge 余量 1104996 B / 合并后余量 1101124 B）；Cargo.lock 112→132→133；附复现一键校验命令",
		entry: "docs/sdk-size.md",
		ui: ["docs/sdk-size.md", "packages/sdk/scripts/build-wasm.sh"],
		api: "oir_sdk_core.wasm",
		dependsOn: ["api-sdk-core", "api-axum-foundation"],
		expect: "docs/sdk-size.md 含三点表（main 基线 / 最终 dev head / 门限）+ wasm 与 TS 包字节 + 复现命令；stat -c %s packages/sdk/wasm/oir_sdk_core.wasm → 149987；gzip -9 -c packages/sdk/wasm/oir_sdk_core.wasm | wc -c → 66338；cargo tree -p oir | grep -c oir-sdk → 0",
	}),
	"sdk-docs": feature({
		status: "done",
		does: "SDK 文档与站点 API 页：packages/sdk/README.md（安装 workspace 依赖/不发布 npm/wasm 产物已提交与 build:wasm 重建、默认 profile 路径口径发现 daemon、quickstart、每方法参数/默认值/钳制/游标/续传语义、OirError 错误模型与 token 脱敏、wasm 用法与 parserKind 证明、SSE payload 不变但 axum 下分帧改 chunked+keep-alive、体积链接 docs/sdk-size.md、CLI 参数→HTTP API→SDK 方法映射表、F1-F5 在最终 axum 代码上复验）；站点 http-api.md 与 en/http-api.md 同步 axum 传输说明、/api/health + /api/version 路由与 SDK 接入章节（zh+en 对等）；packages/README.md 记录准入包与证据",
		entry: "packages/sdk/README.md",
		ui: [
			"apps/site/src/content/docs/http-api.md",
			"apps/site/src/content/docs/en/http-api.md",
			"packages/README.md",
		],
		api: "OirClient",
		dependsOn: ["api-sdk-ts", "api-axum-foundation"],
		gaps: [
			"L3：站点页面链接仓库内 packages/sdk/README.md 以路径文字呈现（站点不托管该文件），无自动链接检查；README/站点示例与 daemon 的语义对齐靠 F1-F5 人工复验与 sdk-contract 契约测试，不自动比对文档文本",
		],
		expect: "packages/sdk/README.md 含 安装/快速开始/API 参考/错误模型/WASM/体积/映射表/F1-F5 章节；apps/site/src/content/docs/http-api.md 与 en/http-api.md 均含默认 profile 路径口径（~/.oir/profile/<profile>/daemon.json、默认 ~/.oir/profile/default；全局注册表 ~/.oir/daemon.json）、axum 传输说明与 /api/health + /api/version；bun run features:check / features:drift / features:gate ok；cd apps/site && bun run typecheck && bun run build ok",
	}),
});