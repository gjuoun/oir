# OIR-221 最终对照 — PI 1.6.0 warm rpc session vs oir warm daemon（同一 mock，同一 16 轮脚本化对话）

Date (UTC): 2027-01-02. Host: baihu (Linux x86_64, 10-user shared host). 正式实测窗口 2027-01-02T14:11:26.506Z–2027-01-02T14:11:29.856Z（ms 精度，raw/meta.json window 记录，包住两个 run 全部 64 条记录；load 全程 7.71 < 20）。

## 0. 首屏对照摘要

| 维度 | 口径 | oir | PI 1.6.0 | 两轮判定 |
|---|---|---|---|---|
| 热启动 turn 延迟 | marginal turn2..16 median（pooled） | 14.49 ms | 21.37 ms | oir 优（run1 14.06 vs 20.83；run2 14.61 vs 21.90，两轮一致） |
| 热启动 turn 延迟 per-kind | text median（pooled） | 13.33 ms | 9.85 ms | PI 优（run1 13.33 vs 10.91；run2 13.74 vs 9.40，两轮一致） |
| 热启动 turn 延迟 per-kind | tool median（pooled） | 20.98 ms | 24.32 ms | oir 优（run1 20.98 vs 25.27；run2 20.17 vs 23.57，两轮一致） |
| 累计 prompt token | 16 轮 24 请求累计（cumulative_prompt_tokens） | 1191068 | 1244404 | oir 优（两轮一致，字节确定） |
| 累计 total token | 16 轮 24 请求累计（cumulative_total_tokens） | 1191428 | 1244764 | oir 优（两轮一致） |
| TTFT | text median（pooled） | 6.65 ms | 7.16 ms | oir 优（run1 7.17 vs 7.29；run2 6.50 vs 7.05，两轮一致） |
| TTFT | tool median（pooled） | 6.10 ms | 6.08 ms | 不一致/inconclusive（run1 PI 优 6.62 vs 6.20；run2 oir 优 5.35 vs 6.07） |
| 16 轮总耗时 total_wall_ms | per run | run1 370.28 ms / run2 460.99 ms | run1 374.42 ms / run2 357.06 ms | 不一致/inconclusive（run1 oir 优；run2 PI 优，run2 oir 含 turn4 185.75 ms 离群点） |

一句话：累计 prompt token 与 tool turn 延迟 oir 两轮一致更优；text turn 延迟 PI 两轮一致更优；TTFT text oir 两轮一致更优、TTFT tool 与 16 轮总耗时两轮方向相反（不一致/inconclusive）。

## 1. 身份与可复算性

- oir binary：sha256 170104ac9b2f7c68c9fa6b4123c0641c31bd25d8d435b7e58d6065947b8c29f4，size 3607720 bytes，fresh release built on leg-02 tree with 219 flags（CARGO_TARGET_DIR=/tmp/oir-221-target-oir-221-leg-02，RUSTC_BOOTSTRAP=1，RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no"，cargo build --release -p oir -Zbuild-std=std,panic_abort，BUILD_RC=0，1m 39s），sha256 identical to 219 → reproducible；oir 0.0.16。
- 对照：PI 1.6.0（/home/jun/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js），node v24.24.0，bun 1.3.14。
- load：7.71 throughout both runs（window 2027-01-02T14:11:26Z–14:11:29Z；LOAD_BEFORE/AFTER 与 64 条记录逐条 load=7.71，<20）。
- raw = docs/design/oir-221/raw/run1.jsonl + raw/run2.jsonl（32 records each，verify/check_raw.ts → RAW_OK records=32，含 run 前缀、16 turn/侧、kind、req_count 1/2、分段和==total、req_bytes_last_total 单调、token=ceil(bytes/4)、load<20 全通过）+ raw/meta.json（verify/check_meta.ts → META_OK runs=2，ABBA 顺序 oir-pi / pi-oir）。
- harness = docs/design/oir-221/bench/warm-turn.ts（同一 Bun.serve SSE openai-completions mock，16 轮脚本化对话，ABBA 交替序；run1 oir-pi，run2 pi-oir）。
- verify recompute command：bun /home/jun/.oir/relay/oir/221/verify/recompute.ts docs/design/oir-221/raw
- 舍入约定（rounding convention）：所有 median/total 在 JS 中计算后用 Number.prototype.toFixed(2) 打印为 2 位小数；恰好 .xx5 的平局按 JS toFixed 行为舍入（例如 25.275 → 25.27，6.075 → 6.07；影响 ≤0.01 ms，不改变任何 winner）。本 README 复算并拷贝的数字与 verify/recompute.ts 输出逐字一致（见 §4 原文块）。

