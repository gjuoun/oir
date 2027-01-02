#!/usr/bin/env bash
# scripts/e2e.sh — unified e2e entry for the oir test machine (OIR-218).
#
# Usage: bash scripts/e2e.sh [--stage <name>]... [--list] [--help]
#   stages: quick gate sdk-contract panel-e2e bench stress
#   no --stage -> all four default stages in order: gate sdk-contract panel-e2e bench
#   quick        bash scripts/check.sh fmt test lines300 boundary guardrail
#   gate         bash scripts/check.sh (no args -> all 10 default gate stages)
#   sdk-contract debug binary (OIR_BIN wins; else <target>/debug/oir; else cargo build -p oir),
#                then bun test packages/sdk-contract/test/contract.test.ts from the repo root
#   panel-e2e    cd apps/panel && bun run e2e:web (real daemon + headless Chrome; OIR_E2E_CHROME)
#   bench        OIR_BIN wins; else canonical release build (RUSTC_BOOTSTRAP=1,
#                RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no",
#                cargo build --release -p oir -Zbuild-std=std,panic_abort) into
#                ${CARGO_TARGET_DIR:-$PWD/target}; then TURN_N=${TURN_N:-5}
#                bun docs/design/code-slim-199/bench/turn.ts
#   stress       bun scripts/e2e-stress.ts (OIR_BIN default <target>/debug/oir,
#                STRESS_N / STRESS_SUBSCRIBERS passed through; FAILs clearly while
#                scripts/e2e-stress.ts is missing)
#
# Output contract: per stage "ok <stage>" on success, "FAIL <stage>" plus tail -30
# of that stage's log and the log path on failure; every requested stage runs even
# after a failure; after all stages "E2E_ALL_OK" (all passed) or "E2E_FAILED"
# (exit 1). Stage logs: ${OIR_E2E_LOG_DIR:-<mktemp log dir>}/<stage>.log.
#
# Isolation: CARGO_HOME / RUSTUP_HOME / MISE_STATE_DIR and PATH are resolved
# against the caller's HOME BEFORE any stage swaps in a fresh mktemp -d temp HOME
# (OIR_CONFIG_DIR / XDG_CONFIG_HOME unset for the stage, EXIT trap cleanup). The
# standard rustup toolchain cargo is prepended (rustup show active-toolchain ->
# $RUSTUP_HOME/toolchains/<active>/bin) because this host's $HOME/.cargo/bin/cargo
# is a fork that ignores CARGO_TARGET_DIR. Real tool binaries from the caller's
# mise installs (node/*/bin, bun/*/bin, ripgrep/*/.mise-bins, the ripgrep-*/ rg
# parent dir, fd/*/.mise-bins, go/*/bin) are put on PATH ahead of the mise shims,
# and the shims dir is stripped from the inherited PATH and appended only at the
# very END as a last-resort fallback: inside the per-stage temp HOME the shims
# fail with "mise ERROR ... not trusted" (rg/node/bun refuse to run), which broke
# the gate stage's feature-gate (rg found nothing) and turbo lint. Generated
# build/cache dirs (root/packages/apps .turbo, apps/panel/.nsh, apps/site/.astro,
# apps/site/dist) are removed by the EXIT trap on success and failure alike.
# Caller env (OIR_BIN, CARGO_TARGET_DIR,
# CARGO_BUILD_JOBS, RUSTC_BOOTSTRAP, TURN_N, STRESS_N, STRESS_SUBSCRIBERS,
# OIR_E2E_CHROME, OIR_E2E_LOG_DIR) is passed through unchanged (never env -i).
# Chrome auto-discovery also runs against the caller's HOME BEFORE the swap (the
# panel-e2e runner resolves its own candidates via homedir(), which inside the
# empty temp HOME would find nothing): when OIR_E2E_CHROME is unset the first
# executable under ~/.cache/ms-playwright (Linux) / ~/Library/Caches/ms-playwright
# (macOS) / /Applications/Google Chrome.app is exported as OIR_E2E_CHROME.
export RUSTC_BOOTSTRAP="${RUSTC_BOOTSTRAP:-1}"

set -uo pipefail

export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
export MISE_STATE_DIR="${MISE_STATE_DIR:-$HOME/.local/state/mise}"

ROOT="$(cd "$(dirname "$0")/.." && pwd)" || exit 1
cd "$ROOT" || exit 1

CALLER_HOME="$HOME"

