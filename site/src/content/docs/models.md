---

title: 模型与 Provider
description: 显式 provider 与 model 配置、四个 api 值、凭据、模型能力字段、effort/fast/prompt_cache 与重试策略。
order: 4
section: runtime
---

# 模型与 Provider

模型只从配置中选择：`config.json` 里用 `providers` 声明每家接入的 api、地址与凭据，用 `models` 把模型 id 绑定到 provider 并声明能力；推理强度、fast 模式与 prompt 缓存由配置键和 flags 控制。

## Provider 与模型配置

所有模型与接入配置都写在一个 `config.json` 里（配置位置与 schema 见 [配置目录与 Schema](/zh/docs/config-location/)，各配置键见 [配置指南](/zh/docs/configuration/)）：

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

- `providers.<name>.api` 必填，只能是 `openai-compatible`、`anthropic`、`responses`、`gemini` 四个值之一（解析时去空白并转小写），其他值报错并列出四个合法值。`base_url` 必填且非空；旧的顶层 `base_url` 键已删除，出现时报错并指向 provider 的 `base_url`。
- `models.<id>.provider` 必填，合并所有层后必须指向已定义的 provider，否则报错。模型解析顺序：配置的 `model` 或 `-m/--model` 选择一个已配置的模型 id → `models[id]`（提供能力字段）→ 对应 provider（提供 `api`、`base_url` 与凭据）。未知模型报错并列出全部已配置的模型 id；两者都没设置时，会话启动报 `no model configured` 并列出已配置 id（若没有已配置模型也会说明）；没有隐式默认模型。模型 id 本身不再按前缀猜测接入方式。
- 模型能力写在 `models.<id>` 里：`reasoning`（bool，默认 `true`）、`efforts`（字符串数组，仅校验为字符串，默认空，表示接受配置的 effort；若无元素 ≤ 目标档位则回退 `efforts[0]`）、`fast`（`"speed"` / `"service_tier"` / `"none"`，默认 `none`）、`fast_tier`（字符串，默认 `priority`，`service_tier` 时发送）；其余字段见下一节。

## 模型能力字段

`models.<id>` 的其余字段与 pi 的模型字段同名，每个字段都会影响运行行为：

| 字段               | 默认       | 运行时效果                                                                                                                                                                                                                                                                                        |
| ------------------ | ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `name`             | 模型 id    | 显示名；`--output-format json` 与 `stream-json` 的 result 同时带 `model`（模型 id）与 `model_name`（未配置时回退模型 id）。                                                                                                                                                                       |
| `contextWindow`    | `128000`   | 上下文窗口（tokens，配置必须为正整数）。与生效输出上限一起推导压缩阈值（OIR-79），公式与样例见 [会话与事件存储](/zh/docs/sessions/)；内部窗口为 0 时不压缩。                                                                                                                                      |
| `maxTokens`        | `16384`    | 该模型的输出上限（tokens，正整数）。全局 `max_tokens` 为 `0`（未设）时使用它；显式 `max_tokens` 仍优先。                                                                                                                                                                                          |
| `input`            | `["text"]` | 模型输入能力，取值 `text` / `image`（解析时去重，拒绝未知值或空数组）。`media_read` 用它做图片门（可由 `media_read.image` 指定专用模型，否则用会话模型）：所选模型 `input` 不含 `image` 时报 `model <id> does not accept image input`；`read` 不直接发图片，读图片文件会报错并指向 `media_read`。 |
| `cost`             | 全 `0`     | 每百万 token 的美元单价：`input` / `output` / `cacheRead` / `cacheWrite`；按 usage 分项计价并写入 `json`/`stream-json` result 的 `cost`。                                                                                                                                                         |
| `thinkingLevelMap` | 空         | 把 oir 的 effort 档映射成 provider 实际发送的值；字符串 = 发送该值，`null` = 隐藏该档。                                                                                                                                                                                                           |
| `compat`           | 见下       | wire 兼容开关，只影响对应 wire 的请求字段。                                                                                                                                                                                                                                                       |

