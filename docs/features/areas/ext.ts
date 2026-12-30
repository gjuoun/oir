// docs/features/areas/ext.ts — 「扩展面」11 行（原 docs/feature-map.md 表）。
import { makeDsl } from "@gjuoun/domain-ts";
import type { OirFields } from "../map.ts";

const { area, feature } = makeDsl<OirFields>();

export const ext = area("扩展面", {
	plugins: feature({
		status: "gap",
		does: "扩展面 plugins（~/.config/oi/plugins JS 插件加载与宿主 API）——M2 决定不做（dropped）：插件/quickjs 宿主不做",
		at: "crate::plane::quickjs（M2 决定不做 dropped）",
		entry: "crates/oir/src/kernel/codemode/mod.rs",
		expect: "rg -n 'mod plugins|struct Plugin|trait Plugin' crates/oir/src → 零命中（quickjs 引擎只服务于 codemode）",
		see: ["config-plugins", "flags-plugin"],
	}),
	hooks: feature({
		status: "done",
		does: "扩展面 hooks：session_start/user_prompt/before_tool/after_tool/stop/notification 的 shell runner——payload stdin + OIR_* env、exit 0/2/其他语义、字段合并、stop 最多 8 次 continue、notification turn_end；matcher 用 anchored 子集 |/\*，非法 pattern 退化精确匹配（与 oi regex 有差异）；无插件 hook seam（OIR-34 不做，插件 hook 入口已删）；hooks 代码与测试保留，但不在用户文档公开（site 文档不写 hooks，公开 schema 也不列 hooks）",
		entry: "crates/oir/src/kernel/hooks/mod.rs",
		ui: ["crates/oir/src/kernel/hooks/mod.rs", "crates/oir/src/kernel/hooks/types.rs", "crates/oir/src/kernel/turn/hooks_notice.rs"],
		api: '"session_start"',
		expect: "cargo test -p oir hooks → matcher/exit 语义/stop continue 用例绿",
	}),
	skills: feature({
		status: "gap",
		does: "扩展面 skills（SKILL.md 发现、提示注入与 /<name> 展开）——OIR-90 删除（故意不实现）：skills 模块与系统提示的 skills 段已移除，/name 作为普通 prompt 送模型",
		at: "crate::kernel::skills（已删除；OIR-90）",
		entry: "crates/oir/src/kernel/turn/prompt_sections.rs",
		expect: "rg -n 'expand_slash|Skills::load' crates/oir/src → 零命中；cargo test -p oir agent:: → system prompt 只剩 preamble",
		see: ["cli-skills"],
	}),
	commands: feature({
		status: "gap",
		does: "扩展面自定义 slash commands（Markdown 模板与 $ARGUMENTS 展开）——OIR-90 删除（故意不实现）：commands 模块已移除，slash 文本作为普通 prompt 原样送模型，不做展开或模型 pin",
		at: "crate::kernel::commands（已删除；OIR-90）",
		entry: "crates/oir/src/client/cli/mod.rs",
		expect: "rg -n 'CommandSet|prepare_command_prompt' crates/oir/src → 零命中；oir \"/foo bar\" 原样到达模型",
	}),
	prompts: feature({
		status: "partial",
		does: "扩展面 prompts：MCP prompt 的 list_prompts/get_prompt 与消息渲染（supervisor API only）；无模型面向工具与 slash 命令，插件 prompt 未做",
		entry: "crates/oir/src/kernel/mcp/supervisor.rs",
		ui: ["crates/oir/src/kernel/mcp/supervisor.rs", "crates/oir/src/kernel/mcp/render.rs"],
		api: "pub async fn list_prompts",
		expect: "cargo test -p oir mcp → list_prompts/get_prompt 用例绿",
	}),
	"subagent-profiles": feature({
		status: "done",
		does: "扩展面 subagent：模板化 subagent：无内置模板，preset 全部来自用户 agents/*.md 文件模板（frontmatter+body；tools 白名单在 reachable_defs 与 compact/tool_calls 执行层双层过滤；没有任何模板时三个 agent 工具不声明），子 agent 继承父 MCP supervisor、<cwd>、<project_context> 与 <active_agent name> 前缀，不派生子 agent",
		entry: "crates/oir/src/kernel/subagent/profile.rs",
		api: "pub const DEFAULT_CONTEXT: Context = Context::Fresh",
		expect: "cargo test -p oir subagent → 无内置默认模板/模板解析/prompt/steer/kill 三工具用例绿",
	}),
	"peer-acp": feature({
		status: "done",
		does: "扩展面 peer（ACP）：peer 模板（type: acp 外部 harness）——strict frontmatter 解析（须以 --- 开头并闭合、正文为 role prompt、description 必填、未知 key/非空无冒号行/重复 key 报错、env 须为 flow map {KEY: \"value\"} 或 {} 且空值/块式报错、command 须为 flow list 且首元素非空、支持 \\\" 转义与 \"\" 空 argv 元素）；项目层 <cwd>/.oir/peers/*.md 覆盖同名全局模板（项目模板一律拒绝并 fail-closed 覆盖、不回退全局；acp 只在用户层配置目录允许、项目层出现报 ERROR）；解析错误收集为 per-file 错误、列入 oir peers ERROR 行并排除出工具面、不致命；ACP stdio client（initialize/session/new/configOptions 驱动 set_model 或 set_config_option（config 项标识同时识别 `configId`/`id`，`configId` 为 null 时回退 `id`，effort 候选 `effort`/`effortLevel`，并采用每次 set_config_option 返回的新 `configOptions`）/session/prompt 收集 session/update/session/cancel，permission 自动选 allow 选项（优先 allow_always，其次任意 allow*，否则回 cancelled），通知队列 16 MiB 字节预算，子进程继承 daemon env 再叠加模板 env），首轮 session/prompt 发两个 text block（role prompt + task，正文为空只发 task）；report 为本轮 agent_message_chunk 拼接；一轮的 agent_message_chunk/agent_thought_chunk 分段合并为 peer_message 事件、tool_call/tool_call_update 按 toolCallId 折叠为 peer_tool 事件写入 peer session events 表（peer_spawn 与 peer_turn 之间，tainted；cancelled 轮同样带出 updates，protocol error 轮不保证 partial 事件），`oir session show` 对 peer 会话追加 clipped peer_events 段（普通会话不变）；JSON-RPC error 拼入 `error.data.details`（message/details 限长，空白 message 回退默认文案，details 为空但 data 含其他非空字段时回退拼接整份 data；JSON-RPC error 文本（message/details 及回退序列化的整份 data）与 stderr 尾部先清洗 C0/DEL/C1 控制字符（保留 \\n/\\t）：error 文本跳过前导空白后截断 1000 字符再 trim、判空；stderr 尾部先清洗再取末 5 条非空行、trim 后截断 1000 字符）；stderr 日志 `peer-<job>-stderr.log`（私有 0600，超 1 MiB 下次 spawn 截断清零，记录 spawn 前偏移只取本次新增尾部，读路径 O_NOFOLLOW/O_NONBLOCK + is_file/uid 校验并限长 4096 字节，timeout 错误同样附带，尾部控制字符清洗）；respawn 后 session/load 续用（不支持则报错提示新开；respawn 握手响应 cancel，取消按 cancelled 结算）；peer_steer 对运行中的 type: acp job 以同一 session 的第二条 session/prompt 送达（harness 把当前 turn 交给它：前一条 prompt 以 end_turn 结束、本轮等 steer prompt 的响应再结算；harness 忙时拒绝则在当前 prompt 结束后把文本作为同一轮的下一条 prompt 重发），无活动轮次/启动中/取消中回退排队（ack 带 fallback:true）；transcript 存配置目录 transcripts/peer-<job>-transcript.jsonl（配置目录解析失败回退 temp_dir/oir），usage external 记账不进父会话 token/费用合计（仍出现在 peer-result 文本），daemon 退出 kill 所有 child；idle job 保留续跑，注册表 512 条上限按 LRU 逐出最旧 idle；daemon 配置缓存指纹覆盖全局与项目 peers/*.md（扩展名大小写不敏感、跟随 symlink、悬空 symlink 回退 symlink_metadata 也进指纹）",
		entry: "crates/oir/src/kernel/peer/mod.rs",
		ui: [
			"crates/oir/src/kernel/peer/mod.rs",
			"crates/oir/src/kernel/peer/template.rs",
			"crates/oir/src/kernel/peer/template_parse.rs",
			"crates/oir/src/kernel/peer/acp.rs",
			"crates/oir/src/kernel/peer/acp_error.rs",
			"crates/oir/src/kernel/peer/acp_prompt.rs",
			"crates/oir/src/kernel/peer/acp_session.rs",
			"crates/oir/src/kernel/peer/session.rs",
		],
		api: "pub fn parse_peer_template",
		expect: "cargo test -p oir peer::tests::template → 严格解析/无冒号行/重复 key/flow map env 空值拒绝/引号与尾随垃圾/首元素非空/fail-closed 覆盖/项目层 type acp 拒绝用例绿；cargo test -p oir peer_lifecycle → set_model 与 set_config_option 应用、首轮双 text block、respawn+load、load 拒绝用例绿；cargo test -p oir peer::tests::config_options → set_config_option 返回新 configOptions 与 configId=null 回退 id 用例绿；cargo test -p oir peer::tests::stderr → stderr 尾部限长/偏移/符号链接与 FIFO 拒绝/timeout 附带用例绿；cargo test -p oir peer::tests::acp_reader → permission 选项与 error.data.details 限长/空 details 用例绿；cargo test -p oir peer::tests::hardening → 取消宽限强杀/坏帧/超长帧/transcript 权限用例绿；cargo test -p oir peer::tests::steer_acp → 第二条 session/prompt 交权与忙时拒绝后同轮重发用例绿；cargo test -p oir peer_events_mapping → 多 chunk 拼接/thought 分列/toolCallId 折叠/无关 kind 忽略/缺字段不 panic 用例绿；cargo test -p oir peer_events_job → job 级 kind 序列 peer_spawn/peer_message/peer_tool/peer_message/peer_turn、payload 与 cancelled updates 用例绿",
	}),
	"mcp-server": feature({
		status: "done",
		does: "扩展面 MCP server：config.json 的 mcp 键（user 层 + 项目层累加）；三种 transport 由 type 选择（stdio 子进程 newline-delimited JSON-RPC、streamable HTTP、legacy HTTP+SSE 的 endpoint 事件 + POST + 流回响应；省略 type 时 command 推断 stdio、url 推断 http）、initialize/tools/list/tools/call、目录为启动快照；OAuth 2.1、oir mcp 子命令与 SQLite 目录缓存留 follow-up",
		entry: "crates/oir/src/kernel/mcp/mod.rs",
		ui: ["crates/oir/src/kernel/mcp/mod.rs", "crates/oir/src/kernel/mcp/config.rs", "crates/oir/src/kernel/mcp/transport.rs", "crates/oir/src/kernel/mcp/transport_stdio.rs", "crates/oir/src/kernel/mcp/transport_sse.rs", "crates/oir/src/kernel/config/mod.rs"],
		api: "parse_mcp_value",
		expect: "cargo test -p oir mcp:: → http/sse/stdio/config 用例绿（stdio 假 server 握手/list/call/崩溃/badjson/超时/drop 杀子进程、sse endpoint+POST+id 匹配+超时、三 transport 配置形状与错误组合；--no-default-features 下 stdio 用例同样绿）",
		see: ["cli-sub-mcp"],
	}),
	"tls-feature": feature({
		status: "done",
		does: "Cargo feature tls（默认开）：关掉时 https 请求与 MCP HTTP/SSE transport 返回明确错误（不 panic；MCP stdio 不依赖 tls 照常可用），只保留自有 http1 客户端；lite 构建用 --no-default-features",
		entry: "crates/oir/Cargo.toml",
		ui: ["crates/oir/Cargo.toml", "crates/oir/src/kernel/transport/http1/mod.rs", "crates/oir/src/kernel/mcp/rpc.rs", "crates/oir/src/kernel/mcp/transport.rs"],
		api: 'tls = ["dep:rustls", "dep:tokio-rustls", "dep:webpki-roots"]',
		fields: ["crate: kernel::transport::post_stream"],
		expect: "cargo check -p oir --no-default-features --features tls → exit 0；cargo test -p oir --no-default-features lite_ → test ok: 2 passed（lite_tls_disabled_https_post_errors / lite_tls_disabled_mcp_http_errors）；cargo test -p oir --no-default-features mcp_stdio → stdio 用例绿（lite 下可用）",
	}),
	"wire-api": feature({
		status: "done",
		does: "扩展面 4 种 wire API：Anthropic Messages、OpenAI Responses、OpenAI Completions、Google Gemini——wire::select 一一映射",
		entry: "crates/oir/src/kernel/wire/mod.rs",
		ui: [
			"crates/oir/src/kernel/wire/mod.rs",
			"crates/oir/src/kernel/wire/anthropic/mod.rs",
			"crates/oir/src/kernel/wire/completions/mod.rs",
			"crates/oir/src/kernel/wire/responses/mod.rs",
			"crates/oir/src/kernel/wire/gemini/mod.rs",
		],
		api: "pub fn select",
		expect: "cargo test -p oir wire → 四家 build/parser 用例绿",
	}),
});
