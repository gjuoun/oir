# OIR-220 retention: model-projection preview, store keeps full events

## Decision (Option B)

The event store keeps every `tool_result` payload whole (lossless source for
cache rebuilds, branches, rewind, UI/stats, exports and compaction
transcripts). The model-bound projection of a `tool_result` is derived at
request time and replaces oversized content with a bounded head/tail preview
plus a reference to a retained file holding the full original text.

Why the projection layer, not the append funnel:

- The redirect audit (`audit-finder-retention.md`, sections 1-3) found no
  persisted model projection in the schema: `events.payload` is the only
  stored form and messages are derived in `MessageCache::build` /
  `build_messages` at request time. Changing the append funnel (Option A)
  would destroy the full text for every consumer without a schema change.
- `kind::TOOL_RESULT` has three append sites, not one: the turn funnel
  (`kernel/turn/tool_calls.rs`), synthetic "not executed" results
  (`kernel/turn/output_cut.rs`), and subagent fork seeds
  (`kernel/subagent/spawn.rs`). Previewing only at the turn funnel would
  miss the other two; previewing at all three would still stack on the
  tool-layer 50 KB spill and lose fidelity (e.g. the 8 KB seeded history
  used by compaction tests).
- Some tool results never pass `spill_if_needed` at all (`job_*`,
  `agent_*`, `peer_*` payloads via `agent_payload`). The projection is
  the single shared point that covers every `tool_result`, regardless of
  producer.
- `MessageCache` incremental equality with full `build_messages` is kept
  by making the projection a pure/deterministic function of the payload
  fields plus a deterministic path (no timing, no PID, no sequence).

## Thresholds, preview sizes and rationale

- `RETAIN_THRESHOLD = 4096` bytes (`apps/oir/src/kernel/retain.rs:13`):
  content of `<= 4096` bytes is projected unchanged and creates no retained
  file. Rationale: bounds per-turn history growth to a few KB per tool
  result while keeping typical small tool outputs (read excerpts, write/edit
  acks, short command output) whole. It matches the ~4 KB unit the milestone
  handoff proposed.
- Preview sizes are the tool-layer `OutputPolicy` head/tail values, reduced
  so that an already-spilled preview plus its note stays under the threshold
  (`apps/oir/src/tools/output.rs:23-42`):
  - FILE / MCP / codemode / read / other tools: head `2048`, tail `1024`.
  - SHELL (`bash`, `job_list`, `job_status`, `job_kill`): head `1024`,
    tail `2048` (errors and summaries live at the tail).
  - `write`/`edit` keep `cap = None` (UNBOUNDED) at the tool layer; if a
    result ever exceeds the threshold, the retention policy gives them the
    FILE preview (`retain_policy`, `apps/oir/src/tools/output.rs:67`).
- `OutputPolicy.cap` is still `MAX_OUTPUT = 50_000`; system prompt,
  codemode prompt and tool descriptions are byte-identical (verified by the
  frozen baseline in `bench/system-baseline.json`). Only the tool-layer
  preview sizes changed, so a >50 KB result already spilled by the tool
  layer comes out as ~3.2-3.6 KB (preview + note + path), which is `<= 4096`
  and passes through the projection unchanged (no double spill, no
  preview-of-preview; the note path points at the full original).
- Exact note wording is shared with the tool layer
  (`spill_note`, `apps/oir/src/tools/output.rs:76`): `[oir] The output
  above is N bytes (L lines), too long to show whole: only its beginning and
  end are shown. The full output is saved at PATH; HINT.` Without a
  materialized path the final sentence is omitted so a dead reference is
  never emitted.

## Shared helper (`apps/oir/src/kernel/retain.rs`)

- Deterministic path: `<base>/tool-output/<session>/retained-<sanitized-tool>-<event-id>.txt`
  (`retained_path`, line 43). `base` is `ctx.data_dir` or the temp-dir
  fallback `<tmp>/oir`; `event-id` is `Event.id` (when `<= 0`, an id-less
  unit fixture, a stable FNV-1a content hash is used). Same event always maps
  to the same path, so incremental cache rebuilds keep earlier projected text
  byte-identical.
- `materialize` (line 66): best-effort write of the full content. It reuses
  an existing file only when metadata says it is a regular file with
  `len == content.len() as u64`; a missing, partial or truncated file is
  (re)written atomically via a same-directory temp file + rename, so a file
  left by a failed/crashed write is repaired instead of reused forever.
- `project` (line 89): pure/deterministic given tool, content, event id and
  context; `<= 4096` returns content unchanged; otherwise ensures the
  retained file exists and returns preview + note (with path when
  materialized, without path when no context or the write failed).
- `projected_len` (line 102): same computation with no file I/O, used by
  token estimation.

## Call sites

- Message builder: `apps/oir/src/kernel/agent/cache.rs:173` (`Builder::apply`
  `TOOL_RESULT` arm projects payload `name`/`content`/`ev.id`; images are
  untouched). `build_messages_with` (line 225) and `MessageCache::build_with`
  (line 254) take `Option<&RetainCtx>`; ctx-less `build_messages` (line 221)
  and `MessageCache::build` (line 250) keep working with a path-less
  preview. The cache resets when the retain context changes or the path no
  longer extends the cached prefix.
- Compaction: `apps/oir/src/kernel/context/summary.rs:27`
  (`compaction_request_with` Cached mode uses `build_messages_with`) and
  `summary.rs:153` (`replay_messages_with`). The condensed transcript
  (`compaction.rs` `clip 1500`) is unchanged.
