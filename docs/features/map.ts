// docs/features/map.ts — the single source of truth for oir's feature map (OIR-47).
// There is no generated markdown view: the map lives in domain-ts code only and
// `bun run features` renders it to stdout on demand; `bash scripts/check.sh features`
// fails when the structure, a pointer, typecheck or the gate check is red.
//
// Conventions (replace the back-fill rules the legacy markdown table carried):
//   - `status` vocabulary is repo-local (STATUSES/LABELS live in this file, per
//     @gjuoun/domain-ts 0.3.0): done / partial / todo (not built) / gap (decided not
//     to build, or known missing).
//   - `does` is present-tense behaviour; `expect` is an observable assertion (a command
//     and what it must print) — human-checked text: no gate executes `expect`, so keep
//     counts out of it or accept that they drift.
//   - core fields (0.3.0) are `entry` / `dependsOn` / `expect`; `dependsOn` is an
//     optional checkable edge between keys (a dangling reference fails check).
//   - pointers: `entry` is required on every node (a file string, or { file, symbol })
//     and is the file the SDK drift gate checks exists; `ui` is the secondary-file
//     array (`string[]`); a real code literal → `api` (never start it with `--`: the
//     SDK drift gate runs rg without `-e`, so a flag-shaped api can never pass);
//     nothing landed yet → `at: "crate::…"` keeps the planned module.
//   - `fields` keeps the extra facts: `flag: --x` (checked by
//     scripts/feature-gate.ts with rg outside docs/), `crate: <module>`.
//   - `verify` (optional Pointer) names the executable check for a node and
//     `gaps` lists open debt (one specific line each; dropped when a later
//     task lands the mechanism) — scripts/guardrail.ts checks every verify
//     pointer exists and every gaps value is a non-empty string array (0.3.0
//     check/drift still ignore both), and docs/guardrails.md reads them.
//   - keys derive from nesting: area key + segment, e.g. `flags-print`, `cli-slash-help`.
//   - the `build` area lives here (it describes the repo's own skeleton, this file
//     included); every other area is under ./areas/ and composed below.
//   - the old internal featuremap gate (the m0 arch check's `--stage featuremap`)
//     is retired (H1-T9): `bash scripts/check.sh features` is the only feature-map gate.
import { makeDsl } from "@gjuoun/domain-ts";
import type { ApiPointer, Pointer } from "@gjuoun/domain-ts";
import { api } from "./areas/api.ts";
import { cli } from "./areas/cli.ts";
import { config } from "./areas/config.ts";
import { ext } from "./areas/ext.ts";
import { flags } from "./areas/flags.ts";
import { sandbox } from "./areas/sandbox.ts";
import { session } from "./areas/session.ts";
import { tools } from "./areas/tools.ts";

export const STATUSES = ["done", "partial", "todo", "gap"] as const;
export type Status = (typeof STATUSES)[number];
export const LABELS: Record<Status, string> = {
	done: "已实现",
	partial: "部分实现",
	todo: "未实现",
	gap: "缺失",
};

export interface OirFields {
	readonly status: Status;
	readonly does: string;
	readonly api?: ApiPointer;
	readonly at?: string;
	readonly fields?: readonly string[];
	readonly see?: readonly string[];
	readonly ui?: readonly string[];
	readonly verify?: Pointer;
	readonly gaps?: readonly string[];
}

const { area, feature, defineMap } = makeDsl<OirFields>();

