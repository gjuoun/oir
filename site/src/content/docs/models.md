---

title: 模型与 Provider
description: catalog 模型 id 识别、四家 wire API、凭据查找、effort/fast/prompt_cache 与重试策略。
order: 4
section: runtime
---

<!-- sources: docs/architecture.md crates/oir/src/kernel/catalog.rs crates/oir/src/kernel/secrets.rs crates/oir/src/kernel/wire/mod.rs crates/oir/src/kernel/llm/retry.rs crates/oir/src/kernel/llm/stream.rs crates/oir/src/kernel/llm/mod.rs crates/oir/src/kernel/transport/post.rs crates/oir/src/kernel/config/types.rs crates/oir/src/kernel/config/apply.rs crates/oir/src/client/cli/args.rs docs/features/areas/ext.ts docs/features/areas/config.ts -->

# 模型与 Provider

模型 id 决定用哪家 wire API；凭据按 secret name 查找；推理强度、fast 模式与 prompt 缓存由配置键和 flags 控制。

## 模型 id 与 wire API

`crates/oir/src/kernel/catalog.rs` 的 `resolve` 把模型 id 映射到 `ModelSpec`（wire API、base_url、secret_name 与能力 caps），规则按以下顺序匹配：

| 模型 id 规则                                               | wire API           | base_url                                           | secret      |
| ---------------------------------------------------------- | ------------------ | -------------------------------------------------- | ----------- |
| `claude-` 前缀                                             | Anthropic Messages | `https://api.anthropic.com/v1`                     | `anthropic` |
| 含斜杠的 id（如 `group/flash`、`deepseek/deepseek-flash`） | OpenAI Completions | `http://qinglong:3425/v1`                          | `magpie`    |
| `gpt-`、`o1`、`o3`、`o4`、`codex` 前缀                     | OpenAI Responses   | `https://api.openai.com/v1`                        | `openai`    |
| `gemini-` 前缀                                             | Gemini             | `https://generativelanguage.googleapis.com/v1beta` | `gemini`    |

含斜杠的 magpie 规则先于 `gpt-` / `gemini-` 前缀检查，所以 `devin/gpt-*`、`google/models/gemini-*` 仍走 magpie Completions。未知模型返回 `unknown model: <id>`。默认模型是 `group/flash`；`-m/--model`、`OIR_MODEL` 与 `model` 配置键可覆盖。

四家 wire adapter 的统一入口在 `crates/oir/src/kernel/wire/mod.rs`（`select` 按 `ModelSpec.wire` 选择）：

| wire               | 实现目录                                 | 说明                                                     |
| ------------------ | ---------------------------------------- | -------------------------------------------------------- |
| Anthropic Messages | `crates/oir/src/kernel/wire/anthropic`   | 请求构建与 SSE 解析，API version `2026-10-21`。          |
| OpenAI Completions | `crates/oir/src/kernel/wire/completions` | OpenAI-compatible chat completions，finish reason 映射。 |
| OpenAI Responses   | `crates/oir/src/kernel/wire/responses`   | stateless（`store=false`），按 `output_index` 重组 SSE。 |
| Gemini             | `crates/oir/src/kernel/wire/gemini`      | `generateContent`（`streamGenerateContent?alt=sse`）。   |

## 凭据查找

`crates/oir/src/kernel/secrets.rs` 的 `get(name)` 按 secret name（`anthropic` / `magpie` / `openai` / `gemini`）查找：

1. macOS 先查 keychain：`security find-generic-password -s oi -a <name> -w`（service 固定为 `oi`）。
2. 未命中则读取 0600 的 `secrets.json` 回退文件；路径依次为 `$OIR_CONFIG_DIR/secrets.json` → `$XDG_DATA_HOME/oir/secrets.json` → `$HOME/.local/share/oir/secrets.json`。

密钥值不写日志、不进错误信息。

## effort、fast 与 prompt_cache

- `effort`：`low` / `medium` / `high` / `xhigh` / `max`，由配置键 `effort` 或 `--effort` 设置；按模型 caps 下发（Anthropic `output_config`、Responses `reasoning.effort`、Completions `reasoning_effort`；模型无 reasoning cap 时不发）。Gemini 3 接受 `low` / `medium` / `high`。
- `fast`：配置键 `fast` 或 `--fast`。Anthropic 发 `speed: "fast"`；Responses 与 Completions 发 `service_tier`（默认 `priority`）；magpie 与 Gemini 的 caps 不支持 fast，不发该字段。
- `prompt_cache`：`5m`（默认）/ `1h` / `off`。Anthropic 在 system 上放 `cache_control` ephemeral（`1h` 带 ttl 1h，`off` 不放）；Responses/Completions 发 `prompt_cache_key`（取 cache key 首行截 64 字符），`1h` 时同时发 `prompt_cache_retention=24h`。

## 重试与传输

- `crates/oir/src/kernel/llm/retry.rs` 的 `RetryPolicy`：最多 8 次尝试，指数退避从 1 s 起、封顶 60 s，`Retry-After` 封顶 300 s；仅在尚未输出任何 delta 时重试。
- 错误分类包含 retryable、overflow 与 cutoff（`crates/oir/src/kernel/llm/mod.rs`）；请求 overflow 会触发 Turn 的 Condensed 压缩重试。
- `crates/oir/src/kernel/llm/stream.rs` 的 `stream_with` 解析模型与凭据、按 wire 构建请求并驱动 transport；`crates/oir/src/kernel/transport/post.rs` 连接超时 30 s、请求与空闲超时 120 s，可取消。
