# oir guardrails 五层盘点（OIR-194）

本文按 repo-guardrails skill 的 Step 1 盘点 oir 现有的约束机制，五层由强到弱：
L1 类型/编译器 → L2 约定即代码（含 L2.5 formatter/linter）→ L3 契约（feature map
expect/verify/dependsOn）→ L4 测试 → L5 时序/并发。分层与 `docs/architecture.md` 的
client / kernel / tools 三层一致；每行证据都是本仓库实测（文件:行、命令、计数）。
OIR-194 落地的机制：`scripts/check.sh` 测试 HOME 隔离、`scripts/guardrail.ts` 规则
引擎 + `scripts/guardrail-baseline.json` shrink-only 账本 + doc/map drift 检查、map 的
verify / dependsOn 回填。

## 1. 五层机制盘点

| layer | evidence file | strength | gap |
|---|---|---|---|
| L1 类型/编译器 | `Cargo.toml:7-19`（`[workspace.lints.rust]` `unsafe_code = "deny"`；`[workspace.lints.clippy]` `unwrap_used`/`expect_used`/`panic`/`todo`/`unimplemented`/`dbg_macro`/`undocumented_unsafe_blocks`/`mem_forget` = deny，`pedantic` warn）；`crates/oir/Cargo.toml:35-36`（`[lints] workspace = true`）；`tsconfig.json:9`（`"strict": true`）；`crates/oir/src/kernel/store/schema.rs:16,32-34,47,49,54-55,57,59`（SQLite `CHECK` 与 `UNIQUE (session_id, seq)`） | 强（Rust 编译期 deny + SQLite 约束是现有最硬的类型契约）；中（TS 只到 strict） | 无 branded `SessionId`/`Seq`：`Event.id` 是 i64、`SessionInfo.id`/`session_id` 是 String（`crates/oir/src/kernel/store/types.rs:3-6,23-24`）；无边界 schema：`rg deny_unknown_fields` 0 命中，config `apply_json` 手工逐键应用并忽略未知键（`crates/oir/src/kernel/config/apply.rs:18`）；TS 无 `noUncheckedIndexedAccess`（`tsconfig.json:9`） |
| L2 约定即代码（含 L2.5） | L2：`scripts/check.sh`（默认 STAGES `fmt clippy test lite features guardrail lines300 boundary`，unit 可选；`test`/`unit` 在 `mktemp -d` 临时 HOME 下跑、先按调用者 HOME 求值并 export `CARGO_HOME`/`RUSTUP_HOME`/`MISE_STATE_DIR`、unset `OIR_CONFIG_DIR`/`XDG_CONFIG_HOME`、打印 `temp HOME: <path>`、EXIT trap 清理）；`scripts/guardrail.ts`（4 条纯函数规则 `no-external-checkout` / `no-local-paths` / `no-ignore-without-reason` / `no-test-real-home` + `RULES` + selftest 正反样例 + doc/map drift 硬检查：verify 指针存在、gaps 非空字符串数组、user_version 一致、版本一致）；`scripts/guardrail-baseline.json`（`[{rule,file,count}]` shrink-only：actual>ledger FAIL、actual<ledger stale-baseline FAIL、`--baseline` 拒绝调高与已跟踪规则新行）；`scripts/feature-gate.ts:81-170`（entry/ui/api/flag + 节点 floor 134 + 8 area）；`package.json`（features* / typecheck / features:gate / guardrail）。L2.5：`rustfmt.toml:1`、`rust-toolchain.toml:2,4`、`site/package.json:11`（`biome check .`）、`.github/workflows/ci.yml:37`（只跑 `fmt clippy lite unit lines300 boundary`） | 强（9 个本地 stage 可执行；guardrail 每条规则与 ratchet 有 selftest 红样例；drift 规则真读 schema/Cargo/map 并证明会红）；弱（CI 只跑子集） | CI 不跑 test（含 e2e）、features 与 guardrail stage——服务端不拦截是 Jun 的决定（`.github/workflows/ci.yml:37`）；guardrail 规则目前全 0 存量，账本为空数组（ratchet 语义由 selftest 证明，真正存量由未来规则首次 seed 后只降） |
| L3 契约（feature map） | `docs/features/map.ts:44-55`（`OirFields`：status/does/api/at/fields/see/ui/verify/gaps）；`docs/features/map.ts` + `docs/features/areas/*.ts`（节点 142、8 area；verify 8 处：daemon / daemon-http / http-sse / hub / store / check-sh / guardrail / guardrails；dependsOn 5 条边：guardrail→check-sh、daemon-http→store+hub、http-sse→daemon-http+hub）；domain-ts 0.3.0 `gates.ts:25,29-30,47-56`（check 只查 expect 非空与 dependsOn 悬空，drift 只查 entry 文件存在）；`scripts/guardrail.ts` drift 检查（verify 指针目标文件必须存在、gaps 必须是非空字符串数组）；`scripts/feature-gate.ts:167-170` | 中-强（结构/指针/verify/gaps 形状由 gate 真拦；dependsOn 有真实边） | expect 仍是人读文本，domain-ts gate 不执行 expect/verify；时序/并发不变量只有 store leases 的场景枚举，没有 map 级不变量 |
| L4 测试 | `crates/oir/src/**` 与 `crates/oir/tests/**`：`bash scripts/check.sh test` 实测 876 passed（493 个 `.rs` 文件，max 300 行），且 `test`/`unit` stage 在临时 HOME 下全绿；7 个 `#[ignore]` 各带 reason（`crates/oir/src/kernel/agent/cache_tests.rs:184`、`kernel/llm/tests/suite/live.rs:9`、`kernel/llm/tests.rs:143`、`kernel/peer/tests/real_agy.rs:34,71`、`kernel/turn/tests/codemode.rs:176`、`kernel/turn/tests/perf_c1.rs:62`）——`no-ignore-without-reason` 规则 0 存量；HOME 隔离：`config/tests.rs:53-61` 显式 env map、e2e 设 `OIR_CONFIG_DIR` + `HOME`（`crates/oir/tests/session_control_support/mod.rs:101-102`）、`no-test-real-home` 规则 0 存量；已知 flake `serve_status_not_running_on_stale_socket` 已由 t02 修（`crates/oir/src/client/daemon/tests/serve.rs:76`） | 中-强（lib + 集成/e2e 真跑；HOME 隔离从约定升级为 stage 机制 + 规则；flake 有重复运行证据） | 无 property-based testing；CI 只跑 unit（Jun 的决定） |
| L5 时序/并发 | `docs/features/map.ts` 5 条真实 dependsOn 边（cli-daemon-http → session-store/session-hub，cli-http-sse → cli-daemon-http/session-hub，build-guardrail → build-check-sh）；场景测试：`background_notify_race`（`crates/oir/src/kernel/turn/tests/mod.rs:27`）、`steer_race`（`crates/oir/src/kernel/peer/tests.rs:41`）、`session_control_disconnect`（`crates/oir/src/client/daemon/tests/session_control_disconnect.rs:42`；`session_control_disconnect_b1.rs:195,223`）、jobs timeout（`crates/oir/src/kernel/jobs/tests_timeout.rs:102`）、cascade（`crates/oir/src/kernel/jobs/tests_cascade.rs:39,122,175`）、shell timeout（`crates/oir/src/tools/shell/timeout_tests.rs:10,175`）、store leases 8 个用例（`crates/oir/src/kernel/store/tests/suite/leases.rs:29,55,90,118,151,175,209,253`） | 弱-中（dependsOn 已有机制边；场景测试覆盖竞态/超时） | 无自动 interleaving 搜索 |

