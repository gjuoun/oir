#!/usr/bin/env bash
# score.sh — code-slim campaign score. Run from anywhere inside the repo (the
# script cd's to the repo root derived from its own location).
# Prints machine-readable lines; the last line is SCORE=<0..100> (higher is better).
#
# Targets vs baseline:
#   LOC  -30%  (all apps/oir *.rs incl. tests, normalized to rustfmt default 100-col + apps/panel *.ts/*.tsx/*.mjs)
#   SIZE -20%  (release binary built with the release.yml flags)
#   PERF +50%  (turn bench docs/design/code-slim-199/bench/turn.ts: geomean of
#               text + tool medians, lower is faster; long_history is reported
#               as TURN_LONG but not part of the perf geomean)
# SCORE = 100 * mean(progress_loc, progress_size, progress_perf), each clamped to [0,1].
#
# Env:
#   CARGO_TARGET_DIR  build + binary dir (default /tmp/code-slim-target-<root basename>)
#   TURN_N            timed reps per scenario for the turn bench (default 5, the
#                     official baseline口径)
#   SCORE_SKIP_PERF=1 skip the turn bench (perf progress then counts 0; TURN_*=NA)
#
# Build requirements:
#   cargo + rustc with the nightly std source (rust-src component; rust-toolchain.toml
#   pins channel 1.100.0, edition 2024). The release build exports
#   RUSTC_BOOTSTRAP=1, RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no" and runs
#   `cargo build --release -p oir -Zbuild-std=std,panic_abort`, matching the
#   release profile (panic-immediate-abort needs the unstable -Z flags).
#
# Runtime deps: bash, python3, bun (runs turn.ts), rustfmt + cargo on PATH.
# No external checkout/repo paths: repo files are resolved relative to the repo
# root; temp/build files go to CARGO_TARGET_DIR or /tmp.
set -uo pipefail

LOC_RUST0=83107
LOC_PANEL0=5751
LOC0=$((LOC_RUST0 + LOC_PANEL0))
SIZE0=4546904
TURN_TEXT0=7.71
TURN_TOOL0=8.76

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
cd "$root" || exit 1

# Rust LOC is counted after re-formatting a copy with rustfmt defaults (max_width=100,
# use_small_heuristics=Default): widening rustfmt.toml line width does not reduce LOC.
norm_rust_loc() {
  local tmp
  tmp=$(mktemp -d)
  while IFS= read -r -d '' f; do
    mkdir -p "$tmp/$(dirname "$f")" || return 1
    cp "$f" "$tmp/$f" || return 1
  done < <(find apps/oir -type f -name '*.rs' -print0)
  ( cd "$tmp" && find apps/oir -name '*.rs' -print0 | xargs -0 rustfmt --edition 2024 --config max_width=100,use_small_heuristics=Default >/dev/null 2>&1 )
  find "$tmp/apps/oir" -name '*.rs' -print0 | xargs -0 cat | wc -l | tr -d ' '
  rm -rf "$tmp"
}
loc_rust=$(norm_rust_loc)
loc_panel=$(find apps/panel -type f \( -name '*.ts' -o -name '*.tsx' -o -name '*.mjs' \) -not -path '*/node_modules/*' -not -path '*/.nsh/*' -print0 | xargs -0 cat | wc -l | tr -d ' ')
loc=$((loc_rust + loc_panel))

export RUSTC_BOOTSTRAP=1
export RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no"
base=$(basename "$root")
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/tmp/code-slim-target-$base}"
if ! cargo build --release -p oir -Zbuild-std=std,panic_abort >"/tmp/code-slim-score-build-$base.log" 2>&1; then
  echo "BUILD_FAIL see /tmp/code-slim-score-build-$base.log"
  echo "SCORE=0"
  exit 0
fi
bin="$CARGO_TARGET_DIR/release/oir"
file_size() {
  stat -c %s "$1" 2>/dev/null || stat -f %z "$1" 2>/dev/null || wc -c < "$1" | tr -d ' '
}
size=$(file_size "$bin")

median_for() {
  printf '%s\n' "$1" | awk -F'[ =]' -v name="$2" '{
    for (i = 1; i <= NF; i++) if ($i == "scenario" && $(i + 1) == name) {
      for (j = 1; j <= NF; j++) if ($j == "median_ms") { print $(j + 1); exit }
    }
  }'
}

tt=""
tl=""
tlh=""
if [ "${SCORE_SKIP_PERF:-0}" != "1" ]; then
  out=$(OIR_BIN="$bin" TURN_N="${TURN_N:-5}" bun "$root/docs/design/code-slim-199/bench/turn.ts" 2>/dev/null)
  tt=$(median_for "$out" text | head -1)
  tl=$(median_for "$out" tool | head -1)
  tlh=$(median_for "$out" long_history | head -1)
fi

python3 - "$LOC0" "$loc" "$SIZE0" "$size" "$TURN_TEXT0" "$TURN_TOOL0" "$tt" "$tl" "$tlh" "$loc_rust" "$loc_panel" <<'PY'
import sys, math
loc0, loc, size0, size = float(sys.argv[1]), float(sys.argv[2]), float(sys.argv[3]), float(sys.argv[4])
tt0, tl0 = float(sys.argv[5]), float(sys.argv[6])
tt, tl, tlh = sys.argv[7] or "NA", sys.argv[8] or "NA", sys.argv[9] or "NA"
loc_rust, loc_panel = sys.argv[10], sys.argv[11]
p_loc = max(0.0, min(1.0, (loc0 - loc) / (0.30 * loc0)))
p_size = max(0.0, min(1.0, (size0 - size) / (0.20 * size0)))
try:
    g0 = math.sqrt(tt0 * tl0); g = math.sqrt(float(tt) * float(tl))
    p_perf = max(0.0, min(1.0, (g0 / g - 1.0) / 0.50))
    perf_line = f"TURN_TEXT={tt} TURN_TOOL={tl} TURN_LONG={tlh} PERF_GEOMEAN={g:.2f}"
except ValueError:
    p_perf = 0.0
    perf_line = f"TURN_TEXT={tt} TURN_TOOL={tl} TURN_LONG={tlh} PERF_GEOMEAN=NA"
print(f"LOC_RUST={loc_rust} LOC_PANEL={loc_panel} LOC={int(loc)}")
print(f"SIZE={int(size)}")
print(perf_line)
print(f"PROGRESS loc={p_loc:.3f} size={p_size:.3f} perf={p_perf:.3f}")
print(f"SCORE={100.0 * (p_loc + p_size + p_perf) / 3.0:.2f}")
PY
