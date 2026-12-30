---

title: 模型与 Provider
description: 显式 provider 与 model 配置、四个 api 值、凭据、模型能力字段、effort/fast 与 prompt cache 及重试策略。
order: 8
section: config
---

# 模型与 Provider

模型只从配置中选择：`config.json` 里用 `providers` 声明每家接入的 api、地址与凭据，用 `models` 把模型 id 绑定到 provider 并声明能力；推理强度与 fast 模式由配置键和 flags 控制，prompt cache 的保留（retention）是运行时解析（显式选项，或环境变量 `PI_CACHE_RETENTION=long`），`prompt_cache_key` 由模型级 `compat.promptCacheKeyMode` 控制。

## Provider 与模型配置

所有模型与接入配置都写在一个 `config.json` 里（配置位置与 schema 见 [配置目录与 Schema](/zh/docs/config-location/)，各配置键见 [配置指南](/zh/docs/configuration/)）：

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

- `providers.<name>.api` 必填，只能是 `openai-compatible`、`anthropic`、`responses`、`gemini` 四个值之一（解析时去空白并转小写），其他值报错并列出四个合法值。`base_url` 必填且非空；旧的顶层 `base_url` 键已删除，出现时报错并指向 provider 的 `base_url`。
- `models.<id>.provider` 必填，合并所有层后必须指向已定义的 provider，否则报错。模型解析顺序：配置的 `model` 或 `-m/--model` 选择一个已配置的模型 id → `models[id]`（提供能力字段）→ 对应 provider（提供 `api`、`base_url` 与凭据）。未知模型报错并列出全部已配置的模型 id；两者都没设置时，会话启动报 `no model configured` 并列出已配置 id（若没有已配置模型也会说明）；没有隐式默认模型。模型 id 本身不再按前缀猜测接入方式。
- 模型能力写在 `models.<id>` 里：`reasoning`（bool，默认 `true`）、`efforts`（字符串数组，仅校验为字符串，默认空，表示接受配置的 effort；若无元素 ≤ 目标档位则回退 `efforts[0]`）、`fast`（`"speed"` / `"service_tier"` / `"none"`，默认 `none`）、`fast_tier`（字符串，默认 `priority`，`service_tier` 时发送）；其余字段见下一节。

## 模型能力字段

`models.<id>` 的其余字段每个都会影响运行行为：

| 字段               | 默认       | 运行时效果                                                                                                                                                                                                                                                                                        |
| ------------------ | ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `name`             | 模型 id    | 显示名；`--output-format json` 与 `stream-json` 的 result 同时带 `model`（模型 id）与 `model_name`（未配置时回退模型 id）。                                                                                                                                                                       |
| `contextWindow`    | `128000`   | 上下文窗口（tokens，配置必须为正整数）。与生效输出上限一起推导压缩阈值，公式与样例见 [工作原理](/zh/docs/architecture/)；内部窗口为 0 时不压缩。                                                                                                                                                  |
| `maxTokens`        | `16384`    | 该模型的输出上限（tokens，正整数）。全局 `max_tokens` 为 `0`（未设）时使用它；显式 `max_tokens` 仍优先。                                                                                                                                                                                          |
| `input`            | `["text"]` | 模型输入能力，取值 `text` / `image`（解析时去重，拒绝未知值或空数组）。`media_read` 用它做图片门（可由 `media_read.image` 指定专用模型，否则用会话模型）：所选模型 `input` 不含 `image` 时报 `model <id> does not accept image input`；`read` 不直接发图片，读图片文件会报错并指向 `media_read`。 |
| `cost`             | 全 `0`     | 每百万 token 的美元单价：`input` / `output` / `cacheRead` / `cacheWrite`；按 usage 分项计价并写入 `json`/`stream-json` result 的 `cost`。                                                                                                                                                         |
| `thinkingLevelMap` | 空         | 把 oir 的 effort 档映射成 provider 实际发送的值；字符串 = 发送该值，`null` = 隐藏该档。                                                                                                                                                                                                           |
| `compat`           | 见下       | wire 兼容开关，只影响对应 wire 的请求字段。                                                                                                                                                                                                                                                       |