## 2. 逐 turn 对照表（turns 1..16）

### 2.1 run1（RUN=1，RUN_ORDER=oir-pi，load 7.71，窗口 14:11:26.506Z–14:11:27.884Z）

| turn | kind | oir wall_ms | oir ttft_ms | oir req_bytes_total | oir cum_prompt_tokens | oir cum_total_tokens | PI wall_ms | PI ttft_ms | PI req_bytes_total | PI cum_prompt_tokens | PI cum_total_tokens |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | text | 91.14 | 60.11 | 5686 | 1422 | 1441 | 94.03 | 72.60 | 5384 | 1346 | 1365 |
| 2 | tool | 9.94 | 2.75 | 61657 | 16837 | 16882 | 33.23 | 5.94 | 63451 | 17209 | 17254 |
| 3 | text | 8.62 | 3.46 | 55988 | 30834 | 30898 | 10.66 | 6.02 | 58084 | 31730 | 31794 |
| 4 | tool | 12.45 | 3.39 | 162261 | 71400 | 71490 | 22.54 | 5.82 | 168851 | 73943 | 74033 |
| 5 | text | 10.85 | 4.54 | 106290 | 97973 | 98082 | 11.16 | 7.95 | 110784 | 101639 | 101748 |
| 6 | tool | 21.25 | 5.58 | 262865 | 163690 | 163825 | 31.64 | 8.23 | 274251 | 170202 | 170337 |
| 7 | text | 10.26 | 6.42 | 156592 | 202838 | 202992 | 11.30 | 7.39 | 163484 | 211073 | 211227 |
| 8 | tool | 17.16 | 6.53 | 363469 | 293706 | 293886 | 24.48 | 6.01 | 379651 | 305986 | 306166 |
| 9 | text | 13.57 | 7.65 | 206894 | 345430 | 345629 | 7.59 | 5.75 | 216184 | 360032 | 360231 |
| 10 | tool | 21.54 | 7.55 | 464077 | 461450 | 461675 | 20.83 | 5.89 | 485055 | 481296 | 481521 |
| 11 | text | 22.65 | 6.68 | 257201 | 525751 | 525995 | 9.09 | 6.75 | 268889 | 548519 | 548763 |
| 12 | tool | 22.56 | 6.71 | 564693 | 666925 | 667195 | 23.72 | 6.38 | 590467 | 696136 | 696406 |
| 13 | text | 13.08 | 8.39 | 307509 | 743803 | 744092 | 9.87 | 7.20 | 321595 | 776535 | 776824 |
| 14 | tool | 20.71 | 7.75 | 665309 | 910131 | 910446 | 26.07 | 6.93 | 695879 | 950505 | 950820 |
| 15 | text | 14.06 | 8.47 | 357817 | 999586 | 999920 | 11.22 | 9.48 | 374301 | 1044081 | 1044415 |
| 16 | tool | 60.41 | 8.60 | 765925 | 1191068 | 1191428 | 26.98 | 6.95 | 801291 | 1244404 | 1244764 |

### 2.2 run2（RUN=2，RUN_ORDER=pi-oir，load 7.71，窗口 14:11:28.430Z–14:11:29.856Z）

