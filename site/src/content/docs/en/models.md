---

title: Models and providers
description: Model-id resolution, the four wire APIs, credential lookup, effort/fast/prompt_cache and retry policy.
order: 4
section: runtime
---

# Models and providers

The model id decides which wire API is used; credentials are looked up by secret name; reasoning effort, fast mode and prompt caching are controlled by config keys and flags.

## Model ids and wire APIs

A model id is matched to a wire API, base_url, secret and capabilities in this order:

| Model id rule                                                          | Wire API           | base_url                                           | secret      |
| ---------------------------------------------------------------------- | ------------------ | -------------------------------------------------- | ----------- |
| `claude-` prefix                                                       | Anthropic Messages | `https://api.anthropic.com/v1`                     | `anthropic` |
| ids containing a slash (e.g. `group/flash`, `deepseek/deepseek-flash`) | OpenAI Completions | `http://qinglong:3425/v1`                          | `magpie`    |
| `gpt-`, `o1`, `o3`, `o4`, `codex` prefix                               | OpenAI Responses   | `https://api.openai.com/v1`                        | `openai`    |
| `gemini-` prefix                                                       | Gemini             | `https://generativelanguage.googleapis.com/v1beta` | `gemini`    |

The slash rule (magpie) is checked before the `gpt-` / `gemini-` prefix checks, so `devin/gpt-*` and `google/models/gemini-*` still go through magpie Completions. Unknown models return `unknown model: <id>`. The default model is `group/flash`; `-m/--model`, `OIR_MODEL` and the `model` config key can override it.

Behavior of the four wire APIs:

| wire               | Notes                                                         |
| ------------------ | ------------------------------------------------------------- |
| Anthropic Messages | Request building and SSE parsing, API version `2026-10-21`.   |
| OpenAI Completions | OpenAI-compatible chat completions, finish reason mapping.    |
| OpenAI Responses   | stateless (`store=false`), SSE reassembled by `output_index`. |
| Gemini             | `generateContent` (`streamGenerateContent?alt=sse`).          |

## Credential lookup

Credentials are looked up by secret name (`anthropic` / `magpie` / `openai` / `gemini`):

1. On macOS it checks the keychain first: `security find-generic-password -s oi -a <name> -w` (the service is always `oi`).
2. On a miss it reads the 0600 `secrets.json` fallback file; paths in order are `$OIR_CONFIG_DIR/secrets.json` → `$XDG_DATA_HOME/oir/secrets.json` → `$HOME/.local/share/oir/secrets.json`.

Secret values are never logged and never placed in error messages.

## effort, fast and prompt_cache

- `effort`: `low` / `medium` / `high` / `xhigh` / `max`, set by the `effort` config key or `--effort`; sent according to model capabilities (Anthropic `output_config`, Responses `reasoning.effort`, Completions `reasoning_effort`; not sent when the model has no reasoning capability). Gemini 3 accepts `low` / `medium` / `high`.
- `fast`: config key `fast` or `--fast`. Anthropic sends `speed: "fast"`; Responses and Completions send `service_tier` (default `priority`); magpie and Gemini do not support fast, so the field is not sent.
- `prompt_cache`: `5m` (default) / `1h` / `off`. Anthropic puts a `cache_control` ephemeral on the system prompt (`1h` with ttl 1h, `off` sends none); Responses/Completions send `prompt_cache_key` (taking the first line of the cache key, truncated to 64 characters), and with `1h` also send `prompt_cache_retention=24h`.

## Retries and transport

- Streaming requests attempt at most 8 times, with exponential backoff starting at 1 s capped at 60 s and `Retry-After` capped at 300 s; they retry only while no delta has been emitted yet.
- Error classification covers retryable, overflow and cutoff; a request overflow triggers the Turn's condensed compaction retry.
- A request uses a 30 s connect timeout and a 120 s request/idle timeout, and is cancellable.
