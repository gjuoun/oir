---

title: Models and providers
description: Explicit provider and model config, the four api values, credentials, model capability fields, effort/fast and prompt cache, and retry policy.
order: 8
section: config
---

# Models and providers

Models are selected only from config: in `config.json`, `providers` declares each endpoint's api, address and credential, and `models` binds model ids to providers with their capabilities; reasoning effort and fast mode are controlled by config keys and flags, while prompt cache retention is resolved at runtime (an explicit option, or the `PI_CACHE_RETENTION=long` environment variable) and `prompt_cache_key` is controlled per model by `compat.promptCacheKeyMode`.

## Provider and model config

All model and endpoint config lives in one `config.json` (see [Config location and schema](/docs/config-location/) for location and schema, and the [Configuration guide](/docs/configuration/) for config keys):

```json
{
  "$schema": "https://oir.qqntt.com/schema/config.schema.json",
  "model": "gpt-5",
  "providers": {
    "openai": {
      "api": "openai-compatible",
      "base_url": "https://api.openai.com/v1",
      "api_key": "your-api-key-here"
    },
    "anthropic": {
      "api": "anthropic",
      "base_url": "https://api.anthropic.com/v1",
      "api_key_env": "ANTHROPIC_API_KEY"
    }
  },
  "models": {
    "gpt-5": {
      "provider": "openai",
      "name": "GPT-5",
      "reasoning": true,
      "efforts": ["low", "high"],
      "contextWindow": 200000,
      "maxTokens": 16384,
      "input": ["text", "image"],
      "cost": { "input": 2, "output": 6, "cacheRead": 0.25, "cacheWrite": 0 },
      "thinkingLevelMap": { "low": "low", "medium": "high", "high": null, "xhigh": "max" },
      "compat": {
        "maxTokensField": "max_completion_tokens",
        "supportsDeveloperRole": true,
        "supportsReasoningEffort": false,
        "supportsUsageInStreaming": false
      }
    },
    "claude-sonnet-4-5": { "provider": "anthropic" }
  }
}
```

- `providers.<name>.api` is required and must be one of `openai-compatible`, `anthropic`, `responses` or `gemini` (trimmed and lowercased while parsing); any other value errors and lists the four valid values. `base_url` is required and non-empty; the old top-level `base_url` key is removed and errors by pointing at a provider's `base_url`.
- `models.<id>.provider` is required and must name a defined provider after all layers merge, otherwise config loading fails. Resolution order: the configured `model` or `-m/--model` selects one configured model id → `models[id]` (capabilities) → that provider (`api`, `base_url` and credential). An unknown model errors and lists every configured model id; with neither set, session start reports `no model configured` and lists the configured ids (also saying when no models are configured); there is no implicit default model. Model ids no longer guess their endpoint by prefix.
- Model capabilities live in `models.<id>`: `reasoning` (bool, default `true`), `efforts` (string array, elements checked as strings only, default empty = accept the configured effort; falls back to `efforts[0]` if no entry is ≤ the target level), `fast` (`"speed"` / `"service_tier"` / `"none"`, default `none`) and `fast_tier` (string, default `priority`, sent for `service_tier`); the remaining fields are covered in the next section.

## Model capability fields

Each of the remaining `models.<id>` fields changes runtime behavior:

| Field              | Default    | Runtime effect                                                                                                                                                                                                                                                                                                                                                                                         |
| ------------------ | ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `name`             | model id   | Display name; both `--output-format json` and `stream-json` results carry `model` (the model id) and `model_name` (falling back to the model id when unset).                                                                                                                                                                                                                                           |
| `contextWindow`    | `128000`   | Context window in tokens (config must be a positive integer). With the effective output cap it derives the compaction trigger; formula and examples are in [How it works](/docs/architecture/); an internal window of 0 disables compaction.                                                                                                                                                           |
| `maxTokens`        | `16384`    | Output cap for this model in tokens (positive integer). Used when the global `max_tokens` is `0` (unset); an explicit `max_tokens` still wins.                                                                                                                                                                                                                                                         |
| `input`            | `["text"]` | Accepted input modalities, `text` / `image` (deduplicated while parsing; unknown values or an empty array error). `media_read` uses it as an image gate (overridable via `media_read.image`, else the session model): a model whose `input` lacks `image` errors with `model <id> does not accept image input`; `read` does not send images itself and errors on image files pointing at `media_read`. |
| `cost`             | all `0`    | USD price per million tokens: `input` / `output` / `cacheRead` / `cacheWrite`; usage is priced per field into the `json`/`stream-json` result's `cost`.                                                                                                                                                                                                                                                |
| `thinkingLevelMap` | empty      | Maps oir effort levels to the value actually sent to the provider; a string sends that value, `null` hides the level.                                                                                                                                                                                                                                                                                  |
| `compat`           | see below  | Wire compatibility switches; each affects only the request fields of its wire.                                                                                                                                                                                                                                                                                                                         |

