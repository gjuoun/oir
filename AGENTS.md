# AGENTS.md — oir

Rust single-binary coding-agent runtime: one `oir` binary (plus an embedded local
daemon and read-only loopback HTTP+SSE observation API) across three layers —
`client` (CLI, daemon, HTTP) → `kernel` (turn state machine, config, SQLite event
store, LLM/wire, dispatch/hooks/MCP/codemode/peer/subagent, jobs) → `tools`
(built-in read/media_read/write/edit/bash tools and background shell jobs).
The same repo ships `crates/oir-sdk` (wasm-ready Rust SDK core, independently compiled and
never linked into the CLI binary), `packages/` (`@oir/sdk` TS client + two workspace
consumers `@oir/sdk-example` / `@oir/sdk-contract`), `apps/site/` (Astro docs, bun
workspace member) and the domain-ts feature map.

## Commands

```bash
bun install                          # install dev deps (domain-ts feature gates, typescript)
export RUSTC_BOOTSTRAP=1             # required: Cargo.toml opts into the unstable panic-immediate-abort profile key
bash scripts/check.sh [stage ...]    # repo gate; prints "ok <stage>" / "FAIL <stage>" per stage, then "gate ok"
                                     # stages: fmt clippy test unit lite features guardrail lint lines300 boundary panel panel-e2e ui
                                     # default order: fmt clippy test lite features guardrail lint lines300 boundary panel (unit/panel-e2e/ui opt-in)
                                     #   fmt      cargo fmt --check
                                     #   clippy   cargo clippy --workspace --all-targets -- -D warnings (apps/oir + crates/oir-sdk)
                                     #   test     cargo test --workspace (lib unit + integration/e2e) under a temp HOME (path printed; EXIT trap cleanup; OIR_CONFIG_DIR/XDG_CONFIG_HOME unset)
                                     #   unit     cargo test --workspace --lib under the same temp HOME (lib unit tests only; the CI subset)
                                     #   lite     cargo check -p oir --no-default-features --all-targets (no-tls build stays green)
                                     #   features features:check + features:drift + feature-gate + typecheck (needs node_modules)
                                     #   guardrail scripts/guardrail.ts selftest + 6 rules (no-external-checkout, no-local-paths, no-ignore-without-reason, no-test-real-home, no-directive-without-reason, no-comments) + doc/map drift checks + shrink-only baseline ledger (19 rows, all no-comments)
                                     #   lint     root bun run lint (turbo: @oir/panel biome lint + @oir/site biome check + packages @oir/sdk/@oir/sdk-example/@oir/sdk-contract biome check .) + cd apps/site && bun run schema:check; FAILs with a bun install hint when node_modules is missing (local gate only — CI's explicit stage list in ci.yml does not include lint)
                                     #   lines300 every apps/**/*.rs and crates/**/*.rs (tests included) must be <= 300 lines
                                     #   boundary apps/oir/src/{kernel,tools} must not reference crate::client
                                     #   panel    cd apps/panel && nsh check + nsh test (46 cases, under a throwaway temp HOME) + nsh package --target web -o .nsh --name out + nsh build --split
                                     #   panel-e2e (opt-in, not in defaults) cd apps/panel && bun run e2e:web against a real daemon (the script self-builds the --features ui binary; needs a local Chrome)
                                     # test/unit resolve CARGO_HOME/RUSTUP_HOME/MISE_STATE_DIR against the caller's HOME before swapping to the temp HOME (mise shims)
bash scripts/e2e.sh [--stage <name>]...  # unified e2e entry: stages quick gate sdk-contract panel-e2e bench stress (default gate sdk-contract panel-e2e bench; --list/--help); per-stage temp HOME, logs under ${OIR_E2E_LOG_DIR:-<mktemp>}/<stage>.log, ok/FAIL + E2E_ALL_OK/E2E_FAILED; see docs/testing.md
cargo test --workspace               # full Rust test suite (cargo test --workspace --lib for unit only)
cargo test -p oir -- --ignored       # 7 #[ignore] tests (perf probes / live gateway / real agy / schema image regen); each carries a reason
cargo test -p oir-sdk                # SDK core crate tests (native; wasm artifact is exercised by packages/sdk bun test)
cd packages/sdk && bun test          # 55 @oir/sdk unit tests (incl. wasm-active proof + TS fallback equivalence + subscribe cancellation)
cd packages/sdk && bun run build:wasm  # rebuild packages/sdk/wasm/oir_sdk_core.wasm from crates/oir-sdk (needs wasm32 target + rust-src)
cd packages/sdk-contract && OIR_BIN=<oir binary> bun run test:contract  # 7 real-daemon contract tests (script named test:contract so turbo test never needs OIR_BIN)
bun run features                     # render the feature map to stdout (docs/features/map.ts is the only source)
bun run features:check               # domain-ts structure gate (status / entry / expect / dependsOn)
bun run features:drift               # domain-ts pointer gate (entry file exists in the repo)
bun run features:gate                # repo gate: entry/ui exist, api/flag literals rg in code, node floor 153 + 9 areas (build, session, cli, flags, tools, config, ext, sandbox, api)
bun run guardrail                    # guardrail rules selftest + scan + drift checks against scripts/guardrail-baseline.json
bun run scripts/guardrail.ts --baseline  # rewrite the ledger (refuses raises / new rows for tracked rules)
bun run typecheck                    # ROOT tsc --noEmit over docs/features/** and scripts/*.ts ONLY (not via turbo; panel/site typecheck faces are the turbo typecheck tasks)
cd apps/site && bun run lint              # biome check . (full: lint + formatter)
cd apps/site && bun run schema:check      # bun scripts/config-schema-check.ts
cd apps/site && bun run typecheck         # astro check
cd apps/site && bun run build             # astro build
cd apps/panel && bun run lint             # biome lint . (linter only; formatter declared in biome.jsonc, gate pending a dedicated format commit)
bun run lint                           # turbo lint over @oir/panel + @oir/site + packages @oir/sdk/@oir/sdk-example/@oir/sdk-contract (the TS subset of the lint stage)
bun run check                          # turbo run typecheck lint test build (TS workspace subset only; Rust faces live in check.sh)
```

