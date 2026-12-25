// docs/features/areas/ext.ts — 「扩展面」8 行（原 docs/feature-map.md 表）。
import { makeDsl } from "@gjuoun/domain-ts";
import { STATUSES } from "../status.ts";

const { area, feature } = makeDsl(STATUSES);

export const ext = area("扩展面", {
	plugins: feature({
		status: "gap",
		does: "扩展面 plugins（~/.config/oi/plugins JS 插件加载与宿主 API）——M2 决定不做（dropped）：插件/quickjs 宿主不做",
		at: "crate::plane::quickjs（M2 决定不做 dropped）",
		fields: ["oi: src/plane/plane.zig", "oi: src/plane/Isolate.zig"],
		expect: "rg -n 'mod plugins|struct Plugin|trait Plugin' crates/oir/src → 零命中（quickjs 引擎只服务于 codemode）",
		see: ["config-plugins", "flags-plugin"],
	}),
	hooks: feature({
		status: "done",
		does: "扩展面 hooks：session_start/user_prompt/before_tool/after_tool/stop/notification 的 shell runner——payload stdin + OIR_* env、exit 0/2/其他语义、字段合并、stop 最多 8 次 continue、notification turn_end/approval；matcher 用 anchored 子集 |/\*，非法 pattern 退化精确匹配（与 oi regex 有差异）；插件 hook 仅留 call-order seam，待 OIR-34",
		ui: ["crates/oir/src/kernel/hooks/mod.rs", "crates/oir/src/kernel/hooks/types.rs", "crates/oir/src/kernel/turn/hooks_notice.rs"],
		api: '"session_start"',
		fields: ["oi: src/hooks.zig"],
		expect: "cargo test -p oir hooks → matcher/exit 语义/stop continue 用例绿",
	}),
	skills: feature({
		status: "done",
		does: "扩展面 skills：SKILL.md 目录发现、提示注入与 /<name> 展开",
		ui: ["crates/oir/src/kernel/skills/mod.rs", "crates/oir/src/kernel/skills/render.rs", "crates/oir/src/kernel/agent/mod.rs"],
		api: "pub fn expand_slash",
		fields: ["oi: src/skills.zig"],
		expect: "cargo test -p oir skills → discovery/validation/render 用例绿",
		see: ["cli-skills"],
	}),
	commands: feature({
		status: "done",
		does: "扩展面 自定义 slash commands：<config dir>/commands 与 <cwd>/.oir/commands 的 Markdown 模板；$ARGUMENTS/$1..$9 展开、模型 pin；-p 与 --prompt-file 均走展开；内置 slash 命令仍 todo 归 M4",
		ui: ["crates/oir/src/kernel/commands/mod.rs", "crates/oir/src/kernel/commands/expand.rs", "crates/oir/tests/commands_e2e.rs"],
		api: "$ARGUMENTS",
		fields: ["oi: src/commands.zig"],
		expect: "cargo test -p oir --test commands_e2e → 用户层/项目层加载与展开用例绿",
	}),
	prompts: feature({
		status: "partial",
		does: "扩展面 prompts：MCP prompt 的 list_prompts/get_prompt 与消息渲染（supervisor API only）；无模型面向工具与 slash 命令，插件 prompt 未做",
		ui: ["crates/oir/src/kernel/mcp/supervisor.rs", "crates/oir/src/kernel/mcp/render.rs"],
		api: "pub async fn list_prompts",
		fields: ["oi: src/plane/plane.zig", "oi: src/plane/mcp.zig"],
		expect: "cargo test -p oir mcp → list_prompts/get_prompt 用例绿",
	}),
	"subagent-profiles": feature({
		status: "done",
		does: "扩展面 subagent：唯一内置 worker 类型（继承父工具与权限，不派生子 agent）",
		ui: "crates/oir/src/kernel/subagent/profile.rs",
		api: 'pub const NAME: &str = "worker"',
		fields: ["oi: src/subagent.zig"],
		expect: "cargo test -p oir subagent → worker 单类型/无 type schema 用例绿",
	}),
	"mcp-server": feature({
		status: "done",
		does: "扩展面 MCP server：config.json 的 mcp 键（user 层 + 项目层累加）；stdio/streamable HTTP、initialize/tools/list/tools/call、目录为启动快照；OAuth 2.1、oir mcp 子命令与 SQLite 目录缓存留 follow-up",
		ui: ["crates/oir/src/kernel/mcp/mod.rs", "crates/oir/src/kernel/mcp/config.rs", "crates/oir/src/kernel/mcp/transport.rs", "crates/oir/src/kernel/config/mod.rs"],
		api: "parse_mcp_value",
		fields: ["oi: src/plane/mcp.zig", "oi: src/plane/mcp_http.zig", "oi: src/oauth.zig"],
		expect: "cargo test -p oir mcp → stdio/http/config 用例绿",
		see: ["cli-sub-mcp"],
	}),
	"tls-feature": feature({
		status: "done",
		does: "Cargo feature tls（默认开）：关掉时 https 请求与 MCP HTTP transport 返回明确错误（不 panic），只保留自有 http1 客户端；lite 构建用 --no-default-features",
		ui: ["crates/oir/Cargo.toml", "crates/oir/src/kernel/transport/post.rs", "crates/oir/src/kernel/mcp/rpc.rs", "crates/oir/src/kernel/mcp/transport.rs"],
		api: 'tls = ["dep:reqwest"]',
		fields: ["crate: kernel::transport::post"],
		expect: "cargo check -p oir --no-default-features --features image → exit 0；bash scripts/oir-test.sh --no-default-features lite_ → test ok: 3 passed",
	}),
	"wire-api": feature({
		status: "done",
		does: "扩展面 4 种 wire API：Anthropic Messages、OpenAI Responses、OpenAI Completions、Google Gemini——wire::select 一一映射",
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
