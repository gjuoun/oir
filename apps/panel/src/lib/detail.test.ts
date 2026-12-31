import { test, expect } from "nsh/test";
import {
	SessionEventFeed,
	buildRenderBlocks,
	isStreamingTail,
	groupRenderBlocks,
	dedupeAndSortBySeq,
	extractPayloadText,
	fetchAllHistory,
	findSeqGaps,
	flattenJobTree,
	formatTokenCount,
	headerRows,
	mergeBySeq,
	normalizeAnyEvent,
	normalizeRestEvent,
	normalizeStreamEvent,
	tabsFromJobs,
	loadSessionDetail,
} from "./detail.ts";
import type { JobTreeNode, SessionEvent, SessionSummary } from "./client.ts";
import type { RenderBlock } from "./detail.ts";

function ev(seq: number, kind: string, payload: unknown, over: Partial<SessionEvent> = {}): SessionEvent {
	return {
		id: seq,
		parent_id: null,
		session_id: "s1",
		seq,
		depth: 0,
		ts_ns: seq * 1000,
		kind,
		job_status: null,
		job_ref: null,
		tokens_in: 0,
		tokens_out: 0,
		cost_micro: 0,
		tainted: false,
		payload,
		...over,
	};
}

function summary(over: Partial<SessionSummary> = {}): SessionSummary {
	return {
		id: "s1",
		created_ns: 1,
		updated_ns: 2,
		head: null,
		head_seq: 1500,
		cwd: "/work/proj",
		title: "My session",
		n_events: 1500,
		parent_session: "parent9",
		root_session: "root9",
		spawn_event: 3,
		agent: "runner",
		name: "s1",
		model: "model-x",
		effort: "high",
		tokens_in_total: 1234567,
		tokens_out_total: 89012,
		cost_micro_total: 1234567,
		...over,
	};
}

test("header: tokens grouped, agreeing numerically with summary", () => {
	const s = summary();
	const rows = new Map(headerRows(s).map((r) => [r.label, r.value]));
	expect(rows.get("Model")).toBe("model-x");
	expect(rows.get("Effort")).toBe("high");
	expect(rows.get("CWD")).toBe("/work/proj");
	expect(rows.get("Parent session")).toBe("parent9");
	expect(rows.get("Root session")).toBe("root9");
	expect(rows.get("Tokens in")).toBe("1,234,567");
	expect(rows.get("Tokens out")).toBe("89,012");
	expect(rows.has("Cost")).toBe(false);
	// Round-trip: formatted values parse back to the exact summary fields.
	expect(Number((rows.get("Tokens in") ?? "").replace(/,/g, ""))).toBe(s.tokens_in_total);
	expect(Number((rows.get("Tokens out") ?? "").replace(/,/g, ""))).toBe(s.tokens_out_total);
	expect(formatTokenCount(0)).toBe("0");
	expect(formatTokenCount(1000)).toBe("1,000");
});

test("history paging: >1000 events across 2 pages, no truncation, no gap", async () => {
	const total = 1500;
	const all = Array.from({ length: total }, (_, i) => ev(i + 1, "assistant", { content: `m${i + 1}` }));
	const calls: { since: number; limit: number }[] = [];
	const fetchPage = async (sinceSeq: number, limit: number) => {
		calls.push({ since: sinceSeq, limit });
		const clamped = Math.min(1000, Math.max(1, limit));
		const pageEvents = all.filter((e) => e.seq > sinceSeq).slice(0, clamped);
		const next = pageEvents.length ? pageEvents[pageEvents.length - 1].seq : sinceSeq;
		return {
			session_id: "s1",
			since_seq: sinceSeq,
			events: pageEvents,
			next_since_seq: next,
			has_more: next < total,
		};
	};
	const r = await fetchAllHistory(fetchPage);
	expect(r.pages).toBe(2);
	expect(r.events.length).toBe(total);
	expect(r.nextSinceSeq).toBe(total);
	expect(findSeqGaps(r.events)).toEqual([]);
	expect(r.events[0].seq).toBe(1);
	expect(r.events[total - 1].seq).toBe(total);
	expect(calls).toEqual([
		{ since: 0, limit: 1000 },
		{ since: 1000, limit: 1000 },
	]);
});

test("history paging: stalled cursor (has_more, no progress) throws instead of truncating", async () => {
	let threw = "";
	try {
		await fetchAllHistory(async (since: number) => ({
			session_id: "s1",
			since_seq: since,
			events: [ev(since + 1, "user", "x")],
			next_since_seq: since,
			has_more: true,
		}));
	} catch (e) {
		threw = e instanceof Error ? e.message : String(e);
	}
	expect(threw).toContain("refusing to truncate");
});