## Layout

| Path | Role |
|---|---|
| `apps/oir/src/client` | CLI entry and hand-written arg parsing (`cli/`), interactive REPL, onboarding, local Unix-socket daemon (`daemon/`: proto, sessions, run/control loops, spawn/lock) and the read-only loopback HTTP+SSE observation API served by an **axum 0.8 Router** (`http.rs` router/handlers, `http_route.rs` route table + auth/method guard, `http_meta.rs` /api/health + /api/version, `http_stream.rs` SSE, `http_wire.rs` buffered response/query/CORS, `http_server.rs` serve loop on a dedicated current-thread runtime; axum has default-features off, only http1 + tokio) |
| `apps/oir/src/kernel` | Turn state machine (`turn/`), config (`config/`), SQLite event store with leases and event hub (`store/`), LLM supervisor and wire adapters (`llm/`, `wire/`), tool dispatch (`dispatch/`), hooks, MCP, codemode sandbox, peer, subagent, jobs, context/cost/stats |
| `apps/oir/src/tools` | Built-in tool implementations and registry: files (read / media_read / write / edit / bash), background shell job registry, output truncation and spill |
| `apps/oir/tests` | Integration and e2e suites (daemon_e2e, session_control_e2e, interactive_e2e, nonblocking_e2e, global_session, onboarding, config_bind_e2e) |
| `Cargo.toml` | Workspace (resolver 3, edition 2024, members apps/oir + crates/oir-sdk), `[workspace.lints]`, release profile |
| `crates/oir-sdk` | Rust SDK core crate: wire types matching the daemon HTTP JSON, serde_json codec, SSE parser, resume-cursor/stream-request builder, wasm32 C-ABI FFI exports; deps only serde + serde_json, zero process/socket/fs, compiled independently and never linked into `oir` (`cargo tree -p oir` has no oir-sdk) |
| `packages/` | `@oir/sdk` TS client (private, not published to npm; workspace dependency `workspace:*`) + `@oir/sdk-example` + `@oir/sdk-contract` (real-daemon contract tests); admission rules and evidence in `packages/README.md`; SDK docs in `packages/sdk/README.md`, size accounting in `docs/sdk-size.md` |
| `docs/architecture.md` | Current module map of the three layers and the dependency direction |
| `docs/features/map.ts` + `docs/features/areas/` | Single-source feature map (domain-ts): 9 areas (build, session, cli, flags, tools, config, ext, sandbox, api); `OirFields` carries status/does/api/fields/ui plus `verify` and `gaps` |
| `docs/design/oir-219/README.md` | oir-219 总入口：首屏 oir vs PI 最终对照表（三场景 median/比值/判定，逐字复用 `final-comparison.md` §2）+ 逐场景胜负判定 + 口径注，按路径引用 `pi-discovery.md` / `pi-baseline.md` / `baseline.md` / `cold-path-macos.md` / `final-comparison.md` / `bench/README.md` / `acceptance.md`，附复现命令、PI 版本/安装口径与待 Mac 复测命令 |
| `docs/guardrails.md` | Five-layer guardrails inventory (`layer | evidence file | strength | gap`), OIR-172 9 lessons → mechanism | gap table with gap pilot plans, new-rule target layers, skill gaps |
| `scripts/check.sh` | Local gate runner: the stages above, one `ok`/`FAIL` line each, final `gate ok`/`gate FAILED`; `test`/`unit` run under a temp HOME (printed path + EXIT trap cleanup) |
| `scripts/feature-gate.ts` | Repo's own feature-map gate: entry/ui files exist, api/flag literals exist in code outside docs/, node floor + required areas |
| `scripts/guardrail.ts` + `scripts/guardrail-baseline.json` | Guardrail rule engine (6 pure rules + `RULES` + selftest: `no-external-checkout`, `no-local-paths`, `no-ignore-without-reason`, `no-test-real-home`, `no-directive-without-reason`, `no-comments`), doc/map drift checks (verify pointer exists, gaps shape, user_version, version), shrink-only baseline ledger (`[{rule,file,count}]`, 19 rows all `no-comments`) |
| `apps/site/` | Astro documentation site, bun workspace member `@oir/site` (biome check, config schema check, astro typecheck and build); `apps/panel/` is `@oir/panel`, the real embedded TSX/nsh panel app (`nsh check` / `nsh test` 46 cases / `nsh package` + `nsh build --split`, `biome lint .` — formatter declared in `biome.jsonc` but not yet in the gate, pending a dedicated format commit), and `packages/` now hosts the admitted `@oir/sdk` + its two workspace consumers `@oir/sdk-example` / `@oir/sdk-contract` (admission rules and evidence in `packages/README.md`: ≥2 consumers, `@oir/<name>`, own lint script picked up by turbo lint) — root package name `oir` stays (private, unreferenced); `turbo.json` drives workspace build/typecheck/lint/test; `bunfig.toml` pins the hoisted install linker (the isolated workspace linker breaks the domain-ts github prepare script and root tsc `@types/node` resolution) |
| `.github/workflows/` | `ci.yml` (runs fmt clippy lite unit lines300 boundary panel — the panel stage includes `nsh test`; lint/guardrail/features/test stages stay local-only by Jun's decision), `release.yml` (three-target release build with artifact size gate, plus `oir-ui-*` legs built `--features ui` with no size gate this release) and `cloudflare.yml` (deploys apps/site/ to Cloudflare Pages on push to main when apps/site/** changed; root frozen-lockfile workspace install, then site typecheck + lint + build) |
| `tsconfig.json`, `package.json` | Root TypeScript config: `strict: true` only, include covers `docs/features/**` + `scripts/*.ts` — root `bun run typecheck` stays on that surface; the package typecheck faces go through the turbo `typecheck` tasks (panel `nsh check`, site `astro check`, packages `tsc --noEmit`) |

## Conventions

- Rust edition 2024, resolver 3. Workspace lints in `Cargo.toml`: `unsafe_code = "deny"`;
  clippy `unwrap_used`/`expect_used`/`panic`/`todo`/`unimplemented`/`dbg_macro`/
  `undocumented_unsafe_blocks`/`mem_forget` deny, `pedantic` warn (with the listed allows).
  `apps/oir/Cargo.toml` opts in via `[lints] workspace = true`.
- Every `apps/**/*.rs` and `crates/**/*.rs` file — test files included — stays at
  <= 300 lines (`scripts/check.sh lines300`).
- The SDK core (`crates/oir-sdk`) is never a dependency of `oir`: `cargo tree -p oir`
  must stay free of `oir-sdk`, and `@oir/sdk` stays private (workspace `workspace:*`
  deps only; never published to npm).
- `kernel` and `tools` never reference `crate::client` (`boundary` stage); layers meet
  through pure data types such as `ToolCtx` / `ToolOutput`.
- Tests must isolate HOME: `scripts/check.sh test`/`unit` run cargo test under a fresh temp
  HOME (mktemp -d + EXIT trap, `OIR_CONFIG_DIR`/`XDG_CONFIG_HOME` unset, temp HOME path
  printed); the `panel` stage likewise runs `nsh test` under a throwaway temp HOME; in code
  use explicit env maps (`BTreeMap<String, String>`), a temp HOME via
  `TempTree`/`TempDir`, and `OIR_CONFIG_DIR`; never touch the real HOME
  (`no-test-real-home` rule flags `HOME`/`OIR_CONFIG_DIR`/`XDG_CONFIG_HOME` literals passed
  to `std::env::var/var_os` in Rust test files, and TS `*.test.ts(x)` reads of those keys
  from `process.env` in four forms: dot (`process.env.HOME`), bracket (`process.env["HOME"]`),
  optional-chain (`process.env?.HOME`), destructuring (`const { HOME } = process.env`)).
- Guardrails are mechanisms, not prose: `bun run guardrail` runs `scripts/guardrail.ts`
  (selftest positive/negative samples for every rule + ratchet; rules: `no-external-checkout`,
  `no-local-paths`, `no-ignore-without-reason`, `no-test-real-home`, `no-directive-without-reason`,
  `no-comments` (panel pilot); drift checks:
  `verify-pointer-exists`, `map-gaps-shape`, `user-version-consistent`,
  `version-consistent`). `scripts/guardrail-baseline.json` is shrink-only: actual > ledger
  fails, actual < ledger fails as stale-baseline, `--baseline` refuses raises and new rows
  for already-tracked rules. The `guardrail` stage runs in the default `check.sh` gate.
- Biome runs dual-track, registered here: `@oir/site` runs `biome check .` (full: lint +
  formatter); `@oir/panel` runs `biome lint .` only — its formatter is declared in
  `biome.jsonc` (tab/100) but the format gate waits for a dedicated format commit (owner:
  panel maintainers). The linter owns every rule Biome can express; guardrail owns only
  what it cannot — both run together in the `lint`/`guardrail` stages, no rule twice.
- Gate division of labor: `bash scripts/check.sh` is the whole-repo gate (Rust faces +
  turbo lint + panel stage); root `bun run check` (turbo) is the TS-subset gate
  (typecheck/lint/test/build over `@oir/panel` + `@oir/site` + `packages/` members that
  declare the script; `@oir/sdk-contract` names its test script `test:contract`) — turbo
  `test` alone is not the repo test surface (Rust tests live in `check.sh test`/`unit`).
- `docs/features/map.ts` is the single source of the feature map (no generated markdown
  view). For a behaviour change, change `expect` first and then the code (or both in the
  same commit); pointer changes update the map and keep `features:check`, `features:drift`,
  `features:gate`, `guardrail` and `typecheck` green. `verify` pointers must name files
  that exist and `gaps` must be non-empty string arrays (enforced by `scripts/guardrail.ts`);
  `dependsOn` edges are checked by `features:check`.
- Guardrails pointers: `docs/guardrails.md` (five-layer table), node `gaps` in
  `docs/features/map.ts` (the debt registry), the external local-only repo-guardrails skill (not in this repo; methodology), `Cargo.toml` `[workspace.lints]` and `tsconfig.json` strict (type lints).
- Run `bash scripts/check.sh` before commit.