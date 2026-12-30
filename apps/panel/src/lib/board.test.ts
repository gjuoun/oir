import { test, expect } from "nsh/test";
import type { RenderBlock } from "./detail.ts";
import type { RootSessionRow } from "./sessions.ts";
import {
	BUCKETS,
	blockKey,
	bucketFor,
	countByBucket,
	lastPendingTool,
	readableText,
	relativeTime,
	rowsForBucket,
	toolSummary,
	totalCostMicro,
} from "./board.ts";

function row(id: string, status: string, costMicro: number): RootSessionRow {
	return {
		session: {
			id,
			created_ns: 0,
			updated_ns: 0,
			head: null,
			head_seq: 0,
			cwd: "",
			title: id,
			n_events: 0,
			parent_session: "",
			root_session: id,
			spawn_event: null,
			agent: "",
			name: id,
			model: "",
			effort: "",
			tokens_in_total: 0,
			tokens_out_total: 0,
			cost_micro_total: costMicro,
		},
		daemonLabel: "d",
		daemonBaseUrl: "http://127.0.0.1:1",
		status,
		statusDerived: false,
		statusSource: "job",
		descendantCount: null,
		directChildCount: null,
		tokensIn: 0,
		tokensOut: 0,
		costMicro,
		subtreeTokensIn: null,
		subtreeTokensOut: null,
		subtreeCostMicro: null,
		swarm: null,
	};
}

test("bucketFor maps daemon job statuses to the five board columns", () => {
	expect(BUCKETS.map((b) => b.id)).toEqual(["running", "queued", "done", "failed", "stopped"]);
	expect(bucketFor("running")).toBe("running");
	expect(bucketFor("queued")).toBe("queued");
	expect(bucketFor("done")).toBe("done");
	expect(bucketFor("error")).toBe("failed");
	expect(bucketFor("timeout")).toBe("failed");
	expect(bucketFor("killed")).toBe("stopped");
	expect(bucketFor("cancelled")).toBe("stopped");
	expect(bucketFor("unknown")).toBe("stopped");
	expect(bucketFor("")).toBe("stopped");
});

test("counts, per-bucket filtering and total cost", () => {
	const rows = [row("a", "running", 100), row("b", "error", 250), row("c", "done", 50), row("d", "killed", 0)];
	expect(countByBucket(rows)).toEqual({ running: 1, queued: 0, done: 1, failed: 1, stopped: 1 });
	expect(rowsForBucket(rows, "failed").map((r) => r.session.id)).toEqual(["b"]);
	expect(totalCostMicro(rows)).toBe(400);
});

test("relativeTime formats recent ages and blank timestamps", () => {
	const now = 1_700_000_000_000;
	expect(relativeTime(0, now)).toBe("—");
	expect(relativeTime(now * 1_000_000 - 5_000 * 1_000_000, now)).toBe("5s ago");
	expect(relativeTime(now * 1_000_000 - 120_000 * 1_000_000, now)).toBe("2m ago");
	expect(relativeTime(now * 1_000_000 - 3 * 3_600_000 * 1_000_000, now)).toBe("3h ago");
});

test("lastPendingTool finds the latest uncompleted tool call", () => {
	const blocks: RenderBlock[] = [
		{ type: "tool_call", toolCallId: "t1", name: "read", args: "", complete: true, unpaired: false, startSeq: 1, seqs: [1] },
		{ type: "tool_call", toolCallId: "t2", name: "bash", args: "{\"cmd\":\"ls\"}", complete: false, unpaired: false, startSeq: 2, seqs: [2] },
	];
	expect(lastPendingTool(blocks)).toBe("bash");
	expect(blockKey(blocks[1])).toBe("tool:t2");
	expect(toolSummary("  {\n  \"cmd\": \"ls\"  \n}")).toBe('{ "cmd": "ls" }');
});

test("readableText extracts text parts from content-array payloads", () => {
	expect(readableText("plain text")).toBe("plain text");
	expect(
		readableText(JSON.stringify({ content: [{ type: "text", text: "hello" }, { type: "tool_use", name: "x" }] })),
	).toBe("hello");
	expect(readableText("{not json")).toBe("{not json");
});

test("lastPendingTool is null when all tool calls completed", () => {
	const blocks: RenderBlock[] = [
		{ type: "tool_call", toolCallId: "t1", name: "read", args: "", complete: true, unpaired: false, startSeq: 1, seqs: [1] },
		{ type: "text", role: "assistant", text: "ok", seq: 2, seqs: [2] },
	];
	expect(lastPendingTool(blocks)).toBeNull();
});
