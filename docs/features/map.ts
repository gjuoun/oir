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
		expect: "cd apps/panel && bun run e2e:web -> E2E PASS against real daemon (page loads with top bar, + Daemon dialog hand-filled URL+token shows seeded session card on the status board, conversation sheet opens, second turn marker arrives in open page DOM via SSE); cargo run -p oir --features ui -- --version prints version; binary without ui feature running `oir ui` reports built without the ui feature and exits 1",
	}),
	workspace: feature({
		status: "done",
		does: "Cargo workspace 骨架：edition 2024 / resolver 3，单成员 apps/oir，clippy pedantic + unwrap/expect deny",
		entry: "Cargo.toml",
		api: 'resolver = "3"',
		expect: 'cargo metadata --no-deps → 1 member apps/oir；Cargo.toml 含 resolver = "3"',
		gaps: [
			"L1：无 branded 标识/序号类型——Event.id 为 i64、SessionInfo.id 与 session_id 为 String，类型层拦不住混用（apps/oir/src/kernel/store/types.rs:3-6,23-24）",
			"L1：无边界 schema——配置 JSON 手工解析，apply_json 忽略未知键，无 #[serde(deny_unknown_fields)]（apps/oir/src/kernel/config/apply.rs:18）",
			"L1：TS 侧仅 strict，无 noUncheckedIndexedAccess（tsconfig.json:9）",
		],
	}),
	"release-profile": feature({
		status: "done",
		does: "release profile：opt-level z、lto fat、codegen-units 1、panic immediate-abort、strip；发布 3 个 target——Linux x64 musl（静态，cargo-zigbuild 在 ubuntu-latest 交叉编译）、macOS arm64（原生）、Windows x64 MSVC（windows-latest、x86_64-pc-windows-msvc、普通 cargo 构建，oir-windows-x64.exe），linux-arm64 已去掉，资产名不变；build job 三个 leg 都按各自实测基线 +5% 做产物大小门禁（axum HTTP 面后基线更新：darwin 实测 3,084,768 B → 上限 3,239,006；linux / windows 在原上限 4,483,273 / 4,008,883 基础上再上调约 5%）",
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
		does: "本地门禁 scripts/check.sh：fmt / clippy / test / unit / lite / features / guardrail / lines300 / boundary，每 stage ok 或 FAIL，末行 gate ok；test 与 unit 在临时 HOME（mktemp -d，先把 CARGO_HOME/RUSTUP_HOME/MISE_STATE_DIR 的默认值按调用者 HOME 求值并 export，unset OIR_CONFIG_DIR/XDG_CONFIG_HOME，EXIT trap 清理）下跑 cargo test 并打印 temp HOME 路径；unit 只跑 lib 单元测试（cargo test -p oir --lib，CI 用），lite stage 跑 cargo check --no-default-features --all-targets",
		entry: "scripts/check.sh",
		ui: ["scripts/check.sh", "rustfmt.toml", "Cargo.toml"],
		api: "cargo clippy -p oir --all-targets -- -D warnings",
		verify: "scripts/check.sh",
		expect: "bash scripts/check.sh → 每 stage ok（test/unit 先打印「  temp HOME: <path>」，ok test: <N> passed 的 N 随测试数增长）、ok guardrail、ok lines300: <N> files, max 300 lines、末行 gate ok",
	}),
	guardrail: feature({
		status: "done",
		does: "guardrail 规则引擎 scripts/guardrail.ts（OIR-194）：纯函数规则（no-external-checkout / no-local-paths / no-ignore-without-reason / no-test-real-home）+ RULES 可审计列表 + selftest 正反样例 + doc/map drift 硬检查（verify 指针存在、gaps 非空字符串数组、user_version 一致、版本一致）+ shrink-only 账本 scripts/guardrail-baseline.json（[{rule,file,count}]；actual>ledger FAIL、actual<ledger 报 stale-baseline FAIL、--baseline 拒绝调高与已跟踪规则新行）",
		entry: "scripts/guardrail.ts",
		ui: ["scripts/guardrail.ts", "scripts/guardrail-baseline.json", "docs/guardrails.md"],
		api: "GUARDRAIL PASS",
		verify: "scripts/guardrail.ts",
		dependsOn: ["build-check-sh"],
		expect: "bun run guardrail → selftest 全 PASS + PASS: guardrail scan files=N rules=4 baseline_rows=N + GUARDRAIL PASS；bash scripts/check.sh guardrail → ok guardrail；调高账本或新增违规 → FAIL",
	}),
	ci: feature({
		status: "done",
		does: "GitHub Actions CI（ci.yml）：push main 与 PR 上跑 check.sh fmt clippy lite unit lines300 boundary——只跑 fmt/clippy/lite/unit（lib 单元测试）/lines300/boundary，不跑 test（e2e/集成测试）、features 与 guardrail stage（features stage 需 bun/node_modules，feature-map 与 test/guardrail 留本地 bash scripts/check.sh）",
		entry: ".github/workflows/ci.yml",
		ui: [".github/workflows/ci.yml", "scripts/check.sh"],
		expect: "gh run list --workflow ci.yml → completed success",
		gaps: [
			"L2：CI 不跑 test（含 e2e）与 features stage——服务端不拦截是 Jun 的决定，不是遗漏（.github/workflows/ci.yml:37）",
		],
	}),
	"ignored-tests": feature({
		status: "done",
		does: "7 个 #[ignore] 测试（默认 cargo test 不跑，需 --ignored 手动跑）：3 个 perf probe（turn perf_c1、agent cache、llm）、2 个 live acme gateway（turn codemode、llm live）、2 个 peer real_agy（apps/oir/src/kernel/peer/tests/real_agy.rs:34 与 :71）；各带 reason 字符串",
		entry: "apps/oir/src/kernel/peer/tests/real_agy.rs",
		ui: ["apps/oir/src/kernel/llm/tests/suite/live.rs", "apps/oir/src/kernel/turn/tests/perf_c1.rs", "apps/oir/src/kernel/agent/cache_tests.rs"],
		expect: "rg -n '#\\[ignore' apps/oir/src → 7 处，各带 reason",
	}),
	guardrails: feature({
		status: "partial",
		does: "五层 guardrails 盘点 docs/guardrails.md（OIR-194）：L1 类型/编译器、L2 约定即代码（含 L2.5 formatter/linter）、L3 契约（feature map expect/verify/dependsOn）、L4 测试、L5 时序/并发，每层一行 layer | evidence file | strength | gap；附 OIR-172 9 条教训 → mechanism | gap 表（每条 gap 配 pilot plan）、new rules → target layer 与 repo-guardrails skill 在 Rust repo 的缺口",
		entry: "docs/guardrails.md",
		ui: ["docs/guardrails.md", "scripts/check.sh", "scripts/feature-gate.ts", "scripts/guardrail.ts", "scripts/guardrail-baseline.json"],
		verify: "docs/guardrails.md",
		expect: "docs/guardrails.md 含表头 | layer | evidence file | strength | gap |，L1/L2/L3/L4/L5 五行各带 文件:行 证据；含 9 条 lesson → mechanism | gap 表（9 条全出现）与 gaps pilot plan；含 new rules → target layer 与 known gaps (skill) 两节",
		gaps: [
			"L4：无 property-based testing（纯函数模块未试点）——pilot：先给 store 的 seq/租约算术加一个 proptest 用例",
			"L5：并发只靠场景枚举，无自动 interleaving 搜索——pilot：给 store leases 写 2 线程 2 操作的最小 interleaving 枚举器",
			"L2：CI 不跑 test（含 e2e）与 features/guardrail stage——服务端不拦截是 Jun 的决定（.github/workflows/ci.yml:37）",
		],
	}),
	agents: feature({
		status: "done",
		does: "repo 根 AGENTS.md：Rust 单二进制 coding-agent runtime（client/kernel/tools 三层）的一句话定位、Commands（scripts/check.sh 全部 stage + cargo test + bun features/typecheck + site lint/schema:check/typecheck/build）、Layout 表、Conventions（≤300 行、boundary、HOME 隔离、map 同步、guardrails 指针）",
		entry: "AGENTS.md",
		ui: ["AGENTS.md", "docs/guardrails.md", "docs/architecture.md"],
		expect: "AGENTS.md 存在且含 ## Commands、## Layout 表、## Conventions（check.sh 全 stage、cargo test -p oir、bun run features*/typecheck、site lint/schema:check）",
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
});
