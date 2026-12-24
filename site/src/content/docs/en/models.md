---

title: Models and providers
description: Explicit provider and model config, the four api values, credentials, effort/fast/prompt_cache and retry policy.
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
    "group/flash": { "provider": "magpie", "reasoning": true },
    "deepseek/deepseek-v4.1-flash-fast": { "provider": "magpie" }
  }
}
```

- `providers.<name>.api` is required and must be one of `openai-compatible`, `anthropic`, `responses` or `gemini`; any other value errors and lists the four valid values. `base_url` is required and non-empty; the old top-level `base_url` key is removed and errors by pointing at a provider's `base_url`.
- `models.<id>.provider` is required and must name a defined provider, otherwise config loading fails. Resolution order: the configured `model` or `-m/--model` selects one configured model id → `models[id]` → that provider's api, base_url, credential and capabilities. An unknown model errors and lists every configured model id; with neither set, loading reports `no model configured` and lists the configured ids — there is no implicit default model. Model ids no longer guess their endpoint by prefix.
- Model capabilities live in `models.<id>`: `reasoning` (bool, default `true`), `efforts` (string array, default empty = accept the configured effort), `fast` (`"speed"` / `"service_tier"` / `"none"`, default `none`) and `fast_tier` (string, default `priority`, sent for `service_tier`).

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

- `effort`: `low` / `medium` / `high` / `xhigh` / `max`, set by the `effort` config key or `--effort`; sent according to the selected model's declared capabilities in `models` (Anthropic `output_config`, Responses `reasoning.effort`, Completions `reasoning_effort`; not sent when the model's `reasoning` is `false`). A declared `efforts` list clamps the value.
- `fast`: config key `fast` or `--fast`, then sent per the model's `fast` capability. Anthropic `speed` models send `speed: "fast"`; Responses and Completions `service_tier` models send `service_tier` (from `fast_tier`, default `priority`); `none` models send no fast field.
- `prompt_cache`: `5m` (default) / `1h` / `off`. Anthropic puts a `cache_control` ephemeral on the system prompt (`1h` with ttl 1h, `off` sends none); Responses/Completions send `prompt_cache_key` (taking the first line of the cache key, truncated to 64 characters), and with `1h` also send `prompt_cache_retention=24h`.

## Retries and transport

- Streaming requests attempt at most 8 times, with exponential backoff starting at 1 s capped at 60 s and `Retry-After` capped at 300 s; they retry only while no delta has been emitted yet.
- Error classification covers retryable, overflow and cutoff; a request overflow triggers the Turn's condensed compaction retry.
- A request uses a 30 s connect timeout and a 120 s request/idle timeout, and is cancellable.