- `cost` and the result JSON: both `--output-format json` and `stream-json` results always carry `cost: {input, output, cacheRead, cacheWrite, total}` (USD, all `0` when `cost` is unconfigured); usage `input_tokens` excludes cache tokens, with cache reads and writes reported as `cache_read_tokens` / `cache_write_tokens`.
- `thinkingLevelMap`: when non-empty it takes precedence over `efforts` (`efforts` remains a compatibility fallback). `low` / `medium` / `high` default to identity-available, `xhigh` / `max` default to unsupported (selectable only when explicitly mapped to a string), and any `null` entry hides that level. An unavailable selection clamps down to the nearest available level, else the lowest available, else nothing is sent. `off` / `minimal` keys parse but do not participate in oir's five effort levels. Gemini uppercases the result when sending.
- The nine `compat` switches: `maxTokensField` (`max_tokens` default / `max_completion_tokens`), `supportsDeveloperRole` (default `false`; when `true` the system message uses the `developer` role), `supportsReasoningEffort` (default `true`; when `false` no `reasoning_effort` is sent) and `supportsUsageInStreaming` (default `true`; when `false` no `stream_options` is sent) apply only to OpenAI Completions; `supportsStrictMode` (default `false`; emits `strict: true` when `true` and still explicitly emits `strict: false` when `false`) applies only to OpenAI Responses; `sendSessionAffinityHeaders` (default `false`), `sessionAffinityFormat` (default `"openai"`; also `"openai-nosession"` / `"openrouter"`), `promptCacheKeyMode` (default `"auto"`; also `"enabled"` / `"disabled"`) and `supportsLongCacheRetention` (bool, default `true`) control the session affinity headers, the body `prompt_cache_key` / `prompt_cache_retention` fields, and the Anthropic `cache_control` ttl (see "effort, fast and prompt cache" below). Invalid values are config errors naming `models.<id>.compat.<field>`; unknown compat keys are ignored.
- Session affinity header values are the full untruncated session id, sent only when the session id is non-empty and retention is not `none`. `sendSessionAffinityHeaders` gates Completions and Anthropic (nothing is sent when it is `false`); Responses has no boolean gate — `sendSessionAffinityHeaders` is ignored there and headers are sent whenever a session id exists (and retention is not `none`).

  | wire        | Gate                                                   | `openai`                                                  | `openai-nosession`                          | `openrouter`   |
  | ----------- | ------------------------------------------------------ | --------------------------------------------------------- | ------------------------------------------- | -------------- |
  | Completions | `sendSessionAffinityHeaders`                           | `session_id`, `x-client-request-id`, `x-session-affinity` | `x-client-request-id`, `x-session-affinity` | `x-session-id` |
  | Responses   | no boolean gate (`sendSessionAffinityHeaders` ignored) | `session-id` (hyphen), `x-client-request-id`              | `x-client-request-id`                       | `x-session-id` |
  | Anthropic   | `sendSessionAffinityHeaders`                           | `x-session-affinity`                                      | `x-session-affinity`                        | `x-session-id` |
  | Gemini      | —                                                      | none                                                      | none                                        | none           |

  When retention is `none` none of these are sent.

Behavior of the four wire APIs:

| wire               | Notes                                                                                                                                              |
| ------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| Anthropic Messages | Request building and SSE parsing, API version `2026-10-21`.                                                                                        |
| OpenAI Completions | OpenAI-compatible chat completions, finish reason mapping.                                                                                         |
| OpenAI Responses   | stateless (`store=false`), SSE reassembled by `output_index`.                                                                                      |
| Gemini             | `streamGenerateContent?alt=sse`; tool schemas recursively drop `$schema` / `$id` / `$comment` and `required` entries naming undeclared properties. |

When Gemini's `reasoning` is `true` it sends `thinkingConfig`: if both `efforts` and `thinkingLevelMap` are empty it sends `{includeThoughts: true, thinkingBudget: -1}`, otherwise `{includeThoughts: true, thinkingLevel: <resolved effort uppercased>}` (no `thinkingLevel` when the resolved effort is empty).

