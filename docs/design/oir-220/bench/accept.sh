#!/usr/bin/env bash
# accept.sh — OIR-220 milestone verify entry (docs/design/oir-220/bench).
#
# Run from anywhere; the script cd's to the repo root (its ../../..).
# Env:
#   CARGO_TARGET_DIR  build target dir for the rebuilt binary; default
#                     /var/tmp/oir-220-accept-target-$(basename "$PWD").
#   TURN_N            timed reps for docs/design/code-slim-199/bench/turn.ts
#                     (default 5).
#   STRICT_TARGET=1   make combined > 912995 (the 5% net-win line) fatal
#                     (default: OIR220_TARGET_HIT=no is reported, not fatal,
#                     so the pre-change tree still verifies green).
#   OIR220_CARGO_HOME optional writable cargo home fallback (see below).
# Steps:
#   1. rebuild a fresh release binary (RUSTC_BOOTSTRAP=1, RUSTFLAGS
#      "-Zlocation-detail=none -C force-unwind-tables=no",
#      cargo build --release -p oir -Zbuild-std=std,panic_abort) and print
#      OIR220_BIN sha256/size/mtime/newest_source_mtime; FAIL when the binary
#      is older than the newest source file (apps/oir/src, crates, Cargo.toml,
#      Cargo.lock).
#   2. run capture.ts on that binary (SIDE=oir, both scenarios) and parse
#      CAPTURE / CAPTURE_TOTAL lines.
#   3. FAIL unless every captured request's system_chars/system_sha256 and
#      tools_chars/tools_sha256 equal bench/system-baseline.json; print
#      OIR220_SYSTEM_SHA_MATCH=yes and OIR220_TOOLS_SHA_MATCH=yes.
#   4. FAIL unless text total <= 68644 and tool total <= 892404 (per-scenario
#      PI baseline ceilings).
#   5. run the default 10-stage gate: bash scripts/check.sh (the node_modules
#      symlink must already exist; this script never creates it) and require
#      exit 0 ("gate ok").
#   6. run turn.ts (OIR_BIN, TURN_N) and require numeric TURN lines for
#      text/tool/long_history plus TURN_DONE.
#   7. print OIR220_COMBINED=<text+tool>, OIR220_NET_WIN_PCT (= 100*(1 -
#      combined/961048), 2 decimals), OIR220_TARGET_HIT=<yes|no> (combined <=
#      912995). TARGET_HIT=no is non-fatal unless STRICT_TARGET=1.
#   Ends with OIR220_ACCEPT_OK (exit 0) only if all required assertions held.
set -uo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)" || exit 1
ROOT="$(cd "$SCRIPT_DIR/../../../.." && pwd)" || exit 1
cd "$ROOT" || exit 1

export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$HOME/.local/share/mise/shims:$PATH"
CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/var/tmp/oir-220-accept-target-$(basename "$PWD")}"
export CARGO_TARGET_DIR
export RUSTC_BOOTSTRAP=1
export RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no"

# Host cargo fork (huacnlee/cargo) ignores CARGO_TARGET_DIR and writes shared
# deps under $CARGO_HOME/targets/shared-deps. If that tree is not writable,
# swap CARGO_HOME to a writable dir that symlinks the registry/bin cache dirs.
REAL_CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
if [ -w "$REAL_CARGO_HOME/targets/shared-deps" ]; then
  export CARGO_HOME="$REAL_CARGO_HOME"
else
  CH="${OIR220_CARGO_HOME:-/var/tmp/oir-220-cargo-home}"
  mkdir -p "$CH/targets"
  for d in bin cache index registry src; do
    [ -e "$CH/$d" ] || ln -s "$REAL_CARGO_HOME/$d" "$CH/$d" 2>/dev/null || true
  done
  [ -e "$CH/config.toml" ] || cp "$REAL_CARGO_HOME/config.toml" "$CH/config.toml" 2>/dev/null || true
  export CARGO_HOME="$CH"
