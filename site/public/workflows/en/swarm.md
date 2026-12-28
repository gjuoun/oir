# Swarm workflow (default scaffold)

Paste this document into your prompt (or have the main session read it first), together with your task and acceptance criteria, and run the work in parallel following the orchestration below. There is no workflow engine and no `--workflow` flag: all orchestration is done by the main session via `agent_prompt` / `agent_steer` / `agent_kill` (called from codemode).

## Roles

- **Orchestrator = the main session (you)**: split the work, dispatch, collect reports, and make the final call; do not bounce your own judgment between subagents.
- **researcher**: evidence only, never edits a file. Every claim in its report carries a path, line number, command output, or quoted source; if evidence is missing, it says so — not finding something is not proof it does not exist.
- **builder**: writes code. Each builder owns one non-overlapping file scope (one owner per file scope) and touches nothing outside it; after editing it runs that scope's format/test checks and reports the results.
- **reviewer**: reads only this diff and the acceptance criteria; it does not redo the implementation or patch code on the builder's behalf. Its verdict is `PASS`, or findings with `file:line` (each stating the problem, its impact, and a suggested fix).

Optional: install the companion templates as presets and dispatch with `preset: "researcher"` (see the download page). Without templates, put the one-line role constraint for the job into each `task` instead.

## The loop

1. **Recon**: dispatch 1–2 researchers in parallel to map the relevant code, config, and existing tests. Do not split the work until the picture is clear.
2. **Split**: cut the work into non-overlapping file scopes. Each slice states: goal, owned files, acceptance criteria, and the checks to run. If scopes overlap, re-cut before dispatching.
3. **Dispatch**: in **one codemode call**, fan the whole batch out with `Promise.all` (`preset: "builder"` if you installed the templates), then **end the turn** with the returned `job_id`s and wait for reports to arrive as messages — do not poll in the same turn:

```ts
const acks = await Promise.all([
  tools.agent_prompt({
    task: "<task A: goal, file scope, acceptance criteria, checks to run>",
    preset: "builder",
  }),
  tools.agent_prompt({
    task: "<task B: goal, file scope (disjoint from A), acceptance criteria, checks to run>",
    preset: "builder",
  }),
]);
log({ acks });
```

4. **Collect reports**: check each report against its scope and criteria. For missing information, follow up a running job with `agent_steer`, or continue the same finished builder with `agent_prompt({ job_id })` (its context is kept) — do not start a second builder for the same scope.
5. **Review**: once all builders finish, dispatch a reviewer (`preset: "reviewer"`) with only the diff scope and acceptance criteria; require `PASS` or findings with `file:line`.
6. **Fix and gate**: send findings back to the owning builder (same `job_id`), re-review after fixes, then run the repository gate in the main session (e.g. `bash scripts/check.sh` or the project's own checks). Finish only when it is green.

## When not to swarm

- One- or two-file fixes, and exploratory debugging that needs rapid trial and error: do it directly in the main session — dispatch overhead outweighs the gain.
- Work whose scopes naturally overlap, or that must run strictly in sequence: if it cannot be split cleanly, do not force it.
- When the acceptance criteria are still unclear: write them down first (or dispatch a researcher), then decide whether to parallelize.

## About web search

oir has no built-in web search. To look things up online, configure an MCP server that provides search, or use a peer that has search built in. With neither, restrict researchers to evidence from the repository and local commands, and mark conclusions "not verified online".
