#!/usr/bin/env bash
# check.sh — repo gate (H1-T7 / OIR-45): fmt / clippy / test / unit / lite / features / guardrail / lint / lines300 / boundary / panel / panel-e2e / ui.
#
# Usage: bash scripts/check.sh [stage ...]
#   stages: fmt clippy test unit lite features guardrail lint lines300 boundary panel panel-e2e ui   (default: all except unit, panel-e2e and ui, in this order)
# Prints "ok <stage>" or "FAIL <stage>" per stage, runs every requested
# stage even after a failure, then "gate ok" (exit 0) or "gate FAILED" (exit 1).
#
# unit: lib unit tests only (cargo test --workspace --lib); the CI subset — no
#   integration/e2e targets.
# test / unit HOME isolation (OIR-194): both stages run cargo test under a fresh
#   temp HOME (mktemp -d + EXIT trap cleanup), unsetting OIR_CONFIG_DIR and
#   XDG_CONFIG_HOME, and print the temp HOME path ("  temp HOME: <path>") before
#   the stage result. CARGO_HOME / RUSTUP_HOME / MISE_STATE_DIR defaults are
#   resolved against the caller's HOME before any stage swaps HOME, so cargo/bun
#   mise shims keep working locally (CI has no mise; the defaults are inert).
# lite: the --no-default-features build (architecture.md §1) must still compile
#   (cargo check -p oir --no-default-features --all-targets).
# lines300: every apps/**/*.rs file (including tests) must be <= 300 lines.
# boundary: apps/oir/src/kernel and apps/oir/src/tools must not
#   reference crate::client.
# features: the feature map (H1-T9 / OIR-47). docs/features/map.ts is the single
#   source (there is no generated markdown view), so the stage runs:
#     bun run features:check   domain-ts structure gate (status/does/expect/entry)
#     bun run features:drift   domain-ts entry gate (entry files exist in repo)
#     scripts/feature-gate.ts  the repo's own gate: entry/ui/api/flag pointers outside docs/
#                             + node floor (134, from package.json features:gate) and the 8 required areas
#     bun run typecheck        tsc --noEmit over docs/features/** and scripts/*.ts
#   `bun run features` renders the map to stdout on demand (no file).
#   The old internal featuremap gate (the m0 arch check's `--stage featuremap`)
#   is retired (H1-T9): this stage is the repo's only feature-map gate, and the repo
#   no longer references that script.
# guardrail: scripts/guardrail.ts — pure rule engine + selftest + doc/map drift
#   checks (verify pointers exist, gaps shape, user_version, version) + the
#   shrink-only baseline ledger scripts/guardrail-baseline.json (actual > ledger
#   fails; actual < ledger fails as stale-baseline; --baseline respects the ratchet).
# lint: root bun run lint (turbo: @oir/panel biome lint + @oir/site biome check)
#   plus cd apps/site && bun run schema:check; missing node_modules FAILs with a
#   bun install hint (same as features). The linter owns every rule Biome can
#   express; guardrail owns only what it cannot — both run in this gate, no rule twice.
# ui (opt-in, not in defaults): clippy with --features ui plus lib tests
#   under a temp HOME (same isolation as test/unit).
# panel-e2e (opt-in, not in defaults): apps/panel e2e:web against a real
#   daemon (the script builds cargo --features ui itself, then drives
#   headless Chrome via CDP). Chrome is found via $OIR_E2E_CHROME, then
#   /Applications/Google Chrome, then the macOS Playwright cache — CI
#   (ubuntu, no Chrome installed) cannot run it, so it stays out of the
#   default gate; the daemon/seed/serve steps run under a temp HOME
#   created inside e2e-web.mjs.
# Cargo.toml opts into the unstable `panic-immediate-abort` profile key
# (release builds use -Zbuild-std=std,panic_abort); cargo only parses that
# manifest key with RUSTC_BOOTSTRAP=1, so every stage needs it.
export RUSTC_BOOTSTRAP=1

set -uo pipefail

# Resolve cargo/mise state defaults against the caller's real HOME before any
# stage swaps in a temp HOME (OIR-194; see the test/unit note above).
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
export MISE_STATE_DIR="${MISE_STATE_DIR:-$HOME/.local/state/mise}"

ROOT="$(cd "$(dirname "$0")/.." && pwd)" || exit 1
cd "$ROOT" || exit 1

STAGES=("$@")
if [ ${#STAGES[@]} -eq 0 ]; then
  STAGES=(fmt clippy test lite features guardrail lint lines300 boundary panel)
fi

# Unknown stages fail the gate before anything runs.
for s in "${STAGES[@]}"; do
  case "$s" in
    fmt|clippy|test|unit|lite|features|guardrail|lint|lines300|boundary|panel|panel-e2e|ui) ;;
    *) echo "FAIL $s (unknown stage)"; exit 1 ;;
  esac
done

want() {
  local s
  for s in "${STAGES[@]}"; do [ "$s" = "$1" ] && return 0; done
  return 1
}

fail=0
LOG="$(mktemp)" || exit 1
TMP_HOME=""
trap 'rm -f "$LOG"; if [ -n "$TMP_HOME" ]; then rm -rf "$TMP_HOME"; fi' EXIT

run_stage() {
  local stage="$1"; shift
  echo "== $stage =="
  if "$@" >"$LOG" 2>&1; then
    if [ "$stage" = "test" ]; then
      local n
      n="$(grep -Eo 'test result: ok\. [0-9]+ passed' "$LOG" | awk '{s+=$4} END {print s+0}')"
      echo "ok test: $n passed"
    else
      echo "ok $stage"
    fi
  else
    echo "FAIL $stage"
    tail -30 "$LOG"
    fail=1
  fi
}