- `cost` 与 result JSON：`--output-format json` 与 `stream-json` 的 result 始终带 `cost: {input, output, cacheRead, cacheWrite, total}`（USD，未配置 `cost` 时全为 `0`）；usage 里的 `input_tokens` 不含缓存 token，缓存读写分别记在 `cache_read_tokens` / `cache_write_tokens`。
- `thinkingLevelMap`：非空时优先于 `efforts`（`efforts` 仅作兼容回退）。`low` / `medium` / `high` 缺省视为恒等可用，`xhigh` / `max` 缺省视为不支持（只有显式映射为字符串才可选），任一档为 `null` 即隐藏。所选 effort 不可用时向下取最近可用档，没有更小档则取最小可用档，全部隐藏则不发送。`off` / `minimal` 键可解析但不参与 oir 的五个 effort 档。Gemini 发送时把结果转为大写。
- `compat` 六个开关：`maxTokensField`（`max_tokens` 默认 / `max_completion_tokens`）、`supportsDeveloperRole`（默认 `false`，为 `true` 时 system 消息用 `developer` 角色）、`supportsReasoningEffort`（默认 `true`，为 `false` 时不发 `reasoning_effort`）、`supportsUsageInStreaming`（默认 `true`，为 `false` 时不发 `stream_options`）只作用于 OpenAI Completions；`supportsStrictMode`（默认 `false`，为 `true` 时发 `strict: true`、为 `false` 时仍显式发 `strict: false`）只作用于 OpenAI Responses；`sendSessionAffinityHeaders`（默认 `false`，为 `true` 且有 session id 时按 wire 追加 session affinity header，值为完整 session id 不截断：Completions 发 `session_id` / `x-client-request-id` / `x-session-affinity`，Anthropic 发 `x-session-affinity`，Responses 发 `session-id` / `x-client-request-id`，Gemini 不发；body 的 `prompt_cache_key` 不变）。未知 compat 键忽略。

四家 wire API 的行为：

| wire               | 说明                                                                                                                    |
| ------------------ | ----------------------------------------------------------------------------------------------------------------------- |
| Anthropic Messages | 请求构建与 SSE 解析，API version `2026-10-21`。                                                                         |
| OpenAI Completions | OpenAI-compatible chat completions，finish reason 映射。                                                                |
| OpenAI Responses   | stateless（`store=false`），按 `output_index` 重组 SSE。                                                                |
| Gemini             | `streamGenerateContent?alt=sse`；工具 schema 递归去掉 `$schema` / `$id` / `$comment` 与指向未声明属性的 `required` 项。 |

Gemini 的 `reasoning` 为 `true` 时发送 `thinkingConfig`：`efforts` 与 `thinkingLevelMap` 都为空时发 `{includeThoughts: true, thinkingBudget: -1}`，否则发 `{includeThoughts: true, thinkingLevel: <解析后的 effort 大写>}`（解析结果为空时不写 `thinkingLevel`）。

## 凭据

每个 provider 二选一提供凭据：

- `api_key`：密钥直接写在配置里。`config.json` 建议设为仅本人可读（`chmod 600`，代码不强制检查）。
- `api_key_env`：写环境变量名，运行时读取该变量的值。两个都写报配置错误；两个都不写在加载配置时报缺凭据；环境变量未设置或为空时，在发起该 provider 请求时报错且不发请求。

密钥值不写日志、不进错误信息。

## effort、fast 与 prompt_cache

- `effort`：`low` / `medium` / `high` / `xhigh` / `max`，由配置键 `effort` 或 `--effort` 设置；按所选模型在 `models` 里声明的能力下发（Anthropic `output_config`、Responses `reasoning.effort`、Completions `reasoning_effort`；模型 `reasoning` 为 `false` 时不发）。`thinkingLevelMap` 优先于 `efforts`；`efforts` 声明了接受列表时按列表钳制；Gemini 的 `thinkingConfig` 见上。
- `fast`：配置键 `fast` 或 `--fast`，再按模型能力的 `fast` 下发。Anthropic 的 `speed` 模型发 `speed: "fast"`；Responses 与 Completions 的 `service_tier` 模型发 `service_tier`（取 `fast_tier`，默认 `priority`）；`none` 模型不发任何 fast 字段。
- `prompt_cache`：`5m`（默认）/ `1h` / `off`。Anthropic 仅在 `system` 非空时同时在 system text block 与请求顶层 body 放 `cache_control` ephemeral（`1h` 带 ttl 1h，`off` 不放且 system 为普通字符串；`system` 为空时不写顶层 `cache_control`）；Responses/Completions 发 `prompt_cache_key`（取 cache key 首行截 64 字节，按 UTF-8 字符边界），`1h` 时同时发 `prompt_cache_retention: "24h"`；cache key 就是会话 id。Gemini 忽略 `prompt_cache` 与 `fast`。

## 重试与传输

- 流式请求最多 8 次尝试，指数退避从 1 s 起、封顶 60 s，HTTP 408 / 429 / 5xx 视为可重试；优先解析 `Retry-After-Ms`，其次 `Retry-After`（封顶 300 s）；仅在尚未输出任何 delta 时重试。
- 错误分类包含 retryable、overflow（匹配 `context` + `length`/`token` 或 wire 侧 `context` 错误）与 cutoff（SSE 流提前结束记在 `StreamResult.cutoff`，输出达上限 `stop_reason: "max_tokens"` 由 Turn 连续处理最多 3 次）；步骤循环在 `Err(overflow)` 时触发精简式压缩重试（最多 2 次），摘要回退则同时检查结果与错误 overflow。
- 请求单次连接超时 30 s、请求与空闲超时 120 s，支持取消。`tls`（`rustls` + `ring` + `webpki-roots`）在默认 Cargo feature 中开启；关闭 `tls` 编译时，仅模型侧明文 `http://` 可用，`https://` 报错。
