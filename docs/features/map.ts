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
		does: "embedded web panel (feature ui): daemon serves panel on loopback HTTP plane (root and subresources via unauthenticated fallback, API still needs bearer token), `oir ui` auto-starts current profile daemon and prints loopback URL with #token= fragment to open browser; panel is read-only (GET list/detail + SSE live events), hand-filled URL+token form is the alternative to fragment bootstrap; without ui feature `oir ui` reports missing feature and exits nonzero; UI is the TSX/nsh app under apps/panel (design record docs/design/panel-ui.md): component library in src/ui, markdown through nsh/base TextView with CodeBlock taking over fenced code, adjacent tool calls folded into a Collapsible tool group, subagent peers switch via a tab bar inside the sheet built from the root jobs tree, cards and sheet header compact 2-line rows, card context menu removed (left-click opens the sheet)",
		entry: "apps/oir/src/client/daemon/http.rs",
		ui: ["apps/panel/App.tsx", "apps/oir/src/client/cli/ui.rs", "apps/oir/src/client/daemon/ui_assets.rs", "apps/panel/src/components/ConversationSheet.tsx", "apps/panel/src/ui/index.ts", "docs/design/panel-ui.md"],
		api: "serve_fallback",
		verify: "apps/panel/e2e-web.mjs",
		gaps: [
			"L2：panel formatter gate 未启用——lint 已落地（apps/panel/biome.json extends biome.jsonc，linter preset none 与 @oir/site 一致，lint script=biome lint .，@biomejs/biome ^2.2.0 devDependency），但存量未按 Biome formatter 排版（tab/100 下 format --write 实测改约 794 行 TS/TSX + 595 行 e2e-web.mjs），启用 format gate（biome check）留专用 format commit（owner：panel 维护者）；nsh 版本仍只在 .github/workflows/ci.yml:36-39 钉 v0.11.1",
			"L5：panel-unit 节点真边已落地（build-panel-unit dependsOn build-web-panel）；该边只由 e2e:web 支撑（对真实 daemon 以 headless Chrome 覆盖手填 URL+token、会话详情、SSE 实时进 DOM、markdown 与围栏渲染、tool 分组展开、子代理 tab 切换与右键菜单缺席（29 步））——七个 *.test.ts（含 src/lib/markdown.test.ts 与 src/ui/ui.test.ts） 是 daemon-free 纯单测（stream.test.ts 用 stub/recording FetchFn，无 daemon/网络），不构成对真实 daemon 的依赖；SSE/流式状态仍无 timing 场景枚举行，只靠确定性单测与 e2e 间接覆盖——pilot：后续 leg 给 stream 重连/乱序帧补最小场景枚举，不在本 task 硬造边",
			"L4（终态实测）：87 个 nsh test 用例两连绿（87/87，每次 <1s；七个 *.test.ts grep 无 HOME/env 面、temp HOME 下亦 87/87 且 HOME 无写入）已进默认 panel stage（scripts/check.sh:244，nsh check 之后、package 之前，temp HOME 包裹），CI 经既有 panel stage 命令（.github/workflows/ci.yml:42）一并覆盖、无需改 ci.yml；e2e:web 29 步全 PASS（含脚本自建 cargo build --features ui，复用 CARGO_TARGET_DIR；真 tab 切换 settleTabPair、CDP 观测根 refetch、真右键 menu-absent 断言）但不进默认 gate：chromeCandidates（apps/panel/e2e-web.mjs）只有 $OIR_E2E_CHROME、/Applications/Google Chrome 与 macOS playwright 缓存路径，CI ubuntu 无 Chrome；改走 opt-in panel-e2e stage（bash scripts/check.sh panel-e2e，等价手动 cd apps/panel && bun run e2e:web）；pilot 条件：chromeCandidates 补 linux 路径且 CI 装 Chrome（并缓存 cargo build）后，两连绿且总耗时 ≤3 分钟再议进默认 panel stage 末尾。HOME 面已核：seed/serve daemon 以临时 HOME+OIR_CONFIG_DIR 起（e2e-web.mjs）、Chrome --user-data-dir 同根，cargo build 步只写 CARGO_HOME/目标目录构建缓存",
			"L1：panel tsconfig 只 extends 生成的 .nsh/tsconfig.json（apps/panel/tsconfig.json:2，生成文件不入库）——生成文件实测：strict=true、无 noUncheckedIndexedAccess（缺席即关）、jsx=preserve + jsxImportSource=nsh、target=ES2023（nsh package 生成后已删 .nsh/）；根 tsconfig include 不含 panel 源码是现行设计（仅 docs/features+scripts），结论登记于此与 workspace/site 节点，收紧/扩 include 不在本 milestone（pilot，owner：后续 leg）",
			"L2：guardrail no-comments panel 试点存量 243 条 comment-bearing lines（19 文件，scripts/guardrail-baseline.json shrink-only ledger equality ratchet）——shrink owner = panel 维护者：panel .ts/.tsx 改动时同 commit 删除注释并降账，清零删行，禁止新增注释顶格；扩围 site/scripts/docs-features 由 guardrail follow-up leg seeding（登记于 guardrail 节点 gaps）",
		],
		expect: "cd apps/panel && bun run e2e:web -> E2E PASS against real daemon (page loads with top bar, + Daemon dialog hand-filled URL+token shows seeded session card on the status board, conversation sheet opens, markdown bold text and fenced code block render, tool group expands, subagent tab bar switches child and root (CDP-observed root refetch), card right-click menu absent, second turn marker arrives in open page DOM via SSE); cargo run -p oir --features ui -- --version prints version; binary without ui feature running `oir ui` reports built without the ui feature and exits 1; panel stage = nsh check + nsh test（87 用例，temp HOME，scripts/check.sh:244）+ package+build，CI panel stage 同步覆盖；e2e:web 不在默认 gate、走 opt-in panel-e2e stage（bash scripts/check.sh panel-e2e；前置本机 Chrome + cargo build --features ui 由脚本自建），87 用例验收面见 build-panel-unit 节点",
	}),
	"panel-unit": feature({
		status: "done",
		does: "panel 单测与浏览器 e2e 面：apps/panel 七个 *.test.ts（src/lib 的 board/client/detail/markdown/sessions/stream + src/ui/ui.test.ts）以 nsh test 覆盖纯逻辑（board 分桶与成本、REST/SSE client、detail 历史分页与 tool 配对/分组与 tabsFromJobs、markdown link 分流与 tone、sessions swarm tree 与多 daemon 聚合、stream 重连游标/退避与 store、ui class 白名单与图标注册表），e2e-web.mjs 29 步对真实 daemon 以 headless Chrome 覆盖手填 URL+token、会话详情与 SSE 实时推送进 DOM、markdown 与围栏渲染、tool 分组展开、子代理 tab 切换（settleTabPair + CDP 观测根 refetch）与真右键菜单缺席断言",
		entry: "apps/panel/package.json",
		ui: ["apps/panel/e2e-web.mjs", "apps/panel/src/lib/board.test.ts", "apps/panel/src/lib/client.test.ts", "apps/panel/src/lib/detail.test.ts", "apps/panel/src/lib/markdown.test.ts", "apps/panel/src/lib/sessions.test.ts", "apps/panel/src/ui/ui.test.ts"],
		api: "nsh test",
		verify: "apps/panel/src/lib/stream.test.ts",
		dependsOn: ["build-monorepo-workspace", "build-web-panel"],
		gaps: [
			"L4（终态实测）：87 个 nsh test 用例已进默认 panel stage（scripts/check.sh:244，nsh check 后、package 前，temp HOME 包裹；CI 经既有 ci.yml:42 panel stage 命令一并跑），且七个 *.test.ts 无 HOME/env 面（temp HOME 下亦全绿）；e2e:web 不进默认 gate（chromeCandidates 仅 $OIR_E2E_CHROME、macOS Chrome 与 playwright 缓存路径，CI ubuntu 无 Chrome 可用）——opt-in 入口 bash scripts/check.sh panel-e2e（等价手动 cd apps/panel && bun run e2e:web），pilot：补 linux Chrome 路径 + CI 装 Chrome 后两连绿 ≤3 分钟再议默认（详见 build-web-panel gaps）",
			"L4：无 property-based 测试覆盖 seq/游标算术——pilot（owner：panel 测试维护者/后续 leg）：先给 stream/detail 的 seq 与重连游标加 property 用例，与 guardrails 节点 L4 pilot 同步登记",
		],
		expect: "cd apps/panel && bun run test（nsh test）→ 87 用例全过（board.test.ts 6 / client.test.ts 12 / detail.test.ts 21 / markdown.test.ts 24 / sessions.test.ts 10 / stream.test.ts 8 / ui/ui.test.ts 6，覆盖 board 分桶与成本、REST Bearer/401 脱敏与 SSE parser、detail 历史分页与 tool 配对/分组/tabsFromJobs、markdown link 分流与 toneClasses、sessions swarm tree 与多 daemon 聚合、stream 重连游标/退避与 store、ui class 白名单与 ICON_NAMES）；该 87 用例在默认 panel stage 内执行（temp HOME，nsh check 后、package 前）；cd apps/panel && bun run e2e:web → E2E PASS 29 steps（真实 daemon + headless Chrome，证明文件 apps/panel/e2e-web.mjs，不在默认 gate，走 opt-in panel-e2e stage）",
	}),
	"panel-ui-kit": feature({
		status: "done",
		does: "panel 组件库 apps/panel/src/ui（OIR-196）：Icon（icons.ts 注册表 7 个 svg 图标 x/chevronDown/chevronRight/plus/check/externalLink/gitBranch + tint 词表）、Button（primary/outline/ghost/danger × sm/md/icon）、Badge（7 tone）、Surface（surface/card/background）、Collapsible（受控折叠行）、Dot、Field、CodeBlock、Markdown；index.ts barrel 导出组件与纯 class 映射函数（buttonVariantClass/buttonSizeClass/badgeToneClass/surfaceToneClass/iconTintClass 等），映射只用 nsh.json token class 白名单、无 hex 字面量；卡片右键菜单与 ContextMenu wrapper 已删除（左键开 Sheet）",
		entry: "apps/panel/src/ui/index.ts",
		ui: ["apps/panel/src/ui/Icon.tsx", "apps/panel/src/ui/icons.ts", "apps/panel/src/ui/Button.tsx", "apps/panel/src/ui/Badge.tsx", "apps/panel/src/ui/Surface.tsx", "apps/panel/src/ui/Collapsible.tsx", "apps/panel/src/ui/ui.test.ts"],
		api: "iconTintClass",
		verify: "apps/panel/src/ui/ui.test.ts",
		dependsOn: ["build-web-panel"],
		gaps: [
			"L4：组件库单测只覆盖纯 class 映射与图标注册表（ui.test.ts 6 例：ICON_NAMES 恰 7 项且 path/asset 齐、tint 词表、Button/Badge/Surface class 白名单、Collapsible 箭头选择），渲染层与真实点击仍只由 e2e:web 覆盖——pilot（owner：panel 维护者）：需要时补组件级快照或在 e2e 追加组件断言",
		],
		expect: "cd apps/panel && bun run test → ui/ui.test.ts 6 例全过（class 映射只含 token 白名单、无 hex；ICON_NAMES 恰 7 项）；src/ui 下无 ContextMenu.tsx 且 ui/index.ts 不导出 ContextMenu",
	}),
	"panel-markdown": feature({
		status: "done",
		does: "chat markdown 渲染走 nsh/base 原生 TextView（docs/design/panel-ui.md 决定 D1）：ui/Markdown.tsx 以 markdown prop 渲染、options 关闭 html/images、streaming 透传、links=report、renderCodeBlock 交给 CodeBlock（单色 text-code，truncateLines 截断纯函数）；lib/markdown.ts 提供 linkActionFor（仅 https 才可能 open，javascript: 与 // 拒绝，#anchor 忽略，其余拒绝）与 toneClasses（default 原生配色 / onPrimary 覆盖 root/paragraph/code/link 四 part）；零新增依赖，nsh.json 不授予 openUrl capability，故 canOpen 恒 false、链接点击无动作",
		entry: "apps/panel/src/ui/Markdown.tsx",
		ui: ["apps/panel/src/lib/markdown.ts", "apps/panel/src/lib/markdown.test.ts", "apps/panel/src/ui/CodeBlock.tsx"],
		api: "linkActionFor",
		verify: "apps/panel/src/lib/markdown.test.ts",
		dependsOn: ["build-panel-ui-kit"],
		gaps: [
			"L3：openUrl capability 未授予（docs/design/panel-ui.md §4 第 2 项，Jun 已确认按 (B) 落地）——https 链接 report-only、点击无动作；若将来批准须同 commit 改 apps/panel/nsh.json 并把 Markdown 的 canOpen 接为 true",
			"L4：逐 token 语法高亮放弃（t07 路线 B：原生 palette 注释对比度不达 AA，且无逐 token 重着色入口），围栏代码统一单色 text-code；长行换行（CodeBlock 未透传 wrap）——视觉回归仍靠 e2e 的 markdown/围栏断言与截图",
		],
		expect: "cd apps/panel && bun run test → markdown.test.ts 24 例全过（linkActionFor 五类分流与 toneClasses 两态）；cd apps/panel && bun run e2e:web → 断言 assistant 粗体文本不含 ** 字面量且围栏代码块渲染在 Sheet 内",
	}),
	"panel-subagent-tabs": feature({
		status: "done",
		does: "chat 与 Sheet 交互（OIR-196）：detail.ts 的 groupRenderBlocks 把相邻 ≥2 个 tool_call 合成 tool_group 折叠块（run_started/run_finished/text/custom 断开，key 取首块 startSeq 稳定），ConversationSheet 用 ui Collapsible 渲染 tool 分组；tabsFromJobs(mainId, jobs) 自根会话 jobs 树构建 Sheet 内 tab 条（主会话在首 + depth>0 且 sessionId 非空的去重子会话），App 的 SelectedSession 持 {baseUrl, rootSessionId, sessionId}，点 tab 只换 sessionId 故 tab 条在看子会话时仍稳定；卡片与 Sheet 页眉压到 2 行（去 cost、去卡面 meta 行），关闭钮为 icon Button",
		entry: "apps/panel/src/components/ConversationSheet.tsx",
		ui: ["apps/panel/App.tsx", "apps/panel/src/components/Board.tsx", "apps/panel/src/lib/detail.ts", "apps/panel/src/lib/detail.test.ts"],
		api: "tabsFromJobs",
		verify: "apps/panel/e2e-web.mjs",
		dependsOn: ["build-panel-markdown"],
		gaps: [
			"L4：tool 分组与 tabsFromJobs 有纯函数单测（detail.test.ts 覆盖 grouping 7 例、jobs 树展开与 rootSessionId 单请求），tab 点击与根 refetch 只在 opt-in panel-e2e stage 的 e2e:web 里真浏览器证明，不进默认 gate",
			"L5：tab 切换依赖 settleTabPair 轮询坐标稳定后再点击（Sheet 动画未落定时会误点）——e2e 以重试收敛而非事件等待，pilot（owner：panel 维护者）：若 Sheet 动画引入稳定结束信号再改为事件式等待",
		],
		expect: "cd apps/panel && bun run test → detail.test.ts 21 例含 grouping 与 tabsFromJobs 断言；cd apps/panel && bun run e2e:web → 29 steps PASS，含 tab 条结构断言、child/main tab 真点击后目标视图独有内容落地、主 tab 点击后 CDP 观测到根 refetch、真右键点卡后菜单文字 absent",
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
		does: "bun workspaces monorepo 骨架（与 Cargo workspace 区分）：根包 oir（private、name 保留无被引用）以 workspaces apps/*+packages/* 纳管 @oir/panel 与 @oir/site 两个成员，packages/* 是 t02 选 (b) 保留的 reserved 空 glob（packages/ 仅 README.md，首个真实包须 ≥2 消费者、@oir/<name>、自带 lint script），turbo 四任务 typecheck/lint/test/build 编排各成员同名 script，bunfig hoisted linker 统一依赖布局",
		entry: "turbo.json",
		ui: ["package.json", "bunfig.toml", "packages/README.md"],
		api: "apps/*",
		verify: "turbo.json",
		gaps: [
			"L4（终态核实）：turbo test 任务面只有 @oir/panel 声明 test script（nsh test，cache=false 每次真跑）；@oir/site 无 test script 属实（apps/site/package.json 无 test 字段），turbo 为其生成零任务、非静默跳过已声明 script——site 无单测，其等价证明面 = turbo typecheck（astro check）+ check.sh lint stage 的 schema:check；root turbo test（及 bun run check 的 test 段）不等于全仓测试面（Rust 面在 check.sh test/unit）",
			"L2（packages reserved）：packages/* 空 glob 按 (b) 保留，首个真实包准入条件见 packages/README.md（≥2 消费者、@oir/<name>、自带 lint script），第二个真实消费者出现时才提取——pilot：新增 packages/<name> 时同 commit 更新本节点 expect 与 workspace 节点 gaps",
		],
		expect: 'turbo 入口 = 根 bun run check（turbo run typecheck lint test build，package.json:20）与根 bun run lint/test/build（各 turbo run <task>）；根 bun run typecheck 是另一条面（tsc --noEmit 只覆 docs/features+scripts，不经 turbo，见 workspace 节点）。turbo.json 四任务分派到两包同名 scripts：typecheck×2（panel nsh check、site astro check）、lint×2（panel biome lint .、site biome check .）、build×2（dependsOn ^build+typecheck）、test×1 仅 @oir/panel（nsh test，dependsOn build 且 cache=false）——@oir/site 无 test script 故无 test 任务（实测 bun run check：冷跑 7 任务 0 cached 全执行 7.3s、复跑 6 cached + panel:test force 真跑，rc=0）；package.json workspaces 含 apps/* 与 packages/* 且 packages/ 仅 packages/README.md（无 package）；bunfig.toml 含 linker = "hoisted"；根包名 oir 保留（private=true、无被引用，改名无收益）',
	}),
	workspace: feature({
		status: "done",
		does: "Cargo workspace 骨架：edition 2024 / resolver 3，单成员 apps/oir，clippy pedantic + unwrap/expect deny",
		entry: "Cargo.toml",
		api: 'resolver = "3"',
		expect: 'cargo metadata --no-deps → 1 member apps/oir；Cargo.toml 含 resolver = "3"',
		gaps: [
			"L1：无 branded 标识/序号类型——Event.id 为 i64、SessionInfo.id 与 session_id 为 String，类型层拦不住混用（apps/oir/src/kernel/store/types.rs:3-6,23-24）；pilot（owner：后续 leg）：先给 SessionId 做 newtype 并在 store 入口 parse",
			"L1：无边界 schema——配置 JSON 手工解析，apply_json 忽略未知键，无 #[serde(deny_unknown_fields)]（apps/oir/src/kernel/config/apply.rs:18）；pilot（owner：后续 leg）：先给 config apply_json 加 deny_unknown_fields 或未知键拒绝 + 负例测试",
			"L1（TS 选项，终态）：根 tsconfig 仅 strict=true、无 noUncheckedIndexedAccess（tsconfig.json:9，缺席即关）；panel 生成 tsconfig strict=true 同样无该选项（结论见 web-panel 节点 gaps），site strict 来自 astro/tsconfigs/strict（apps/site/tsconfig.json:2）——收紧任一选项不在本 milestone，pilot（owner：后续 leg）：评估时逐包实测后同 commit 改选项",
			"L2（monorepo/packages，(b) reserved 已落地）：packages/ 仅 packages/README.md，根 workspaces 保留 packages/* 空 glob（package.json:8）；README 写明 reserved 意图与首个真实包准入（≥2 消费者、@oir/<name>、自带 lint script）；包名已统一 @oir/panel/@oir/site（apps/panel/package.json:2、apps/site/package.json:2），根包名 oir 保留（private、无被引用）；AGENTS.md 已同步该终态",
			"L1（TS 覆盖，终态）：根 tsconfig include（tsconfig.json:21-24）只有 docs/features+scripts 是现行设计，panel/site 源码不在根 typecheck 面——panel 类型面走 nsh check（panel stage）、site 类型面走 astro check（见 build-site 节点）、lint 面由 turbo lint 覆盖 @oir/panel+@oir/site；扩大根 include 不在本 milestone，pilot（owner：后续 leg）：如需统一根 typecheck 面再登记",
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
		does: "本地门禁 scripts/check.sh：fmt / clippy / test / unit / lite / features / guardrail / lint / lines300 / boundary，每 stage ok 或 FAIL，末行 gate ok；lint stage（guardrail 之后、lines300 之前）跑根 bun run lint（turbo，覆盖 @oir/panel+@oir/site）+ cd apps/site && bun run schema:check，缺 node_modules 时 FAIL 并提示 bun install；test 与 unit 在临时 HOME（mktemp -d，先把 CARGO_HOME/RUSTUP_HOME/MISE_STATE_DIR 的默认值按调用者 HOME 求值并 export，unset OIR_CONFIG_DIR/XDG_CONFIG_HOME，EXIT trap 清理）下跑 cargo test 并打印 temp HOME 路径；unit 只跑 lib 单元测试（cargo test -p oir --lib，CI 用），lite stage 跑 cargo check --no-default-features --all-targets；panel stage 跑 nsh check + nsh test（temp HOME）+ package+build，panel-e2e 为 opt-in stage（默认不跑）跑 e2e:web",
		entry: "scripts/check.sh",
		ui: ["scripts/check.sh", "rustfmt.toml", "Cargo.toml"],
		api: "cargo clippy -p oir --all-targets -- -D warnings",
		verify: "scripts/check.sh",
		gaps: [
			"L4（终态）：panel stage（scripts/check.sh:244）已含 nsh test 的 87 用例（两连绿每次 <1s，temp HOME 包裹，nsh check 后、package 前快速失败），CI 经既有 panel stage 一并覆盖；e2e:web 只做 opt-in panel-e2e stage 不进默认（CI ubuntu 无 Chrome 候选路径；理由与 pilot 见 web-panel 节点 gaps）",
		],
		expect: "bash scripts/check.sh → 每 stage ok（test/unit 先打印「  temp HOME: <path>」，ok test: <N> passed 的 N 随测试数增长）、ok guardrail、ok lint（turbo lint 覆盖 @oir/panel+@oir/site 两包 + site schema:check，子行 ok turbo lint / ok site schema:check）、ok panel、ok lines300: <N> files, max 300 lines、末行 gate ok；分工：check.sh 是全仓 gate（Rust 面 fmt/clippy/test/lite/boundary + 经 turbo lint 的 TS 面），turbo check（根 bun run check）是 TS workspace 子集（typecheck/lint/test/build 两包分派，见 monorepo-workspace 节点）",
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
		does: "GitHub Actions CI（ci.yml）：push main 与 PR 上跑 check.sh fmt clippy lite unit lines300 boundary panel——panel stage 内含 nsh check + nsh test（87 用例）+ package+build，不跑 test（集成测试全集）、features、guardrail 与 lint stage（features/lint stage 需 bun/node_modules，feature-map 与 test/guardrail/lint 留本地 bash scripts/check.sh；ci.yml 显式 stage 列表不含 lint，pilot：ci.yml 加 lint stage 由 Jun 决定）",
		entry: ".github/workflows/ci.yml",
		ui: [".github/workflows/ci.yml", "scripts/check.sh"],
		expect: "gh run list --workflow ci.yml → completed success",
		gaps: [
			"L2：CI 跑 fmt clippy lite unit lines300 boundary panel（.github/workflows/ci.yml:42），panel stage 含 nsh test 87 用例（temp HOME）已进 CI，仅 e2e:web 不在默认（走 opt-in panel-e2e stage）；不跑 test（含集成/e2e）、features、guardrail、lint，服务端不拦截诸 stage 是 Jun 的决定，不是遗漏——pilot（owner：Jun）：ci.yml 加 lint stage（先 bun install）由 Jun 拍板，本轮不改 CI（.github/workflows/ci.yml:42）",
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
			"L2：panel lint/check.sh lint stage/turbo 覆盖均已落地（@oir/panel biome lint preset none 与 @oir/site 一致，formatter gate 未启用登记于 web-panel gaps）；guardrail TS 规则已落地（6 规则含 no-directive-without-reason/no-comments panel 试点/no-test-real-home 扩 TS，ledger 19 行）——no-comments 扩围与 no-as/no-try/no-sleep 不做项见 guardrail 节点 gaps",
			"L5：并发只靠场景枚举，无自动 interleaving 搜索——pilot（owner：后续 leg / store 维护者）：给 store leases 写 2 线程 2 操作的最小 interleaving 枚举器",
			"L4（终态）：panel 87 单测已进默认 panel stage 并经 CI panel stage 覆盖（temp HOME，两连绿），e2e:web 仅不在默认 gate、走 opt-in panel-e2e stage（进默认 gate 的 pilot 条件见 web-panel 节点 gaps）；剩余真 gap：无 property-based testing——pilot（owner：后续 leg）：先给 store 的 seq/租约算术加一个 proptest 用例；SSE/流式 timing 场景枚举未落——pilot（owner：panel 维护者/后续 leg，见 web-panel gaps）",
			"L2：CI 跑 panel stage（含 nsh test 87 用例、temp HOME），不跑 test（含集成/e2e）、features、guardrail、lint，panel 仅 e2e:web 不在默认（opt-in panel-e2e）——服务端不跑其余诸 stage 是 Jun 的决定（.github/workflows/ci.yml:42），pilot（owner：Jun）：ci.yml 加 lint stage",
			"cross-layer：无 secret 扫描器、无 pre-commit hook，门禁只有本地与 CI 的 check.sh/turbo 命令面（docs/guardrails.md §2）——是否引入待 Jun 决定，非遗漏",
			"L1：根 tsconfig include 只覆盖 docs/features+scripts、无 branded/边界 schema（deny_unknown_fields grep 实测 0 命中）；panel 生成 tsconfig 已探明（strict=true、无 noUncheckedIndexedAccess、jsx=preserve+jsxImportSource=nsh）、site strict 在 astro 包（astro/tsconfigs/strict），终态结论登记于 web-panel/workspace/site 节点，docs/guardrails.md 已同步终态",
		],
	}),
	agents: feature({
		status: "done",
		does: "repo 根 AGENTS.md：Rust 单二进制 coding-agent runtime（client/kernel/tools 三层）的一句话定位、Commands（scripts/check.sh 全部 stage + cargo test + bun features/typecheck + site lint/schema:check/typecheck/build）、Layout 表（含 docs/features/map.ts + areas 的 8 areas 列表与 build 区 panel 节点名、docs/design/panel-ui.md）、Conventions（≤300 行、boundary、HOME 隔离、map 同步、guardrails 指针）",
		entry: "AGENTS.md",
		ui: ["AGENTS.md", "docs/guardrails.md", "docs/architecture.md", "docs/design/panel-ui.md"],
		expect: "AGENTS.md 存在且含 ## Commands、## Layout 表、## Conventions（check.sh 全 stage、cargo test -p oir、bun run features*/typecheck、site lint/schema:check）；Layout 的 feature map 行列出 8 areas（build, session, cli, flags, tools, config, ext, sandbox）与 build 区 panel 节点（web-panel / panel-ui-kit / panel-markdown / panel-subagent-tabs / panel-unit），panel 用例数为 87，并指向 docs/design/panel-ui.md",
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
