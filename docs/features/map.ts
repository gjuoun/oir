// docs/features/map.ts — the single source of truth for oir's feature map (OIR-47).
// There is no generated markdown view: the map lives in domain-ts code only and
// `bun run features` renders it to stdout on demand; `bash scripts/check.sh features`
// fails when the structure, a pointer, typecheck or the gate check is red.
//
// Conventions (replace the back-fill rules the legacy markdown table carried):
//   - `status` comes from ./status.ts: done / partial / todo (not built) / gap (decided
//     not to build, or known missing).
//   - `does` is present-tense behaviour; `expect` is an observable assertion (a command
//     and what it must print).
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
//   - the old notebook-side featuremap gate (the m0 arch check's `--stage featuremap`)
//     is retired (H1-T9): `bash scripts/check.sh features` is the only feature-map gate.
import { makeDsl } from "@gjuoun/domain-ts";
import type { ApiPointer } from "@gjuoun/domain-ts";
import { STATUSES, type Status } from "./status.ts";
import { cli } from "./areas/cli.ts";
import { config } from "./areas/config.ts";
import { ext } from "./areas/ext.ts";
import { flags } from "./areas/flags.ts";
import { sandbox } from "./areas/sandbox.ts";
import { session } from "./areas/session.ts";
import { tools } from "./areas/tools.ts";

export { LABELS, STATUSES } from "./status.ts";

export interface OirFields {
	readonly status: Status;
	readonly does: string;
	readonly api?: ApiPointer;
	readonly at?: string;
	readonly fields?: readonly string[];
	readonly see?: readonly string[];
	readonly ui?: readonly string[];
}

const { area, feature, defineMap } = makeDsl<OirFields>(STATUSES);

const build = area("构建", {
	hello: feature({
		status: "done",
		does: "oir hello binary：main 只转进 client::cli::run，--version 打印 oir 0.0.2",
		entry: "crates/oir/src/main.rs",
		api: "oir::client::cli::run",
		fields: ["oi: docs/architecture.md"],
		expect: "cargo run -p oir -- --version → oir 0.0.2",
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
		does: "release profile：opt-level z、lto fat、codegen-units 1、panic abort、strip；Linux 发布为 musl 静态（x86_64 + aarch64），CI 用 cargo-zigbuild 在 ubuntu-latest 交叉编译，macOS 原生 arm64，Windows x64 原生 MSVC（windows-latest、x86_64-pc-windows-msvc、oir-windows-x64.exe，普通 cargo 构建），资产名不变；build job 按基线 +5% 做产物大小门禁（Windows leg 暂无基线，跳过门禁）",
		entry: "Cargo.toml",
		ui: ["Cargo.toml", ".github/workflows/release.yml"],
		api: 'opt-level = "z"',
		fields: ["oi: docs/architecture.md"],
		expect: 'rg -n \'lto = "fat"\' Cargo.toml → 1 行；rg -n "cargo zigbuild" .github/workflows/release.yml → 命中；rg -n "windows-latest" .github/workflows/release.yml → 命中（Windows leg）；cargo build --release 产物为 strip 后的单二进制',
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
		does: "本地门禁 scripts/check.sh：fmt / clippy / test / check / features / lines300 / boundary，每 stage ok 或 FAIL，末行 gate ok",
		entry: "scripts/check.sh",
		ui: ["scripts/check.sh", "rustfmt.toml", "Cargo.toml"],
		api: "cargo clippy -p oir --all-targets -- -D warnings",
		fields: ["oi: docs/architecture.md"],
		expect: "bash scripts/check.sh → 每 stage ok、ok test: 265 passed、末行 gate ok",
	}),
	"bench-rubric": feature({
		status: "done",
		does: "bench 质量复核 scripts/bench-rubric.ts：对一轮 bench 的 4 个任务按验收点探测 workspace + out/result + gate 日志，输出 0–3 rubric（0 失败 / 1 缺验收点或 gate 红 / 2 验收点全中且 gate 绿 / 3 再加 tests+docs+schema+feature map 同步）",
		entry: "scripts/bench-rubric.ts",
		api: "scoreOf",
		fields: ["oi: docs/architecture.md"],
		expect: "bun run scripts/bench-rubric.ts --round 27 --ws-template '<ws>/{task}-{agent}' → 每任务 rubric n/3、TOTAL <agent>: n/12",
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