## 2. new rules → target layer（OIR-194）

| rule | target layer | 落地形态 |
|---|---|---|
| t02 测试补齐与回归（含已知 flake 稳定化） | L4 测试 | 已落地：`crates/oir/src/**` / `crates/oir/tests/**` 红→绿回归断言（store `tests/suite/{head_lease,jobs_rebuild,hub_history,events}.rs`、`daemon/tests/{http,http_sse,serve}.rs`） |
| t03 文档同步（`docs/architecture.md` 等与代码/数字漂移） | L3 契约（map expect/verify 同步）+ L2 doc/map drift 检查 | 已落地：t03 同步 user_version/api_key 语义/ci 注释；`scripts/guardrail.ts` 的 `user-version-consistent` 与 `version-consistent` 长期拦截 |
| t04 测试 HOME 隔离 | L2 约定即代码 | 已落地：`scripts/check.sh` 的 `test`/`unit` stage 用临时 HOME（打印路径、trap 清理、保留 cargo/mise 默认），`no-test-real-home` 规则拦测试读真实 HOME 字面量 |
| t04 guardrail 规则引擎 + shrink-only baseline 账本 | L2 约定即代码 | 已落地：`scripts/guardrail.ts`（纯函数规则 + `RULES` + selftest + `--baseline`）+ `scripts/guardrail-baseline.json`，`bash scripts/check.sh guardrail` 默认跑 |
| t04 doc/map drift 检查 | L2 约定即代码 | 已落地：`scripts/guardrail.ts` drift 检查（verify 指针存在、gaps 形状、user_version、版本），每条带 selftest 负样例 |
| t04 verify / dependsOn 回填 | L3 契约（map） | 已落地：142 节点中 8 个 verify（daemon-http → `daemon/tests/http.rs`、http-sse → `daemon/tests/http_sse.rs`、store → `store/tests.rs`、hub → `store/tests/suite/hub_history.rs`、check-sh → `scripts/check.sh`、guardrail → `scripts/guardrail.ts`、guardrails → `docs/guardrails.md`、daemon → `daemon/tests/server.rs`）+ 5 条 dependsOn 边 |