test("seam: live overlap with history dedupes by seq; resume cursor is max seq", () => {
	const history = [ev(1, "user", { content: "hi" }), ev(2, "assistant", { content: "yo" }), ev(3, "assistant", { content: "there" })].map(normalizeRestEvent);
	const feed = new SessionEventFeed(history, 3);
	// Seam overlap: seq 2,3 replayed by SSE, plus new seq 4.
	feed.addLiveRaw({ type: "TEXT_MESSAGE_CONTENT", role: "assistant", messageId: "s1:2", contentDelta: "yo", seq: 2, session_id: "s1" });
	feed.addLiveRaw({ type: "TEXT_MESSAGE_CONTENT", role: "assistant", messageId: "s1:4", contentDelta: "next", seq: 4, session_id: "s1" });
	const seqs = feed.getEvents().map((e) => e.seq);
	expect(seqs).toEqual([1, 2, 3, 4]);
	expect(feed.resumeSeq()).toBe(4);
	const merged = mergeBySeq(history, history.slice(1));
	expect(merged.map((e) => e.seq)).toEqual([1, 2, 3]);
	expect(dedupeAndSortBySeq([3, 1, 2, 2].map((seq) => ({ seq })))).toEqual([{ seq: 1 }, { seq: 2 }, { seq: 3 }]);
});

test("out-of-order live frames are re-sequenced by seq", () => {
	const feed = new SessionEventFeed([normalizeRestEvent(ev(1, "user", "a"))], 1);
	feed.addLiveRaw({ type: "TEXT_MESSAGE_CONTENT", role: "assistant", messageId: "s1:4", contentDelta: "d", seq: 4, session_id: "s1" });
	feed.addLiveRaw({ type: "TEXT_MESSAGE_CONTENT", role: "assistant", messageId: "s1:2", contentDelta: "b", seq: 2, session_id: "s1" });
	feed.addLiveRaw({ type: "TEXT_MESSAGE_CONTENT", role: "assistant", messageId: "s1:3", contentDelta: "c", seq: 3, session_id: "s1" });
	expect(feed.getEvents().map((e) => e.seq)).toEqual([1, 2, 3, 4]);
	expect(feed.getEvents().map((e) => e.text)).toEqual(["a", "b", "c", "d"]);
	expect(feed.resumeSeq()).toBe(4);
});

test("tool pairing (REST vocab): tool_use + tool_call_args x2 + tool_result under one block", () => {
	const events = [
		ev(1, "tool_use", { tool_call_id: "call-1", name: "bash" }),
		ev(2, "tool_call_args", { tool_call_id: "call-1", delta: '{"cmd":' }),
		ev(3, "tool_call_args", { tool_call_id: "call-1", delta: '"ls"}' }),
		ev(4, "tool_result", { tool_call_id: "call-1", content: "file.txt" }),
	].map(normalizeRestEvent);
	const blocks = buildRenderBlocks(events);
	expect(blocks.length).toBe(1);
	const b = blocks[0];
	expect(b.type).toBe("tool_call");
	if (b.type === "tool_call") {
		expect(b.toolCallId).toBe("call-1");
		expect(b.name).toBe("bash");
		expect(b.args).toBe('{"cmd":"ls"}');
		expect(b.result).toBe("file.txt");
		expect(b.complete).toBe(true);
		expect(b.seqs).toEqual([1, 2, 3, 4]);
	}
	// tool_call spelling also starts a call; fallback id is <session>:<seq>, unpaired result degrades.
	const alt = buildRenderBlocks([
		normalizeRestEvent(ev(5, "tool_call", { name: "read" })),
		normalizeRestEvent(ev(6, "tool_result", { tool_call_id: "orphan", content: "x" })),
	]);
	expect(alt.length).toBe(2);
	if (alt[0].type === "tool_call") expect(alt[0].toolCallId).toBe("s1:5");
	if (alt[1].type === "tool_call") {
		expect(alt[1].unpaired).toBe(true);
		expect(alt[1].result).toBe("x");
	}
});

