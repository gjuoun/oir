// docs/features/areas/ext.ts — 「扩展面」9 行（原 docs/feature-map.md 表）。
import { makeDsl } from "@gjuoun/domain-ts";
import type { OirFields } from "../map.ts";

const { area, feature } = makeDsl<OirFields>();

export const ext = area("扩展面", {
	plugins: feature({
		status: "gap",
		does: "扩展面 plugins（~/.config/oi/plugins JS 插件加载与宿主 API）——M2 决定不做（dropped）：插件/quickjs 宿主不做",
		at: "crate::plane::quickjs（M2 决定不做 dropped）",
		entry: "crates/oir/src/kernel/codemode/mod.rs",
		fields: ["oi: src/plane/plane.zig", "oi: src/plane/Isolate.zig"],
		expect: "rg -n 'mod plugins|struct Plugin|trait Plugin' crates/oir/src → 零命中（quickjs 引擎只服务于 codemode）",
		see: ["config-plugins", "flags-plugin"],
	}),
	hooks: feature({
		status: "done",
		does: "扩展面 hooks：session_start/user_prompt/before_tool/after_tool/stop/notification 的 shell runner——payload stdin + OIR_* env、exit 0/2/其他语义、字段合并、stop 最多 8 次 continue、notification turn_end；matcher 用 anchored 子集 |/\*，非法 pattern 退化精确匹配（与 oi regex 有差异）；插件 hook 仅留 call-order seam，待 OIR-34；hooks 代码与测试保留，但已从 oir 文档移除（site 文档不再写 hooks）",
		entry: "crates/oir/src/kernel/hooks/mod.rs",
		ui: ["crates/oir/src/kernel/hooks/mod.rs", "crates/oir/src/kernel/hooks/types.rs", "crates/oir/src/kernel/turn/hooks_notice.rs"],
		api: '"session_start"',
		fields: ["oi: src/hooks.zig"],
		expect: "cargo test -p oir hooks → matcher/exit 语义/stop continue 用例绿",
	}),
	skills: feature({
		status: "gap",
		does: "扩展面 skills（SKILL.md 发现、提示注入与 /<name> 展开）——OIR-90 删除（故意不实现）：skills 模块与系统提示的 skills 段已移除，/name 作为普通 prompt 送模型",
		at: "crate::kernel::skills（已删除；OIR-90）",
		entry: "crates/oir/src/kernel/turn/prompt_sections.rs",
		fields: ["oi: src/skills.zig"],
		expect: "rg -n 'expand_slash|Skills::load' crates/oir/src → 零命中；cargo test -p oir agent:: → system prompt 只剩 preamble",
		see: ["cli-skills"],
	}),
	commands: feature({
		status: "gap",
		does: "扩展面自定义 slash commands（Markdown 模板与 $ARGUMENTS 展开）——OIR-90 删除（故意不实现）：commands 模块已移除，slash 文本作为普通 prompt 原样送模型，不做展开或模型 pin",
		at: "crate::kernel::commands（已删除；OIR-90）",
		entry: "crates/oir/src/client/cli/mod.rs",
		fields: ["oi: src/commands.zig"],
		expect: "rg -n 'CommandSet|prepare_command_prompt' crates/oir/src → 零命中；oir \"/foo bar\" 原样到达模型",
	}),
	prompts: feature({
		status: "partial",
		does: "扩展面 prompts：MCP prompt 的 list_prompts/get_prompt 与消息渲染（supervisor API only）；无模型面向工具与 slash 命令，插件 prompt 未做",
		entry: "crates/oir/src/kernel/mcp/supervisor.rs",
		ui: ["crates/oir/src/kernel/mcp/supervisor.rs", "crates/oir/src/kernel/mcp/render.rs"],
		api: "pub async fn list_prompts",
		fields: ["oi: src/plane/plane.zig", "oi: src/plane/mcp.zig"],
		expect: "cargo test -p oir mcp → list_prompts/get_prompt 用例绿",
	}),
	"subagent-profiles": feature({
		status: "done",
		does: "扩展面 subagent：模板化 subagent：内置 worker 类型（始终可用、不可 disable，body 为中性通用 worker prompt：遵循任务指令、自主用工具、结束给简短报告）+ agents/*.md 文件模板（frontmatter+body；tools 白名单在 reachable_defs 与 compact/tool_calls 执行层双层过滤），worker 继承父 MCP supervisor、<cwd>、<project_context> 与 <active_agent name> 前缀，不派生子 agent",
		entry: "crates/oir/src/kernel/subagent/profile.rs",
		api: 'pub const NAME: &str = "worker"',
		fields: ["oi: src/subagent.zig"],
		expect: "cargo test -p oir subagent → worker 默认模板/模板解析/prompt/steer/kill 三工具用例绿",
	}),
	"mcp-server": feature({
		status: "done",
		does: "扩展面 MCP server：config.json 的 mcp 键（user 层 + 项目层累加）；streamable HTTP（stdio 已删除，OIR-90）、initialize/tools/list/tools/call、目录为启动快照；OAuth 2.1、oir mcp 子命令与 SQLite 目录缓存留 follow-up",
		entry: "crates/oir/src/kernel/mcp/mod.rs",
		ui: ["crates/oir/src/kernel/mcp/mod.rs", "crates/oir/src/kernel/mcp/config.rs", "crates/oir/src/kernel/mcp/transport.rs", "crates/oir/src/kernel/config/mod.rs"],
		api: "parse_mcp_value",
		fields: ["oi: src/plane/mcp.zig", "oi: src/plane/mcp_http.zig", "oi: src/oauth.zig"],
		expect: "cargo test -p oir mcp:: → http/config 用例绿；command 式 server 定义报 stdio removed 配置错误",
		see: ["cli-sub-mcp"],
	}),
	"tls-feature": feature({
		status: "done",
		does: "Cargo feature tls（默认开）：关掉时 https 请求与 MCP HTTP transport 返回明确错误（不 panic），只保留自有 http1 客户端；lite 构建用 --no-default-features",
		entry: "crates/oir/Cargo.toml",
		ui: ["crates/oir/Cargo.toml", "crates/oir/src/kernel/transport/http1/mod.rs", "crates/oir/src/kernel/mcp/rpc.rs", "crates/oir/src/kernel/mcp/transport.rs"],
		api: 'tls = ["dep:rustls", "dep:tokio-rustls", "dep:webpki-roots"]',
		fields: ["crate: kernel::transport::post_stream"],
		expect: "cargo check -p oir --no-default-features --features tls → exit 0；cargo test -p oir --no-default-features lite_ → test ok: 2 passed（lite_tls_disabled_https_post_errors / lite_tls_disabled_mcp_http_errors）",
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
		fields: ["oi: src/wire/anthropic.zig", "oi: src/wire/responses.zig", "oi: src/wire/completions.zig", "oi: src/wire/gemini.zig"],
		expect: "cargo test -p oir wire → 四家 build/parser 用例绿",
	}),
});
