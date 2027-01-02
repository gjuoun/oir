# OIR-220 net accounting: saved history bytes vs real-model re-read cost

## What the mock capture measures — and what it cannot

The capture rig (`docs/design/oir-220/bench/capture.ts`, see `bench/README.md`)
drives the real release binary against a local mock SSE provider that returns
**fixed replies**: a 403-char final answer in the text scenario, and the fixed
tool call `read {"path":"big.txt"}` plus a 403-char answer in the tool scenario.
The mock **never reads a retained file** and never decides to page a preview.
Every number in `ab.md` is therefore a measure of **bytes saved in the request
history** ("what the client sends"), not of real-model behaviour. A real model
that needs more than the ~3.4 KB preview must issue follow-up turns; that cost
is estimated below (assumptions explicitly separated from measurements) and is
left as a Mac / real-model retest item.

## Measured in this leg (same-window capture, see ab.md)

- Tool scenario (4 turns x 2 provider requests = 8 requests, each turn reads the
  pinned 128 KiB `big.txt`; the `read` result is ~49 KB of numbered lines):
  - before (pre-change binary): total 848,532 B
  - after (retention binary): 112,200 B
  - delta: 736,332 B (-86.78% of the tool total)
- Per-result saving at the request level (before minus after, same request
  index): 46,021 B on every request **after** a tool result enters history
  (turn 1 req 2: 46,021; then 92,042, 138,062, 184,082 as the prior turns'
  results accumulate). Concretely, the second request of a turn grows by
  `E = 49,615 B` before vs `E = 3,594 B` after — the projected tool_result
  message is the ~3.4 KB head/tail preview + note + retained path instead of
  the ~49 KB read output.
- Combined suite: before 65460 + 848532 = 913,992 B; after 65460 + 112200 =
  177,660 B; reduction 736,332 B = 80.56% (est. tokens 228,498 -> 44,415 at
  bytes/4, same estimator both sides).

The saving **compounds**: one retained result saves 46,021 B on every later
provider request of that session. In the 4-turn tool suite the saved bytes per
output are, by turn, 7 x 46,021 = 322,147 (turn 1), 5 x 46,021 = 230,105 (turn
2), 3 x 46,021 = 138,063 (turn 3), 1 x 46,021 = 46,021 (turn 4) — 736,332 B in
total (rounding accounts for the last 4 B).

## The existing full-text read path after this change

The preview note names an **absolute** retained path (under the data dir's
`tool-output/<session>/retained-<tool>-<event-id>.txt`, or the tool layer's
spill file for >50 KB outputs). The model recovers the full text with the
existing tools:

- `read` on that absolute path with `start_line`/`end_line` windows. `read`
  accepts absolute paths; a single response window is capped at
  `MAX_RESPONSE_CHARS = MAX_OUTPUT - 1024 = 48,976` chars
  (`apps/oir/src/tools/files/read_window.rs:16`). **However**, a `read` window
  whose returned content exceeds `RETAIN_THRESHOLD = 4096` bytes is itself
  previewed + retained when it becomes a `tool_result` (`retention.md`), so
  practical full-text paging uses windows whose rendered result stays <= ~4 KB:
  roughly 40-60 lines of ~80-char text (for the 128-char fixture lines, with
  the `<lineNo>:` prefix, ~30 lines) — i.e. ~3.6-4.0 KB readable per call.
- `bash` `grep`/`sed -n` on the same path (small targeted output, also <=4 KB
  projected unchanged).

Trap (documented, not solved in this leg): asking for the whole 49 KB in one
`read` window (e.g. `start_line=1, end_line=1024`) returns up to 48,976 chars,
which is again >4,096 and is re-projected to a ~3.3-3.6 KB preview of that
same window's head/tail — the model learns nothing new and wastes a call. The
prompt/note hint asks the model to page with `start_line`/`end_line`, but a
real model can still make this mistake; it is part of the Mac/real-model
retest below.

## Transparent estimation of real-model re-read cost (assumptions, not measured)

All numbers in this section are **assumptions** built on the measured sizes
above; no real model was run.

Assumptions:

- A1: the model needs the **whole** 49 KB read result of one 128 KiB file read.
- A2: usable visible content per paging `read` call is ~3.7 KB (a window that
  keeps the rendered result <= 4096 B, see above) -> recovering 48,976 chars
  needs `ceil(48976 / 3700) = 14` extra read calls (13 if each call yields
  ~3.8-4.0 KB).
