---

title: Models and providers
description: Explicit provider and model config, the four api values, credentials, model capability fields, effort/fast/prompt_cache and retry policy.
order: 4
section: runtime
---

# Models and providers

Models are selected only from config: in `config.json`, `providers` declares each endpoint's api, address and credential, and `models` binds model ids to providers with their capabilities; reasoning effort, fast mode and prompt caching are controlled by config keys and flags.

## Provider and model config

All model and endpoint config lives in one `config.json` file (see [Configuration guide](/docs/configuration/)):

```json
{
  "$schema": "https://oir.qqntt.com/schema/config.schema.json",
  "model": "group/flash",
  "providers": {
    "magpie": {
      "api": "openai-compatible",
      "base_url": "http://qinglong:3425/v1",
      "api_key": "sk-…"
    },
    "anthropic": {
      "api": "anthropic",
      "base_url": "https://api.anthropic.com/v1",
      "api_key_env": "ANTHROPIC_API_KEY"
    }
  },
  "models": {
    "group/flash": {
      "provider": "magpie",
      "name": "Flash",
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
    "deepseek/deepseek-v4.1-flash-fast": { "provider": "magpie" }
  }
}
```

- `providers.<name>.api` is required and must be one of `openai-compatible`, `anthropic`, `responses` or `gemini`; any other value errors and lists the four valid values. `base_url` is required and non-empty; the old top-level `base_url` key is removed and errors by pointing at a provider's `base_url`.
- `models.<id>.provider` is required and must name a defined provider, otherwise config loading fails. Resolution order: the configured `model` or `-m/--model` selects one configured model id → `models[id]` → that provider's api, base_url, credential and capabilities. An unknown model errors and lists every configured model id; with neither set, loading reports `no model configured` and lists the configured ids — there is no implicit default model. Model ids no longer guess their endpoint by prefix.
- Model capabilities live in `models.<id>`: `reasoning` (bool, default `true`), `efforts` (string array, default empty = accept the configured effort), `fast` (`"speed"` / `"service_tier"` / `"none"`, default `none`) and `fast_tier` (string, default `priority`, sent for `service_tier`); the remaining fields are covered in the next section.

## Model capability fields

The remaining `models.<id>` fields share pi's model field names, and each one changes runtime behavior:

| Field              | Default    | Runtime effect                                                                                                                                                                                                                                                                                                                                                              |
| ------------------ | ---------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `name`             | model id   | Display name; used as `result.model_name` in `--output-format json`, falling back to the model id when unset.                                                                                                                                                                                                                                                               |
| `contextWindow`    | `128000`   | Context window in tokens. With `maxTokens` it derives the compaction trigger (OIR-79): reserve `maxTokens` for the output, take 75% of what remains below a 512k window and 50% at or above it, floored at min(64k, 85% of the budget) and capped at 85% of the budget; the default model (128,000 / 16,384) compacts at 83,712. An unknown window (0) disables compaction. |
| `maxTokens`        | `16384`    | Output cap for this model in tokens. Used when the global `max_tokens` is `0` (unset); an explicit `max_tokens` still wins.                                                                                                                                                                                                                                                 |
| `input`            | `["text"]` | Accepted input modalities, `text` / `image`; informational metadata only: still parsed, no longer gating anything (images are sent to the model through the `read` tool).                                                                                                                                                                                                   |
| `cost`             | all `0`    | USD price per million tokens: `input` / `output` / `cacheRead` / `cacheWrite`. Usage (including cache tokens) is priced into the json result's `cost`.                                                                                                                                                                                                                      |
| `thinkingLevelMap` | empty      | Maps oir effort levels to the value actually sent to the provider; a string sends that value, `null` hides the level.                                                                                                                                                                                                                                                       |
| `compat`           | see below  | Wire compatibility switches; each affects only the request fields of its wire.                                                                                                                                                                                                                                                                                              |

- `cost` and the json result: the `--output-format json` result always carries `cost: {input, output, cacheRead, cacheWrite, total}` (USD, all `0` when `cost` is unconfigured); usage `input_tokens` excludes cache tokens, with cache reads and writes reported as `cache_read_tokens` / `cache_write_tokens`.
- `thinkingLevelMap`: when non-empty it takes precedence over `efforts` (`efforts` remains a compatibility fallback). `low` / `medium` / `high` default to identity-available, `xhigh` / `max` default to unsupported (selectable only when explicitly mapped to a string), and any `null` entry hides that level. An unavailable selection clamps down to the nearest available level, else the lowest available, else nothing is sent. `off` / `minimal` keys parse but do not participate in oir's five effort levels. Gemini uppercases the result when sending.
- The five `compat` switches: `maxTokensField` (`max_tokens` default / `max_completion_tokens`), `supportsDeveloperRole` (default `false`; when `true` the system message uses the `developer` role), `supportsReasoningEffort` (default `true`; when `false` no `reasoning_effort` is sent) and `supportsUsageInStreaming` (default `true`; when `false` no `stream_options` is sent) apply only to OpenAI Completions; `supportsStrictMode` (default `false`; when `true` tool items carry `strict: true`) applies only to OpenAI Responses. Unknown compat keys are ignored.

Behavior of the four wire APIs:

| wire               | Notes                                                         |
| ------------------ | ------------------------------------------------------------- |
| Anthropic Messages | Request building and SSE parsing, API version `2026-10-21`.   |
| OpenAI Completions | OpenAI-compatible chat completions, finish reason mapping.    |
| OpenAI Responses   | stateless (`store=false`), SSE reassembled by `output_index`. |
| Gemini             | `generateContent` (`streamGenerateContent?alt=sse`).          |

## Credentials

Each provider supplies its credential in exactly one of two ways:

- `api_key`: the secret written directly in config. Keep `config.json` owner-only readable (`chmod 600` is recommended; the code does not enforce it).
- `api_key_env`: names an environment variable read at request time. Setting both is a config error; setting neither fails config loading as a missing credential; an unset or empty variable fails the request for that provider before anything is sent.

Secret values are never logged and never placed in error messages.

## effort, fast and prompt_cache

- `effort`: `low` / `medium` / `high` / `xhigh` / `max`, set by the `effort` config key or `--effort`; sent according to the selected model's declared capabilities in `models` (Anthropic `output_config`, Responses `reasoning.effort`, Completions `reasoning_effort`; not sent when the model's `reasoning` is `false`). `thinkingLevelMap` takes precedence over `efforts`; a declared `efforts` list clamps the value.
- `fast`: config key `fast` or `--fast`, then sent per the model's `fast` capability. Anthropic `speed` models send `speed: "fast"`; Responses and Completions `service_tier` models send `service_tier` (from `fast_tier`, default `priority`); `none` models send no fast field.
- `prompt_cache`: `5m` (default) / `1h` / `off`. Anthropic puts a `cache_control` ephemeral on the system prompt (`1h` with ttl 1h, `off` sends none); Responses/Completions send `prompt_cache_key` (taking the first line of the cache key, truncated to 64 characters), and with `1h` also send `prompt_cache_retention=24h`.

## Retries and transport

- Streaming requests attempt at most 8 times, with exponential backoff starting at 1 s capped at 60 s and `Retry-After` capped at 300 s; they retry only while no delta has been emitted yet.
- Error classification covers retryable, overflow and cutoff; a request overflow triggers the Turn's condensed compaction retry.
- A request uses a 30 s connect timeout and a 120 s request/idle timeout, and is cancellable.
