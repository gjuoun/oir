# packages — workspace packages

`packages/` holds shared bun workspace packages (`packages/*` in the root
`package.json` workspaces). Root package name `oir` stays (private,
unreferenced).

Admission for a package under `packages/<name>/`:

- it is consumed by at least two workspace members (or is clearly shared
  code that cannot live inside one app), and
- it ships its own `package.json` named `@oir/<name>`, and
- root `bun run lint` / turbo picks up its lint script when it declares one.

## Admitted packages (OIR-216 t03)

| package | role | consumers (≥2) | lint / typecheck | admission evidence |
|---|---|---|---|---|
| `@oir/sdk` (`packages/sdk`) | TypeScript client for the loopback read-only HTTP+SSE API; private, not published to npm | `@oir/sdk-example` + `@oir/sdk-contract` (both `"@oir/sdk": "workspace:*"`) | `biome check .` (lint), `tsc --noEmit` (typecheck), `bun test` (44 cases) | `packages/sdk/package.json:2` name `@oir/sdk`; `packages/sdk-example/package.json` and `packages/sdk-contract/package.json` both depend on `workspace:*`; all three declare `lint: biome check .` and are workspace members in `bun.lock`; root `bun run lint` (turbo) covers all three |
| `@oir/sdk-example` (`packages/sdk-example`) | quickstart consumer: prints version/health/sessions.list summary JSON | consumer of `@oir/sdk` (not a library) | `biome check .`, `tsc --noEmit` | `packages/sdk-example/package.json` (`@oir/sdk-example`, workspace dep on `@oir/sdk`, own lint script) |
| `@oir/sdk-contract` (`packages/sdk-contract`) | real-daemon contract tests (temp HOME, 5 cases); test script named `test:contract` so turbo `test` never needs a prebuilt `OIR_BIN` | consumer of `@oir/sdk` | `biome check .`, `tsc --noEmit`, `test:contract` | `packages/sdk-contract/package.json` (`@oir/sdk-contract`, workspace dep on `@oir/sdk`, own lint script) |

The `packages/*` glob stays in the root workspaces; adding a speculative
package without a second real consumer is still rejected — extract on the
second real consumer, not before. Tracked in `docs/features/map.ts` (build
`monorepo-workspace` / `workspace` nodes and the `api` area `sdk-*` nodes);
size accounting in `docs/sdk-size.md`, SDK docs in `packages/sdk/README.md`.