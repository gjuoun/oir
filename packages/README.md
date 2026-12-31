# packages — reserved

`packages/` is reserved for shared bun workspace packages (`packages/*` in
the root `package.json` workspaces). It intentionally contains no package
yet: the `@oir/panel` and `@oir/site` apps under `apps/` are the only
workspace members, and no shared code has a second real consumer so far.

Admission for the first real package under `packages/<name>/`:

- it is consumed by at least two workspace members (or is clearly shared
  code that cannot live inside one app), and
- it ships its own `package.json` named `@oir/<name>`, and
- root `bun run lint` / turbo picks up its lint script when it declares one.

Until then this directory stays a placeholder: adding a speculatively
extracted package is rejected — extract on the second real consumer, not
before. Tracked in `docs/features/map.ts` (build workspace gaps).