# Temp-HOME stage runner (test/unit): prints the temp HOME path, unsets
# OIR_CONFIG_DIR/XDG_CONFIG_HOME, cleans the temp dir afterwards.
run_test_home() {
  local stage="$1"; shift
  TMP_HOME="$(mktemp -d)" || { echo "FAIL $stage (mktemp failed)"; fail=1; return; }
  echo "== $stage =="
  echo "  temp HOME: $TMP_HOME"
  if ( unset OIR_CONFIG_DIR XDG_CONFIG_HOME; export HOME="$TMP_HOME"; "$@" ) >"$LOG" 2>&1; then
    if [ "$stage" = "test" ]; then
      local n
      n="$(grep -Eo 'test result: ok\. [0-9]+ passed' "$LOG" | awk '{s+=$4} END {print s+0}')"
      echo "ok test: $n passed"
    else
      echo "ok $stage"
    fi
  else
    echo "FAIL $stage"
    tail -30 "$LOG"
    fail=1
  fi
  rm -rf "$TMP_HOME"
  TMP_HOME=""
}

if want fmt; then run_stage fmt cargo fmt --check; fi
if want clippy; then run_stage clippy cargo clippy --workspace --all-targets -- -D warnings; fi
if want test; then run_test_home test cargo test --workspace; fi
if want unit; then run_test_home unit cargo test --workspace --lib; fi
if want lite; then run_stage lite cargo check -p oir --no-default-features --all-targets; fi

if want features; then
  echo "== features =="
  if [ ! -d node_modules ]; then
    echo "FAIL features (node_modules missing: run bun install)"
    fail=1
  else
    feat_fail=0
    feat_run() {
      local name="$1"; shift
      if "$@" >"$LOG" 2>&1; then
        echo "  ok $name"
      else
        echo "  FAIL $name"
        tail -30 "$LOG"
        feat_fail=1
      fi
    }
    feat_run "features:check" bun run --silent features:check
    feat_run "features:drift" bun run --silent features:drift
    feat_run "feature-gate" bun run --silent features:gate
    feat_run "typecheck" bun run --silent typecheck
    if [ "$feat_fail" -eq 0 ]; then echo "ok features"; else echo "FAIL features"; fail=1; fi
  fi
fi

if want guardrail; then run_stage guardrail bun run --silent guardrail; fi

if want lint; then
  echo "== lint =="
  if [ ! -d node_modules ]; then
    echo "FAIL lint (node_modules missing: run bun install)"
    fail=1
  else
    lint_fail=0
    if bun run lint >"$LOG" 2>&1; then
      echo "  ok turbo lint"
    else
      echo "  FAIL turbo lint"
      tail -30 "$LOG"
      lint_fail=1
    fi
    if (cd apps/site && bun run schema:check) >"$LOG" 2>&1; then
      echo "  ok site schema:check"
    else
      echo "  FAIL site schema:check"
      tail -30 "$LOG"
      lint_fail=1
    fi
    if [ "$lint_fail" -eq 0 ]; then echo "ok lint"; else echo "FAIL lint"; fail=1; fi
  fi
fi

if want lines300; then
  echo "== lines300 =="
  count=0
  max=0
  over=0
  while IFS= read -r f; do
    [ -n "$f" ] || continue
    n="$(wc -l < "$f" | tr -d ' ')"
    count=$((count + 1))
    if [ "$n" -gt "$max" ]; then max=$n; fi
    if [ "$n" -gt 300 ]; then
      echo "FAIL over300: $f ($n lines > 300)"
      over=1
    fi
  done < <(find apps crates -type f -name '*.rs' | sort)
  if [ "$over" -eq 1 ]; then
    echo "FAIL lines300"
    fail=1
  else
    echo "ok lines300: $count files, max $max lines"
  fi
fi

if want boundary; then
  echo "== boundary =="
  # Approximate check: crate::client / oir::client path segments in code lines (comments ignored).
  { grep -rnE --include='*.rs' '(crate|oir)::client' apps/oir/src/kernel apps/oir/src/tools || true; } \
    | grep -vE '^[^:]+:[0-9]+:[[:space:]]*//' >"$LOG" 2>&1
  rc=$?
  if [ "$rc" -eq 1 ]; then
    echo "ok boundary"
  elif [ "$rc" -eq 0 ]; then
    cat "$LOG"
    echo "FAIL boundary"
    fail=1
  else
    cat "$LOG"
    echo "FAIL boundary"
    fail=1
  fi
fi

if want ui; then
  run_stage ui cargo clippy -p oir --all-targets --features ui -- -D warnings
  run_test_home ui cargo test -p oir --features ui --lib
fi

# panel: nsh check + nsh test + package + nsh build --split (the panel
# package's build). nsh test (46 lib unit tests, measured 46/46 in <1s)
# runs right after nsh check so failures surface before packaging, under
# a throwaway HOME (the five *.test.ts files read no HOME/env; verified
# 46/46 with an empty temp HOME). The web package step lands the static
# site at apps/panel/.nsh/out/index.html (-o .nsh --name out), which
# build --split alone does not emit in nsh 0.11.1.
if want panel; then run_stage panel bash -c 'cd apps/panel && nsh check && (h=$(mktemp -d) || exit 1; HOME=$h nsh test; rc=$?; rm -rf "$h"; exit $rc) && nsh package --target web -o .nsh --name out && nsh build --split'; fi

# panel-e2e: opt-in only (see the header note) — e2e:web builds the
# --features ui binary and talks to a real daemon under a temp HOME.
if want panel-e2e; then run_stage panel-e2e bash -c 'cd apps/panel && bun run e2e:web'; fi

if [ "$fail" -eq 0 ]; then
  echo "gate ok"
else
  echo "gate FAILED"
fi
exit "$fail"