| turn | kind | oir wall_ms | oir ttft_ms | PI wall_ms | PI ttft_ms |
|---|---|---|---|---|---|
| 1 | text | 26.22 | 14.90 | 94.20 | 72.99 |
| 2 | tool | 11.54 | 2.44 | 33.70 | 6.19 |
| 3 | text | 9.48 | 3.50 | 9.85 | 5.85 |
| 4 | tool | 185.75 | 3.46 | 22.99 | 5.46 |
| 5 | text | 16.00 | 4.76 | 8.41 | 5.78 |
| 6 | tool | 12.79 | 4.31 | 25.31 | 5.73 |
| 7 | text | 9.66 | 5.09 | 9.84 | 7.13 |
| 8 | tool | 14.38 | 5.04 | 21.90 | 5.93 |
| 9 | text | 14.61 | 6.37 | 8.34 | 6.42 |
| 10 | tool | 22.26 | 5.67 | 24.16 | 6.14 |
| 11 | text | 11.53 | 6.62 | 8.89 | 6.96 |
| 12 | tool | 18.89 | 7.47 | 22.03 | 6.01 |
| 13 | text | 12.87 | 7.74 | 9.53 | 7.48 |
| 14 | tool | 21.44 | 7.06 | 26.63 | 7.08 |
| 15 | text | 14.94 | 8.56 | 9.28 | 7.56 |
| 16 | tool | 58.65 | 8.16 | 22.00 | 6.89 |

run2 的累计 token 曲线与 run1 逐 turn 完全一致（请求字节确定：prompt 文本、工具集、read 结果固定）：oir turn1 1422 → turn16 1191068；PI turn1 1346 → turn16 1244404；逐 turn cumulative_total_tokens 同样与 run1 相同。

### 2.3 累计 token 曲线摘要

- 累计 prompt token 曲线（两轮一致）：oir 1422 → 16837 → 30834 → 71400 → 97973 → 163690 → 202838 → 293706 → 345430 → 461450 → 525751 → 666925 → 743803 → 910131 → 999586 → 1191068；PI 1346 → 17209 → 31730 → 73943 → 101639 → 170202 → 211073 → 305986 → 360032 → 481296 → 548519 → 696136 → 776535 → 950505 → 1044081 → 1244404。
- 终值差：PI 多 53336 prompt tokens（相对 oir +4.48%，两轮一致，字节确定）。字节分解（16 轮 24 请求全部求和，run1/run2 相同）：oir 总 4764233 B = system 118488 + tools 12648 + history 4629881 + envelope 3216；PI 总 4977601 B = system 55128 + tools 68184 + history 4851097 + envelope 3192；PI − oir = +213368 B，其中 history +221216 B、tools +55536 B、system −63360 B、envelope −24 B。驱动：① tools：PI 每请求携带 4 工具定义（2841 B/请求），oir 仅 1 工具（527 B/请求），两边各 24 请求，(2841−527)×24 = +55536 B；② history：从 turn 2 起 tool 请求的 131072 B big.txt read 结果进入历史并在后续每请求重复携带（bench/warm-turn.ts BIG_BYTES=131072），且 PI 每轮 history 段均大于 oir（turn-16 两请求 history 合计 PI 790749 B vs oir 754729 B，+36020 B），16 轮累计 +221216 B；③ system：PI 自身 system prompt 比 oir 小（2297 vs 4937 B/请求，(2297−4937)×24 = −63360 B）；④ envelope −24 B 可忽略。token 差 53336 与 213368/4 = 53342 相差 6，因为 est_prompt_tokens 按 turn 对 ceil(req_bytes_total/4) 估算（逐 turn ceil 差 16 轮合计 = 53336）。completion_bytes 两边一致（16 轮合计 1411 B）。
- turn-16 上下文体积（req_bytes_last_total，另列，不作主指标）：run1 oir 407929 B vs PI 426786 B（run2 相同）。

## 3. 16 轮累计总 token 与总耗时

| 指标 | oir run1 | PI run1 | oir run2 | PI run2 |
|---|---|---|---|---|
| total_wall_ms（16 轮总耗时） | 370.28 | 374.42 | 460.99 | 357.06 |
| cumulative_prompt_tokens | 1191068 | 1244404 | 1191068 | 1244404 |
| cumulative_total_tokens | 1191428 | 1244764 | 1191428 | 1244764 |
| completion_bytes | 1411 | 1411 | 1411 | 1411 |

总耗时两轮不一致：run1 oir 370.28 < PI 374.42（oir 优），run2 oir 460.99 > PI 357.06（PI 优；oir run2 的 turn4 wall 185.75 ms 为单点离群，median 口径不受其影响）。累计 prompt token 与累计 total token 两轮完全一致（字节确定），oir 优。

