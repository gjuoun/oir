# AGENTS.md — oir

Rust single-binary coding-agent runtime: one `oir` binary (plus an embedded local
daemon and read-only loopback HTTP+SSE observation API) across three layers —
`client` (CLI, daemon, HTTP) → `kernel` (turn state machine, config, SQLite event
store, LLM/wire, dispatch/hooks/MCP/codemode/peer/subagent, jobs) → `tools`
(built-in read/media_read/write/edit/bash tools and background shell jobs).
The same repo ships `apps/site/` (Astro docs, bun workspace member) and the domain-ts feature map.

## Commands

```bash
bun install                          # install dev deps (domain-ts feature gates, typescript)
export RUSTC_BOOTSTRAP=1             # required: Cargo.toml opts into the unstable panic-immediate-abort profile key
bash scripts/check.sh [stage ...]    # repo gate; prints "ok <stage>" / "FAIL <stage>" per stage, then "gate ok"
                                     # stages: fmt clippy test unit lite features guardrail lines300 boundary
                                     # default order: fmt clippy test lite features guardrail lines300 boundary (unit is opt-in)
                                     #   fmt      cargo fmt --check
                                     #   clippy   cargo clippy -p oir --all-targets -- -D warnings
                                     #   test     cargo test -p oir (lib unit + integration/e2e) under a temp HOME (path printed; EXIT trap cleanup; OIR_CONFIG_DIR/XDG_CONFIG_HOME unset)
                                     #   unit     cargo test -p oir --lib under the same temp HOME (lib unit tests only; the CI subset)
                                     #   lite     cargo check -p oir --no-default-features --all-targets (no-tls build stays green)
                                     #   features features:check + features:drift + feature-gate + typecheck (needs node_modules)
                                     #   guardrail scripts/guardrail.ts selftest + 4 rules + doc/map drift checks + shrink-only baseline ledger
                                     #   lines300 every apps/**/*.rs (tests included) must be <= 300 lines
                                     #   boundary apps/oir/src/{kernel,tools} must not reference crate::client
                                     # test/unit resolve CARGO_HOME/RUSTUP_HOME/MISE_STATE_DIR against the caller's HOME before swapping to the temp HOME (mise shims)
cargo test -p oir                    # full Rust test suite (cargo test -p oir --lib for unit only)
cargo test -p oir -- --ignored       # 7 #[ignore] tests (perf probes / live gateway / real agy); each carries a reason
bun run features                     # render the feature map to stdout (docs/features/map.ts is the only source)
bun run features:check               # domain-ts structure gate (status / entry / expect / dependsOn)
bun run features:drift               # domain-ts pointer gate (entry file exists in the repo)
bun run features:gate                # repo gate: entry/ui exist, api/flag literals rg in code, node floor 134 + 8 areas
bun run guardrail                    # guardrail rules selftest + scan + drift checks against scripts/guardrail-baseline.json
bun run scripts/guardrail.ts --baseline  # rewrite the ledger (refuses raises / new rows for tracked rules)
bun run typecheck                    # tsc --noEmit over docs/features/** and scripts/*.ts
cd apps/site && bun run lint              # biome check .
cd apps/site && bun run schema:check      # bun scripts/config-schema-check.ts
cd apps/site && bun run typecheck         # astro check
cd apps/site && bun run build             # astro build
```

## Layout