fi

fail=0
TMPFILES=()
cleanup() { for f in "${TMPFILES[@]}"; do rm -f "$f"; done; }
trap cleanup EXIT
# Temp files are created with: var="$(mktemp)"; TMPFILES+=("$var") — the
# array is updated in the parent shell, never inside a $(...) subshell (a
# subshell's copy of TMPFILES never reaches the parent's EXIT trap).

echo "OIR220_ACCEPT_START root=$ROOT target_dir=$CARGO_TARGET_DIR cargo_home=$CARGO_HOME"

# --- 1. fresh release build -------------------------------------------------
build_log="$(mktemp)"; TMPFILES+=("$build_log")
echo "== build =="
if cargo build --release -p oir -Zbuild-std=std,panic_abort >"$build_log" 2>&1; then
  echo "ok build"
  tail -3 "$build_log" | sed 's/^/  build: /'
else
  echo "FAIL build"
  tail -30 "$build_log"
  echo "OIR220_ACCEPT_FAILED"
  exit 1
fi

# Locate the freshly built binary. The host cargo fork ignores
# CARGO_TARGET_DIR and writes to $CARGO_HOME/targets/<workspace>-<hash>;
# a stock cargo writes to $CARGO_TARGET_DIR/release/oir. Pick the newest
# existing candidate, then copy it to $CARGO_TARGET_DIR/release/oir.
bin=""
bin_mtime=0
for cand in "$CARGO_TARGET_DIR/release/oir" "$PWD/target/release/oir" "$CARGO_HOME"/targets/"$(basename "$PWD")"-*/release/oir; do
  [ -f "$cand" ] || continue
  mt="$(stat -c %Y "$cand" 2>/dev/null || echo 0)"
  if [ "$mt" -gt "$bin_mtime" ]; then bin="$cand"; bin_mtime="$mt"; fi
done
if [ -z "$bin" ]; then
  echo "FAIL OIR220_BIN (no built oir binary found)"
  echo "OIR220_ACCEPT_FAILED"
  exit 1
fi
mkdir -p "$CARGO_TARGET_DIR/release"
if [ "$bin" != "$CARGO_TARGET_DIR/release/oir" ]; then
  cp -p "$bin" "$CARGO_TARGET_DIR/release/oir" || true
fi

newest_line="$( { find apps/oir/src crates -type f \( -name '*.rs' -o -name 'Cargo.toml' -o -name 'Cargo.lock' \) -printf '%T@ %p\n'; stat -c '%Y %n' Cargo.toml Cargo.lock; } | sort -nr | head -1 )"
newest_epoch="${newest_line%% *}"
newest_path="${newest_line#* }"
bin_sha="$(sha256sum "$bin" | awk '{print $1}')"
bin_size="$(stat -c %s "$bin")"
bin_mtime="$(stat -c %Y "$bin")"
bin_iso="$(date -u -d "@$bin_mtime" +%Y-%m-%dT%H:%M:%SZ)"
newest_iso="$(date -u -d "@${newest_epoch%.*}" +%Y-%m-%dT%H:%M:%SZ)"
echo "OIR220_BIN path=$bin sha256=$bin_sha size=$bin_size mtime=$bin_iso newest_source_mtime=$newest_iso newest_source=$newest_path"
if [ "$bin_mtime" -lt "${newest_epoch%.*}" ]; then
  echo "FAIL OIR220_BIN stale: binary mtime $bin_iso older than source $newest_path ($newest_iso)"
  fail=1
fi

# --- 2. capture rig ---------------------------------------------------------
echo "== capture =="
cap_out="$(mktemp)"; TMPFILES+=("$cap_out")
SIDE=oir SCENARIO=all OIR_BIN="$bin" bun docs/design/oir-220/bench/capture.ts >"$cap_out" 2>&1
cap_rc=$?
cat "$cap_out"
if [ "$cap_rc" -ne 0 ] || ! grep -q '^CAPTURE_DONE ' "$cap_out"; then
  echo "FAIL OIR220_CAPTURE (exit=$cap_rc)"
  echo "OIR220_ACCEPT_FAILED"
  exit 1