const build = area("构建", {
	hello: feature({
		status: "done",
		does: "oir hello binary：main 只转进 client::cli::run，--version 打印 oir 0.0.16",
		entry: "apps/oir/src/main.rs",
		api: "oir::client::cli::run",
		expect: "cargo run -p oir -- --version → oir 0.0.16",
	}),
	"web-panel": feature({
		status: "done",
		does: "embedded web panel (feature ui): daemon serves panel on loopback HTTP plane (root and subresources via unauthenticated fallback, API still needs bearer token), `oir ui` auto-starts current profile daemon and prints loopback URL with #token= fragment to open browser; panel is read-only (GET list/detail + SSE live events), hand-filled URL+token form is the alternative to fragment bootstrap; without ui feature `oir ui` reports missing feature and exits nonzero",
		entry: "apps/oir/src/client/daemon/http.rs",
		ui: ["apps/panel/App.tsx", "apps/oir/src/client/cli/ui.rs", "apps/oir/src/client/daemon/ui_assets.rs"],
		api: "serve_fallback",
		verify: "apps/panel/e2e-web.mjs",
		gaps: [
			"L2：panel formatter gate 未启用——lint 已落地（apps/panel/biome.json extends biome.jsonc，linter preset recommended（leg-06，与 @oir/site 一致；*.test.ts style/noNonNullAssertion off），lint script=biome lint .，@biomejs/biome ^2.2.0 devDependency），但存量未按 Biome formatter 排版（tab/100 下 format --write 实测改约 794 行 TS/TSX + 595 行 e2e-web.mjs），启用 format gate（biome check）留专用 format commit（owner：panel 维护者）；nsh 版本仍只在 .github/workflows/ci.yml:36-39 钉 v0.11.1",
			"L5：panel-unit 节点真边已落地（build-panel-unit dependsOn build-web-panel）；该边只由 e2e:web 支撑（对真实 daemon 以 headless Chrome 覆盖手填 URL+token、会话详情与 SSE 实时进 DOM）——五个 *.test.ts 是 daemon-free 纯单测（stream.test.ts 用 stub/recording FetchFn，无 daemon/网络），不构成对真实 daemon 的依赖；SSE/流式状态仍无 timing 场景枚举行，只靠确定性单测与 e2e 间接覆盖——pilot：后续 leg 给 stream 重连/乱序帧补最小场景枚举，不在本 task 硬造边",
			"L4（终态实测）：46 个 nsh test 用例两连绿（46/46，每次 <1s；五个 *.test.ts grep 无 HOME/env 面、temp HOME 下亦 46/46 且 HOME 无写入）已进默认 panel stage（scripts/check.sh:244，nsh check 之后、package 之前，temp HOME 包裹），CI 经既有 panel stage 命令（.github/workflows/ci.yml:42）一并覆盖、无需改 ci.yml；e2e:web 两连绿（含脚本自建 cargo build --features ui，热跑 18.1s，复用 CARGO_TARGET_DIR）但不进默认 gate：chromeCandidates（apps/panel/e2e-web.mjs:64-70）只有 $OIR_E2E_CHROME、/Applications/Google Chrome 与 macOS playwright 缓存路径，CI ubuntu 无 Chrome；改走 opt-in panel-e2e stage（bash scripts/check.sh panel-e2e，等价手动 cd apps/panel && bun run e2e:web）；pilot 条件：chromeCandidates 补 linux 路径且 CI 装 Chrome（并缓存 cargo build）后，两连绿且总耗时 ≤3 分钟再议进默认 panel stage 末尾。HOME 面已核：seed/serve daemon 以临时 HOME+OIR_CONFIG_DIR 起（e2e-web.mjs:79-83）、Chrome --user-data-dir 同根，cargo build 步只写 CARGO_HOME/目标目录构建缓存",
			"L1：panel tsconfig 只 extends 生成的 .nsh/tsconfig.json（apps/panel/tsconfig.json:2，生成文件不入库）——生成文件实测：strict=true、无 noUncheckedIndexedAccess（缺席即关）、jsx=preserve + jsxImportSource=nsh、target=ES2023（nsh package 生成后已删 .nsh/）；根 tsconfig include 不含 panel 源码是现行设计（仅 docs/features+scripts），结论登记于此与 workspace/site 节点，收紧/扩 include 不在本 milestone（pilot，owner：后续 leg）",
			"L2：guardrail no-comments panel 试点存量 243 条 comment-bearing lines（19 文件，scripts/guardrail-baseline.json shrink-only ledger equality ratchet）——shrink owner = panel 维护者：panel .ts/.tsx 改动时同 commit 删除注释并降账，清零删行，禁止新增注释顶格；扩围 site/scripts/docs-features 由 guardrail follow-up leg seeding（登记于 guardrail 节点 gaps）",
		],
		expect: "cd apps/panel && bun run e2e:web -> E2E PASS against real daemon (page loads with top bar, + Daemon dialog hand-filled URL+token shows seeded session card on the status board, conversation sheet opens, second turn marker arrives in open page DOM via SSE); cargo run -p oir --features ui -- --version prints version; binary without ui feature running `oir ui` reports built without the ui feature and exits 1; panel stage = nsh check + nsh test（46 用例，temp HOME，scripts/check.sh:244）+ package+build，CI panel stage 同步覆盖；e2e:web 不在默认 gate、走 opt-in panel-e2e stage（bash scripts/check.sh panel-e2e；前置本机 Chrome + cargo build --features ui 由脚本自建），46 用例验收面见 build-panel-unit 节点",
	}),
	"panel-unit": feature({
		status: "done",
		does: "panel lib 单测与浏览器 e2e 面：apps/panel/src/lib 五个 *.test.ts（board/client/detail/sessions/stream）以 nsh test 覆盖纯逻辑（board 分桶与成本、REST/SSE client、detail 历史分页与 tool 配对、sessions swarm tree 与多 daemon 聚合、stream 重连游标/退避与 store），e2e-web.mjs 对真实 daemon 以 headless Chrome 覆盖手填 URL+token、会话详情与 SSE 实时推送进 DOM",
		entry: "apps/panel/package.json",
		ui: ["apps/panel/e2e-web.mjs", "apps/panel/src/lib/board.test.ts", "apps/panel/src/lib/client.test.ts", "apps/panel/src/lib/detail.test.ts", "apps/panel/src/lib/sessions.test.ts"],
		api: "nsh test",
		verify: "apps/panel/src/lib/stream.test.ts",
		dependsOn: ["build-monorepo-workspace", "build-web-panel"],
		gaps: [
			"L4（终态实测）：46 个 nsh test 用例已进默认 panel stage（scripts/check.sh:244，nsh check 后、package 前，temp HOME 包裹；两连 46/46、每次 <1s；CI 经既有 ci.yml:42 panel stage 命令一并跑，ci.yml 未改），且五个 *.test.ts 无 HOME/env 面（grep 实测、temp HOME 实测）；e2e:web 不进默认 gate（两连绿、热跑 18.1s，但 chromeCandidates 仅 mac 路径/$OIR_E2E_CHROME，CI ubuntu 无 Chrome 可用）——opt-in 入口 bash scripts/check.sh panel-e2e（等价手动 cd apps/panel && bun run e2e:web），pilot：补 linux Chrome 路径 + CI 装 Chrome 后两连绿 ≤3 分钟再议默认（详见 build-web-panel gaps）",
			"L4：无 property-based 测试覆盖 seq/游标算术——pilot（owner：panel 测试维护者/后续 leg）：先给 stream/detail 的 seq 与重连游标加 property 用例，与 guardrails 节点 L4 pilot 同步登记",
		],
		expect: "cd apps/panel && bun run test（nsh test）→ 46 用例全过（board.test.ts 6 / client.test.ts 12 / detail.test.ts 10 / sessions.test.ts 10 / stream.test.ts 8，覆盖 board 分桶与成本、REST Bearer/401 脱敏与 SSE parser、detail 历史分页与 tool 配对、sessions swarm tree 与多 daemon 聚合、stream 重连游标/退避与 store）；该 46 用例在默认 panel stage 内执行（temp HOME，nsh check 后、package 前）；cd apps/panel && bun run e2e:web → E2E PASS（真实 daemon + headless Chrome，证明文件 apps/panel/e2e-web.mjs，不在默认 gate，走 opt-in panel-e2e stage）",
	}),
	"site": feature({
		status: "done",
		does: "apps/site 静态站点（@oir/site，Astro）：内容文档与 config.schema.json 示例校验、React 交互区，lint/schema:check/typecheck/build 四面各由 apps/site/package.json 的同名 script 自有验收，turbo lint 面经根任务分派",
		entry: "apps/site/package.json",
		ui: ["apps/site/scripts/config-schema-check.ts", "apps/site/tsconfig.json", "apps/site/astro.config.mjs", "apps/site/public/schema/config.schema.json"],
		verify: "apps/site/scripts/config-schema-check.ts",
		dependsOn: ["build-monorepo-workspace"],
		gaps: [
			"L3：verify 只证明 apps/site/scripts/config-schema-check.ts 存在（drift 只验存在），lint/typecheck/build 三命令是人读 expect、无自动证明文件进 check.sh——check.sh lint stage 只跑 turbo lint + site schema:check（pilot，owner：后续 leg：site typecheck/build 是否进 check.sh 默认面待机制决策）",
			"L1：site strict 来自 astro 包（apps/site/tsconfig.json:2 extends astro/tsconfigs/strict），根 tsconfig include 只覆盖 docs/features+scripts 是现行设计——扩根 include 或收紧选项不在本 milestone，pilot：收紧与否由后续 leg 登记评估",
		],
		expect: "cd apps/site && bun run lint（lint script = biome check .，即 biome lint 面）→ 退出 0；cd apps/site && bun run schema:check → ok: config schema（doc JSON examples 对 public/schema/config.schema.json 校验通过、negatives 被拒、positives 被接受）；cd apps/site && bun run typecheck → astro check 无错误（astro typecheck 面）；cd apps/site && bun run build → astro build 生成站点产物；以上四命令为人工执行验收，verify 文件只证明 schema:check 脚本存在",
	}),
	"monorepo-workspace": feature({
		status: "done",
		does: "bun workspaces monorepo 骨架（与 Cargo workspace 区分）：根包 oir（private、name 保留无被引用）以 workspaces apps/*+packages/* 纳管 apps 的 @oir/panel、@oir/site 与 packages 下三个真实成员 @oir/sdk（OIR-216 t03 core TS 包）+ 两个消费者 @oir/sdk-example、@oir/sdk-contract（packages/README.md 准入已满足：≥2 消费者、@oir/<name>、自带 lint script），turbo 四任务 typecheck/lint/test/build 编排各成员同名 script（packages 各包 lint/typecheck 经 turbo lint/typecheck 覆盖），bunfig hoisted linker 统一依赖布局",
		entry: "turbo.json",
		ui: ["package.json", "bunfig.toml", "packages/README.md", "packages/sdk/package.json", "packages/sdk-example/package.json", "packages/sdk-contract/package.json"],
		api: "apps/*",
		verify: "turbo.json",
		gaps: [
			"L4（终态核实）：turbo test 任务面覆盖 @oir/panel（nsh test，cache=false 每次真跑）与 @oir/sdk（bun test 44 用例）；@oir/site 与 @oir/sdk-example 无 test script（turbo 为其生成零任务、非静默跳过已声明 script）；@oir/sdk-contract 的 script 名为 test:contract（故意不被 turbo test 跑，避免需要预建 OIR_BIN）——site 等价证明面 = turbo typecheck（astro check）+ check.sh lint stage 的 schema:check；root turbo test（及 bun run check 的 test 段）不等于全仓测试面（Rust 面在 check.sh test/unit）",
			"L2（packages 准入已兑现，OIR-216 t03）：packages/ 不再 reserved——@oir/sdk（core）+ @oir/sdk-example + @oir/sdk-contract 三个 workspace 成员，满足 packages/README.md 准入（≥2 消费者、@oir/<name>、自带 biome check . lint script 被 turbo lint 覆盖）；后续包仍按同规则准入并同 commit 更新本节点与 workspace 节点",
		],
		expect: 'turbo 入口 = 根 bun run check（turbo run typecheck lint test build，package.json:20）与根 bun run lint/test/build（各 turbo run <task>）；根 bun run typecheck 是另一条面（tsc --noEmit 只覆 docs/features+scripts，不经 turbo，见 workspace 节点）。turbo.json 四任务分派到 workspace 成员的同名 scripts：typecheck×5（@oir/panel nsh check、@oir/site astro check、@oir/sdk / @oir/sdk-example / @oir/sdk-contract 各 tsc --noEmit）、lint×5（@oir/panel biome lint .、@oir/site biome check .、@oir/sdk / @oir/sdk-example / @oir/sdk-contract 各 biome check .）、build×2（@oir/panel 与 @oir/site，dependsOn ^build+typecheck）、test×2（@oir/panel nsh test，dependsOn build 且 cache=false；@oir/sdk bun test 44 用例）——@oir/site 与 @oir/sdk-example 无 test script 故无 test 任务；@oir/sdk-contract 的 script 名是 test:contract，故意不被 turbo test 跑（turbo test 保持不需要预建 OIR_BIN 的二元面）；package.json workspaces 含 apps/* 与 packages/*，packages/ 有 README.md + sdk/sdk-example/sdk-contract 三包（bun.lock 同步 workspace 条目）；bunfig.toml 含 linker = "hoisted"；根包名 oir 保留（private=true、无被引用，改名无收益）；turbo lint 覆盖 @oir/panel/@oir/site/@oir/sdk/@oir/sdk-example/@oir/sdk-contract（各包 biome check .）',
	}),
	workspace: feature({
		status: "done",
		does: "Cargo workspace 骨架：edition 2024 / resolver 3，双成员 apps/oir + crates/oir-sdk（SDK core 独立编译、不进入 CLI 依赖图），clippy pedantic + unwrap/expect deny",
		entry: "Cargo.toml",
		api: 'resolver = "3"',
		expect: 'cargo metadata --no-deps → 2 members apps/oir + crates/oir-sdk；Cargo.toml 含 resolver = "3"；cargo tree -p oir | grep -c oir-sdk → 0',
		gaps: [
			"L1：无 branded 标识/序号类型——Event.id 为 i64、SessionInfo.id 与 session_id 为 String，类型层拦不住混用（apps/oir/src/kernel/store/types.rs:14-17,34-35）；pilot（owner：后续 leg）：先给 SessionId 做 newtype 并在 store 入口 parse",
			"L1：无边界 schema——配置 JSON 手工解析，apply_json 忽略未知键，无 #[serde(deny_unknown_fields)]（apps/oir/src/kernel/config/apply.rs:41）；pilot（owner：后续 leg）：先给 config apply_json 加 deny_unknown_fields 或未知键拒绝 + 负例测试",
			"L1（TS 选项，终态）：根 tsconfig 仅 strict=true、无 noUncheckedIndexedAccess（tsconfig.json:9，缺席即关）；panel 生成 tsconfig strict=true 同样无该选项（结论见 web-panel 节点 gaps），site strict 来自 astro/tsconfigs/strict（apps/site/tsconfig.json:2）——收紧任一选项不在本 milestone，pilot（owner：后续 leg）：评估时逐包实测后同 commit 改选项",
			"L2（monorepo/packages，(b) 已由 OIR-216 t03 兑现）：packages/ 现为 @oir/sdk + @oir/sdk-example + @oir/sdk-contract（packages/README.md 记录准入条件与已准入包证据），根 workspaces packages/* 不变（package.json:8）；包名统一 @oir/panel/@oir/site/@oir/sdk*（apps/panel/package.json:2、apps/site/package.json:2、packages/sdk/package.json:2），根包名 oir 保留（private、无被引用）；AGENTS.md 已同步该终态",
			"L1（TS 覆盖，终态）：根 tsconfig include（tsconfig.json:21-24）只有 docs/features+scripts 是现行设计，panel/site 源码不在根 typecheck 面——panel 类型面走 nsh check（panel stage）、site 类型面走 astro check（见 build-site 节点）、lint 面由 turbo lint 覆盖全部 5 个成员（@oir/panel/@oir/site/@oir/sdk/@oir/sdk-example/@oir/sdk-contract，各包 biome check .），packages 三包的类型面由 turbo typecheck（tsc --noEmit）覆盖；扩大根 include 不在本 milestone，pilot（owner：后续 leg）：如需统一根 typecheck 面再登记",
		],
	}),
	"release-profile": feature({
		status: "done",
		does: "release profile：opt-level z、lto fat、codegen-units 1、panic immediate-abort、strip；发布 6 个 matrix leg（.github/workflows/release.yml:37,42,45,46,48,49）= 3 个普通 target（Linux x64 musl（静态，cargo-zigbuild 在 ubuntu-latest 交叉编译）、macOS arm64（原生）、Windows x64 MSVC（windows-latest、x86_64-pc-windows-msvc、普通 cargo 构建，oir-windows-x64.exe）；普通 leg 按实测基线 +5% 做产物大小门禁：darwin 3,084,768 → 3,239,006、linux 上限 4,707,436、windows 上限 4,209,327）+ 3 个 oir-ui-* leg（--features ui，max_size 置空即故意跳过大小门禁，见 release.yml:43-44 注释），linux-arm64 已去掉，资产名不变；macOS 二进制地板 macOS 13.0 Ventura（系统 libsqlite3 SQLite 3.39.4，12.4 的 3.37.0 无 sqlite3_error_offset），部署目标 13.0 见 .cargo/config.toml 与 release workflow",
		entry: "Cargo.toml",
		ui: ["Cargo.toml", ".github/workflows/release.yml"],
		api: 'opt-level = "z"',
		expect: 'rg -n \'lto = "fat"\' Cargo.toml → 1 行；rg -n "cargo zigbuild" .github/workflows/release.yml → 命中；rg -n "windows-latest" .github/workflows/release.yml → 命中（Windows leg）；rg -n "aarch64" .github/workflows/release.yml → 零命中（linux-arm64 已去掉）；cargo build --release 产物为 strip 后的单二进制',
	}),
	toolchain: feature({
		status: "done",
		does: "rust-toolchain 固定 1.100.0 + clippy/rustfmt 组件",
		entry: "rust-toolchain.toml",
		api: 'channel = "1.100.0"',
		expect: "rustc --version（仓库内）→ 1.100.0；cargo fmt --check / cargo clippy 可用",
	}),
	"architecture-doc": feature({
		status: "done",
		does: "架构映射文档 docs/architecture.md：apps/oir 的 kernel / tools / client 三层与 oi 对照",
		entry: "docs/architecture.md",
		ui: ["docs/architecture.md"],
		expect: "docs/architecture.md 存在且含 kernel/tools/client 分层说明",
	}),
	"check-sh": feature({
		status: "done",
		does: "本地门禁 scripts/check.sh：fmt / clippy / test / unit / lite / features / guardrail / lint / lines300 / boundary，每 stage ok 或 FAIL，末行 gate ok；clippy/test/unit 用 --workspace（apps/oir + crates/oir-sdk）；lint stage（guardrail 之后、lines300 之前）跑根 bun run lint（turbo，覆盖 @oir/panel+@oir/site+packages 的 @oir/sdk/@oir/sdk-example/@oir/sdk-contract，各 biome check .）+ cd apps/site && bun run schema:check，缺 node_modules 时 FAIL 并提示 bun install；test 与 unit 在临时 HOME（mktemp -d，先把 CARGO_HOME/RUSTUP_HOME/MISE_STATE_DIR 的默认值按调用者 HOME 求值并 export，unset OIR_CONFIG_DIR/XDG_CONFIG_HOME，EXIT trap 清理）下跑 cargo test --workspace 并打印 temp HOME 路径；unit 只跑 lib 单元测试（cargo test --workspace --lib，CI 用），lite stage 跑 cargo check -p oir --no-default-features --all-targets；lines300 扫 apps/** 与 crates/**/*.rs（568 文件）；panel stage 跑 nsh check + nsh test（temp HOME）+ package+build，panel-e2e 为 opt-in stage（默认不跑）跑 e2e:web",
		entry: "scripts/check.sh",
		ui: ["scripts/check.sh", "rustfmt.toml", "Cargo.toml"],
		api: "cargo clippy --workspace --all-targets -- -D warnings",
		verify: "scripts/check.sh",
		gaps: [
			"L4（终态）：panel stage（scripts/check.sh:244）已含 nsh test 的 46 用例（两连绿每次 <1s，temp HOME 包裹，nsh check 后、package 前快速失败），CI 经既有 panel stage 一并覆盖；e2e:web 只做 opt-in panel-e2e stage 不进默认（CI ubuntu 无 Chrome 候选路径；理由与 pilot 见 web-panel 节点 gaps）",
		],
		expect: "bash scripts/check.sh → 每 stage ok（test/unit 先打印「  temp HOME: <path>」，ok test: <N> passed 的 N 随测试数增长）、ok guardrail、ok lint（turbo lint 覆盖 @oir/panel/@oir/site/@oir/sdk/@oir/sdk-example/@oir/sdk-contract + site schema:check，子行 ok turbo lint / ok site schema:check）、ok panel、ok lines300: 568 files, max 300 lines、末行 gate ok；分工：check.sh 是全仓 gate（Rust 面 fmt/clippy/test/lite/boundary 覆盖 apps/oir + crates/oir-sdk + 经 turbo lint 的 TS 面），turbo check（根 bun run check）是 TS workspace 子集（typecheck/lint/test/build 各成员分派，见 monorepo-workspace 节点）",
	}),
	guardrail: feature({
		status: "done",
		does: "guardrail 规则引擎 scripts/guardrail.ts（OIR-194，TS 侧扩围 OIR-197）：纯函数规则 6 条（no-external-checkout 覆盖 apps/、packages/、scripts/、.github/workflows/、docs/ 与根配置 turbo.json/bunfig.toml/tsconfig*.json/biome.json（根若有）+ AGENTS.md/package.json，SKIP 含 apps/panel/.nsh/ 与 apps/site/.astro/ / no-local-paths / no-ignore-without-reason（仅 Rust）/ no-test-real-home（Rust env::var 字面量不变；TS 测试 *.test.ts(x) 与 tests/ 下 .ts(x) 读 HOME/OIR_CONFIG_DIR/XDG_CONFIG_HOME 违规（process.env dot/可选链、任意 bracket 访问（masked 行仅剩 process.env[ … ] 形状，computed key 同样拦，为有意严格）、const { HOME } = process.env 解构），env map/临时目录合法、字符串内字面量不报，e2e-web.mjs 为进程编排合法传临时 HOME 不纳入）/ no-directive-without-reason（.ts/.tsx/.mjs/.js 的 suppression directive 必须带冒号后 reason，块注释在整段注释文本内搜「冒号后非空」多行 reason，与 no-comments sanctioned 排除共用 directiveHasReason 同口径，AST comment ranges 扫描、字符串/模板内字面量不误报）/ no-comments 试点仅 apps/panel .ts/.tsx（typescript AST scanSource：leading/trailing/JSDoc comment ranges、blank 字符串/模板/regex literal、带 reason 的 sanctioned directive 与三斜杠 reference 标签计数前排除、URL 字符串内 // 不误报））+ RULES 可审计列表 + selftest 正反陷阱样例先行全 PASS + doc/map drift 硬检查（verify 指针存在、gaps 非空字符串数组、user_version 一致、版本一致，行为不变）+ shrink-only 账本 scripts/guardrail-baseline.json（[{rule,file,count}]；新规则 no-comments baseline day 实测 seeding 19 行共 243 条 comment-bearing lines，之后 equality ratchet：actual>ledger FAIL、actual<ledger 报 stale-baseline FAIL 须同 commit 降账、--baseline 只许新规则 seeding 且拒绝调高与已跟踪规则新行，zero-only 规则无 ledger 行）；与 lint stage 同进 check.sh 默认序列——linter 归 Biome、guardrail 只补 linter 表达不了的规则，不重复实现同一规则",
		entry: "scripts/guardrail.ts",
		ui: ["scripts/guardrail.ts", "scripts/guardrail-baseline.json", "docs/guardrails.md"],
		api: "GUARDRAIL PASS",
		verify: "scripts/guardrail.ts",
		dependsOn: ["build-check-sh"],
		gaps: [
			"L2（扩围）：no-comments 试点仅 apps/panel .ts/.tsx，存量 19 行/243 条在 ledger shrink-only 锁定——试点外 TS/JS（apps/site src、scripts、docs/features）扩围与清零由 guardrail follow-up leg 任 owner：先逐域 AST 实测 seeding 再 equality ratchet，panel 存量 shrink owner 见 web-panel 节点 gaps",
			"L2（不做登记）：no-as 不落（panel 约 24 处粗计存量，未 AST 实测；owner 待 guardrail follow-up leg 审计后另行 seeding）、no-try 不落（无分层 scope 实测，待 follow-up leg 定层）、no-sleep-in-tests 不落（panel 测试以注入 sleep 的条件等待为主、固定 sleep 规则误报风险高，审计结论登记于此），三者均不进 RULES、不建 ledger 行",
		],
		expect: "bun run guardrail → selftest 全 PASS（含新规则陷阱样例）+ PASS: guardrail scan files=N rules=6 baseline_rows=19 + GUARDRAIL PASS；bash scripts/check.sh guardrail → ok guardrail；bash scripts/check.sh lint → ok lint（turbo 跑 @oir/panel+@oir/site + site schema:check）；调高账本或新增违规 → FAIL",
	}),
	ci: feature({
		status: "done",
		does: "GitHub Actions CI（ci.yml）：push main 与 PR 上跑 check.sh fmt clippy lite unit lines300 boundary panel——panel stage 内含 nsh check + nsh test（46 用例）+ package+build，不跑 test（集成测试全集）、features、guardrail 与 lint stage（features/lint stage 需 bun/node_modules，feature-map 与 test/guardrail/lint 留本地 bash scripts/check.sh；ci.yml 显式 stage 列表不含 lint，pilot：ci.yml 加 lint stage 由 Jun 决定）",
		entry: ".github/workflows/ci.yml",
		ui: [".github/workflows/ci.yml", "scripts/check.sh"],
		expect: "gh run list --workflow ci.yml → completed success",
		gaps: [
			"L2：CI 跑 fmt clippy lite unit lines300 boundary panel（.github/workflows/ci.yml:42），panel stage 含 nsh test 46 用例（temp HOME）已进 CI，仅 e2e:web 不在默认（走 opt-in panel-e2e stage）；不跑 test（含集成/e2e）、features、guardrail、lint，服务端不拦截诸 stage 是 Jun 的决定，不是遗漏——pilot（owner：Jun）：ci.yml 加 lint stage（先 bun install）由 Jun 拍板，本轮不改 CI（.github/workflows/ci.yml:42）",
		],
	}),
	"ignored-tests": feature({
		status: "done",
		does: "7 个 #[ignore] 测试（默认 cargo test 不跑，需 --ignored 手动跑；全部在 apps/oir/tests，apps/oir/src 0 处）：3 个 perf probe（agent/cache_tests.rs:108、llm/tests/mod.rs:84、turn/tests/perf_c1.rs:60）、2 个 live acme gateway（llm/tests/suite/live.rs:8、turn/tests/codemode.rs:66）、1 个 peer real_agy（peer/tests/real_agy.rs:26）、1 个 schema 图像重生成（store/tests/suite/schema_image.rs:258）；各带 reason 字符串",
		entry: "apps/oir/tests/unit/kernel/peer/tests/real_agy.rs",
		ui: ["apps/oir/tests/unit/kernel/llm/tests/suite/live.rs", "apps/oir/tests/unit/kernel/turn/tests/perf_c1.rs", "apps/oir/tests/unit/kernel/agent/cache_tests.rs", "apps/oir/tests/unit/kernel/store/tests/suite/schema_image.rs"],
		expect: "rg -n '#\\[ignore' apps/oir/tests → 7 处，各带 reason（apps/oir/src 0 处）",
	}),
	guardrails: feature({
		status: "partial",
		does: "五层 guardrails 盘点 docs/guardrails.md（OIR-194）：L1 类型/编译器、L2 约定即代码（含 L2.5 formatter/linter）、L3 契约（feature map expect/verify/dependsOn）、L4 测试、L5 时序/并发，每层一行 layer | evidence file | strength | gap；附 OIR-172 9 条教训 → mechanism | gap 表（每条 gap 配 pilot plan）、new rules → target layer 与 repo-guardrails skill 在 Rust repo 的缺口",
		entry: "docs/guardrails.md",
		ui: ["docs/guardrails.md", "scripts/check.sh", "scripts/feature-gate.ts", "scripts/guardrail.ts", "scripts/guardrail-baseline.json"],
		verify: "docs/guardrails.md",
		expect: "docs/guardrails.md 含表头 | layer | evidence file | strength | gap |，L1/L2/L3/L4/L5 五行各带 文件:行 证据；含 9 条 lesson → mechanism | gap 表（9 条全出现）与 gaps pilot plan；含 new rules → target layer 与 known gaps (skill) 两节",
		gaps: [
			"L2：panel lint/check.sh lint stage/turbo 覆盖均已落地（@oir/panel biome lint preset recommended（leg-06，与 @oir/site 一致；*.test.ts style/noNonNullAssertion off），formatter gate 未启用登记于 web-panel gaps）；guardrail TS 规则已落地（6 规则含 no-directive-without-reason/no-comments panel 试点/no-test-real-home 扩 TS，ledger 19 行）——no-comments 扩围与 no-as/no-try/no-sleep 不做项见 guardrail 节点 gaps",
			"L5：并发只靠场景枚举，无自动 interleaving 搜索——pilot（owner：后续 leg / store 维护者）：给 store leases 写 2 线程 2 操作的最小 interleaving 枚举器",
			"L4（终态）：panel 46 单测已进默认 panel stage 并经 CI panel stage 覆盖（temp HOME，两连绿），e2e:web 仅不在默认 gate、走 opt-in panel-e2e stage（进默认 gate 的 pilot 条件见 web-panel 节点 gaps）；剩余真 gap：无 property-based testing——pilot（owner：后续 leg）：先给 store 的 seq/租约算术加一个 proptest 用例；SSE/流式 timing 场景枚举未落——pilot（owner：panel 维护者/后续 leg，见 web-panel gaps）",
			"L2：CI 跑 panel stage（含 nsh test 46 用例、temp HOME），不跑 test（含集成/e2e）、features、guardrail、lint，panel 仅 e2e:web 不在默认（opt-in panel-e2e）——服务端不跑其余诸 stage 是 Jun 的决定（.github/workflows/ci.yml:42），pilot（owner：Jun）：ci.yml 加 lint stage",
			"cross-layer：无 secret 扫描器、无 pre-commit hook，门禁只有本地与 CI 的 check.sh/turbo 命令面（docs/guardrails.md §2）——是否引入待 Jun 决定，非遗漏",
			"L1：根 tsconfig include 只覆盖 docs/features+scripts、无 branded/边界 schema（deny_unknown_fields grep 实测 0 命中）；panel 生成 tsconfig 已探明（strict=true、无 noUncheckedIndexedAccess、jsx=preserve+jsxImportSource=nsh）、site strict 在 astro 包（astro/tsconfigs/strict），终态结论登记于 web-panel/workspace/site 节点，docs/guardrails.md 已同步终态",
		],
	}),
	agents: feature({
		status: "done",
		does: "repo 根 AGENTS.md：Rust 单二进制 coding-agent runtime（client/kernel/tools 三层）的一句话定位、Commands（scripts/check.sh 全部 stage：clippy/test/unit --workspace、lines300 扫 apps+crates、features:gate floor 153 + 9 areas；cargo test + bun features/typecheck + site lint/schema:check/typecheck/build）、Layout 表（含 axum 传输的 daemon 布局、crates/oir-sdk、packages 三包）、Conventions（≤300 行、boundary、HOME 隔离、map 同步、guardrails 指针）",
		entry: "AGENTS.md",
		ui: ["AGENTS.md", "docs/guardrails.md", "docs/architecture.md"],
		expect: "AGENTS.md 存在且含 ## Commands、## Layout 表、## Conventions（check.sh 全 stage 含 --workspace/lines300 apps+crates/features:gate floor 153+9 areas、cargo test、bun run features*/typecheck、site lint/schema:check；Layout 含 axum daemon 布局与 crates/oir-sdk + packages 三包）",
	}),
});

export const map = defineMap({
	build,
	session,
	cli,
	flags,
	tools,
	config,
	ext,
	sandbox,
	api,
});
