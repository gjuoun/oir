// docs/features/areas/session.ts — 「session」11 行（原 docs/feature-map.md 表）。
// key 由 area 前缀派生：session-<segment>。
import { makeDsl } from "@gjuoun/domain-ts";
import type { OirFields } from "../map.ts";

const { area, feature } = makeDsl<OirFields>();

export const session = area("session", {
	mode: feature({
		status: "done",
		does: "session UX（CLI 会话解析）：默认每次运行新建 session；-c/--continue 续用该目录最近会话（latest_session_for_cwd，没有就新建）；--session [<id>] 带 id 时存在续用、不存在按该 id 新建，不带 id 时新建；--work-dir &lt;path&gt; 校验目录存在并作为本轮 cwd；session new / session continue 子命令已删除（报 unexpected argument）",
		entry: "apps/oir/src/client/cli/turn.rs",
		ui: ["apps/oir/src/client/cli/turn.rs", "apps/oir/src/client/cli/args.rs", "apps/oir/src/kernel/store/sessions.rs"],
		api: "latest_session_for_cwd",
		expect: "cargo test -p oir --test session_control_e2e → e2e_directory_session_list_show_and_session_flag 绿；cargo test -p oir --test global_session → e2e_session_selection_default_continue_and_named 绿；oir session new → unexpected argument（session new/continue 已删）",
	}),
	hub: feature({
		status: "done",
		does: "内核事件 hub + since_seq 续传 + history 读接口（OIR-189）：每 Store 一份 EventHub（clone 共享），事件在 flush 事务提交后广播给每订阅者独立 broadcast 环（容量 256，lag 丢最旧、可凭 seq 从库补齐），Run 与 detached（subagent/peer/bash）append 全走此路、不受 TurnEvent root-only emit_events 门控，观察者断开不 abort/block turn；subscribe_since 先订阅再读历史（seq>since)、按 seq 去重不重不漏，cursor() 只在 backfill/live 实际投递时推进（排空前仍报 since_seq）；history 只读三接口 session_summary/history_events（seq 游标分页 + next_cursor）/job_tree（jobs_for_root + 子会话父子嵌套）",
		entry: "apps/oir/src/kernel/store/hub.rs",
		ui: ["apps/oir/src/kernel/store/hub.rs", "apps/oir/src/kernel/store/resume.rs", "apps/oir/src/kernel/store/history.rs", "apps/oir/src/kernel/store/batch.rs"],
		api: "subscribe_since",
		verify: "apps/oir/tests/unit/kernel/store/tests/suite/hub_history.rs",
		expect: "cargo test -p oir --lib hub → hub 广播 Run+detached/多订阅者/丢弃不 abort/lag 补读绿；cargo test -p oir --lib since_seq → 跨 flush 续传去重 + cursor 仅在投递后推进/refill 不重不漏绿；cargo test -p oir --lib history → 摘要/events 游标分页/job 树绿",
	}),
	store: feature({
		status: "done",
		does: "SQLite 事件树（user_version=2，16 KiB 页；open 读 0 建库、2 重开、7（≤0.0.14 旧库）自动迁到 v2（一次性原子临时文件替换：整数 id/seq/depth、session 聚合、profile 取打开方 Config.profile、jobs 投影从 payload 重建、blobs/projects/mcp_catalog 照搬、v7 payload 原样），其它值拒开）：整数 leased id 与 per-session leased seq（durable counters/seq_leased_until 高水位，崩溃留洞永不复用）；攒批 append（后台 flusher 动态 timer min 2ms/max 50ms/cap 64，单 IMMEDIATE 事务批量插入事件、维护 sessions 聚合（n_events/tokens/cost/updated_ns/head_seq）与 jobs 投影（agent_spawn/peer_spawn/bash_job 各一行、job_ref 回放终态、rebuild_jobs 可整表重建：sessionless bash_job 的 name 从事件 content command 首行恢复，job_status=NULL 的 job_ref 事件保留 ended_ns），flush 强制落盘，读合并 pending overlay）；游标读 events_after_seq/events_after_id 与 jobs_for_root（走 idx_jobs_root）；set_head 仅接受完整整数 id、先 flush 再 resolve（支持唯一 prefix）得 canonical 后校验归属，未知 session 或 UPDATE 命中 0 行报错不静默成功；per-session seq 续租后内存窗口高水位等于 DB seq_leased_until；短 session id（s_+6 base36 共 8 字符，查库查重重摇，list 按 created_ns DESC）；OIR-220：events.payload 仍是原始事件全文（tool_result 不裁剪），模型投影只在请求时由 kernel/agent/cache.rs 经 kernel/retain.rs 生成、不落库",
		entry: "apps/oir/src/kernel/store/mod.rs",
		ui: ["apps/oir/src/kernel/store/mod.rs", "apps/oir/src/kernel/store/schema.rs", "apps/oir/src/kernel/store/events.rs", "apps/oir/src/kernel/store/jobs.rs", "apps/oir/src/kernel/store/leases.rs", "apps/oir/src/kernel/retain.rs"],
		api: "CREATE TABLE events",
		verify: "apps/oir/tests/unit/kernel/store/tests/mod.rs",
		expect: "cargo test -p oir store → schema/open/events/sessions/blobs 测试绿；regression：prefix set_head resolve+未知 session 报错、lease 内存高水位==DB、rebuild bash_job name 从 command 首行、NULL job_status 保留 ended_ns 绿",
		gaps: [
			"L1：Event.id 为 i64、SessionInfo.id/session_id 为 String，无 branded SessionId/Seq（apps/oir/src/kernel/store/types.rs:14-17,34-35）；pilot（owner：后续 leg）：先给 SessionId 做 newtype 并在 store 入口 parse",
			"L5：leases.rs 3 个用例（seq_lease_renewal_past_256_never_reuses:15 / cursor_seq_pagination_across_flush_boundary:133 / depth_fork_child_continues_parent_depth:178）只枚举并发场景，无自动 interleaving 搜索；pilot（owner：后续 leg / store 维护者）：给 apps/oir/tests/unit/kernel/store/tests/suite/leases.rs 写 2 线程 2 操作的最小 interleaving 枚举器，每步断言不变量（与 docs/guardrails.md §5 pilot 对齐）",
		],
	}),
	views: feature({
		status: "gap",
		does: "sessions/log 视图（会话列表与事件树输出）——M2 决定不做（dropped）",
		at: "crate::client::commands（计划；M2 决定不做 dropped）",
		entry: "apps/oir/src/client/cli/mod.rs",
		expect: "oir sessions / oir log → 报 unexpected argument（无子命令；手写解析器）",
	}),
	rewind: feature({
		status: "gap",
		does: "rewind：setHead 移动分支 + 按 tool_result 文件快照还原——M2 决定不做（dropped）；store 已有 set_head 分支原语",
		entry: "apps/oir/src/kernel/store/events.rs",
		api: "fn set_head",
		at: "crate::kernel::rewind（计划；M2 决定不做 dropped）",
		expect: "rg -n 'fn set_head' apps/oir/src/kernel/store/events.rs → 1 行；oir rewind → unexpected argument",
	}),
	checkpoint: feature({
		status: "gap",
		does: "checkpoint：会话树、子会话与 blob 的 JSON 导出/导入——M2 决定不做（dropped）",
		at: "crate::kernel::checkpoint（计划；M2 决定不做 dropped）",
		entry: "apps/oir/src/kernel/store/mod.rs",
		expect: "oir checkpoint → 报 unexpected argument（无子命令；手写解析器）",
	}),
	replay: feature({
		status: "gap",
		does: "replay：回放录制的模型请求用于测试",
		at: "crate::kernel::replay（计划）",
		entry: "apps/oir/src/kernel/llm/mod.rs",
		expect: "rg -n 'fn replay\\(|struct Replay|mod replay' apps/oir/src → 零命中（无会话回放模块）",
	}),
	timings: feature({
		status: "done",
		does: "per-step 延迟埋点：llm/stream.rs 记录请求发出→首个 content/thinking delta→流结束，assistant 事件 payload 附带 ttft_ms / decode_ms（不改 schema、不新增行）；离线 per-step 分析脚本已删",
		entry: "apps/oir/src/kernel/llm/stream.rs",
		ui: ["apps/oir/src/kernel/llm/types.rs", "apps/oir/src/kernel/agent/mod.rs"],
		api: "ttft_ms",
		expect: "cargo test -p oir llm_stream_reports_ttft_and_decode → 绿",
	}),
	compaction: feature({
		status: "done",
		does: "compaction：摘要事件 + keep_from 保留最近消息；cutoff/overflow 重试；OIR-220：compaction_request_with/replay_messages_with/estimate_visible_with/choose_cut_with 与消息构建共用 kernel/retain.rs 模型投影，token 估算按投影后长度",
		entry: "apps/oir/src/kernel/context/mod.rs",
		ui: ["apps/oir/src/kernel/context/mod.rs", "apps/oir/src/kernel/context/summary.rs", "apps/oir/src/kernel/context/tokens.rs", "apps/oir/src/kernel/agent/cache.rs", "apps/oir/src/kernel/retain.rs", "apps/oir/src/kernel/turn/compact.rs"],
		api: "keep_from",
		expect: "cargo test -p oir compaction → summary/keep_from/cutoff 重试测试绿；cargo test -p oir retain → 投影 token 估算/缓存等价/回读用例绿",
	}),
	control: feature({
		status: "done",
		does: "会话控制运行时：per-session running/steer/queue 状态；同会话重复 Run 报 already running；turn 结束后队列非空同连接续跑；steer 在 step 边界注入为 steer/user 消息；stop 取消 token 以 stop_reason=cancelled 结束并保持会话可恢复；list/show 输出会话摘要（show 含 stats 统计）",
		entry: "apps/oir/src/client/daemon/session.rs",
		ui: [
			"apps/oir/src/client/daemon/session_control.rs",
			"apps/oir/src/client/daemon/session_run.rs",
			"apps/oir/src/client/daemon/session_turn.rs",
			"apps/oir/src/kernel/turn/loop.rs",
		],
		api: "already running",
		expect: "cargo test -p oir → session registry/steer/queue/stop 测试绿；oir session show <id> → 含 state: running|idle 与 stats 统计行",
	}),
	stats: feature({
		status: "done",
		does: "可观测性：由事件派生的 SessionStats（tool_calls/tool_errors/inner_tool_calls/inner_tool_errors/poll_calls/retries/steps/stop_reasons）；codemode 内层计数写进外层 tool_result 的 stats，模型请求重试写 retry 事件；result JSON 的 stats 是本 turn 增量，session show 的 stats 是 head 路径累计",
		entry: "apps/oir/src/kernel/stats.rs",
		ui: [
			"apps/oir/src/kernel/stats.rs",
			"apps/oir/src/client/daemon/session_turn.rs",
			"apps/oir/src/client/daemon/session_control.rs",
			"apps/oir/src/client/cli/render.rs",
		],
		api: "SessionStats",
		expect: "cargo test -p oir stats → stats_derive_from_events 绿",
	}),
	title: feature({
		status: "todo",
		does: "title：按首轮对话生成并持久化会话标题",
		at: "crate::kernel::title（计划）",
		entry: "apps/oir/src/kernel/store/sessions.rs",
		expect: "rg -n 'TITLE' apps/oir/src/kernel/types.rs → 仅事件名字典项，无按首轮对话生成标题的逻辑",
	}),
});
