---

title: Models and providers
description: catalog model-id resolution, the four wire APIs, credential lookup, effort/fast/prompt_cache and retry policy.
order: 4
section: runtime
---

<!-- sources: docs/architecture.md crates/oir/src/kernel/catalog.rs crates/oir/src/kernel/secrets.rs crates/oir/src/kernel/wire/mod.rs crates/oir/src/kernel/llm/retry.rs crates/oir/src/kernel/llm/stream.rs crates/oir/src/kernel/llm/mod.rs crates/oir/src/kernel/transport/post.rs crates/oir/src/kernel/config/types.rs crates/oir/src/kernel/config/apply.rs crates/oir/src/client/cli/args.rs docs/features/areas/ext.ts docs/features/areas/config.ts -->

# Models and providers

The model id decides which wire API is used; credentials are looked up by secret name; reasoning effort, fast mode and prompt caching are controlled by config keys and flags.

## Model ids and wire APIs

`resolve` in `crates/oir/src/kernel/catalog.rs` maps a model id to a `ModelSpec` (wire API, base_url, secret_name and capability caps), matching rules in this order:

| Model id rule                                                          | Wire API           | base_url                                           | secret      |
| ---------------------------------------------------------------------- | ------------------ | -------------------------------------------------- | ----------- |
| `claude-` prefix                                                       | Anthropic Messages | `https://api.anthropic.com/v1`                     | `anthropic` |
| ids containing a slash (e.g. `group/flash`, `deepseek/deepseek-flash`) | OpenAI Completions | `http://qinglong:3425/v1`                          | `magpie`    |
| `gpt-`, `o1`, `o3`, `o4`, `codex` prefix                               | OpenAI Responses   | `https://api.openai.com/v1`                        | `openai`    |
| `gemini-` prefix                                                       | Gemini             | `https://generativelanguage.googleapis.com/v1beta` | `gemini`    |

The slash rule (magpie) is checked before the `gpt-` / `gemini-` prefix checks, so `devin/gpt-*` and `google/models/gemini-*` still go through magpie Completions. Unknown models return `unknown model: <id>`. The default model is `group/flash`; `-m/--model`, `OIR_MODEL` and the `model` config key can override it.

The single entry point for the four wire adapters is `crates/oir/src/kernel/wire/mod.rs` (`select` picks by `ModelSpec.wire`):

| wire               | Implementation directory                 | Notes                                                         |
| ------------------ | ---------------------------------------- | ------------------------------------------------------------- |
| Anthropic Messages | `crates/oir/src/kernel/wire/anthropic`   | Request building and SSE parsing, API version `2026-10-21`.   |
| OpenAI Completions | `crates/oir/src/kernel/wire/completions` | OpenAI-compatible chat completions, finish reason mapping.    |
| OpenAI Responses   | `crates/oir/src/kernel/wire/responses`   | stateless (`store=false`), SSE reassembled by `output_index`. |
| Gemini             | `crates/oir/src/kernel/wire/gemini`      | `generateContent` (`streamGenerateContent?alt=sse`).          |

## Credential lookup

`get(name)` in `crates/oir/src/kernel/secrets.rs` looks up by secret name (`anthropic` / `magpie` / `openai` / `gemini`):

1. On macOS it checks the keychain first: `security find-generic-password -s oi -a <name> -w` (the service is always `oi`).
2. On a miss it reads the 0600 `secrets.json` fallback file; paths in order are `$OIR_CONFIG_DIR/secrets.json` → `$XDG_DATA_HOME/oir/secrets.json` → `$HOME/.local/share/oir/secrets.json`.

Secret values are never logged and never placed in error messages.

## effort, fast and prompt_cache

- `effort`: `low` / `medium` / `high` / `xhigh` / `max`, set by the `effort` config key or `--effort`; sent according to model caps (Anthropic `output_config`, Responses `reasoning.effort`, Completions `reasoning_effort`; not sent when the model has no reasoning cap). Gemini 3 accepts `low` / `medium` / `high`.
- `fast`: config key `fast` or `--fast`. Anthropic sends `speed: "fast"`; Responses and Completions send `service_tier` (default `priority`); magpie and Gemini caps do not support fast, so the field is not sent.
- `prompt_cache`: `5m` (default) / `1h` / `off`. Anthropic puts a `cache_control` ephemeral on the system prompt (`1h` with ttl 1h, `off` sends none); Responses/Completions send `prompt_cache_key` (taking the first line of the cache key, truncated to 64 characters), and with `1h` also send `prompt_cache_retention=24h`.

## Retries and transport

- `RetryPolicy` in `crates/oir/src/kernel/llm/retry.rs`: at most 8 attempts, exponential backoff starting at 1 s capped at 60 s, `Retry-After` capped at 300 s; retries only while no delta has been emitted yet.
- Error classification covers retryable, overflow and cutoff (`crates/oir/src/kernel/llm/mod.rs`); a request overflow triggers the Turn's Condensed compaction retry.
- `stream_with` in `crates/oir/src/kernel/llm/stream.rs` resolves model and credentials, builds the request per wire and drives the transport; `crates/oir/src/kernel/transport/post.rs` uses a 30 s connect timeout and a 120 s request/idle timeout, and is cancellable.