- `cost` 与 result JSON：`--output-format json` 与 `stream-json` 的 result 始终带 `cost: {input, output, cacheRead, cacheWrite, total}`（USD，未配置 `cost` 时全为 `0`）；usage 里的 `input_tokens` 不含缓存 token，缓存读写分别记在 `cache_read_tokens` / `cache_write_tokens`。
- `thinkingLevelMap`：非空时优先于 `efforts`（`efforts` 仅作兼容回退）。`low` / `medium` / `high` 缺省视为恒等可用，`xhigh` / `max` 缺省视为不支持（只有显式映射为字符串才可选），任一档为 `null` 即隐藏。所选 effort 不可用时向下取最近可用档，没有更小档则取最小可用档，全部隐藏则不发送。`off` / `minimal` 键可解析但不参与 oir 的五个 effort 档。Gemini 发送时把结果转为大写。
- `compat` 九个开关：`maxTokensField`（`max_tokens` 默认 / `max_completion_tokens`）、`supportsDeveloperRole`（默认 `false`，为 `true` 时 system 消息用 `developer` 角色）、`supportsReasoningEffort`（默认 `true`，为 `false` 时不发 `reasoning_effort`）、`supportsUsageInStreaming`（默认 `true`，为 `false` 时不发 `stream_options`）只作用于 OpenAI Completions；`supportsStrictMode`（默认 `false`，为 `true` 时发 `strict: true`、为 `false` 时仍显式发 `strict: false`）只作用于 OpenAI Responses；`sendSessionAffinityHeaders`（默认 `false`）、`sessionAffinityFormat`（默认 `"openai"`，另有 `"openai-nosession"` / `"openrouter"`）、`promptCacheKeyMode`（默认 `"auto"`，另有 `"enabled"` / `"disabled"`）与 `supportsLongCacheRetention`（bool，默认 `true`）控制 session affinity headers、body 的 `prompt_cache_key` / `prompt_cache_retention` 与 Anthropic `cache_control` 的 ttl（见下文「effort、fast 与 prompt cache」一节）。非法值报配置错误并点名 `models.<id>.compat.<field>`；未知 compat 键忽略。
- Session affinity headers 的值都是完整未截断的 session id，且只在 session id 非空且 retention 不是 `none` 时发送。`sendSessionAffinityHeaders` 对 Completions 与 Anthropic 是门控（为 `false` 时不发），对 Responses 无此门：`sendSessionAffinityHeaders` 被忽略，只要 session id 非空（且 retention 不是 `none`）就发。

  | wire        | 门控                                            | `openai`                                                  | `openai-nosession`                          | `openrouter`   |
  | ----------- | ----------------------------------------------- | --------------------------------------------------------- | ------------------------------------------- | -------------- |
  | Completions | `sendSessionAffinityHeaders`                    | `session_id`、`x-client-request-id`、`x-session-affinity` | `x-client-request-id`、`x-session-affinity` | `x-session-id` |
  | Responses   | 无布尔门控（忽略 `sendSessionAffinityHeaders`） | `session-id`（连字符）、`x-client-request-id`             | `x-client-request-id`                       | `x-session-id` |
  | Anthropic   | `sendSessionAffinityHeaders`                    | `x-session-affinity`                                      | `x-session-affinity`                        | `x-session-id` |
  | Gemini      | —                                               | 不发                                                      | 不发                                        | 不发           |

  retention 为 `none` 时以上全部不发。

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

- `api_key`：字符串配置值，按 [配置指南](/zh/docs/configuration/) 的三段规则解析——字面量（密钥直接写在配置里，`config.json` 建议设为仅本人可读 `chmod 600`，代码不强制检查）、`${NAME}` 插值（例如 `"${OPENAI_API_KEY}"`，变量未设置时配置加载报错）或 `!command`。
- `api_key_env`：旧写法，写环境变量名，等价于 `api_key: "${VAR}"`，推荐用 `api_key` 的插值拼写。两个都写报配置错误；两个都不写在加载配置时报缺凭据；环境变量未设置或为空时在加载配置时报错。

