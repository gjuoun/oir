---

title: HTTP and SSE read-only API
description: "The daemon loopback read-only HTTP+SSE API: axum transport, routes (incl. health/version), bearer token, daemon.json discovery, SSE resume and heartbeat, @oir/sdk."
order: 14
section: internals
---

# HTTP and SSE read-only API

Besides the local socket, the daemon serves a read-only HTTP+SSE observation API on `127.0.0.1`: the port is assigned by the OS (bind `127.0.0.1:0`), every route accepts only `GET`/`HEAD`, there are no writes and no TLS — it exists so local programs (scripts, status pages, embedded UIs, SDKs) can read sessions and events. The HTTP plane is served by an **axum 0.8** Router (`default-features = false`, only `http1` + `tokio`, replacing the hand-rolled transport) with unchanged wire semantics: same routes, methods/status codes, error JSON, and byte-identical SSE payloads; it adds two metadata routes, `GET /api/health` and `GET /api/version`. For the daemon lifecycle see Daemon mode in the [CLI reference](/docs/cli/); for the overall structure see [How it works](/docs/architecture/).

## Discovering the daemon: daemon.json

On startup the daemon writes its entry points to two files; clients read the port and token from them and then call the API:

- The per-config-directory `daemon.json` (`~/.oir/profile/<profile>/daemon.json`): fields `addr` (`127.0.0.1:<port>`), `port`, `token`, and `pid`, removed on graceful stop. It describes only the daemon for that config directory. **The default profile's path is `~/.oir/profile/default/daemon.json`** (every profile lives under `~/.oir/profile/<profile>`, selected by `--profile` / `$OIR_PROFILE` / `default`; see [Config location and schema](/docs/config-location/)).
- The global registry `~/.oir/daemon.json` (`$HOME/.oir/daemon.json`): the discovery entry point for every daemon on the machine, with fields `pid`, `port` (the HTTP port, `0` when the HTTP plane failed to bind), `token` (empty when the HTTP plane is down), `socket` (the Unix socket path, or the named-pipe name on Windows), `version`, and `started_at` (start time in Unix seconds). When several profiles each run a daemon, this file holds the **most recent starter's** entry; a daemon removes the file on exit only when the recorded pid is its own, so an older daemon never deletes a newer one's entry. The file is written atomically with mode `0600` (temp file plus rename).

Example (global registry; values are whatever the local daemon wrote):

```text
{"pid":12345,"port":54321,"token":"…","socket":"~/.oir/profile/default/daemon.sock","version":"0.0.16","started_at":1767000000}
```

## Authentication: bearer token

Except for preflight, every route requires an `Authorization: Bearer <token>` header; a missing or wrong token returns `401` with `WWW-Authenticate: Bearer` (auth is checked before the method check: an unauthenticated POST is still 401, a non-GET/HEAD request with a token is 405). The token comes from the `OIR_API_TOKEN` environment variable when it is non-empty; otherwise the daemon generates a random one at each startup. Cross-origin browser access is allowed only from loopback origins (`localhost` / `127.0.0.1` / `::1`; IPv6 loopback `[::1]` / `::1` is now reflected too), and `OPTIONS` preflight needs no token.

```bash
# Read the token from the default profile's config directory (jq in this example; any parse of the fields above works)
TOKEN=$(jq -r .token ~/.oir/profile/default/daemon.json)
PORT=$(jq -r .port ~/.oir/profile/default/daemon.json)

# Or from the global registry (the most recently started daemon)
# TOKEN=$(jq -r .token ~/.oir/daemon.json)
# PORT=$(jq -r .port ~/.oir/daemon.json)

# No token: 401
curl -i "http://127.0.0.1:$PORT/api/sessions"

# With token: 200, sessions JSON
curl -s -H "Authorization: Bearer $TOKEN" "http://127.0.0.1:$PORT/api/sessions"
```

## Routes

- `GET /api/health`: daemon metadata, returning `{"status":"ok","version":"0.0.16"}` (version = `CARGO_PKG_VERSION`, the suffix of `oir --version`).
- `GET /api/version`: daemon metadata, returning `{"version":"0.0.16"}`.
- `GET /api/sessions?limit=<n>`: session summaries as a `sessions` array plus `count`. `limit` defaults to `100` and is clamped to `1`–`1000`; a non-usize value (such as `-1`) returns `400 {"error":"invalid query"}`.
- `GET /api/sessions/{id}`: one session summary; an unknown id returns `404`.
- `GET /api/sessions/{id}/events?since_seq=<seq>&limit=<n>`: one page of a session's events (ascending per-session `seq`, `seq > since_seq`), returning `session_id`, `since_seq`, `events`, `next_since_seq`, and `has_more`; `limit` defaults to `100` and clamps to `1`–`1000`; an unknown session returns `404` (not an empty page).
- `GET /api/sessions/{id}/jobs`: the job tree rooted at that session, returning `root_session`, `root`, `sessions`, `jobs`, and `tree`; an unknown session returns `404`.
- `GET /api/stream`: the global SSE event stream (see below).