# Generated build/cache dirs left by gate stages (turbo cache, nsh package output,
# Astro build dirs): always removed on exit, success or failure.
cleanup_generated() {
  rm -rf \
    "$ROOT/.turbo" \
    "$ROOT"/packages/*/.turbo \
    "$ROOT/apps/panel/.turbo" \
    "$ROOT/apps/panel/.nsh" \
    "$ROOT/apps/site/.turbo" \
    "$ROOT/apps/site/.astro" \
    "$ROOT/apps/site/dist"
}

TMP_HOME=""
cleanup_on_exit() {
  if [ -n "${TMP_HOME:-}" ]; then rm -rf "$TMP_HOME"; fi
  cleanup_generated
}
trap cleanup_on_exit EXIT

# Real tool binaries from the caller's mise installs, resolved BEFORE any HOME
# swap so the per-stage temp HOME never hits the mise shims first.
SHIMS_DIR="$CALLER_HOME/.local/share/mise/shims"
MISE_INSTALLS="$CALLER_HOME/.local/share/mise/installs"
REAL_TOOL_DIRS=()
add_real_path() {
  local d="${1%/}"
  [ -n "$d" ] || return 0
  [ -d "$d" ] || return 0
  local existing
  for existing in "${REAL_TOOL_DIRS[@]:-}"; do
    [ "$existing" = "$d" ] && return 0
  done
  REAL_TOOL_DIRS+=("$d")
}
if [ -d "$MISE_INSTALLS" ]; then
  for d in "$MISE_INSTALLS"/node/*/bin "$MISE_INSTALLS"/bun/*/bin "$MISE_INSTALLS"/go/*/bin; do
    add_real_path "$d"
  done
  for d in "$MISE_INSTALLS"/ripgrep/*/.mise-bins "$MISE_INSTALLS"/fd/*/.mise-bins; do
    add_real_path "$d"
  done
  for d in "$MISE_INSTALLS"/ripgrep/*/ripgrep-*/ "$MISE_INSTALLS"/fd/*/fd-*/; do
    add_real_path "$d"
  done
fi

# Strip the mise shims dir from the inherited PATH; it is appended again only at
# the very END as a last-resort fallback.
PATH_NO_SHIMS=""
if [ -n "${PATH:-}" ]; then
  IFS=':' read -r -a _path_parts <<< "$PATH"
  for p in "${_path_parts[@]}"; do
    [ -n "$p" ] || continue
    [ "${p%/}" = "$SHIMS_DIR" ] && continue
    PATH_NO_SHIMS="${PATH_NO_SHIMS:+$PATH_NO_SHIMS:}$p"
  done
  unset p _path_parts
fi

# PATH additions resolved from the caller's HOME (real tool binaries first, then
# .local/bin and .cargo/bin; shims only as the final fallback below).
EXTRA_PATH=""
for d in "${REAL_TOOL_DIRS[@]:-}" "$CALLER_HOME/.local/bin" "$CALLER_HOME/.cargo/bin"; do
  [ -n "$d" ] && [ -d "$d" ] && EXTRA_PATH="${EXTRA_PATH:+$EXTRA_PATH:}$d"
done
SHIMS_FALLBACK=""
[ -d "$SHIMS_DIR" ] && SHIMS_FALLBACK="$SHIMS_DIR"

find_rustup() {
  local c
  for c in "$(command -v rustup 2>/dev/null || true)" "$CARGO_HOME/bin/rustup" "$CALLER_HOME/.cargo/bin/rustup"; do
    [ -n "$c" ] && [ -x "$c" ] && { printf '%s\n' "$c"; return 0; }
  done
  return 1
}

TOOLCHAIN_BIN=""
if RU="$(find_rustup)"; then
  TC="$("$RU" show active-toolchain 2>/dev/null | awk '{print $1}')"
  if [ -n "$TC" ] && [ -x "$RUSTUP_HOME/toolchains/$TC/bin/cargo" ]; then
    TOOLCHAIN_BIN="$RUSTUP_HOME/toolchains/$TC/bin"
  fi
fi

if [ -n "$TOOLCHAIN_BIN" ]; then
  export PATH="$TOOLCHAIN_BIN:$EXTRA_PATH:$PATH_NO_SHIMS${SHIMS_FALLBACK:+:$SHIMS_FALLBACK}"
else
  echo "warn: active rustup toolchain bin not found under $RUSTUP_HOME/toolchains; falling back to PATH and $CALLER_HOME/.cargo/bin"
  export PATH="$EXTRA_PATH:$PATH_NO_SHIMS${SHIMS_FALLBACK:+:$SHIMS_FALLBACK}"
fi

ALL_STAGES=(quick gate sdk-contract panel-e2e bench stress)
DEFAULT_STAGES=(gate sdk-contract panel-e2e bench)

usage() {
  cat <<'USAGE'
Usage: bash scripts/e2e.sh [--stage <name>]... [--list] [--help]
  stages: quick gate sdk-contract panel-e2e bench stress
  default (no --stage): gate sdk-contract panel-e2e bench
  --stage <name>  run one stage (repeatable, runs in the given order)
  --list          print the stage list and exit
  --help          print this help and exit
Per stage: "ok <stage>" or "FAIL <stage>" (+ tail -30 and the log path); after all
stages: "E2E_ALL_OK" (exit 0) or "E2E_FAILED" (exit 1). Stage logs go to
${OIR_E2E_LOG_DIR:-<mktemp log dir>}/<stage>.log.
USAGE
}

STAGES=()
LIST=0
while [ $# -gt 0 ]; do
  case "$1" in
    --stage)
      if [ $# -lt 2 ]; then echo "FAIL --stage (missing stage name; see --list)"; exit 1; fi
      STAGES+=("$2"); shift 2 ;;
    --stage=*) STAGES+=("${1#--stage=}"); shift ;;
    --list) LIST=1; shift ;;
    --help|-h) usage; exit 0 ;;
    *) echo "FAIL $1 (unknown argument; see --help)"; exit 1 ;;
  esac
