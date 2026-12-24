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
		does: "扩展面 subagent profiles：frontmatter 定义的 agent 类型，含内置 general/explore",
		ui: "crates/oir/src/kernel/subagent/profile.rs",
		api: 'name: "explore"',
		fields: ["oi: src/subagent.zig"],
		expect: "cargo test -p oir subagent → 内置 general/explore profile 用例绿",
	}),
	"mcp-server": feature({
		status: "done",
		does: "扩展面 MCP server：<config dir>/mcp.json + <cwd>/.oir/mcp.json；stdio/streamable HTTP、initialize/tools/list/tools/call、目录为启动快照；OAuth 2.1、oir mcp 子命令与 SQLite 目录缓存留 follow-up",
		ui: ["crates/oir/src/kernel/mcp/mod.rs", "crates/oir/src/kernel/mcp/config.rs", "crates/oir/src/kernel/mcp/transport.rs", "crates/oir/src/kernel/config/mod.rs"],
		api: "mcp.json",
		fields: ["oi: src/plane/mcp.zig", "oi: src/plane/mcp_http.zig", "oi: src/oauth.zig"],
		expect: "cargo test -p oir mcp → stdio/http/config 用例绿",
		see: ["cli-sub-mcp"],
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