Every route supports `HEAD` (no body); `/api/health` and `/api/version` share the same auth/method/CORS rules as the rest of `/api/*`. Error responses are uniformly a JSON object `{"error": "<message>"}`, for example an unknown session:

```http
HTTP/1.1 404 Not Found
content-type: application/json

{"error":"unknown session: s_nope"}
```

## Transport: axum

The HTTP plane is served by an axum 0.8 Router (`apps/oir/src/client/daemon/http.rs` / `http_route.rs` / `http_meta.rs` / `http_stream.rs` / `http_wire.rs` / `http_server.rs`): `default-features = false` with only `http1` + `tokio` enabled (JSON/query parsing still uses the repo's serde_json and query parser; axum's json/query extractors stay off). Wire semantics match the pre-migration implementation, pinned by characterization tests:

- Route table and methods: the same `/api/sessions*` and `/api/stream` routes plus `GET /api/health` and `GET /api/version`; legacy trailing segments (`/api/sessions/{id}/events/extra`) still resolve to the matching route.
- Auth/method/preflight order: `OPTIONS` preflight → bearer auth (401 + `WWW-Authenticate: Bearer`) → GET/HEAD (otherwise 405 `method not allowed`).
- Error bodies: 400 `invalid query` / `invalid Last-Event-ID header` / the bare `since_seq` text, 401 `unauthorized`, 404 `unknown session: <id>` / `not found`, 405 `method not allowed`, 500 store errors — all `{"error":"…"}`.
- CORS: only loopback origins are reflected (`localhost` / `127.0.0.1` / `::1`, IPv6 loopback included), never `*`; authorities carrying userinfo (`@`) or malformed brackets are rejected.
- SSE: **the payload is byte-identical** (same frame format and `: heartbeat` comments), but **framing changed to chunked transfer-encoding + keep-alive** (hyper also adds a `date` header and answers malformed request heads with its own empty 400 instead of the old silent drop); browsers/fetch dechunk transparently, so panel and SDK consumers are unaffected. `HEAD /api/stream` returns 200, `content-type: text/event-stream`, `cache-control: no-cache`, `content-length: 0`, and an empty body.
- Size: axum foundation delta 164352 B + CORS/HEAD hardening 192 B = 164544 B (CLI release 3437896 B → 3602440 B, Linux gate 4707436 B); full accounting lives in the repo's `docs/sdk-size.md`.

## SSE stream: resume and heartbeat

`GET /api/stream` emits Server-Sent Events: each frame carries `id: <global event id>`, `event: <event type>`, and `data: <event JSON>`. Keep the two resume cursors apart:

- **Global mode (default)**: resume by global event id. The `Last-Event-ID: <id>` request header wins, then the `?since_id=<id>` query parameter; events after that id are replayed, then live events follow.
- **Per-session mode**: `?session_id=<id>&since_seq=<seq>` replays by that session's per-session seq (the same `since_seq` as the `events` route), defaulting `since_seq` to `0`; an unknown session returns `404`. Passing `since_seq` without `session_id` is always a client error (`400`), even when a global `Last-Event-ID` / `since_id` cursor is also present — a seq alone names no global position; resume the global stream with `Last-Event-ID` / `since_id` only.
- A non-integer `Last-Event-ID` returns `400`.
- When idle, a `: heartbeat` comment frame is sent every `15` seconds to keep the long-lived connection from being cut by intermediaries; on reconnect, send the last frame id you saw as `Last-Event-ID` to resume where you left off.

```bash
# Follow the global stream (replay everything after id 0, then live)
curl -N -H "Authorization: Bearer $TOKEN" -H "Last-Event-ID: 0" "http://127.0.0.1:$PORT/api/stream"

# Reconnect: pass the last frame id you saw as Last-Event-ID; old events are not replayed again
curl -N -H "Authorization: Bearer $TOKEN" -H "Last-Event-ID: 42" "http://127.0.0.1:$PORT/api/stream"

# One session only: session_id + since_seq
curl -N -H "Authorization: Bearer $TOKEN" "http://127.0.0.1:$PORT/api/stream?session_id=s_abc123&since_seq=10"
```

## SDK: `@oir/sdk`

The repo ships a TypeScript SDK `@oir/sdk` (`packages/sdk/`, private, not published to npm; consumed as the workspace dependency `"@oir/sdk": "workspace:*"`) wrapping the read-only HTTP+SSE plane above. The full API reference, error model, wasm notes, and the CLI→HTTP→SDK mapping table live in the repo's `packages/sdk/README.md`.

### Getting started

- Discovery: read the current profile's config-directory `daemon.json` — `~/.oir/profile/<profile>/daemon.json`, **default profile `~/.oir/profile/default/daemon.json`** (fields `addr` / `port` / `token` / `pid`); or read the global registry `~/.oir/daemon.json` (fields `pid` / `port` / `token` / `socket` / `version` / `started_at`; the most recent starter when several profiles run).
- Install: declare `"@oir/sdk": "workspace:*"` in a workspace member (`packages/sdk-example` and `packages/sdk-contract` are the two real consumers).
- Construct `OirClient({ baseUrl, token?, fetch?, wasm? })`; `baseUrl` gets a default `http://` scheme, trailing slashes removed, and query/fragment dropped (a token never rides a URL).

