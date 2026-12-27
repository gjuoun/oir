// docs/features/areas/session.ts — 「session」7 行（原 docs/feature-map.md 表）。
// key 由 area 前缀派生：session-<segment>。
import { makeDsl } from "@gjuoun/domain-ts";
import type { OirFields } from "../map.ts";
import { STATUSES } from "../status.ts";

const { area, feature } = makeDsl<OirFields>(STATUSES);

export const session = area("session", {
	store: feature({
		status: "done",
		does: "SQLite event tree：sessions/events/blobs/projects schema 与攒批 append（后台 flusher 按动态 timer min 2ms/max 50ms/cap 64 批量事务写，flush 强制落盘，读合并 pending overlay）；set_head 先 flush 再在分支上移动 head；并发 session 共享 db 时 busy_timeout=5000、cache_size=-8；v5 建 idx_sessions_cwd_created 索引供 latest_session_for_cwd 单行查询；短 session id（s_+6 base36 共 8 字符，root/child 共用生成器、查库查重重摇，list 按 created_ns DESC）",
		entry: "crates/oir/src/kernel/store/mod.rs",
		ui: ["crates/oir/src/kernel/store/mod.rs", "crates/oir/src/kernel/store/schema.rs", "crates/oir/src/kernel/store/events.rs"],
		api: "CREATE TABLE IF NOT EXISTS events",
		fields: ["oi: src/Store.zig", "oi: src/sqlite.zig"],
		expect: "cargo test -p oir store → schema/open/events/sessions/blobs 测试绿",
	}),
	views: feature({
		status: "gap",
		does: "sessions/log 视图（会话列表与事件树输出）——M2 决定不做（dropped）",
		at: "crate::client::commands（计划；M2 决定不做 dropped）",
		entry: "crates/oir/src/client/cli/mod.rs",
		fields: ["oi: src/cli/commands.zig", "oi: src/checkpoint.zig"],
		expect: "oir sessions / oir log → 报 unexpected argument（无子命令；手写解析器）",
	}),
	rewind: feature({
		status: "gap",
		does: "rewind：setHead 移动分支 + 按 tool_result 文件快照还原——M2 决定不做（dropped）；store 已有 set_head 分支原语",
		entry: "crates/oir/src/kernel/store/events.rs",
		api: "fn set_head",
		at: "crate::kernel::rewind（计划；M2 决定不做 dropped）",
		fields: ["oi: src/rewind.zig"],
		expect: "rg -n 'fn set_head' crates/oir/src/kernel/store/events.rs → 1 行；oir rewind → unexpected argument",
	}),
	checkpoint: feature({
		status: "gap",
		does: "checkpoint：会话树、子会话与 blob 的 JSON 导出/导入——M2 决定不做（dropped）",
		at: "crate::kernel::checkpoint（计划；M2 决定不做 dropped）",
		entry: "crates/oir/src/kernel/store/mod.rs",
		fields: ["oi: src/checkpoint.zig"],
		expect: "oir checkpoint → 报 unexpected argument（无子命令；手写解析器）",
	}),
	replay: feature({
		status: "gap",
		does: "replay：回放录制的模型请求用于测试",
		at: "crate::kernel::replay（计划）",
		entry: "crates/oir/src/kernel/llm/mod.rs",
		fields: ["oi: src/replay.zig"],
		expect: "rg -n 'fn replay\\(|struct Replay|mod replay' crates/oir/src → 零命中（无会话回放模块）",
	}),
	timings: feature({
		status: "done",
		does: "per-step 延迟埋点：llm/stream.rs 记录请求发出→首个 content/thinking delta→流结束，assistant 事件 payload 附带 ttft_ms / decode_ms（不改 schema、不新增行）；scripts/perf-steps.py 从 events 算 model 往返 / 工具 / 后台等待的中位与 p90、TTFT、decode 与 tok/s",
		entry: "crates/oir/src/kernel/llm/stream.rs",
		ui: ["crates/oir/src/kernel/llm/types.rs", "crates/oir/src/kernel/agent/mod.rs", "scripts/perf-steps.py"],
		api: "ttft_ms",
		expect: "cargo test -p oir llm_stream_reports_ttft_and_decode → 绿；python3 scripts/perf-steps.py <db> 输出 ttft/decode 与 per-step 分布",
	}),
	compaction: feature({
		status: "done",
		does: "compaction：摘要事件 + keep_from 保留最近消息；cutoff/overflow 重试",
		entry: "crates/oir/src/kernel/context/mod.rs",
		ui: ["crates/oir/src/kernel/context/mod.rs", "crates/oir/src/kernel/turn/compact.rs"],
		api: "keep_from",
		fields: ["oi: src/context.zig", "oi: src/agent.zig"],
		expect: "cargo test -p oir compaction → summary/keep_from/cutoff 重试测试绿",
	}),
	control: feature({
		status: "done",
		does: "会话控制运行时：per-session running/steer/queue 状态；同会话重复 Run 报 already running；turn 结束后队列非空同连接续跑；steer 在 step 边界注入为 steer/user 消息；stop 取消 token 以 stop_reason=cancelled 结束并保持会话可恢复；list/show 输出会话摘要（show 含 stats 统计）",
		entry: "crates/oir/src/client/daemon/session.rs",
		ui: [
			"crates/oir/src/client/daemon/session_control.rs",
			"crates/oir/src/client/daemon/session_run.rs",
			"crates/oir/src/client/daemon/session_turn.rs",
			"crates/oir/src/kernel/turn/loop.rs",
		],
		api: "already running",
		fields: ["oi: src/main.zig", "oi: src/cli/commands.zig"],
		expect: "cargo test -p oir → session registry/steer/queue/stop 测试绿；oir session show <id> → 含 state: running|idle 与 stats 统计行",
	}),
	stats: feature({
		status: "done",
		does: "可观测性：由事件派生的 SessionStats（tool_calls/tool_errors/inner_tool_calls/inner_tool_errors/poll_calls/retries/steps/stop_reasons）；codemode 内层计数写进外层 tool_result 的 stats，模型请求重试写 retry 事件；result JSON 的 stats 是本 turn 增量，session show 的 stats 是 head 路径累计",
		entry: "crates/oir/src/kernel/stats.rs",
		ui: [
			"crates/oir/src/kernel/stats.rs",
			"crates/oir/src/client/daemon/session_turn.rs",
			"crates/oir/src/client/daemon/session_control.rs",
			"crates/oir/src/client/cli/render.rs",
			"scripts/bench-compare.py",
		],
		api: "SessionStats",
		fields: ["oi: src/Store.zig", "oi: src/cli/commands.zig"],
		expect: "cargo test -p oir stats → stats_derive_from_events 绿；python3 scripts/bench-compare.py <runs-dir> → 输出 oir vs pi 工具错误率/轮询率/每步延迟",
	}),
	title: feature({
		status: "todo",
		does: "title：按首轮对话生成并持久化会话标题",
		at: "crate::kernel::title（计划）",
		entry: "crates/oir/src/kernel/store/sessions.rs",
		fields: ["oi: src/title.zig"],
		expect: "rg -n 'TITLE' crates/oir/src/kernel/types.rs → 仅事件名字典项，无按首轮对话生成标题的逻辑",
	}),
});