fi

text_total="$(awk '/^CAPTURE_TOTAL / && /side=oir / && /scenario=text / {for(i=1;i<=NF;i++) if($i ~ /^total_bytes=/){split($i,a,"=");print a[2]}}' "$cap_out")"
tool_total="$(awk '/^CAPTURE_TOTAL / && /side=oir / && /scenario=tool / {for(i=1;i<=NF;i++) if($i ~ /^total_bytes=/){split($i,a,"=");print a[2]}}' "$cap_out")"
if [ -z "$text_total" ] || [ -z "$tool_total" ]; then
  echo "FAIL OIR220_CAPTURE totals (text=$text_total tool=$tool_total)"
  echo "OIR220_ACCEPT_FAILED"
  exit 1
fi
echo "OIR220_CAPTURE_TOTALS text_total=$text_total tool_total=$tool_total"

# --- 3. system/tools baseline freeze ---------------------------------------
echo "== system/tools baseline =="
base_file="docs/design/oir-220/bench/system-baseline.json"
if [ ! -f "$base_file" ]; then
  echo "FAIL OIR220_BASELINE missing $base_file"
  echo "OIR220_ACCEPT_FAILED"
  exit 1
fi
baseline_vals="$(node -e 'const b=JSON.parse(require("fs").readFileSync(process.argv[1],"utf8")); console.log([b.system_chars,b.system_sha256,b.tools_chars,b.tools_sha256].join(" "))' "$base_file")"
read -r b_sys_chars b_sys_sha b_tools_chars b_tools_sha <<< "$baseline_vals"
echo "OIR220_BASELINE system_chars=$b_sys_chars system_sha256=$b_sys_sha tools_chars=$b_tools_chars tools_sha256=$b_tools_sha"
req_count=0
sys_bad=0
tools_bad=0
while IFS= read -r line; do
  case "$line" in "CAPTURE "*) ;; *) continue ;; esac
  req_count=$((req_count + 1))
  sc="$(printf '%s\n' "$line" | sed -n 's/.* system_chars=\([0-9]*\).*/\1/p')"
  ss="$(printf '%s\n' "$line" | sed -n 's/.* system_sha256=\([0-9a-f]*\).*/\1/p')"
  tc="$(printf '%s\n' "$line" | sed -n 's/.* tools_chars=\([0-9]*\).*/\1/p')"
  ts="$(printf '%s\n' "$line" | sed -n 's/.* tools_sha256=\([0-9a-f]*\).*/\1/p')"
  if [ "$sc" != "$b_sys_chars" ] || [ "$ss" != "$b_sys_sha" ]; then
    echo "FAIL OIR220_SYSTEM_SHA mismatch: $line"
    sys_bad=1
  fi
  if [ "$tc" != "$b_tools_chars" ] || [ "$ts" != "$b_tools_sha" ]; then
    echo "FAIL OIR220_TOOLS_SHA mismatch: $line"
    tools_bad=1
  fi
done < "$cap_out"
if [ "$req_count" -eq 0 ]; then
  echo "FAIL OIR220_BASELINE no CAPTURE lines"
  fail=1
fi
if [ "$sys_bad" -eq 0 ] && [ "$req_count" -gt 0 ]; then
  echo "OIR220_SYSTEM_SHA_MATCH=yes requests=$req_count chars=$b_sys_chars sha256=$b_sys_sha"
else
  echo "OIR220_SYSTEM_SHA_MATCH=no"
  fail=1
fi
if [ "$tools_bad" -eq 0 ] && [ "$req_count" -gt 0 ]; then
  echo "OIR220_TOOLS_SHA_MATCH=yes requests=$req_count chars=$b_tools_chars sha256=$b_tools_sha"