## 3. OIR-172 实战教训 → mechanism | gap（9 条全量）

| # | lesson（容易犯错的地方） | mechanism | gap / pilot plan |
|---|---|---|---|
| 1 | 测试/verify 碰真实 HOME（t05 gate 迁真实 `~/.config/oir`） | `scripts/check.sh` 的 `test`/`unit` stage 强制临时 HOME（`mktemp -d` + `HOME="$TMPHOME"` + unset `OIR_CONFIG_DIR`/`XDG_CONFIG_HOME` + EXIT trap 清理 + 打印 temp HOME 路径；替换 HOME 前先按旧 HOME 求值并 export `CARGO_HOME`/`RUSTUP_HOME`/`MISE_STATE_DIR`，local mise shim 不炸）；测试侧沿用显式 env map（`crates/oir/src/kernel/config/tests.rs:53-61`）；`no-test-real-home` 规则（0 存量，selftest 证明红） | 无 |
| 2 | feature-gate 依赖外部 checkout（外部 oi 仓库缺失即挂） | `no-external-checkout` 规则：`crates/` `scripts/` `.github/workflows/` `docs/` `AGENTS.md` `package.json` 不得出现外部 checkout 的环境变量或同级仓库路径（t03 后 0 存量；负样例 selftest 证明红）；`scripts/feature-gate.ts` 现在只用本仓库 path/rg | 无 |
| 3 | 文档/地图与实现漂移（user_version 写 1 实现 2；api_key_env / legacy migration / api_key 三形式描述过时） | t03 已同步（`docs/architecture.md`、`docs/features/areas/{session,config}.ts`、site zh+en architecture.md）；`scripts/guardrail.ts` drift 规则长期拦截：`user-version-consistent`（schema.rs `PRAGMA user_version = N` == docs/architecture.md + session.ts + site architecture zh/en 中出现的值）、`version-consistent`（Cargo.toml `[workspace.package]` version == flags.ts `version = "X"` == map.ts 与 site cli.md zh+en 的 `oir X`）、`verify-pointer-exists`、`map-gaps-shape`；每条规则 selftest 带负样例 | 无 |
| 4 | `--profile` 在 init / 首启指引漏掉（`oir --profile relay init` 写到 default） | t07 已修（`crates/oir/src/client/cli/run.rs:63` 把 `cli.profile` 传给 `run_init_with`，`onboard.rs:51-54` 按 explicit profile 选目录）；回归测试指针：`crates/oir/src/client/cli/tests/init_profile.rs:38,54`（`init_with_profile_writes_under_that_profile_only`、`init_with_oir_prefixed_profile_lands_in_stripped_profile`） | 无 |
| 5 | 投影 rebuild 一致性（sessionless bash_job name 没进日志；`REBUILD_REPLAY` 对 NULL `job_status` 清掉 `ended_ns`） | t02 已修（`crates/oir/src/kernel/store/jobs.rs`）；回归测试 verify 指针：`crates/oir/src/kernel/store/tests/suite/jobs_rebuild.rs:92,132`（`jobs_rebuild_bash_job_name_from_payload_command`、`jobs_rebuild_null_status_keeps_terminal_ended_ns`，外加 `:53` 整表 rebuild 逐行相等）；map store 节点 verify 指向 `crates/oir/src/kernel/store/tests.rs` | 无 |
| 6 | 状态机边角（`set_head` 不 resolve 前缀 sid / UPDATE 0 行仍 Ok；per-session lease 续租内存高水位比 DB 少 1；`subscribe_since` 的 `cursor()` 在 backfill 未排空前就报最后一条） | t02 已修（`store/events.rs`、`store/flush.rs`、`store/resume.rs`）；回归测试 verify 指针：`crates/oir/src/kernel/store/tests/suite/head_lease.rs:24,79`（`set_head_prefix_resolves_and_errors_on_missing_session`、`seq_lease_renewal_high_water_matches_db`）、`crates/oir/src/kernel/store/tests/suite/hub_history.rs`（since_seq cursor 仅投递推进 + refill）；map hub 节点 verify 指向 `crates/oir/src/kernel/store/tests/suite/hub_history.rs` | 无 |
| 7 | dev CORS 回落 `*`（非 loopback Origin 的 preflight 也回 ACAO `*`） | t02 已修（`crates/oir/src/client/daemon/http.rs`）；回归测试 verify 指针：`crates/oir/src/client/daemon/tests/http.rs:215`（`cors_preflight_and_loopback_origin_only`，三态断言：无 Origin / 非 loopback 不设 ACAO 且永不回落 `*`）；map daemon-http 节点 verify 指向 `crates/oir/src/client/daemon/tests/http.rs` | 无 |
| 8 | HTTP API 语义边界（只给 `since_seq` 不带 session_id 时，有全局 cursor 也被静默忽略而非 400） | t02 已修（`crates/oir/src/client/daemon/http_stream.rs`）；回归测试 verify 指针：`crates/oir/src/client/daemon/tests/http_sse.rs:45`（`sse_last_event_id_resume_and_heartbeat` 含裸 since_seq / Last-Event-ID / since_id 三种 400 断言）与 `http_sse.rs:91`（per-session since_seq 模式）；map http-sse 节点 verify 指向 `crates/oir/src/client/daemon/tests/http_sse.rs` | 无 |
| 9 | 预存 flake `client::daemon::spawn::tests::serve_status_not_running_on_stale_socket`（隔离 30/30 通过，OIR-172 gate 偶发两次） | t02 已修根因（macOS 无 SOCK_CLOEXEC，测试进程内 bind/drop 的监听 fd 可被并行 spawn 子进程继承）：测试改由短命子进程 `stale_socket_helper` bind 后退出留下确定性 stale socket（`crates/oir/src/client/daemon/tests/serve.rs:76`）；重复运行证据：`/tmp/fd_repro2.rs` 旧 8/300 leaks → 新 0/300，`cargo test -p oir --lib` 连续 3 次绿 | 无 |