test("tool pairing (SSE vocab): TOOL_CALL_START/ARGS/RESULT pair by toolCallId", () => {
	const data = [
		{ type: "TOOL_CALL_START", toolCallId: "tc-9", toolCallName: "grep", seq: 1, session_id: "s1" },
		{ type: "TOOL_CALL_ARGS", toolCallId: "tc-9", delta: "pat", seq: 2, session_id: "s1" },
		{ type: "TOOL_CALL_ARGS", toolCallId: "tc-9", delta: "tern", seq: 3, session_id: "s1" },
		{ type: "TOOL_CALL_RESULT", toolCallId: "tc-9", content: "hit", seq: 4, session_id: "s1" },
	].map((d) => normalizeStreamEvent(d)!);
	const blocks = buildRenderBlocks(data);
	expect(blocks.length).toBe(1);
	const b = blocks[0];
	expect(b.type).toBe("tool_call");
	if (b.type === "tool_call") {
		expect(b.name).toBe("grep");
		expect(b.args).toBe("pattern");
		expect(b.result).toBe("hit");
		expect(b.complete).toBe(true);
	}
	// Mixed vocabularies for the same id still pair (history REST + live SSE).
	const mixed = buildRenderBlocks([
		normalizeRestEvent(ev(1, "tool_use", { tool_call_id: "m1", name: "bash" })),
		normalizeAnyEvent({ type: "TOOL_CALL_ARGS", toolCallId: "m1", delta: "ls", seq: 2, session_id: "s1" })!,
		normalizeAnyEvent({ type: "TOOL_CALL_RESULT", toolCallId: "m1", content: "done", seq: 3, session_id: "s1" })!,
	]);
	expect(mixed.length).toBe(1);
	if (mixed[0].type === "tool_call") expect(mixed[0].args).toBe("ls");
});

test("text, turn boundaries, and CUSTOM passthrough (both vocabularies)", () => {
	// REST
	const rest = buildRenderBlocks([
		normalizeRestEvent(ev(1, "turn_start", {})),
		normalizeRestEvent(ev(2, "user", { content: "hello" })),
		normalizeRestEvent(ev(3, "assistant", "raw assistant text")),
		normalizeRestEvent(ev(4, "weird_kind", { odd: [1, 2] })),
		normalizeRestEvent(ev(5, "turn_end", {})),
	]);
	expect(rest.map((b) => b.type)).toEqual(["run_started", "text", "text", "custom", "run_finished"]);
	if (rest[1].type === "text") {
		expect(rest[1].role).toBe("user");
		expect(rest[1].text).toBe("hello");
	}
	if (rest[3].type === "custom") {
		expect(rest[3].name).toBe("weird_kind");
		expect(rest[3].value).toEqual({ odd: [1, 2] });
	}
	// SSE: deltas sharing messageId merge; CUSTOM value passes through untouched.
	const value = { nested: { deep: true }, list: [3, 1] };
	const sse = buildRenderBlocks([
		normalizeStreamEvent({ type: "RUN_STARTED", runId: "r1", seq: 1, session_id: "s1" })!,
		normalizeStreamEvent({ type: "TEXT_MESSAGE_CONTENT", role: "user", messageId: "s1:2", contentDelta: "hel", seq: 2, session_id: "s1" })!,
		normalizeStreamEvent({ type: "TEXT_MESSAGE_CONTENT", role: "user", messageId: "s1:2", contentDelta: "lo", seq: 3, session_id: "s1" })!,
		normalizeStreamEvent({ type: "CUSTOM", name: "telemetry", value, seq: 4, session_id: "s1" })!,
		normalizeStreamEvent({ type: "RUN_FINISHED", runId: "r1", seq: 5, session_id: "s1" })!,
	]);
	expect(sse.map((b) => b.type)).toEqual(["run_started", "text", "custom", "run_finished"]);
	if (sse[1].type === "text") expect(sse[1].text).toBe("hello");
	if (sse[2].type === "custom") {
		expect(sse[2].name).toBe("telemetry");
		expect(sse[2].value).toBe(value);
	}
	expect(extractPayloadText({ text: "t" })).toBe("t");
	expect(extractPayloadText({ content: "c", text: "t" })).toBe("c");
	expect(extractPayloadText("plain")).toBe("plain");
});

function toolB(startSeq: number, complete = true): RenderBlock {
	return {
		type: "tool_call",
		toolCallId: "call-" + startSeq,
		name: "bash",
		args: "{}",
		startSeq,
		seqs: [startSeq],
		complete,
		unpaired: false,
	};
}

function textB(seq: number): RenderBlock {
	return { type: "text", role: "assistant", text: "hi", seq, seqs: [seq] };
}

test("grouping: empty input stays empty", () => {
	expect(groupRenderBlocks([])).toEqual([]);
});

test("grouping: single tool call stays ungrouped", () => {
	const out = groupRenderBlocks([toolB(1)]);
	expect(out.length).toBe(1);
	expect(out[0].type).toBe("tool_call");
});