## 4. warm 每轮边际延迟（turn2..16 median）与 per-kind median

| 口径 | oir run1 | PI run1 | oir run2 | PI run2 | oir pooled | PI pooled |
|---|---|---|---|---|---|---|
| 边际 marginal warm_marginal_ms (turn2..16) | 14.06 | 20.83 | 14.61 | 21.90 | 14.49 | 21.37 |
| warm text turn median | 13.33 | 10.91 | 13.74 | 9.40 | 13.33 | 9.85 |
| warm tool turn median | 20.98 | 25.27 | 20.17 | 23.57 | 20.98 | 24.32 |
| TTFT text median | 7.17 | 7.29 | 6.50 | 7.05 | 6.65 | 7.16 |
| TTFT tool median | 6.62 | 6.20 | 5.35 | 6.07 | 6.10 | 6.08 |

verify/recompute.ts 原文输出（逐字）：

```text
MEDIAN warm_marginal_ms oir run1 14.06
MEDIAN warm_text_ms oir run1 13.33
MEDIAN warm_tool_ms oir run1 20.98
MEDIAN ttft_text_ms oir run1 7.17
MEDIAN ttft_tool_ms oir run1 6.62
TOTAL total_wall_ms oir run1 370.28
TOTAL cumulative_prompt_tokens oir run1 1191068
TOTAL cumulative_total_tokens oir run1 1191428
MEDIAN warm_marginal_ms pi run1 20.83
MEDIAN warm_text_ms pi run1 10.91
MEDIAN warm_tool_ms pi run1 25.27
MEDIAN ttft_text_ms pi run1 7.29
MEDIAN ttft_tool_ms pi run1 6.20
TOTAL total_wall_ms pi run1 374.42
TOTAL cumulative_prompt_tokens pi run1 1244404
TOTAL cumulative_total_tokens pi run1 1244764
MEDIAN warm_marginal_ms oir run2 14.61
MEDIAN warm_text_ms oir run2 13.74
MEDIAN warm_tool_ms oir run2 20.17
MEDIAN ttft_text_ms oir run2 6.50
MEDIAN ttft_tool_ms oir run2 5.35
TOTAL total_wall_ms oir run2 460.99
TOTAL cumulative_prompt_tokens oir run2 1191068
TOTAL cumulative_total_tokens oir run2 1191428
MEDIAN warm_marginal_ms pi run2 21.90
MEDIAN warm_text_ms pi run2 9.40
MEDIAN warm_tool_ms pi run2 23.57
MEDIAN ttft_text_ms pi run2 7.05
MEDIAN ttft_tool_ms pi run2 6.07
TOTAL total_wall_ms pi run2 357.06
TOTAL cumulative_prompt_tokens pi run2 1244404
TOTAL cumulative_total_tokens pi run2 1244764
MEDIAN warm_marginal_ms oir pooled 14.49
MEDIAN warm_text_ms oir pooled 13.33
MEDIAN warm_tool_ms oir pooled 20.98
MEDIAN ttft_text_ms oir pooled 6.65
MEDIAN ttft_tool_ms oir pooled 6.10
MEDIAN warm_marginal_ms pi pooled 21.37
MEDIAN warm_text_ms pi pooled 9.85
MEDIAN warm_tool_ms pi pooled 24.32
MEDIAN ttft_text_ms pi pooled 7.16
MEDIAN ttft_tool_ms pi pooled 6.08
```

## 5. 三维度分别胜负判定（预注册规则）

预注册判定规则：每维度按每轮 median（2 位小数，来自 verify/recompute.ts）比较得出该轮 winner；两轮 winner 一致才判该维度胜；两轮 winner 不一致记 不一致/inconclusive。累计 prompt token 主指标 = 16 轮逐请求 prompt token 累计和（cumulative_prompt_tokens，token=ceil(bytes/4) 估算，两边同规则）；turn-16 上下文体积（req_bytes_last_total）另列，不与主指标混用。判定只比较同轮同侧 median，不跨轮挑选最优。

### 5.1 热启动 turn 延迟判定（warm-turn winner）

