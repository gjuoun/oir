// docs/features/areas/tools.ts — 「工具」16 行（原 docs/feature-map.md 表）。
// M2-T10 起工具面对齐 vanilla PI 的 4 个（read/write/edit/bash）+ process/agent/codemode
// 与 M3 的两个 MCP 资源工具；其余 gap（不下沉 / M2 决定不做 dropped）。
import { makeDsl } from "@gjuoun/domain-ts";
import { STATUSES } from "../status.ts";

const { area, feature } = makeDsl(STATUSES);

const FILES = "crates/oir/src/tools/files/mod.rs";
const REGISTRY = "crates/oir/src/tools/mod.rs";
const NOT_SUNK = "rg -n \"<name>\" crates/oir/src/tools → 零命中（未下沉）";

export const tools = area("工具", {
	"image-feature": feature({
		status: "done",
		does: "Cargo feature image（默认开）：关掉时 read 对图片返回 omitted 文本（与不支持的转换一致），image 依赖不编译；lite 构建用 --no-default-features",
		ui: ["crates/oir/Cargo.toml", "crates/oir/src/tools/files/image_resize.rs", "crates/oir/src/tools/files/image_resize_impl.rs"],
		api: 'image = ["dep:image"]',
		fields: ["crate: tools::files::image_resize"],
		expect: "cargo check -p oir --no-default-features --features tls → exit 0；bash scripts/oir-test.sh --no-default-features lite_ → test ok: 3 passed",
	}),
	read: feature({
		status: "done",
		does: "工具 read：读文本（offset/limit）/列目录/看图（png/jpeg/gif/webp/bmp，pi 管线：bmp→png、EXIF 转正、≤2000×2000 且 base64 <4.5 MiB 原样发、否则 PNG/JPEG 候选缩放；超限/守卫走 omit 文本；以 image block 发给模型，四家 wire 承载，重放保留）",
		ui: [FILES, REGISTRY, "crates/oir/src/tools/files/image.rs", "crates/oir/src/tools/files/image_resize.rs", "crates/oir/src/tools/files/image_meta.rs", "crates/oir/src/tools/specs.rs"],
		api: 'name: "read"',
		fields: ["oi: src/tools.zig", "oi: src/media.zig"],
		expect: "cargo test -p oir tools::tests::read_image → png/jpeg/gif/webp/bmp、缩放/转换/omit/EXIF 与二进制非图片用例绿；bash scripts/oir-read-image-e2e.sh → 真二进制 e2e 绿",
	}),
	write: feature({
		status: "done",
		does: "工具 write：创建/覆盖文件并记录改前快照",
		ui: [FILES, "crates/oir/src/tools/specs.rs"],
		api: 'name: "write"',
		fields: ["oi: src/tools.zig"],
		expect: "cargo test -p oir tools → write 改前快照用例绿",
	}),
	edit: feature({
		status: "done",
		does: "工具 edit：精确串替换（old_string/new_string/replace_all）",
		ui: [FILES, "crates/oir/src/tools/specs.rs"],
		api: 'name: "edit"',
		fields: ["oi: src/tools.zig"],
		expect: "cargo test -p oir tools → edit 唯一匹配/replace_all 用例绿",
	}),
	bash: feature({
		status: "partial",
		does: "工具 bash：执行命令（超时、后台、写路径）；background: true 后台已支持并立即返回 job 句柄；write_paths 仍忽略（无 OS sandbox）",
		ui: [FILES, "crates/oir/src/tools/shell/mod.rs", "crates/oir/src/tools/specs.rs"],
		api: 'name: "bash"',
		fields: ["oi: src/tools.zig"],
		expect: "cargo test -p oir tools::tests::bash → 后台 job 句柄与超时用例绿",
	}),
	process: feature({
		status: "done",
		does: "工具 process：管理后台 bash job（action list/status/kill，kill 杀进程组）",
		ui: "crates/oir/src/tools/shell/process.rs",
		api: 'enum": ["list", "status", "kill"]',
		fields: ["oi: src/shells.zig"],
		expect: "cargo test -p oir shell → list/status/kill 用例绿",
	}),
	grep: feature({
		status: "gap",
		does: "工具 grep（正则搜索文件内容，gitignore 感知）——不下沉：M2-T10 起工具面对齐 vanilla PI 的 4 个（read/write/edit/bash），见 OIR-28",
		ui: "crates/oir/src/tools/specs.rs",
		fields: ["oi: src/search.zig"],
		expect: NOT_SUNK,
	}),
	glob: feature({
		status: "gap",
		does: "工具 glob（按 glob 找文件，最新优先）——不下沉：M2-T10 起工具面对齐 vanilla PI 的 4 个（read/write/edit/bash），见 OIR-28",
		ui: "crates/oir/src/tools/specs.rs",
		fields: ["oi: src/search.zig"],
		expect: NOT_SUNK,
	}),
	"bash-output": feature({
		status: "gap",
		does: "工具 bash_output（读取后台 shell 输出）——不下沉：M2 决定不做（dropped），改用 process 工具（action: status）",
		ui: "crates/oir/src/tools/shell/process.rs",
		fields: ["oi: src/shells.zig"],
		expect: NOT_SUNK,
	}),
	"bash-kill": feature({
		status: "gap",
		does: "工具 bash_kill（终止后台 shell）——不下沉：M2 决定不做（dropped），改用 process 工具（action: kill，杀进程组）",
		ui: "crates/oir/src/tools/shell/process.rs",
		fields: ["oi: src/shells.zig"],
		expect: NOT_SUNK,
	}),
	"web-fetch": feature({
		status: "gap",
		does: "工具 web_fetch（抓取 URL 转 Markdown/文本/图片）——M2 决定不做（dropped）：web 工具不做",
		at: "crate::tools::web（M2 决定不做 dropped）",
		fields: ["oi: src/web.zig"],
		expect: "rg -n 'fn web_fetch|mod web' crates/oir/src/tools → 零命中",
	}),
	"web-search": feature({
		status: "gap",
		does: "工具 web_search（网络搜索）——M2 决定不做（dropped）：web 工具不做",
		at: "crate::tools::web（M2 决定不做 dropped）",
		fields: ["oi: src/web.zig"],
		expect: "rg -n 'fn web_search|mod web' crates/oir/src/tools → 零命中",
	}),
	agent: feature({
		status: "done",
		does: "工具 agent：启动唯一 worker 子 agent（fresh/fork/worktree/background）；可在 codemode 内 await 并发调用（受 subagent_max_parallel 限流），父子会话与 worktree 在 turn loop 内处理",
		ui: ["crates/oir/src/kernel/subagent/mod.rs", "crates/oir/src/kernel/turn/subagent.rs"],
		api: "worktree",
		fields: ["oi: src/subagent.zig"],
		expect: "cargo test -p oir subagent → worker spawn/worktree/无 type schema 用例绿；cargo test -p oir codemode → codemode 内 agent 用例绿",
	}),
	"tool-search": feature({
		status: "gap",
		does: "工具 tool_search（发现延迟加载的 plugin/MCP/web 工具）——M2 决定不做（dropped）：延迟加载工具面不做",
		at: "crate::plane::quickjs（M2 决定不做 dropped）",
		fields: ["oi: src/plane/plane.zig"],
		expect: "rg -n 'tool_search' crates/oir/src/tools → 零命中",
	}),
	codemode: feature({
		status: "done",
		does: "工具 codemode：运行 JS 编排多次工具调用（rquickjs；堆上限/超时/cancel；tools.agent 返回 Promise 可 await，受 subagent_max_parallel 限流，等待子 agent 顺延 deadline）",
		ui: ["crates/oir/src/kernel/codemode/mod.rs", "crates/oir/src/kernel/turn/tool_calls.rs"],
		api: "rquickjs",
		fields: ["oi: src/plane/codemode.zig", "oi: src/plane/plane.zig"],
		expect: "cargo test -p oir codemode → 堆上限/超时/cancel/async agent 用例绿",
	}),
	"list-mcp-resources": feature({
		status: "done",
		does: "工具 list_mcp_resources：列出 MCP 资源（有 MCP server 连接时才出现；Meta 分类；server 可选）",
		ui: ["crates/oir/src/kernel/mcp/mod.rs", "crates/oir/src/kernel/dispatch/mod.rs"],
		api: "list_mcp_resources",
		fields: ["oi: src/plane/plane.zig"],
		expect: "cargo test -p oir mcp → resources 用例绿",
	}),
	"read-mcp-resource": feature({
		status: "done",
		does: "工具 read_mcp_resource：读取 MCP 资源（contents[].text 渲染，blob 命名回退；server+uri 必填）",
		ui: ["crates/oir/src/kernel/mcp/mod.rs", "crates/oir/src/kernel/mcp/render.rs"],
		api: "read_mcp_resource",
		fields: ["oi: src/plane/plane.zig"],
		expect: "cargo test -p oir mcp → read_mcp_resource 渲染用例绿",
	}),
});
