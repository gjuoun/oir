# W-1 — OIR-138 第二轮：profiling 驱动的性能优化

基线：main `fc762e1`（worktree `oir-wt/w1`）。方法：release 构建
（`RUSTC_BOOTSTRAP=1 RUSTFLAGS='-Zlocation-detail=none' cargo build --release -p oir -Zbuild-std=std,panic_abort`）
+ `/tmp/jun/c4/prof.py`（STEPS=30 RESULT_KB=8 **PROMPT_KB=150** NCLIENTS=4，sample 用 debuginfo twin）。

## 基线数字

- 二进制 **2,667,584 B**（目标 ≤2.5 MB，差 ~168 KB）；`__text` 0x1e7080=1,993,088 B，`__const`(__TEXT) 0x63354=406,612 B。
- prof.py REPEAT=50 三轮交错：**1.76 / 1.85 / 1.83 ms/req**（中位 1.83，reqs=6200/轮）。
- cache hit / per-session 内存：本轮未测（cache hit 是 provider 侧 prompt-cache 计数，r29 bench 统一跑；per-session 内存沿用 c4 的 19.9 KB@N=100，本轮改动不改变 per-session 保留状态，pool 上限 2/thread）。

## Top self 热点（sample，busy leaves ~4500，debuginfo twin）

1. `js_parse_expr_binary` 466、`js_parse_logical_and_or` 112、`next_token` 102、`js_parse_postfix_expr` 85、`js_parse_assign_expr2` 61、`js_parse_string` 59、`js_parse_unary` 54 —— **QuickJS 解析占绝对大头**
2. `_platform_memmove` 107（大字符串搬运）
3. `alloc::slice::to_vec_in` 105 / `Vec::with_capacity_in` 69 / `try_allocate_in` 65（分配）
4. `serde_json::de::deserialize_any` 121 等 serde 解析（build_messages 重解析、arg_schemas 重解析等）
5. `js_realloc_rt/js_malloc_rt/JS_NewAtomLen/JS_SetPropertyFunctionList/dbuf_put` 等 QuickJS 运行时创建期开销

根因（与 c4 的 completions 热点无关，c4 已修）：**每一次 codemode `execute` 都新建
`AsyncRuntime` + `AsyncContext::full`，并 eval PRELUDE（4,199 B JS）+ ALL_TOOLS 注入 +
用户脚本**；SZ-3 后 warm pool 不预填且 execute 从不归还 sandbox，等于每调用全量重建。
附带浪费：`all_tools_json` 把每个 schema 克隆进 `Vec<Value>` 再序列化，
`arg_schemas` 把刚生成的 JSON 字符串再解析回来克隆一遍，`reachable_defs` 经
`specs()` 把 8 个工具的 schema 全量克隆一遍（每 codemode 调用 ~22 次 schema 深克隆）。

## 优化 1（Step 2）— QuickJS runtime 池

- `codemode/sandbox.rs`：新增 thread-local `RT_POOL`（上限 `WARM_POOL`=2）；
  `take_runtime()` 优先取池；`release_runtime()` 清除 interrupt handler 与
  memory limit（limit=0 即不限；下一次 execute 在 eval 前自会设置）后归还。
- `codemode/exec.rs`：run 结束后丢弃 ctx/slot，把 runtime 归还池。
  **每次仍是全新 `AsyncContext`**（脚本可达状态随上下文销毁，语义不变），
  复用的是 runtime 的 atom 表与已分配堆页。
- 验证：`cargo test -p oir --lib codemode` → 61 passed。REPEAT=20 交错测时邻居 worker
  占满一核，噪声过大（before 2.48/1.86/2.15 vs s2 1.80/2.53/1.98）单项无结论，
  与优化 2 合并在 REPEAT=50 复测（见下）。

## 优化 2（Step 3）— ALL_TOOLS 注入与序列化去重

- `exec.rs`：ALL_TOOLS 改走 `Object.freeze(JSON.parse(<json-string>))` —— 专用 C JSON
  解析器替代 JS 表达式解析，值与可写性语义不变。
- `support.rs`：`all_tools_json` 直接写字符串（键序与旧 serde Map 输出一致：
  description/input_schema/name），不再把 schema 克隆进 `Value` 树。