else
  echo "OIR220_TOOLS_SHA_MATCH=no"
  fail=1
fi

# --- 4. per-scenario PI baseline ceilings ----------------------------------
if [ "$text_total" -le 68644 ]; then
  echo "ok OIR220_TEXT_CEILING text_total=$text_total <= 68644"
else
  echo "FAIL OIR220_TEXT_CEILING text_total=$text_total > 68644"
  fail=1
fi
if [ "$tool_total" -le 892404 ]; then
  echo "ok OIR220_TOOL_CEILING tool_total=$tool_total <= 892404"
else
  echo "FAIL OIR220_TOOL_CEILING tool_total=$tool_total > 892404"
  fail=1
fi

# --- 5. repo gate -----------------------------------------------------------
echo "== gate (scripts/check.sh, default 10 stages) =="
gate_out="$(mktemp)"; TMPFILES+=("$gate_out")
if [ ! -e node_modules ]; then
  echo "FAIL OIR220_GATE node_modules missing (the verify command creates the symlink; accept.sh does not)"
  fail=1
else
  bash scripts/check.sh >"$gate_out" 2>&1
  gate_rc=$?
  cat "$gate_out"
  if [ "$gate_rc" -eq 0 ] && [ "$(tail -1 "$gate_out")" = "gate ok" ]; then
    echo "ok OIR220_GATE exit=0 gate ok"
  else
    echo "FAIL OIR220_GATE exit=$gate_rc"
    fail=1
  fi
fi

# --- 6. turn bench ----------------------------------------------------------
echo "== turn bench (code-slim-199/bench/turn.ts) =="
turn_out="$(mktemp)"; TMPFILES+=("$turn_out")
OIR_BIN="$bin" TURN_N="${TURN_N:-5}" bun docs/design/code-slim-199/bench/turn.ts >"$turn_out" 2>&1
turn_rc=$?
cat "$turn_out"
turn_text=0; turn_tool=0; turn_long=0; turn_done=0
grep -Eq '^TURN scenario=text median_ms=[0-9]+(\.[0-9]+)? ' "$turn_out" && turn_text=1
grep -Eq '^TURN scenario=tool median_ms=[0-9]+(\.[0-9]+)? ' "$turn_out" && turn_tool=1
grep -Eq '^TURN scenario=long_history median_ms=[0-9]+(\.[0-9]+)? ' "$turn_out" && turn_long=1
grep -q '^TURN_DONE ' "$turn_out" && turn_done=1
if [ "$turn_rc" -eq 0 ] && [ "$turn_text" -eq 1 ] && [ "$turn_tool" -eq 1 ] && [ "$turn_long" -eq 1 ] && [ "$turn_done" -eq 1 ]; then
  echo "ok OIR220_TURN_BENCH three scenario lines + TURN_DONE"
else
  echo "FAIL OIR220_TURN_BENCH exit=$turn_rc text=$turn_text tool=$turn_tool long=$turn_long done=$turn_done"
  fail=1
fi

# --- 7. combined accounting -------------------------------------------------
combined=$((text_total + tool_total))
net_pct="$(awk -v c="$combined" 'BEGIN{printf "%.2f", 100*(1 - c/961048)}')"
if [ "$combined" -le 912995 ]; then target_hit=yes; else target_hit=no; fi
echo "OIR220_COMBINED=$combined OIR220_NET_WIN_PCT=$net_pct OIR220_TARGET_HIT=$target_hit"
if [ "$target_hit" = "no" ] && [ "${STRICT_TARGET:-0}" = "1" ]; then
  echo "FAIL OIR220_STRICT_TARGET combined=$combined > 912995 (net win < 5% vs PI baseline 961048)"
  fail=1
fi

if [ "$fail" -eq 0 ]; then
  echo "OIR220_ACCEPT_OK"
  exit 0
else
  echo "OIR220_ACCEPT_FAILED"
  exit 1
fi