done

if [ "$LIST" -eq 1 ]; then
  echo "stages: ${ALL_STAGES[*]}"
  echo "  quick        bash scripts/check.sh fmt test lines300 boundary guardrail"
  echo "  gate         bash scripts/check.sh (all 10 default gate stages)"
  echo "  sdk-contract bun test packages/sdk-contract/test/contract.test.ts against OIR_BIN (debug binary)"
  echo "  panel-e2e    cd apps/panel && bun run e2e:web (real daemon + headless Chrome)"
  echo "  bench        TURN_N=${TURN_N:-5} bun docs/design/code-slim-199/bench/turn.ts (release OIR_BIN)"
  echo "  stress       bun scripts/e2e-stress.ts (STRESS_N / STRESS_SUBSCRIBERS / OIR_BIN)"
  echo "default: ${DEFAULT_STAGES[*]}"
  exit 0
fi

if [ ${#STAGES[@]} -eq 0 ]; then
  STAGES=("${DEFAULT_STAGES[@]}")
fi

for s in "${STAGES[@]}"; do
  case "$s" in
    quick|gate|sdk-contract|panel-e2e|bench|stress) ;;
    *) echo "FAIL $s (unknown stage; see --list)"; exit 1 ;;
  esac
done

if [ -n "${OIR_E2E_LOG_DIR:-}" ]; then
  LOGDIR="$OIR_E2E_LOG_DIR"
else
  LOGDIR="$(mktemp -d "${TMPDIR:-/tmp}/oir-e2e-logs-XXXXXX")" || { echo "FAIL logdir (mktemp -d failed)"; exit 1; }
fi
mkdir -p "$LOGDIR" || { echo "FAIL logdir ($LOGDIR)"; exit 1; }

# Resolve Chrome/Chromium from the caller's HOME before any stage swaps HOME.
# Patterns stay unquoted so the version suffixes expand; an unmatched pattern
# remains literal and fails the -x test.
chrome_pick() {
  local c
  for c in \
    "$CALLER_HOME"/.cache/ms-playwright/chromium_headless_shell-*/chrome-headless-shell-linux64/chrome-headless-shell \
    "$CALLER_HOME"/.cache/ms-playwright/chromium-*/chrome-linux64/chrome \
    "$CALLER_HOME"/.cache/ms-playwright/chromium-*/chrome-linux/chrome \
    "$CALLER_HOME"/Library/Caches/ms-playwright/chromium_headless_shell-*/chrome-headless-shell-mac-arm64/chrome-headless-shell \
    "$CALLER_HOME"/Library/Caches/ms-playwright/chromium_headless_shell-*/chrome-headless-shell-mac-x64/chrome-headless-shell \
    "$CALLER_HOME"/Library/Caches/ms-playwright/chromium-*/chrome-mac/Chromium.app/Contents/MacOS/Chromium \
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"; do
    if [ -x "$c" ]; then printf '%s\n' "$c"; return 0; fi
  done
  return 1
}

if [ -n "${OIR_E2E_CHROME:-}" ]; then
  echo "chrome: $OIR_E2E_CHROME (from OIR_E2E_CHROME)"
elif CHROME_BIN="$(chrome_pick)"; then
  export OIR_E2E_CHROME="$CHROME_BIN"
  echo "chrome: $OIR_E2E_CHROME (auto-discovered from caller HOME $CALLER_HOME)"