- Token estimation: `apps/oir/src/kernel/context/tokens.rs:14`
  (`event_tokens_with` counts `projected_len` at line 40),
  `estimate_tokens_with` (line 72), `choose_cut_with` (line 178),
  `estimate_visible_with` (line 260). Context-less wrappers keep the old
  signatures for tests.
- Turn loop: `apps/oir/src/kernel/turn/loop.rs:58` derives `RetainCtx` from
  `ToolCtx` and threads it through `run_step` (`step.rs:19`) into visible
  estimate (lines 25, 52), compaction (lines 43, 120), message building
  (lines 56-57) and overflow rebuild (lines 98-100). `compact` accepts the
  context (`compact.rs:49`) and passes it to `compaction_request_with`
  (line 56) and `choose_cut_with` (line 90).
- Append funnel: `apps/oir/src/kernel/turn/tool_calls.rs:198-202` captures the
  appended event id and pre-materializes the retained file when the stored
  payload content exceeds `RETAIN_THRESHOLD` (best effort). The stored payload
  itself is not changed.

## Full-text read-back path

The note names an absolute path under the data (or temp) dir. The model
recovers it with the existing `read` tool on that absolute path using
`start_line`/`end_line` windows (`read` accepts absolute paths; response
windows are capped at `MAX_RESPONSE_CHARS = MAX_OUTPUT - 1024 = 48_976`
chars, so any segment is paged directly), or with `bash` grep/sed on the
same path. Tests assert `read` paging recovers head, middle and tail
markers from the retained file and from a >50 KB tool-layer spill file.

## >50 KB pass-through

`spill_if_needed` spills `> 50_000` bytes to a timestamped file under
`tool-output/<session>` and returns preview + note of ~3.2-3.6 KB. Since
that is `<= RETAIN_THRESHOLD`, `project` returns it unchanged and creates
no `retained-*` file; the note's path is the original full file written by
the tool layer. A 60 KB payload that never went through `spill_if_needed`
(e.g. non-spilled producers) is previewed by `project` and gets its own
`retained-*` file.

## Token-estimate consistency

`event_tokens_with` counts `tokens_of_bytes(projected_len(...))` instead of
the raw payload content, using the same preview policy, note wording and
deterministic path length as `project`. Compaction triggers
(`estimate_visible_with`), keep budgets (`choose_cut_with`) and the
condensed-request sizing therefore agree with the bytes actually sent.
When `project` cannot materialize a file its note is slightly shorter than
the path-bearing length `projected_len` assumes (overestimate by roughly
the path length / 4 tokens in the rare write-failure case).

## Tests added

- `kernel::context::tests::retain` (`tests/unit/kernel/context/tests/retain.rs`):
  `retain_projection_previews_and_full_text_reads_back` (49 KB result: store
  payload still the full original, projected block <= 3.7 KB with head/tail
  preview + note + path + file hint, middle marker absent, retained path
  deterministic, `read` paging recovers head/middle/tail),
  `retain_threshold_keeps_small_results_whole` (<=4096 unchanged, no file;
  ctx-less path-less preview), `retain_event_tokens_count_projected_length`,
  `retain_materialize_rewrites_partial_file_and_keeps_complete` (a truncated
  pre-existing retained file is atomically rewritten to the full content, the
  note still points at it, `read` paging recovers head/middle/tail markers,
  and a complete same-length file keeps its mtime/bytes).
- `tools::tests::retain` (`tests/unit/tools/tests/retain.rs`):
  `tools_spill_over_cap_passes_projection_unchanged` (60 KB+ bash spill ~3.5 KB
  <= threshold, projection unchanged with no second retained file, read paging
  recovers key rows; direct 60 KB projection materializes its own file).
- `kernel::agent::cache_tests::cache_matches_full_with_retain_ctx`
  (`tests/unit/kernel/agent/cache_tests.rs`): ctx-less equality across
  prefixes, with-ctx cache == build_messages_with across prefixes,
  incremental rebuild keeps earlier projected text byte-identical and fresh
  rebuild is deterministic; `cache_resets_when_retain_ctx_switches` uses one
  `MessageCache` and switches ctx -> None -> ctx, asserting equality with the
  matching full rebuild and no stale projected path text.
- Frozen prompt/tools evidence: `docs/design/oir-220/bench/accept.sh`
  compares every captured request's `system_chars`/`system_sha256` and
  `tools_chars`/`tools_sha256` with `bench/system-baseline.json`.

## Feature map

- `docs/features/areas/tools.ts` tools-codemode: new OutputPolicy preview
  sizes, projection retention, pass-through, new tests in `expect`, new ui
  files.
- `docs/features/areas/session.ts` session-compaction: shared projection and
  projected token estimation; session-store: events keep the full original,
  projection is request-time only.

## Limitations

- The capture rig uses fixed mock replies, so it cannot measure real-model
  re-read behaviour: a model needing the full text must issue follow-up
  paging `read` or `bash grep` turns. The extra-turn cost is not in the
  captured request bytes; it is tracked in `net-accounting.md` and left as a
  real-model / Mac re-measure item.
- Retained files are never garbage-collected (same as existing
  `tool-output` spill files); cleanup is out of scope for this leg.
- `projected_len` assumes materialization succeeds when a context is
  present; a write failure yields a slightly shorter path-less note than the
  estimate (documented above).
- `write`/`edit` results are normally tiny acks; their retention branch is
  covered by policy mapping but not by a dedicated >4 KB test.