## Credentials

Each provider supplies its credential in exactly one of two ways:

- `api_key`: a string config value, resolved by the three forms in the [Configuration guide](/docs/configuration/) — a literal (the secret written directly in config; keep `config.json` owner-only readable, `chmod 600` recommended, not enforced), a `${NAME}` interpolation (for example `"${OPENAI_API_KEY}"`; an unset variable fails config loading), or a `!command`.
- `api_key_env`: the older spelling, naming an environment variable; equivalent to `api_key: "${VAR}"`, and the interpolation spelling is preferred. Setting both is a config error; setting neither fails config loading as a missing credential; an unset or empty variable fails config loading.

Secret values are never logged and never placed in error messages.

## effort, fast and prompt cache

- `effort`: `low` / `medium` / `high` / `xhigh` / `max`, set by the `effort` config key or `--effort`; sent according to the selected model's declared capabilities in `models` (Anthropic `output_config`, Responses `reasoning.effort`, Completions `reasoning_effort`; not sent when the model's `reasoning` is `false`). `thinkingLevelMap` takes precedence over `efforts`; a declared `efforts` list clamps the value; see above for Gemini's `thinkingConfig`.
- `fast`: config key `fast` or `--fast`, then sent per the model's `fast` capability. Anthropic `speed` models send `speed: "fast"`; Responses and Completions `service_tier` models send `service_tier` (from `fast_tier`, default `priority`); `none` models send no fast field.
- `prompt cache`: retention is resolved at runtime; there is no retention config key and no global `prompt_cache` config key (a `prompt_cache` key in `config.json` is a config error naming `prompt_cache`; see [Configuration guide](/docs/configuration/) for the migration). Resolution order: explicit option → the `PI_CACHE_RETENTION=long` environment variable → `short` (default); `none` comes only from an explicit option — compaction's Condensed form uses `none`, while Cached keeps the session retention. The cache key is the session id: in request bodies it is clamped to the first line of the session id, truncated to 64 bytes on a UTF-8 char boundary; headers carry the full untruncated session id. Gemini ignores all cache fields and `fast`.
  - Completions body: send `prompt_cache_key` when retention is not `none` and the session id is non-empty and (`compat.promptCacheKeyMode` is `"enabled"`, or it is `"auto"` and (the provider `base_url` contains `api.openai.com`, or retention is `long` and `compat.supportsLongCacheRetention` is true)); send `prompt_cache_retention: "24h"` when retention is `long` and `supportsLongCacheRetention` is true (independent of `promptCacheKeyMode`, including `"disabled"`).
  - Responses body: send `prompt_cache_key` when retention is not `none` and the session id is non-empty and `compat.promptCacheKeyMode` is not `"disabled"` (`"auto"` behaves like `"enabled"`); send `prompt_cache_retention: "24h"` when retention is `long` and `compat.supportsLongCacheRetention` is true.
  - Anthropic: when retention is not `none`, put `cache_control` `{"type":"ephemeral"}` (plus `"ttl":"1h"` when retention is `long` and `compat.supportsLongCacheRetention` is true) in exactly three places: the system prompt block, the last tool definition, and the last block of the last message (role user/system; block types text/image/tool_result); no top-level body `cache_control` is written. When retention is `none` no markers are sent and the system prompt is a plain string.

## Retries and transport

- Streaming requests attempt at most 8 times, with exponential backoff starting at 1 s capped at 60 s; HTTP 408 / 429 / 5xx are retryable, preferring `Retry-After-Ms` over `Retry-After` (capped at 300 s); they retry only while no delta has been emitted yet.
- Error classification covers retryable, overflow (matching `context` + `length`/`token`, or wire `context` errors) and cutoff (premature SSE end sets `StreamResult.cutoff`; output `stop_reason: "max_tokens"` cutoffs are handled by the Turn up to 3 consecutive times); the step loop triggers condensed compaction retry (at most 2 times) on `Err(overflow)`, while compaction fallback checks both result and error overflow.
- A request uses a 30 s connect timeout and a 120 s per-read/write idle timeout (not a whole-request deadline), and is cancellable. The `tls` Cargo feature (`rustls` + `ring` + `webpki-roots`) is enabled by default; builds compiled without `tls` only support plain `http://` for model requests and error on `https://`.