- `input_shape.rs`：`arg_schemas` 按 payload 内容记忆化（`Arc<HashMap>`，上限 16 条、满则清空），
  同一 tools_json 只解析一次；`Host.arg_schemas` 由 `Rc` 改 `Arc`。
- 新增 `tools::spec_refs()`（`&'static [ToolSpec]`）；`reachable_defs` 改走引用版，
  只克隆实际纳入的 schema，不再全量 `specs().clone()`。
- 验证：`cargo test -p oir --lib codemode` → 61 passed；`cargo test -p oir --lib` → **424 passed, 0 failed, 4 ignored**。

## Before / after（prof.py，REPEAT=50，三轮交错）

| | round1 | round2 | round3 | 中位 |
|---|---|---|---|---|
| before | 1.76 | 1.85 | 1.83 | **1.83 ms/req** |
| after（opt1+opt2） | 1.53 | 1.60 | 1.56 | **1.56 ms/req** |

**−0.27 ms/req（−15%）**，三轮方向一致。二进制 2,667,584 → 2,667,616 B（+32 B）。
RSS（prof daemon）：before ~21 MB，after ~22 MB（同量级，pool 上限 2/thread）。

## 二进制大头（`nm` 对 debuginfo twin 按符号邻接估算）

- `__text` ~1.99 MB：oir 自身 ~350 KB、quickjs ~280 KB、sqlite3 ~273 KB、rustls ~129 KB、
  core ~118 KB、OUTLINED_FUNCTION ~112 KB、alloc ~56 KB、ring asm ~79 KB、tokio ~49 KB。
- `__const` ~407 KB：ring `ecp_nistz256_precomputed` 148 KB、core flt2dec 基地表 ~111 KB
  （`POW5TO256` 等，随 std 浮点格式化路径链接）、ring k25519 预计算 24 KB、unicode 表 ~20 KB。
- SZ-2 已用 `.cargo/config.toml` 的 `LIBSQLITE3_FLAGS=-U…` 砍掉 FTS3/5、RTREE、DBSTAT、
  LOAD_EXTENSION、STAT4、SOUNDEX；剩余 sqlite ~273 KB 为核心 amalgamation。
- 低风险可砍：**未找到**。剩下的大头要么是硬需求（quickjs 禁删、TLS 默认保留 ——
  rustls+ring+webpki 约 250 KB __text + 180 KB __const，含 148 KB 的 P-256 预计算表），
  要么需要行为取舍（系统根证书替代 webpki-roots、关 TLS1.2、换 aws-lc-rs 都更大）。
  结论：2.5 MB 目标靠 profile 设置腾不出，建议单独立项评估（见 QUESTION）。

## 未做 / 后续候选

- PRELUDE 每次构建仍 eval（4.2 KB JS）：可用 rquickjs Module bytecode 缓存，
  但要改 prelude 载体（script→module 语义），建议单独一轮。
- `build_messages` 每 step 从 payload 字符串重解析全历史（O(steps×history)）：
  本轮 prof（30 step × 8 KB 结果）下排在 JS 解析之后；长会话值得做增量 messages 缓存。
- `specs()` 全量克隆仍有 5 个调用点（agent/mod、dispatch、declare 等），
  可逐个迁到 `spec_refs()`。
- anthropic wire 的 `json!({"input_schema": t.input_schema})` 整树克隆序列化，
  可仿 c4 的 completions 直写（独立项）。

## 文档

行为语义不变（fresh context、ALL_TOOLS 值、shaping 结果一致）；仅文档中
「每次调用新建运行时」的表述与实现不符，已同步：`site/src/content/docs/codemode.md`、
`site/src/content/docs/en/codemode.md`、`kernel/codemode/mod.rs` 模块注释。
feature map 无此声明，未改。

QUESTION: 二进制 2.5 MB 目标是否立项？可选路径：(a) webpki-roots → 平台根证书存储
（rustls-platform-verifier，减 ~150 KB 但根来源/行为变化，需双语 docs+feature map）；
(b) 接受现状，目标改 2.7 MB。
QUESTION: `specs()` 剩余 5 处调用点迁移、`build_messages` 增量缓存、PRELUDE bytecode
缓存是否排进下一轮（建议优先级：build_messages 增量 > PRELUDE bytecode > specs 迁移）？
