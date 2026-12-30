# Session schema candidates (OIR-186)

Three independent candidate designs for oir's session storage, produced by a 3-team
oir relay (design-only — no Rust changes). Each team delivered `proposal.md`,
`schema.sql` and `bench.ts` (same canonical dataset: 100 sessions / 20,000 events
of ~4 KiB; queries Q1–Q6).

| | team-a | team-b | team-c |
|---|---|---|---|
| route | SQLite-native | event log + same-tx projections | minimal |
| tables / indexes | 6 / 6 | 8 / 10 | 2 / 3 |
| per-session seq | yes — `UNIQUE(session_id, seq)` | no — id subsequence | no — rowid |
| id allocation | block lease (global 4096 / session 256) | block lease 1024 | none (cursors only from flushed rows) |
| page size / DB | 8 KiB → 137.4 MB | 16 KiB → 101.8 MB | 16 KiB → 101.9 MB |
| job tree | child sessions + spawn events; mutable `sessions.status` | `jobs` projection: sessionless bash jobs + log-rebuildable status | child sessions + spawn events |
| gaps | no sessionless bash job; status not log-rebuildable | none material | drops `tainted`; no job status lifecycle |

Bench medians (ms): Q1 session_list 0.029 / 0.048 / 0.025 · Q2 event_page 0.070 /
0.130 / 0.102 · Q3 since_resume 0.453 / 0.547 / 0.517 · Q4 stream_since 0.404 /
0.326 / 0.298 · Q5 path 3.529 / 9.514 / 5.708 (rows not like-for-like) · Q6
job_tree 0.012 / 0.032 / 0.027.

**Decision (Jun, 2026-12-30): team-a is the base** — keep the dense per-session
`seq` (O(1) "Nth event" lookup). The implementation folds in from team-b: the
`jobs` projection (sessionless bash jobs + log-rebuildable status) and 16 KiB
pages.