```ts
import { OirClient } from "@oir/sdk";

const client = new OirClient({
  baseUrl: `http://127.0.0.1:${port}`, // from ~/.oir/profile/default/daemon.json or ~/.oir/daemon.json
  token,
});

const health = await client.health(); // { status: "ok", version: "0.0.16" }
const version = await client.version(); // { version: "0.0.16" }
const sessions = await client.sessions.list(); // default limit 1000 (= CLI session list)
const jobs = await client.sessions.jobs(sessions.sessions[0]!.id);
for await (const ev of client.events.subscribe({ resume: { lastEventId: 0 } })) {
  console.log(ev.id, ev.event, ev.data);
}
```

### Methods and parameters

| Method                          | HTTP                          | Parameters / defaults / clamps                                                                                                                                                                                                                                                                                                                                                                                    |
| ------------------------------- | ----------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `sessions.list({ limit? })`     | `GET /api/sessions?limit=`    | Default **1000** (`DEFAULT_SESSIONS_LIMIT`, matching CLI `session list`) and always sent explicitly; daemon clamps `1..1000` (daemon default is 100 when the parameter is absent); invalid (e.g. `-1`) → 400 `invalid query`                                                                                                                                                                                      |
| `sessions.jobs(id)`             | `GET /api/sessions/{id}/jobs` | `id` encoded as one path segment; unknown session 404 `unknown session: <id>`                                                                                                                                                                                                                                                                                                                                     |
| `events.subscribe({ resume? })` | `GET /api/stream`             | `AsyncIterable<StreamEvent>`; `resume` fields `{ lastEventId?, sinceId?, sessionId?, sinceSeq? }`; a global cursor sends `since_id` + the `Last-Event-ID` header (the server prefers the header); `sessionId`+`sinceSeq` sends `session_id`/`since_seq`; a **bare `sinceSeq` throws `OirError(400,"invalid")` before the wire** with the daemon's 400 text; heartbeats dropped, truncated tail not flushed at EOF |
| `health()`                      | `GET /api/health`             | `{ status: "ok", version }`                                                                                                                                                                                                                                                                                                                                                                                       |
| `version()`                     | `GET /api/version`            | `{ version }`                                                                                                                                                                                                                                                                                                                                                                                                     |

### Error model

Every failure throws `OirError`: `status` (HTTP status, 0 for transport/local errors), `code` (`bad_request` 400 / `unauthorized` 401 / `not_found` 404 / `method_not_allowed` 405 / `server_error` ≥500 / `http_error` otherwise / `network`, `invalid` at status 0), `message` (includes the daemon `{"error":…}` text, shaped `"<code> (<status>): <text>"`), and the `unauthorized` getter. Token redaction: the configured token and any `Bearer <cred>` become `[redacted]` / `Bearer [redacted]`.

### wasm parsing

By default the committed `packages/sdk/wasm/oir_sdk_core.wasm` (149987 B raw / 66338 B gzip, built from `crates/oir-sdk`) parses SSE/JSON; any load failure falls back to the pure-TS parser with frame-identical output. `client.parserKind` / `await client.ready()` prove which parser is active (`"wasm"` | `"ts"`); rebuild with `cd packages/sdk && bun run build:wasm`. Under axum the SSE payload is byte-identical while framing changed to chunked + keep-alive (see the transport section above).

## Web panel: `oir ui`

A binary built with the `ui` feature (the `oir-ui-*` release assets, or `cargo build -p oir --features ui` from source) serves a browser panel on top of the read-only HTTP API above:

- Launch: run `oir ui`. It locates the current profile's config-directory `daemon.json`, auto-starts the daemon when it is not running (equivalent to `oir serve start`), then prints `http://127.0.0.1:<port>/#token=<token>` and opens it in the default browser. A plain binary built without the `ui` feature reports the missing feature on `oir ui` and exits 1.
- The page and its subresources are served by an unauthenticated static fallback (the root path `/` and the embedded static files), but every `/api/*` route still requires the bearer token. The token reaches the browser only via the `#token=` URL fragment, which the panel strips from the address bar after loading, so it never lands in server logs. Unknown paths (including unknown `/api/*`) return 404; there is no SPA fallback.
- You can also hand-fill instead of using the fragment: open `http://127.0.0.1:<port>/`, enter the daemon URL and token in the panel's Daemon connection form, and click "Add & connect daemon".
- The panel is read-only: session list, detail, and events all go through GET, live updates through the `/api/stream` SSE above, and there are no write operations. The HTTP plane binds `127.0.0.1` only and CORS allows loopback origins only; do not expose it to a LAN or the public internet.

For config directories and per-profile isolation see [Config location and schema](/docs/config-location/).