else
  echo "warn: no Chrome/Chromium found under caller HOME $CALLER_HOME (ms-playwright cache / Applications); set OIR_E2E_CHROME for panel-e2e"
fi

echo "e2e: repo $ROOT"
echo "log dir: $LOGDIR"
echo "cargo: $(command -v cargo 2>/dev/null || echo none)"

fail=0

run_stage() {
  local stage="$1"; shift
  local log="$LOGDIR/$stage.log"
  local rc=0
  TMP_HOME="$(mktemp -d)" || { echo "FAIL $stage (mktemp -d failed)"; fail=1; return; }
  echo "== $stage =="
  echo "  temp HOME: $TMP_HOME"
  ( unset OIR_CONFIG_DIR XDG_CONFIG_HOME; export HOME="$TMP_HOME"; cd "$ROOT" || exit 1; "$@" ) >"$log" 2>&1 || rc=$?
  rm -rf "$TMP_HOME"
  TMP_HOME=""
  if [ "$rc" -eq 0 ]; then
    echo "ok $stage"
    echo "  log: $log"
  else
    echo "FAIL $stage"
    tail -30 "$log"
    echo "  log: $log"
    fail=1
  fi
}

stage_quick() {
  bash scripts/check.sh fmt test lines300 boundary guardrail
}

stage_gate() {
  bash scripts/check.sh
}

stage_sdk_contract() {
  local tgt="${CARGO_TARGET_DIR:-$ROOT/target}"
  local bin="${OIR_BIN:-}"
  if [ -n "$bin" ]; then
    echo "using OIR_BIN=$bin"
  else
    bin="$tgt/debug/oir"
    if [ ! -x "$bin" ]; then
      echo "== debug build: cargo build -p oir (target dir $tgt) =="
      cargo build -p oir || { echo "debug build failed"; return 1; }
    fi
    if [ ! -x "$bin" ]; then echo "FAIL sdk-contract: debug binary not found at $bin"; return 1; fi
    export OIR_BIN="$bin"
  fi
  echo "OIR_BIN=$OIR_BIN"
  bun test packages/sdk-contract/test/contract.test.ts
}

stage_panel_e2e() {
  cd apps/panel || return 1
  bun run e2e:web
}

stage_bench() {
  local tgt="${CARGO_TARGET_DIR:-$ROOT/target}"
  if [ -n "${OIR_BIN:-}" ]; then
    echo "using existing OIR_BIN=$OIR_BIN"
  else
    echo "== canonical release build: cargo build --release -p oir -Zbuild-std=std,panic_abort =="
    RUSTC_BOOTSTRAP=1 RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no" \
      cargo build --release -p oir -Zbuild-std=std,panic_abort || { echo "release build failed"; return 1; }
    OIR_BIN="$tgt/release/oir"
    export OIR_BIN
    if [ ! -x "$OIR_BIN" ]; then echo "FAIL bench: release binary not found at $OIR_BIN"; return 1; fi
  fi
  echo "OIR_BIN=$OIR_BIN"
  TURN_N="${TURN_N:-5}" bun docs/design/code-slim-199/bench/turn.ts
}

stage_stress() {
  if [ ! -f scripts/e2e-stress.ts ]; then
    echo "FAIL stress: scripts/e2e-stress.ts is missing (the concurrent stress rig is added by a later leg); stage stress needs that script"
    return 1
  fi
  local tgt="${CARGO_TARGET_DIR:-$ROOT/target}"
  export OIR_BIN="${OIR_BIN:-$tgt/debug/oir}"
  export STRESS_N="${STRESS_N:-8}"
  export STRESS_SUBSCRIBERS="${STRESS_SUBSCRIBERS:-4}"
  echo "OIR_BIN=$OIR_BIN STRESS_N=$STRESS_N STRESS_SUBSCRIBERS=$STRESS_SUBSCRIBERS"
  bun scripts/e2e-stress.ts
}

for s in "${STAGES[@]}"; do
  case "$s" in
    quick) run_stage quick stage_quick ;;
    gate) run_stage gate stage_gate ;;
    sdk-contract) run_stage sdk-contract stage_sdk_contract ;;
    panel-e2e) run_stage panel-e2e stage_panel_e2e ;;
    bench) run_stage bench stage_bench ;;
    stress) run_stage stress stage_stress ;;
  esac
done

if [ "$fail" -eq 0 ]; then
  echo "E2E_ALL_OK"
  exit 0
fi
echo "E2E_FAILED"
exit 1