- A3: each extra read call is a **new model step** that re-sends the
  then-current history: base request (9,421 B measured at tool turn 1 req 2,
  which already includes system 4,826 + tools 527 + history + the ~3.6 KB
  preview) + ~4.0 KB per earlier paging result, i.e. request k ~
  9,421 + 4,020 x (k-1) bytes.
- A4: no provider-side prompt caching / cache-hit discount; bytes counted the
  same way as the capture (raw request body).

Estimate: sum over k = 1..14 of (9,421 + 4,020 (k-1)) = 14 x 9,421 + 4,020 x
91 = 131,894 + 365,820 = **~497,700 B (~0.50 MB)** for the 14 paging reads,
plus one final answer step (~65,700 B at k=15) -> **~0.56 MB of request bytes**
per full 49 KB re-read (13-call variant: ~0.46 MB). These paging windows also
stay in history (~14 x 4 KB ~ 56 KB), so every later request of that session
re-sends them too; that adds ~4 KB per read window to each later request.

Compare with the measured saving of 46,021 B per later provider request per
retained result:

| situation | saved by retention | estimated re-read cost (assumption) | verdict |
|---|---|---|---|
| 4-turn tool suite (this leg), one 49 KB output re-read fully | 322,147 B (output at turn 1, 7 later requests) down to 46,021 B (output at turn 4, 1 later request) | ~0.50-0.56 MB | unfavorable if the model re-reads every output fully in a short 4-turn session; the net win comes from outputs the model does **not** need in full, or from longer sessions |
| long session, one 49 KB output, >= 11 later provider requests | >= 11 x 46,021 = 506,231 B | ~0.50 MB (once) | break-even at ~11 later requests (~10.8 = 497,714 / 46,021) ignoring the extra history growth; clearly favorable once the session has many more later requests, since the saving compounds on every one while the re-read is paid once per output |
| output just over the 4096 B threshold, e.g. 5 KB | preview ~3.3-3.6 KB -> saves ~1.4-1.7 KB per later request | ceil(5000/3700) = 2 extras (~19-27 KB incl. later-resend growth) | marginal: needs ~12-18 later requests just to break even even when the full 5 KB is re-read; if the model only needs head/tail (already in the preview) it is a pure win of ~1.5 KB/request |

Rules of thumb from the measured table: one retained result is worth 46,021 B
on **each subsequent request**; recovering a 49 KB output costs ~0.5 MB of
request bytes (one-time, assumption-based). The trade is clearly favorable for
large outputs in long sessions and for outputs the model only samples (grep /
small windows / preview suffices), and marginal for outputs barely over 4 KB
or for short sessions where the model insists on reading everything back.

## Mac / real-model retest item (待 Mac/真实模型复测)

Not measured in this relay: real-model re-read behaviour. Retest on the Mac
with a real provider and both binaries:

```bash
# 1. fixture: 128 KiB big.txt (same generator as capture.ts; 1024 lines x 127 chars)
#    task that forces a mid-file lookup: "quote rows 700-720 of big.txt"
# 2. run the same task against the before and after binaries, fresh session ids:
#    OIR_BIN=<before-or-after> oir -p "quote rows 700-720 of big.txt" \
#      --output-format json -s real-ab-$i --work-dir /tmp/oir220-real/work
#    (repeat 5 times, alternating before / after in one window)
# 3. point the provider base_url at a local logging proxy (capture each provider
#    request body byte count, same method as bench/capture.ts), or read the
#    session events under $OIR_CONFIG_DIR to count read/bash tool_calls per turn.
# 4. record: provider request bytes total, number of turns, number of read/bash
#    calls, wall time, and whether the model hit the >4 KB re-preview trap.
```

Status: 待 Mac/真实模型复测. No real-model numbers are claimed here.

## Not covered

- Retained files are **never garbage-collected** (same as the existing
  `tool-output` spill files); cleanup is out of scope for this leg. Each
  retained result leaves a file under the data dir's `tool-output/<session>/`.
- Image fields (`media_read` images) are unchanged: the projection
  (`apps/oir/src/kernel/retain.rs`) touches only the `tool_result` text
  content; `images` pass through untouched (`retention.md`).
- Provider prompt-cache behaviour, model quality and the cost of a wrong
  window choice are not captured by the mock rig.