- text kind：run1 PI 10.91 < oir 13.33（PI 优）；run2 PI 9.40 < oir 13.74（PI 优）→ text turn PI 两轮一致更优（oir 落后 2.42–4.34 ms）。
- tool kind：run1 oir 20.98 < PI 25.27（oir 优）；run2 oir 20.17 < PI 23.57（oir 优）→ tool turn oir 两轮一致更优。
- marginal turn2..16：run1 oir 14.06 < PI 20.83；run2 oir 14.61 < PI 21.90（pooled 14.49 vs 21.37）→ oir 两轮一致更优。
- 16 轮总耗时 total_wall_ms：run1 oir 370.28 < PI 374.42（oir 优）；run2 oir 460.99 > PI 357.06（PI 优）→ 两轮不一致/inconclusive。
- 维度判定：热启动 turn 延迟判定为分项混合（按口径拆开写清）：marginal turn2..16 口径 oir 两轮一致优；per-kind 拆开 text turn PI 两轮一致优、tool turn oir 两轮一致优；16 轮总耗时 不一致/inconclusive。不能笼统称单侧全胜。

### 5.2 累计 prompt token 判定

- cumulative_prompt_tokens：oir 1191068 vs PI 1244404（run1、run2 均一致，字节确定）→ oir 两轮一致更优，少 53336 tokens。
- cumulative_total_tokens：oir 1191428 vs PI 1244764 → oir 两轮一致更优，少 53336 tokens。
- 注：token 为 ceil(bytes/4) 字节级估算而非真实 tokenizer；PI 的 4 工具定义（tools 段）与更大的 read 历史（history 段）属口径内真实差异，PI 自身 system prompt 反而比 oir 小。turn-16 上下文体积（另列）：oir req_bytes_last_total 407929 B vs PI 426786 B。
- 判定：累计 prompt token oir 优（两轮一致）。

### 5.3 TTFT 判定（ttft winner）

- text：run1 oir 7.17 < PI 7.29；run2 oir 6.50 < PI 7.05（pooled 6.65 vs 7.16）→ oir 两轮一致更优（差 0.12–0.55 ms，小差额）。
- tool：run1 PI 6.20 < oir 6.62（PI 优）；run2 oir 5.35 < PI 6.07（oir 优）→ 两轮方向相反 → 按预注册规则记 不一致/inconclusive（pooled 6.10 vs 6.08 基本打平）。
- 维度判定：TTFT 判定为混合——text 项 oir 两轮一致优；tool 项 不一致/inconclusive。

## 6. 口径差逐条声明（口径注，不隐藏）