### 仍未落地的 gap + pilot plan

| gap | pilot plan |
|---|---|
| L4：无 property-based testing（纯函数模块未试点） | 先给 `store` 的 seq/租约算术（`crates/oir/src/kernel/store/leases.rs`）加一个 proptest：任意 append 序列下 per-session seq 单调不复用、lease 高水位 == DB `seq_leased_until` |
| L5：并发只靠场景枚举，无自动 interleaving 搜索 | 给 `store/tests/suite/leases.rs` 写一个 2 线程 2 操作的最小 interleaving 枚举器（append/flush/set_head/lease），每步断言不变量（不重不漏、无降级高水位） |
| L2：CI 不跑 test（含 e2e）与 features/guardrail stage——服务端不拦截是 Jun 的决定（`.github/workflows/ci.yml:37`） | 保持现状；若 Jun 改主意，在 ci.yml 增跑 `bash scripts/check.sh test features guardrail`（需 bun install + node_modules），否则不动服务端拦截 |

## 4. known gaps (skill)

repo-guardrails skill 面向 TS repo，在 oir 的 Rust 主体上有以下缺口（本次盘点把命令按层
翻译成 Rust 等价物，skill 侧待补）：

- `references/inventory.md` 的命令组面向 TS/bun（`rg '"strict": true|noUncheckedIndexedAccess' tsconfig*.json`、`fd -e test.ts -e spec.ts`、`bunx domain-ts drift`）：L2.5 虽已列出 `rustfmt.toml`/`clippy.toml`（inventory.md:15）且 `lint-and-style.md:18-33` 给了 rustfmt/clippy/shellcheck 工具链，但 L4 测试组没有 Rust 等价命令——`#[test]`/`#[tokio::test]`/`#[ignore]` 计数、`cargo test -p <crate> --lib`（CI 子集）与 `cargo test --ignored`、inline `tests/` 与 `crates/*/tests` 集成测试分布；L2 也没有 bash 分 stage 门禁（`scripts/check.sh`）与 boundary grep 检查的写法。
- `references/type-layer.md` 只有 TS 例子（branded / `assertNever` / boundary schema 用 `z.enum`/`.parse`）：没有 Rust 的 newtype/branded、`#[serde(deny_unknown_fields)]`、SQLite `CHECK`/`UNIQUE` 与 `[workspace.lints]`（clippy deny 列表 + pedantic）的评估法。
- `references/convention-gates.md` 的例子只有 TS 纯函数规则与 tsconfig/biome：没有 `cargo fmt --check`、`cargo clippy -D warnings`、`scripts/check.sh` 分 stage 结构与 bash 门禁（含 boundary 的 grep 近似检查）的写法，也没有 Rust 侧的 shrink-only baseline 账本与 doc/map drift 规则样例（本次参考 `scripts/guardrail.ts`）。
- `references/test-and-timing.md` 未覆盖 `cargo test --ignored`、`cargo test -p oir --lib`（CI 子集）、`#[tokio::test]` 超时/竞态场景与 Rust 侧 HOME/env 隔离（`std::process::Command::env` 显式 env map；`scripts/check.sh` 临时 HOME stage 写法）的审计方法。