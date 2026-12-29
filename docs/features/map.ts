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
//   - `fields` keeps the extra facts: `oi: <path in the oi checkout>` (checked by
//     scripts/feature-gate.ts against $OI_SRC), `flag: --x` (checked by the same gate
//     with rg outside docs/), `crate: <module>`.
//   - keys derive from nesting: area key + segment, e.g. `flags-print`, `cli-slash-help`.
//   - the `build` area lives here (it describes the repo's own skeleton, this file
//     included); every other area is under ./areas/ and composed below.
//   - the old internal featuremap gate (the m0 arch check's `--stage featuremap`)
//     is retired (H1-T9): `bash scripts/check.sh features` is the only feature-map gate.
import { makeDsl } from "@gjuoun/domain-ts";
import type { ApiPointer } from "@gjuoun/domain-ts";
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
}

const { area, feature, defineMap } = makeDsl<OirFields>();

const build = area("构建", {
	hello: feature({
		status: "done",
		does: "oir hello binary：main 只转进 client::cli::run，--version 打印 oir 0.0.13",
		entry: "crates/oir/src/main.rs",
		api: "oir::client::cli::run",
		fields: ["oi: docs/architecture.md"],
		expect: "cargo run -p oir -- --version → oir 0.0.13",
	}),
	workspace: feature({
		status: "done",
		does: "Cargo workspace 骨架：edition 2024 / resolver 3，单成员 crates/oir，clippy pedantic + unwrap/expect deny",
		entry: "Cargo.toml",
		api: 'resolver = "3"',
		fields: ["oi: docs/architecture.md"],
		expect: 'cargo metadata --no-deps → 1 member crates/oir；Cargo.toml 含 resolver = "3"',
	}),
	"release-profile": feature({
		status: "done",
		does: "release profile：opt-level z、lto fat、codegen-units 1、panic immediate-abort、strip；发布 3 个 target——Linux x64 musl（静态，cargo-zigbuild 在 ubuntu-latest 交叉编译）、macOS arm64（原生）、Windows x64 MSVC（windows-latest、x86_64-pc-windows-msvc、普通 cargo 构建，oir-windows-x64.exe），linux-arm64 已去掉，资产名不变；build job 三个 leg 都按各自基线 +5% 做产物大小门禁",
		entry: "Cargo.toml",
		ui: ["Cargo.toml", ".github/workflows/release.yml"],
		api: 'opt-level = "z"',
		fields: ["oi: docs/architecture.md"],
		expect: 'rg -n \'lto = "fat"\' Cargo.toml → 1 行；rg -n "cargo zigbuild" .github/workflows/release.yml → 命中；rg -n "windows-latest" .github/workflows/release.yml → 命中（Windows leg）；rg -n "aarch64" .github/workflows/release.yml → 零命中（linux-arm64 已去掉）；cargo build --release 产物为 strip 后的单二进制',
	}),
	toolchain: feature({
		status: "done",
		does: "rust-toolchain 固定 1.100.0 + clippy/rustfmt 组件",
		entry: "rust-toolchain.toml",
		api: 'channel = "1.100.0"',
		fields: ["oi: docs/architecture.md"],
		expect: "rustc --version（仓库内）→ 1.100.0；cargo fmt --check / cargo clippy 可用",
	}),
	"architecture-doc": feature({
		status: "done",
		does: "架构映射文档 docs/architecture.md：crates/oir 的 kernel / tools / client 三层与 oi 对照",
		entry: "docs/architecture.md",
		ui: ["docs/architecture.md"],
		fields: ["oi: docs/architecture.md"],
		expect: "docs/architecture.md 存在且含 kernel/tools/client 分层说明",
	}),
	"check-sh": feature({
		status: "done",
		does: "本地门禁 scripts/check.sh：fmt / clippy / test / unit / lite / features / lines300 / boundary，每 stage ok 或 FAIL，末行 gate ok；unit 只跑 lib 单元测试（cargo test -p oir --lib，CI 用），lite stage 跑 cargo check --no-default-features --all-targets",
		entry: "scripts/check.sh",
		ui: ["scripts/check.sh", "rustfmt.toml", "Cargo.toml"],
		api: "cargo clippy -p oir --all-targets -- -D warnings",
		fields: ["oi: docs/architecture.md"],
		expect: "bash scripts/check.sh → 每 stage ok（ok test: <N> passed 的 N 随测试数增长）、ok lines300: <N> files, max 300 lines、末行 gate ok",
	}),
	ci: feature({
		status: "done",
		does: "GitHub Actions CI（ci.yml）：push main 与 PR 上跑 check.sh fmt clippy lite unit lines300 boundary——只跑 lib 单元测试与 guardrail，不跑 e2e/集成测试，也不跑需要同级 oi checkout 的 features stage",
		entry: ".github/workflows/ci.yml",
		ui: [".github/workflows/ci.yml", "scripts/check.sh"],
		expect: "gh run list --workflow ci.yml → completed success",
	}),
	"ignored-tests": feature({
		status: "partial",
		does: "6 个 #[ignore] 测试（默认 cargo test 不跑，需 --ignored 手动跑）：3 个 perf probe（turn perf_c1、agent cache、llm）、2 个 live acme gateway（turn codemode、llm live）、1 个 peer real_agy 冒烟；各带 reason 字符串",
		entry: "crates/oir/src/kernel/peer/tests/real_agy.rs",
		ui: ["crates/oir/src/kernel/llm/tests/suite/live.rs", "crates/oir/src/kernel/turn/tests/perf_c1.rs"],
		expect: "rg -n '#\\[ignore' crates/oir/src → 6 处，各带 reason",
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
