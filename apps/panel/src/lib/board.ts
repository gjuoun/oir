// Presentation helpers for the read-only observation board: status buckets,
// counts/cost totals, relative timestamps, and conversation block helpers.
// Pure functions only — data-fetch semantics live in sessions.ts/detail.ts.
import type { RenderBlock } from "./detail.ts";
import type { RootSessionRow } from "./sessions.ts";

export type BucketId = "running" | "queued" | "done" | "failed" | "stopped";

export interface BucketDef {
	id: BucketId;
	label: string;
	tone: Tone;
}

export type Tone = "primary" | "success" | "warning" | "error" | "muted" | "hollow";

export const BUCKETS: readonly BucketDef[] = [
	{ id: "running", label: "Running", tone: "primary" },
	{ id: "queued", label: "Queued", tone: "hollow" },
	{ id: "done", label: "Done", tone: "success" },
	{ id: "failed", label: "Failed", tone: "error" },
	{ id: "stopped", label: "Stopped · Unknown", tone: "muted" },
];

export function bucketFor(status: string): BucketId {
	switch ((status ?? "").trim().toLowerCase()) {
		case "running":
			return "running";
		case "queued":
			return "queued";
		case "done":
			return "done";
		case "error":
		case "timeout":
			return "failed";
		default:
			return "stopped";
	}
}

export function toneForStatus(status: string): Tone {
	switch ((status ?? "").trim().toLowerCase()) {
		case "running":
		case "live":
		case "connected":
			return "primary";
		case "queued":
		case "connecting":
		case "reconnecting":
			return "warning";
		case "done":
			return "success";
		case "error":
		case "timeout":
			return "error";
		default:
			return "muted";
	}
}

export function connectionTone(status: string): Tone {
	switch (status) {
		case "connected":
			return "success";
		case "connecting":
			return "warning";
		case "error":
			return "error";
		default:
			return "muted";
	}
}

export function countByBucket(rows: readonly RootSessionRow[]): Record<BucketId, number> {
	const counts: Record<BucketId, number> = { running: 0, queued: 0, done: 0, failed: 0, stopped: 0 };
	for (const row of rows) counts[bucketFor(row.status)] += 1;
	return counts;
}

export function rowsForBucket(
	rows: readonly RootSessionRow[],
	bucket: BucketId,
): RootSessionRow[] {
	return rows.filter((row) => bucketFor(row.status) === bucket);
}

export function totalCostMicro(rows: readonly RootSessionRow[]): number {
	let total = 0;
	for (const row of rows) total += row.costMicro ?? 0;
	return total;
}

export function relativeTime(ns: number, nowMs: number = Date.now()): string {
	if (!ns || ns <= 0) return "—";
	const ms = ns / 1_000_000;
	const diff = Math.max(0, nowMs - ms);
	const sec = Math.floor(diff / 1000);
	if (sec < 60) return `${sec}s ago`;
	const min = Math.floor(sec / 60);
	if (min < 60) return `${min}m ago`;
	const hr = Math.floor(min / 60);
	if (hr < 24) return `${hr}h ago`;
	const days = Math.floor(hr / 24);
	if (days < 30) return `${days}d ago`;
	return new Date(ms).toISOString().slice(0, 10);
}

export function blockKey(block: RenderBlock): string {
	switch (block.type) {
		case "text":
			return `text:${block.seq}`;
		case "tool_call":
			return `tool:${block.toolCallId}`;
		case "run_started":
		case "run_finished":
			return `${block.type}:${block.seq}`;
		case "custom":
			return `custom:${block.seq}`;
	}
}

export function stringifyValue(v: unknown): string {
	if (typeof v === "string") return v;
	try {
		return JSON.stringify(v, null, 2) ?? String(v);
	} catch {
		return String(v);
	}
}

/** Assistant events may carry an OpenAI-style content array as JSON;
 * show the text parts when they do, otherwise the raw string unchanged. */
export function readableText(raw: string): string {
	const s = (raw ?? "").trim();
	if (!s.startsWith("{") || !s.includes('"content"')) return raw ?? "";
	try {
		const parsed: unknown = JSON.parse(s);
		if (!parsed || typeof parsed !== "object") return raw ?? "";
		const content = (parsed as { content?: unknown }).content;
		if (!Array.isArray(content)) return raw ?? "";
		const parts: string[] = [];
		for (const item of content) {
			if (!item || typeof item !== "object") continue;
			const rec = item as Record<string, unknown>;
			if (rec.type === "text" && typeof rec.text === "string") parts.push(rec.text);
		}
		return parts.length > 0 ? parts.join("\n\n") : raw ?? "";
	} catch {
		return raw ?? "";
	}
}

export function toolSummary(args: string): string {
	const flat = (args ?? "").replace(/\s+/g, " ").trim();
	if (!flat) return "";
	return flat.length > 60 ? `${flat.slice(0, 60)}…` : flat;
}

/** Name of the last uncompleted tool call in the conversation, if any. */
export function lastPendingTool(blocks: readonly RenderBlock[]): string | null {
	for (let i = blocks.length - 1; i >= 0; i--) {
		const b = blocks[i];
		if (b.type === "tool_call" && !b.complete) return b.name;
	}
	return null;
}
