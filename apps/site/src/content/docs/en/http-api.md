---

title: HTTP and SSE read-only API
description: "The daemon loopback read-only HTTP+SSE API: routes, bearer token, daemon.json discovery, SSE resume and heartbeat."
order: 14
section: internals
---

# HTTP and SSE read-only API

Besides the local socket, the daemon serves a read-only HTTP+SSE observation API on `127.0.0.1`: the port is assigned by the OS (bind `127.0.0.1:0`), every route accepts only `GET`, there are no writes and no TLS — it exists so local programs (scripts, status pages, embedded UIs) can read sessions and events. For the daemon lifecycle see Daemon mode in the [CLI reference](/docs/cli/); for the overall structure see [How it works](/docs/architecture/).

## Discovering the daemon: daemon.json

On startup the daemon writes its entry points to two files; clients read the port and token from them and then call the API:

- The global registry `~/.oir/daemon.json` (`$HOME/.oir/daemon.json`): the discovery entry point for every daemon on the machine, with fields `pid`, `port` (the HTTP port, `0` when the HTTP plane failed to bind), `token` (empty when the HTTP plane is down), `socket` (the Unix socket path, or the named-pipe name on Windows), `version`, and `started_at` (start time in Unix seconds). When several profiles each run a daemon, this file holds the **most recent starter's** entry; a daemon removes the file on exit only when the recorded pid is its own, so an older daemon never deletes a newer one's entry. The file is written atomically with mode `0600` (temp file plus rename).
- The per-config-directory `daemon.json` (`~/.oir/profile/<profile>/daemon.json`): fields `addr` (`127.0.0.1:<port>`), `port`, `token`, and `pid`, removed on graceful stop. It describes only the daemon for that config directory.

Example (global registry; values are whatever the local daemon wrote):

```text
{"pid":12345,"port":54321,"token":"…","socket":"~/.oir/profile/default/daemon.sock","version":"0.0.16","started_at":1767000000}
```

## Authentication: bearer token

Except for preflight, every route requires an `Authorization: Bearer <token>` header; a missing or wrong token returns `401` with `WWW-Authenticate: Bearer`. The token comes from the `OIR_API_TOKEN` environment variable when it is non-empty; otherwise the daemon generates a random one at each startup. Cross-origin browser access is allowed only from loopback origins (`localhost` / `127.0.0.1` / `::1`), and `OPTIONS` preflight needs no token.

```bash
# Read the token from the global registry (jq in this example; any parse of the fields above works)
TOKEN=$(jq -r .token ~/.oir/daemon.json)
PORT=$(jq -r .port ~/.oir/daemon.json)

# No token: 401
curl -i "http://127.0.0.1:$PORT/api/sessions"

# With token: 200, sessions JSON
curl -s -H "Authorization: Bearer $TOKEN" "http://127.0.0.1:$PORT/api/sessions"
```

## Routes

- `GET /api/sessions?limit=<n>`: session summaries as a `sessions` array plus `count`. `limit` defaults to `100` and is clamped to `1`–`1000`.
- `GET /api/sessions/{id}`: one session summary; an unknown id returns `404`.
- `GET /api/sessions/{id}/events?since_seq=<seq>&limit=<n>`: one page of a session's events (ascending per-session `seq`, `seq > since_seq`), returning `session_id`, `since_seq`, `events`, `next_since_seq`, and `has_more`; `limit` defaults to `100` and clamps to `1`–`1000`; an unknown session returns `404` (not an empty page).
- `GET /api/sessions/{id}/jobs`: the job tree rooted at that session, returning `root_session`, `root`, `sessions`, `jobs`, and `tree`; an unknown session returns `404`.
- `GET /api/stream`: the global SSE event stream (see below).

Error responses are uniformly a JSON object `{"error": "<message>"}`, for example an unknown session:

```http
HTTP/1.1 404 Not Found
content-type: application/json

{"error":"unknown session: s_nope"}
```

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

## Web panel: `oir ui`

A binary built with the `ui` feature (the `oir-ui-*` release assets, or `cargo build -p oir --features ui` from source) serves a browser panel on top of the read-only HTTP API above:

- Launch: run `oir ui`. It locates the current profile's config-directory `daemon.json`, auto-starts the daemon when it is not running (equivalent to `oir serve start`), then prints `http://127.0.0.1:<port>/#token=<token>` and opens it in the default browser. A plain binary built without the `ui` feature reports the missing feature on `oir ui` and exits 1.
- The page and its subresources are served by an unauthenticated static fallback (the root path `/` and the embedded static files), but every `/api/*` route still requires the bearer token. The token reaches the browser only via the `#token=` URL fragment, which the panel strips from the address bar after loading, so it never lands in server logs. Unknown paths (including unknown `/api/*`) return 404; there is no SPA fallback.
- You can also hand-fill instead of using the fragment: open `http://127.0.0.1:<port>/`, enter the daemon URL and token in the panel's Daemon connection form, and click "Add & connect daemon".
- The panel is read-only: session list, detail, and events all go through GET, live updates through the `/api/stream` SSE above, and there are no write operations. The HTTP plane binds `127.0.0.1` only and CORS allows loopback origins only; do not expose it to a LAN or the public internet.

For config directories and per-profile isolation see [Config location and schema](/docs/config-location/).