test("grouping: two adjacent tool calls form one group", () => {
	const out = groupRenderBlocks([toolB(1), toolB(2)]);
	expect(out.length).toBe(1);
	const g = out[0];
	expect(g.type).toBe("tool_group");
	if (g.type === "tool_group") {
		expect(g.blocks.length).toBe(2);
		expect(g.complete).toBe(true);
		expect(g.key).toBe("toolgroup:1");
	}
});

test("grouping: text breaks a run", () => {
	const out = groupRenderBlocks([toolB(1), textB(2), toolB(3)]);
	expect(out.map((b) => b.type)).toEqual(["tool_call", "text", "tool_call"]);
});

test("grouping: run_finished breaks a run", () => {
	const out = groupRenderBlocks([toolB(1), { type: "run_finished", runId: "r1", seq: 2 }, toolB(3)]);
	expect(out.map((b) => b.type)).toEqual(["tool_call", "run_finished", "tool_call"]);
});

test("grouping: incomplete group is not complete", () => {
	const out = groupRenderBlocks([toolB(1, true), toolB(2, false)]);
	expect(out.length).toBe(1);
	const g = out[0];
	if (g.type === "tool_group") expect(g.complete).toBe(false);
	else expect(g.type).toBe("tool_group");
});

test("grouping: key stable after append", () => {
	const before = groupRenderBlocks([toolB(1), toolB(2)])[0];
	const after = groupRenderBlocks([toolB(1), toolB(2), toolB(3)])[0];
	const afterText = groupRenderBlocks([toolB(1), toolB(2), textB(3)])[0];
	expect(before.type).toBe("tool_group");
	expect(after.type).toBe("tool_group");
	if (before.type === "tool_group" && after.type === "tool_group") expect(after.key).toBe(before.key);
	expect(afterText.type).toBe("tool_group");
	if (before.type === "tool_group" && afterText.type === "tool_group") expect(afterText.key).toBe(before.key);
	if (after.type === "tool_group") expect(after.blocks.length).toBe(3);
});

test("streaming tail: history tail stays non-streaming when tool_result merges into an earlier block", () => {
	const history = [
		normalizeRestEvent(ev(2, "tool_use", { tool_call_id: "c1", name: "bash" })),
		normalizeRestEvent(ev(5, "assistant", { content: "tail text" })),
	];
	const merged = normalizeRestEvent(ev(9, "tool_result", { tool_call_id: "c1", content: "done" }));
	const blocks = buildRenderBlocks([...history, merged]);
	const last = blocks[blocks.length - 1];
	expect(last.type).toBe("text");
	expect(isStreamingTail(blocks, 5)).toBe(false);
});

test("streaming tail: live-appended assistant text is streaming", () => {
	const history = [
		normalizeRestEvent(ev(2, "tool_use", { tool_call_id: "c1", name: "bash" })),
		normalizeRestEvent(ev(5, "assistant", { content: "tail text" })),
	];
	const live = normalizeRestEvent(ev(10, "assistant", { content: "more text" }));
	const blocks = buildRenderBlocks([...history, live]);
	expect(isStreamingTail(blocks, 5)).toBe(true);
	expect(isStreamingTail([{ type: "text", role: "assistant", text: "tail more", seq: 5, seqs: [5, 10] }], 5)).toBe(true);
});