| Path | Role |
|---|---|
| `apps/oir/src/client` | CLI entry and hand-written arg parsing (`cli/`), interactive REPL, onboarding, local Unix-socket daemon (`daemon/`: proto, sessions, run/control loops, spawn/lock) and the read-only loopback HTTP+SSE observation API |
| `apps/oir/src/kernel` | Turn state machine (`turn/`), config (`config/`), SQLite event store with leases and event hub (`store/`), LLM supervisor and wire adapters (`llm/`, `wire/`), tool dispatch (`dispatch/`), hooks, MCP, codemode sandbox, peer, subagent, jobs, context/cost/stats |
| `apps/oir/src/tools` | Built-in tool implementations and registry: files (read / media_read / write / edit / bash), background shell job registry, output truncation and spill |
| `apps/oir/tests` | Integration and e2e suites (daemon_e2e, session_control_e2e, interactive_e2e, nonblocking_e2e, global_session, onboarding, config_bind_e2e) |
| `Cargo.toml` | Workspace (resolver 3, edition 2024, single member apps/oir), `[workspace.lints]`, release profile |
| `docs/architecture.md` | Current module map of the three layers and the dependency direction |
| `docs/features/map.ts` + `docs/features/areas/` | Single-source feature map (domain-ts): 8 areas (build, session, cli, flags, tools, config, ext, sandbox); `OirFields` carries status/does/api/fields/ui plus `verify` and `gaps` |
| `docs/guardrails.md` | Five-layer guardrails inventory (`layer | evidence file | strength | gap`), OIR-172 9 lessons → mechanism | gap table with gap pilot plans, new-rule target layers, skill gaps |
| `scripts/check.sh` | Local gate runner: the stages above, one `ok`/`FAIL` line each, final `gate ok`/`gate FAILED`; `test`/`unit` run under a temp HOME (printed path + EXIT trap cleanup) |
| `scripts/feature-gate.ts` | Repo's own feature-map gate: entry/ui files exist, api/flag literals exist in code outside docs/, node floor + required areas |
| `scripts/guardrail.ts` + `scripts/guardrail-baseline.json` | Guardrail rule engine (4 pure rules + `RULES` + selftest), doc/map drift checks (verify pointer exists, gaps shape, user_version, version), shrink-only baseline ledger (`[{rule,file,count}]`) |
| `apps/site/` | Astro documentation site, bun workspace member `oir-site` (biome lint, config schema check, astro typecheck and build); `apps/panel/` is the panel placeholder and `packages/` is reserved for shared workspace packages — root `package.json` workspaces (`apps/*`, `packages/*`) + `turbo.json` drive workspace build/typecheck/lint/test; `bunfig.toml` pins the hoisted install linker (the isolated workspace linker breaks the domain-ts github prepare script and root tsc `@types/node` resolution) |
| `.github/workflows/` | `ci.yml` (runs fmt clippy lite unit lines300 boundary), `release.yml` (three-target release build with artifact size gate, plus `oir-ui-*` legs built `--features ui` with no size gate this release) and `cloudflare.yml` (deploys apps/site/ to Cloudflare Pages on push to main when apps/site/** changed; root frozen-lockfile workspace install, then site typecheck + lint + build) |
| `tsconfig.json`, `package.json` | TypeScript strict config and bun scripts for the feature map and typecheck |

## Conventions

- Rust edition 2024, resolver 3. Workspace lints in `Cargo.toml`: `unsafe_code = "deny"`;
  clippy `unwrap_used`/`expect_used`/`panic`/`todo`/`unimplemented`/`dbg_macro`/
  `undocumented_unsafe_blocks`/`mem_forget` deny, `pedantic` warn (with the listed allows).
  `apps/oir/Cargo.toml` opts in via `[lints] workspace = true`.
- Every `apps/**/*.rs` file — test files included — stays at <= 300 lines
  (`scripts/check.sh lines300`).
- `kernel` and `tools` never reference `crate::client` (`boundary` stage); layers meet
  through pure data types such as `ToolCtx` / `ToolOutput`.
- Tests must isolate HOME: `scripts/check.sh test`/`unit` run cargo test under a fresh temp
  HOME (mktemp -d + EXIT trap, `OIR_CONFIG_DIR`/`XDG_CONFIG_HOME` unset, temp HOME path
  printed); in code use explicit env maps (`BTreeMap<String, String>`), a temp HOME via
  `TempTree`/`TempDir`, and `OIR_CONFIG_DIR`; never touch the real HOME
  (`no-test-real-home` rule flags `HOME`/`OIR_CONFIG_DIR`/`XDG_CONFIG_HOME` literals passed
  to `std::env::var/var_os` in test files).
- Guardrails are mechanisms, not prose: `bun run guardrail` runs `scripts/guardrail.ts`
  (selftest positive/negative samples for every rule + ratchet; rules: `no-external-checkout`,
  `no-local-paths`, `no-ignore-without-reason`, `no-test-real-home`; drift checks:
  `verify-pointer-exists`, `map-gaps-shape`, `user-version-consistent`,
  `version-consistent`). `scripts/guardrail-baseline.json` is shrink-only: actual > ledger
  fails, actual < ledger fails as stale-baseline, `--baseline` refuses raises and new rows
  for already-tracked rules. The `guardrail` stage runs in the default `check.sh` gate.
- `docs/features/map.ts` is the single source of the feature map (no generated markdown
  view). For a behaviour change, change `expect` first and then the code (or both in the
  same commit); pointer changes update the map and keep `features:check`, `features:drift`,
  `features:gate`, `guardrail` and `typecheck` green. `verify` pointers must name files
  that exist and `gaps` must be non-empty string arrays (enforced by `scripts/guardrail.ts`);
  `dependsOn` edges are checked by `features:check`.
- Guardrails pointers: `docs/guardrails.md` (five-layer table), node `gaps` in
  `docs/features/map.ts` (the debt registry), `~/.xiaoyi/bear_bot/skills/repo-guardrails/SKILL.md`
  (methodology), `Cargo.toml` `[workspace.lints]` and `tsconfig.json` strict (type lints).
- Run `bash scripts/check.sh` before commit.
