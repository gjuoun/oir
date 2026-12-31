# @oir/panel

Embedded web panel app (`apps/panel/`, bun workspace member `@oir/panel`):
a TSX/nsh web package (entry `App.tsx`, config `nsh.json`) that the `oir`
daemon serves on its loopback HTTP plane. Source lives in `App.tsx`,
`src/components/`, `src/lib/` (incl. `*.test.ts`) and `src/ui/`.

## Scripts

- `bun run lint` — `biome lint .` (config: `biome.json`, which extends
  `biome.jsonc` where the baseline/override rationale lives — `biome.json`
  is strict JSON and cannot hold comments; baseline Google TS Style Guide
  via Biome). The
  formatter is declared for a future dedicated format commit; see the
  web-panel gaps in `docs/features/map.ts`.
- `bun run typecheck` — `nsh check`
- `bun run build` — `nsh package --target web -o .nsh --name out && nsh build --split`
  (`.nsh/` is generated output: gitignored and excluded from Biome)
- `bun run test` — `nsh test`
- `bun run e2e:web` — `bun run e2e-web.mjs` (against a real daemon)

The `nsh.json` `name` (`oir-panel`) is the nsh app display name, distinct
from the bun package name `@oir/panel` and from the app id
`com.gjuoun.oirpanel`; it is intentionally unchanged by the package rename.
`nsh` itself is pinned v0.11.1 in CI (`.github/workflows/ci.yml`), not here.
`@biomejs/biome` (`^2.2.0`, same spec as `@oir/site`) is a devDependency,
hoisted at the workspace root.