- 常驻形态不同（这正是要测的架构差）：oir = 预启动 warm daemon 持有 session/runtime + 每轮 fresh Rust CLI 客户端进程（oir -p <prompt> --output-format json -s warmbench）经 unix socket 连 daemon 后退出；PI = 一个常驻 node rpc 进程（--mode rpc，stdin 换行 JSON 驱动，agent_settled 表示该轮完成）。故 oir wall_ms 含每轮 CLI 进程启动 + 配置加载 + socket 连接 + 退出；PI wall_ms 无进程启动，但含 PI 自身 turn 机制。
- t0/t1：oir wall_ms = CLI spawn 之前 → CLI 进程退出；PI wall_ms = 向 rpc stdin 写入 prompt 行之前 → 收到 agent_settled（agent_end 之后）；两边 ttft_ms = prompt 发出 → mock 写出当轮首个 provider 请求的第一个 delta chunk 的时刻（content 或 tool_calls）。
- TTFT = prompt issue → mock first delta chunk write；mock 零延迟 ⇒ TTFT 测的是 pre-model path 代理（非模型延迟）；harness 断言 ttft_ms <= wall_ms。
- warm-start 两边都未计时（untimed，单列）：oir serve start 约 4–6 ms（正式 run1 6.08 / run2 4.10；smoke 6.11 / 4.01）；PI rpc spawn→get_state 约 515–580 ms（正式 run1 571.36 / run2 550.18；leg-01 smoke 575.14；leg-03 smoke 547.30）。219 已展示 oir 冷启动优势，这里排除启动差。
- session 与 turn-1 非对称（declared）：session 在两边 turn 1 创建。PI 的 session open 发生在 rpc loop attach stdin 之前（runRpcMode enters with runtimeHost.session），已预付在 PI 未计时的 warm-start 内；oir 的 serve start daemon 是 lazy 的（apps/oir/src/client/daemon/preload.rs:6、server.rs:120-122），turn 1 的首次请求才支付 store/config preload。所以「session 创建在 turn 1 且不排除」对 oir 严格成立；该非对称只影响 turn 1，marginal turn2..16 与 per-kind、累计 token 解读不受影响。
- 请求分段规则：每请求真实分区，req_bytes_total = raw body 字节；system/tools/history/envelope 四段之和逐请求 == total，逐 turn 对当轮全部请求求和（text=1、tool=2，req_count 断言每侧 24）；req_bytes_last_total = 当轮最后一个 provider 请求的 raw body 字节（单调上下文体积，另列）。
- token 估算：ceil(bytes/4)，两边同规则、是字节级代理而非真实 tokenizer；completion_bytes = mock 实际发出的 completion 字符串 UTF-8 字节；回复固定，两边 completion bytes 相同（16 轮合计 1411 B）。
- load：共享宿主机 1-min loadavg，正式两轮逐条记录 load=7.71（<20）；smoke 8.74。
- 219-vs-221 口径差：221 tool turn = 2 个 provider 请求 / read big.txt 131072 B，warm 状态；219 tool = 3 个请求 / read hello.txt，冷 one-shot（spawn→exit）；219 的 long_history 含 incidental warm daemon（15 个 setup turn 后 timed 第 16 turn 走 warm daemon）。故 219 与 221 的绝对 ms 不可直接比较。

## 7. 与 219 冷口径四口径并表

| 口径 | 场景 | oir | PI 1.6.0 | 判定 |
|---|---|---|---|---|
| 冷 one-shot（219 final-comparison.md 主表，TURN_N=9） | text | 25.21 ms | 649.78 ms | oir 优（快 25.8×） |
| 冷 one-shot（219 主表） | tool | 26.95 ms | 666.51 ms | oir 优（快 24.7×） |
| 冷 one-shot（219 主表） | long_history | 7.16 ms | 656.14 ms | oir 优（快 91.6×） |
| warm turn（221，marginal turn2..16 pooled median） | text+tool | 14.49 ms | 21.37 ms | oir 优（两轮一致） |
| warm turn per-kind（221 pooled median） | text | 13.33 ms | 9.85 ms | PI 优（两轮一致） |
| warm turn per-kind（221 pooled median） | tool | 20.98 ms | 24.32 ms | oir 优（两轮一致） |
| multi-turn 累计 token（221，16 轮 24 请求） | prompt | 1191068 | 1244404 | oir 优（两轮一致） |
| multi-turn 累计 token（221） | total | 1191428 | 1244764 | oir 优（两轮一致） |
| TTFT（221 pooled median） | text | 6.65 ms | 7.16 ms | oir 优（两轮一致） |
| TTFT（221 pooled median） | tool | 6.10 ms | 6.08 ms | 打平/不一致（run1 PI 优，run2 oir 优） |

Footnote（口径差，必须随表读）：

- 219 冷 one-shot 六个数取自 docs/design/oir-219/final-comparison.md 主表：text 25.21 vs 649.78；tool 26.95 vs 666.51；long_history 7.16 vs 656.14。冷 one-shot 是 spawn→exit 口径，与 221 warm per-turn 绝对 ms 不可直接比较。
- tool 协议不同：219 tool = 3 请求 / read hello.txt / 冷 spawn→exit；221 tool = 2 请求 / read big.txt 131072 B / warm。
- 219 long_history 含 incidental warm daemon（非刻意 warm-start）；221 两侧 warm-start 均显式排除并单列。
- 四口径并表结论：冷 one-shot 三场景 oir 全胜；warm 口径下 oir 守住 tool turn 与 multi-turn 累计 token，text turn 与 tool TTFT 出现 PI 优或两轮不一致。

## 8. 仍落后或打平维度的代码级下一刀候选（带证据等级）

（本 leg 只改 docs，不改产品代码；若候选需产品改动，属未来 milestone，不在本 milestone 实施。）

