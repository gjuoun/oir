---

title: 模型与 Provider
description: 显式 provider 与 model 配置、四个 api 值、凭据、effort/fast/prompt_cache 与重试策略。
order: 4
section: runtime
---

# 模型与 Provider

模型只从配置中选择：`config.json` 里用 `providers` 声明每家接入的 api、地址与凭据，用 `models` 把模型 id 绑定到 provider 并声明能力；推理强度、fast 模式与 prompt 缓存由配置键和 flags 控制。

## Provider 与模型配置

所有模型与接入配置都写在一个 `config.json` 里（见 [配置指南](/zh/docs/configuration/)）：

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

- `providers.<name>.api` 必填，只能是 `openai-compatible`、`anthropic`、`responses`、`gemini` 四个值之一，其他值报错并列出四个合法值。`base_url` 必填且非空；旧的顶层 `base_url` 键已删除，出现时报错并指向 provider 的 `base_url`。
- `models.<id>.provider` 必填，必须指向已定义的 provider，否则报错。模型解析顺序：配置的 `model` 或 `-m/--model` 选择一个已配置的模型 id → `models[id]` → 对应 provider 的 api、base_url、凭据与能力。未知模型报错并列出全部已配置的模型 id；两者都没设置时报 `no model configured` 并列出已配置 id，没有隐式默认模型。模型 id 本身不再按前缀猜测接入方式。
- 模型能力写在 `models.<id>` 里：`reasoning`（bool，默认 `true`）、`efforts`（字符串数组，默认空，表示接受配置的 effort）、`fast`（`"speed"` / `"service_tier"` / `"none"`，默认 `none`）、`fast_tier`（字符串，默认 `priority`，`service_tier` 时发送）。

四家 wire API 的行为：

| wire               | 说明                                                     |
| ------------------ | -------------------------------------------------------- |
| Anthropic Messages | 请求构建与 SSE 解析，API version `2026-10-21`。          |
| OpenAI Completions | OpenAI-compatible chat completions，finish reason 映射。 |
| OpenAI Responses   | stateless（`store=false`），按 `output_index` 重组 SSE。 |
| Gemini             | `generateContent`（`streamGenerateContent?alt=sse`）。   |

## 凭据

每个 provider 二选一提供凭据：

- `api_key`：密钥直接写在配置里。`config.json` 建议设为仅本人可读（`chmod 600`，代码不强制检查）。
- `api_key_env`：写环境变量名，运行时读取该变量的值。两个都写报配置错误；两个都不写在加载配置时报缺凭据；环境变量未设置或为空时，在发起该 provider 请求时报错且不发请求。

密钥值不写日志、不进错误信息。

## effort、fast 与 prompt_cache

- `effort`：`low` / `medium` / `high` / `xhigh` / `max`，由配置键 `effort` 或 `--effort` 设置；按所选模型在 `models` 里声明的能力下发（Anthropic `output_config`、Responses `reasoning.effort`、Completions `reasoning_effort`；模型 `reasoning` 为 `false` 时不发）。`efforts` 声明了接受列表时按列表钳制。
- `fast`：配置键 `fast` 或 `--fast`，再按模型能力的 `fast` 下发。Anthropic 的 `speed` 模型发 `speed: "fast"`；Responses 与 Completions 的 `service_tier` 模型发 `service_tier`（取 `fast_tier`，默认 `priority`）；`none` 模型不发任何 fast 字段。
- `prompt_cache`：`5m`（默认）/ `1h` / `off`。Anthropic 在 system 上放 `cache_control` ephemeral（`1h` 带 ttl 1h，`off` 不放）；Responses/Completions 发 `prompt_cache_key`（取 cache key 首行截 64 字符），`1h` 时同时发 `prompt_cache_retention=24h`。

## 重试与传输

- 流式请求最多 8 次尝试，指数退避从 1 s 起、封顶 60 s，`Retry-After` 封顶 300 s；仅在尚未输出任何 delta 时重试。
- 错误分类包含 retryable、overflow 与 cutoff；请求 overflow 会触发 Turn 的紧凑压缩重试。
- 请求单次连接超时 30 s、请求与空闲超时 120 s，支持取消。
