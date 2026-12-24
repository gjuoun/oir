// docs/features/areas/flags.ts — 「flags」22 行（原 docs/feature-map.md 表）。
// flag 字面量不能当 api（`--` 前缀让 SDK drift 恒红），放 fields: ["flag: --x"]，由
// scripts/feature-gate.ts 用 rg 在 docs 外校验；clap 从字段名派生 long、源码里没有字面量的
// （--model / --help / --version）改绑定义处的真字面量。
import { makeDsl } from "@gjuoun/domain-ts";
import { STATUSES } from "../status.ts";

const { area, feature } = makeDsl(STATUSES);

const CLI = "crates/oir/src/client/cli/args.rs";
const NO_FLAG = "oir <flag> → clap 报 unexpected argument（flag 不存在）";

export const flags = area("flags", {
	print: feature({
		status: "done",
		does: "flag -p/--print：一次性提示并退出（不开 REPL）",
		ui: [CLI, "crates/oir/src/client/cli/mod.rs"],
		fields: ["oi: src/main.zig", "flag: --print"],
		expect: "cargo run -p oir -- -p hi → 回答后退出码 0",
	}),
	"prompt-file": feature({
		status: "done",
		does: "flag --prompt-file：从文件读取 prompt（≤16 MiB；- 读 stdin；空文件报错；与 -p、位置参数互斥）",
		ui: [CLI, "crates/oir/src/client/cli/prompt.rs"],
		api: "cannot use both -p and --prompt-file",
		fields: ["oi: src/main.zig", "flag: --prompt-file"],
		expect: "cargo test -p oir cli::tests::parse → --prompt-file 互斥/位置参数断言绿",
	}),
	"output-format": feature({
		status: "done",
		does: "flag --output-format：text / json / stream-json；json 由 TurnEvent observer seam 驱动",
		ui: [CLI, "crates/oir/src/kernel/turn/mod.rs"],
		api: "StreamJson",
		fields: ["oi: src/main.zig", "flag: --output-format"],
		expect: "cargo run -p oir -- -p hi --output-format json → 每行一个 JSON 事件",
	}),
	image: feature({
		status: "partial",
		does: "flag --image（可重复）：校验可读非空并按模型 input 能力校验（不支持 image 的模型发请求前报错），仍以 [image attached: <path>] 文本占位；缺图片 content block，留后续卡",
		ui: [CLI, "crates/oir/src/client/cli/prompt.rs", "crates/oir/src/client/cli/turn.rs"],
		fields: ["oi: src/main.zig", "flag: --image"],
		expect: "cargo test -p oir config_bind_image_input → 文本模型报 does not accept image input、视觉模型放行；cli::tests::parse 空文件/累积断言绿",
	}),
	file: feature({
		status: "done",
		does: "flag --file（可重复）：文本内联 ≤1 MiB，以 attached-file 块前置到 prompt；二进制报错；需要 -p/--prompt-file",
		ui: [CLI, "crates/oir/src/client/cli/prompt.rs"],
		api: "exceeds 1 MiB limit",
		fields: ["oi: src/main.zig", "flag: --file"],
		expect: "cargo test -p oir cli::tests::parse → --file 二进制/超 1 MiB/无 prompt 报错断言绿",
	}),
	session: feature({
		status: "done",
		does: "flag -s/--session：指定或恢复会话（id 不存在则报 no session）",
		ui: CLI,
		fields: ["oi: src/main.zig", "flag: --session"],
		expect: "cargo test -p oir cli::tests::output → --session 不存在报错断言绿",
	}),
	continue: feature({
		status: "done",
		does: "flag -c/--continue：继续当前目录最近会话（无则新建）",
		ui: CLI,
		fields: ["oi: src/main.zig", "flag: --continue"],
		expect: "cargo test -p oir cli::tests::output → --continue 选同 cwd 最新会话断言绿",
	}),
	"no-save": feature({
		status: "done",
		does: "flag --no-save：不持久化会话事件（内存 store 不落盘）；与 -c/-s 互斥",
		ui: [CLI, "crates/oir/src/kernel/config/mod.rs"],
		api: "cannot be used with --continue (-c)",
		fields: ["oi: src/main.zig", "flag: --no-save"],
		expect: "cargo test -p oir cli::tests::parse → --no-save 与 -c/-s 互斥断言绿",
	}),
	yes: feature({
		status: "partial",
		does: "flag -y/--yes：自动批准模式（mode=auto）已接；approvals + auto reviewer M2 决定不做（dropped），Review 按 deny",
		ui: [CLI, "crates/oir/src/kernel/gate/mod.rs"],
		fields: ["oi: src/main.zig", "flag: --yes"],
		expect: "cargo test -p oir cli::tests::parse → --yes 与 --yolo/--read-only 互斥断言绿",
	}),
	yolo: feature({
		status: "done",
		does: "flag --yolo：跳过审批（mode=yolo）",
		ui: CLI,
		fields: ["oi: src/main.zig", "flag: --yolo"],
		expect: "cargo test -p oir cli::tests::parse → --yolo 解析为 PermissionMode::Yolo",
	}),
	"read-only": feature({
		status: "done",
		does: "flag --read-only：只读模式（拒绝 write/shell/mcp 工具）；与 --yes/--yolo 互斥",
		ui: CLI,
		fields: ["oi: src/main.zig", "flag: --read-only"],
		expect: "cargo test -p oir cli::tests::parse → --read-only 解析断言绿",
	}),
	model: feature({
		status: "done",
		does: "flag -m/--model：从已配置 models 中选择模型（优先于 config model，未知 id 报错列出已配置 id）",
		ui: CLI,
		api: 'long = "model"',
		fields: ["oi: src/main.zig"],
		expect: 'rg -n \'long = "model"\' crates/oir/src/client/cli/args.rs → 1 行',
	}),
	effort: feature({
		status: "done",
		does: "flag --effort：推理 effort 级别（low/medium/high/xhigh/max）——覆盖 config effort，经 StreamOptions.effort 按模型 caps 由 resolve_effort 下发（anthropic output_config / responses reasoning / completions reasoning_effort）",
		ui: [CLI, "crates/oir/src/kernel/config/mod.rs", "crates/oir/src/kernel/wire/mod.rs"],
		api: "enum Effort",
		fields: ["oi: src/main.zig", "flag: --effort"],
		expect: "cargo test -p oir cli::tests::parse → 五个 effort 值接受、bogus 拒绝断言绿",
	}),
	fast: feature({
		status: "done",
		does: "flag --fast：fast 模式——覆盖 config fast，经 StreamOptions.fast 下发（responses/completions service_tier / anthropic speed=fast；模型 caps 不支持时不发）",
		ui: [CLI, "crates/oir/src/kernel/config/mod.rs", "crates/oir/src/kernel/wire/mod.rs"],
		fields: ["oi: src/main.zig", "flag: --fast"],
		expect: "cargo test -p oir cli::tests::parse → --fast 解析断言绿",
	}),
	"no-net": feature({
		status: "gap",
		does: "flag --no-net（禁用网络与 web 工具）——M2 决定不做（dropped）：无 OS sandbox/network 策略，web 工具也未做",
		at: "crate::client::cli（M2 决定不做 dropped）",
		fields: ["oi: src/main.zig"],
		expect: NO_FLAG,
		see: ["sandbox-scope"],
	}),
	db: feature({
		status: "gap",
		does: "flag --db（覆盖 SQLite 数据库路径）——OIR-30 删除：DB 由 OIR_CONFIG_DIR 决定（<config dir>/oir.db），传该 flag 直接报错",
		ui: "crates/oir/src/client/cli/tests/parse.rs",
		api: "db must no longer parse",
		fields: ["oi: src/main.zig"],
		expect: "cargo test -p oir cli::tests::parse → 「--db 不再解析」断言绿",
	}),
	"write-root": feature({
		status: "gap",
		does: "flag --write-root（追加可写根目录）——M2 决定不做（dropped）：sandbox 卡未合，flag 未做",
		at: "crate::kernel::scope（M2 决定不做 dropped）",
		fields: ["oi: src/main.zig"],
		expect: NO_FLAG,
		see: ["config-write-roots"],
	}),
	plugin: feature({
		status: "gap",
		does: "flag --plugin（加载指定插件文件）——M2 决定不做（dropped）：插件/quickjs 宿主不做",
		at: "crate::plane::quickjs（M2 决定不做 dropped）",
		fields: ["oi: src/main.zig"],
		expect: NO_FLAG,
		see: ["config-plugins", "ext-plugins"],
	}),
	"no-plugins": feature({
		status: "gap",
		does: "flag --no-plugins（禁用全部插件）——M2 决定不做（dropped）：插件/quickjs 宿主不做",
		at: "crate::plane::quickjs（M2 决定不做 dropped）",
		fields: ["oi: src/main.zig"],
		expect: NO_FLAG,
		see: ["config-plugins", "ext-plugins"],
	}),
	sandbox: feature({
		status: "gap",
		does: "flag --sandbox（启用 OS sandbox：off/on/require）——M2 决定不做（dropped）：OS sandbox 不做",
		at: "crate::plane::sandbox（M2 决定不做 dropped）",
		fields: ["oi: src/main.zig"],
		expect: NO_FLAG,
		see: ["config-sandbox", "sandbox-scope"],
	}),
	help: feature({
		status: "done",
		does: "flag -h/--help：clap 自动生成帮助（name oir、about 与各 flag 说明）",
		ui: CLI,
		api: 'about = "oir — a Rust-native coding agent runtime"',
		fields: ["oi: src/main.zig"],
		expect: "cargo run -p oir -- --help → 打印 Usage: oir [OPTIONS] 与 flag 列表",
	}),
	version: feature({
		status: "done",
		does: "flag -v/--version：打印版本（clap 读 CARGO_PKG_VERSION）",
		ui: "Cargo.toml",
		api: 'version = "0.0.1"',
		fields: ["oi: src/main.zig"],
		expect: "cargo run -p oir -- --version → oir 0.0.1",
	}),
});