密钥值不写日志、不进错误信息。

## effort、fast 与 prompt cache

- `effort`：`low` / `medium` / `high` / `xhigh` / `max`，由配置键 `effort` 或 `--effort` 设置；按所选模型在 `models` 里声明的能力下发（Anthropic `output_config`、Responses `reasoning.effort`、Completions `reasoning_effort`；模型 `reasoning` 为 `false` 时不发）。`thinkingLevelMap` 优先于 `efforts`；`efforts` 声明了接受列表时按列表钳制；Gemini 的 `thinkingConfig` 见上。
- `fast`：配置键 `fast` 或 `--fast`，再按模型能力的 `fast` 下发。Anthropic 的 `speed` 模型发 `speed: "fast"`；Responses 与 Completions 的 `service_tier` 模型发 `service_tier`（取 `fast_tier`，默认 `priority`）；`none` 模型不发任何 fast 字段。
- `prompt cache`：保留（retention）是运行时解析，没有保留配置键，也没有全局 `prompt_cache` 配置键（`config.json` 里再出现 `prompt_cache` 会报配置错误并点名 `prompt_cache`，迁移方法见 [配置指南](/zh/docs/configuration/)）。解析顺序为：显式选项 → 环境变量 `PI_CACHE_RETENTION=long` → `short`（默认）；`none` 只能由显式选项给出，其中压缩的 Condensed 形式用 `none`，Cached 形式保留会话的 retention。cache key 就是 session id：发到 body 时取其首行并按 UTF-8 字符边界截断到 64 字节；headers 里用的是完整未截断的 session id。Gemini 忽略所有 cache 字段与 `fast`。
  - Completions body：retention 不是 `none` 且 session id 非空，并且（`compat.promptCacheKeyMode` 为 `"enabled"`，或为 `"auto"` 且（provider 的 `base_url` 包含 `api.openai.com`，或 retention 为 `long` 且 `compat.supportsLongCacheRetention` 为真））时发 `prompt_cache_key`；retention 为 `long` 且 `supportsLongCacheRetention` 为真时同时发 `prompt_cache_retention: "24h"`（与 `promptCacheKeyMode` 无关，`"disabled"` 时也不例外）。
  - Responses body：retention 不是 `none` 且 session id 非空，并且 `compat.promptCacheKeyMode` 不是 `"disabled"` 时发 `prompt_cache_key`（`"auto"` 与 `"enabled"` 相同）；retention 为 `long` 且 `compat.supportsLongCacheRetention` 为真时发 `prompt_cache_retention: "24h"`。
  - Anthropic：retention 不是 `none` 时在恰好三处放 `cache_control` `{"type":"ephemeral"}`（retention 为 `long` 且 `compat.supportsLongCacheRetention` 为真时另带 `"ttl":"1h"`）：system prompt block、最后一个 tool 定义、以及最后一条消息的最后一个 block（role 为 user/system，block 类型为 text/image/tool_result）；body 顶层不放 `cache_control`。retention 为 `none` 时不放任何标记，且 system 是普通字符串。

## 重试与传输

- 流式请求最多 8 次尝试，指数退避从 1 s 起、封顶 60 s，HTTP 408 / 429 / 5xx 视为可重试；优先解析 `Retry-After-Ms`，其次 `Retry-After`（封顶 300 s）；仅在尚未输出任何 delta 时重试。
- 错误分类包含 retryable、overflow（匹配 `context` + `length`/`token` 或 wire 侧 `context` 错误）与 cutoff（SSE 流提前结束记在 `StreamResult.cutoff`，输出达上限 `stop_reason: "max_tokens"` 由 Turn 连续处理最多 3 次）；步骤循环在 `Err(overflow)` 时触发精简式压缩重试（最多 2 次），摘要回退则同时检查结果与错误 overflow。
- 连接超时 30 s、单次读写空闲超时 120 s（不是整个请求的时限），支持取消。`tls`（`rustls` + `ring` + `webpki-roots`）在默认 Cargo feature 中开启；关闭 `tls` 编译时，仅模型侧明文 `http://` 可用，`https://` 报错。