1. text turn warm 延迟仍落后：oir 13.33–13.74 ms vs PI 9.40–10.91 ms（差约 2.4–4.3 ms）。机制候选：每轮 fresh CLI 客户端进程 spawn + 配置加载 + unix socket 连接。真实代码位置：apps/oir/src/client/cli/session.rs:129（pub(super) fn run_turn，每轮 CLI turn 入口）；apps/oir/src/client/daemon/client.rs:119-121（spawn::connect_or_spawn(paths) 后构造 Request::Run）；apps/oir/src/client/daemon/paths.rs:71（socket_path，<config dir>/daemon.sock 或 /tmp hash fallback）；apps/oir/src/kernel/config/load.rs:15 load 与 :58 load_base（CLI 侧每轮配置加载）。证据等级：中（未对 CLI spawn→first_req 单独计时；219 warm long_history 的 spawn→first_req 2.21 ms 表明该段与 2.4–4.3 ms 差距同量级）。
2. TTFT tool 打平/不一致：run1 PI 优 6.20 vs 6.62；run2 oir 优 5.35 vs 6.07；pooled 6.10 vs 6.08。机制候选：每轮 CLI 连接建立 + 请求序列化。真实代码位置：apps/oir/src/client/daemon/client.rs:119-121（connect_or_spawn / Request::Run 路径）；apps/oir/src/kernel/wire/completions/build.rs 与 apps/oir/src/kernel/wire/completions/emit.rs（请求构建与流式 emit）。证据等级：低/中（差 0.1 ms 级且两轮方向相反，可能是噪声）。
3. 累计 prompt token：已 oir 优（1191068 vs 1244404，两轮一致），无需下一刀；若未来继续压缩，方向是减小 oir system/tools 字节（当前 4937 + 527 B/请求），但已领先，非本 milestone 需求。
4. 16 轮总耗时 total_wall_ms 两轮不一致（run1 oir 优，run2 PI 优，oir run2 turn4 185.75 ms 离群）。候选：把 turn 级离群排查加入 harness/CI（仅观测，非产品改动）。证据等级：低（单点离群，median 已规避）。

## 9. 复现命令

构建（219 flags，fresh release；登记 sha256/size/mtime）：

```bash
export PATH="/home/jun/.rustup/toolchains/1.100.0-x86_64-unknown-linux-gnu/bin:/home/jun/.cargo/bin:$PATH"
CARGO_TARGET_DIR=/tmp/oir-221-target-oir-221-leg-02 RUSTC_BOOTSTRAP=1 \
  RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no" \
  cargo build --release -p oir -Zbuild-std=std,panic_abort
B=/tmp/oir-221-target-oir-221-leg-02/release/oir
sha256sum "$B"; stat -c '%s %y' "$B"; "$B" --version
```

正式 2 轮 ABBA 实测（同窗背靠背，run1 oir-pi，run2 pi-oir）：

```bash
OIR_BIN=$B PI_BIN=$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js \
  RUN=1 RUN_ORDER=oir-pi OUT_JSONL=docs/design/oir-221/raw/run1.jsonl \
  bun docs/design/oir-221/bench/warm-turn.ts
OIR_BIN=$B PI_BIN=$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js \
  RUN=2 RUN_ORDER=pi-oir OUT_JSONL=docs/design/oir-221/raw/run2.jsonl \
  bun docs/design/oir-221/bench/warm-turn.ts
```

校验与复算（cwd = workspace root）：

```bash
bun /home/jun/.oir/relay/oir/221/verify/check_raw.ts docs/design/oir-221/raw/run1.jsonl
bun /home/jun/.oir/relay/oir/221/verify/check_raw.ts docs/design/oir-221/raw/run2.jsonl
bun /home/jun/.oir/relay/oir/221/verify/check_meta.ts docs/design/oir-221/raw/meta.json
bun /home/jun/.oir/relay/oir/221/verify/recompute.ts docs/design/oir-221/raw
bash /home/jun/.oir/relay/oir/221/verify/score.sh
```

score 目标：bash /home/jun/.oir/relay/oir/221/verify/score.sh → 5 项 CHECK 全满，SCORE=100/100。