test("streaming tail: non-text or non-assistant last block is never streaming", () => {
	expect(isStreamingTail([textB(3), toolB(10)], 5)).toBe(false);
	expect(isStreamingTail([], 5)).toBe(false);
	expect(isStreamingTail([{ type: "text", role: "user", text: "hi", seq: 10, seqs: [10] }], 5)).toBe(false);
});
test("job tree: flattening preserves API parent/child order and depth", () => {
	const s = (id: string, parent: string) => summary({ id, parent_session: parent, root_session: "root" });
	const job = (sessionId: string, status: string) => ({
		spawn_event_id: 1,
		session_id: sessionId,
		parent_session: "",
		root_session: "root",
		kind: "child",
		agent: "runner",
		name: sessionId,
		status,
		created_ns: 1,
		updated_ns: 2,
		ended_ns: null,
		n_events: 1,
	});
	const tree: JobTreeNode[] = [
		{
			job: job("root", "running"),
			session: s("root", ""),
			children: [
				{
					job: job("childA", "running"),
					session: s("childA", "root"),
					children: [{ job: job("grandA", "completed"), session: s("grandA", "childA"), children: [] }],
				},
				{ job: job("childB", "failed"), session: s("childB", "root"), children: [] },
			],
		},
	];
	const flat = flattenJobTree(tree);
	expect(flat.map((r) => r.sessionId)).toEqual(["root", "childA", "grandA", "childB"]);
	expect(flat.map((r) => r.depth)).toEqual([0, 1, 2, 1]);
	expect(flat.map((r) => r.status)).toEqual(["running", "running", "completed", "failed"]);
	expect(flat[2].session?.parent_session).toBe("childA");
	const tabs = tabsFromJobs("root", { root_session: "root", root: s("root", ""), sessions: [], jobs: [], tree });
	expect(tabs.map((t) => t.sessionId)).toEqual(["root", "childA", "grandA", "childB"]);
	expect(tabs[0].status).toBe("running");
	expect(tabs[1].label).toBe("My session");
	expect(tabsFromJobs("root", null)).toEqual([{ sessionId: "root", label: "root", status: "" }]);
	const dupTree: JobTreeNode[] = [
		{
			job: { spawn_event_id: 1, session_id: "root", parent_session: "", root_session: "root", kind: "child", agent: "runner", name: "root", status: "running", created_ns: 1, updated_ns: 2, ended_ns: null, n_events: 1 },
			session: s("root", ""),
			children: [
				{ job: { spawn_event_id: 2, session_id: "", parent_session: "root", root_session: "root", kind: "child", agent: "runner", name: "", status: "running", created_ns: 1, updated_ns: 2, ended_ns: null, n_events: 1 }, session: null, children: [] },
				{ job: { spawn_event_id: 3, session_id: "kid", parent_session: "root", root_session: "root", kind: "child", agent: "runner", name: "kid", status: "done", created_ns: 1, updated_ns: 2, ended_ns: null, n_events: 1 }, session: s("kid", "root"), children: [] },
				{ job: { spawn_event_id: 4, session_id: "kid", parent_session: "root", root_session: "root", kind: "child", agent: "runner", name: "kid", status: "done", created_ns: 1, updated_ns: 2, ended_ns: null, n_events: 1 }, session: s("kid", "root"), children: [] },
			],
		},
	];
	expect(tabsFromJobs("root", { root_session: "root", root: null, sessions: [], jobs: [], tree: dupTree }).map((t) => t.sessionId)).toEqual(["root", "kid"]);
});
test("real kernel shapes: tool_use id pairs with tool_result tool_use_id + payload name", () => {
	const start = normalizeRestEvent(ev(1, "tool_use", { id: "t1", name: "read", input: { path: "a.txt" } }));
	expect(start.toolCallId).toBe("t1");
	const result = normalizeRestEvent(
		ev(2, "tool_result", { tool_use_id: "t1", name: "read", content: "hello file", is_error: false }),
	);
	expect(result.toolCallId).toBe("t1");
	expect(result.toolCallName).toBe("read");
	const blocks = buildRenderBlocks([start, result]);
	expect(blocks.length).toBe(1);
	if (blocks[0].type === "tool_call") {
		expect(blocks[0].toolCallId).toBe("t1");
		expect(blocks[0].name).toBe("read");
		expect(blocks[0].result).toBe("hello file");
		expect(blocks[0].complete).toBe(true);
		expect(blocks[0].unpaired).toBe(false);
		expect(blocks[0].seqs).toEqual([1, 2]);
	}
	const sse = normalizeStreamEvent({
		type: "TOOL_CALL_RESULT",
		payload: { tool_use_id: "t1", name: "read", content: "hello file" },
		seq: 2,
		session_id: "s1",
	})!;
	expect(sse.toolCallId).toBe("t1");
	expect(sse.toolCallName).toBe("read");
	const lone = buildRenderBlocks([result]);
	expect(lone.length).toBe(1);
	if (lone[0].type === "tool_call") {
		expect(lone[0].name).toBe("read");
		expect(lone[0].unpaired).toBe(true);
	}
});

test("loadSessionDetail: rootSessionId routes the single jobs request to the root", async () => {
	const jobsCalls: string[] = [];
	const client = {
		getSession: async (id: string) => summary({ id }),
		getSessionEvents: async () => ({ session_id: "kid", since_seq: 0, events: [], next_since_seq: 0, has_more: false }),
		getSessionJobs: async (id: string) => {
			jobsCalls.push(id);
			return { root_session: "root", root: null, sessions: [], jobs: [], tree: [] };
		},
	};
	const data = await loadSessionDetail(client, "kid", { rootSessionId: "root" });
	expect(jobsCalls).toEqual(["root"]);
	expect(data.summary.id).toBe("kid");
	expect(data.jobs?.root_session).toBe("root");
	const jobsCalls2: string[] = jobsCalls;
	jobsCalls2.length = 0;
	await loadSessionDetail(client, "kid");
	expect(jobsCalls2).toEqual(["kid"]);
});
