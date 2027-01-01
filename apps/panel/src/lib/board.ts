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

const BUCKET_BY_STATUS: Readonly<Record<string, BucketId>> = {
	running: "running",
	queued: "queued",
	done: "done",
	error: "failed",
	timeout: "failed",
};

export function bucketFor(status: string): BucketId {
	const key = (status ?? "").trim().toLowerCase();
	return Object.hasOwn(BUCKET_BY_STATUS, key) ? BUCKET_BY_STATUS[key] : "stopped";
}

const TONE_BY_STATUS: Readonly<Record<string, Tone>> = {
	running: "primary",
	live: "primary",
	connected: "primary",
	queued: "warning",
	connecting: "warning",
	reconnecting: "warning",
	done: "success",
	error: "error",
	timeout: "error",
};

export function toneForStatus(status: string): Tone {
	const key = (status ?? "").trim().toLowerCase();
	return Object.hasOwn(TONE_BY_STATUS, key) ? TONE_BY_STATUS[key] : "muted";
}

const TONE_BY_CONNECTION: Readonly<Record<string, Tone>> = {
	connected: "success",
	connecting: "warning",
	error: "error",
};

export function connectionTone(status: string): Tone {
	return Object.hasOwn(TONE_BY_CONNECTION, status) ? TONE_BY_CONNECTION[status] : "muted";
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
	let value = Math.floor(Math.max(0, nowMs - ms) / 1000);
	for (const [limit, suffix] of [[60, "s"], [60, "m"], [24, "h"], [30, "d"]] as const) {
		if (value < limit) return `${value}${suffix} ago`;
		value = Math.floor(value / limit);
	}
	return new Date(ms).toISOString().slice(0, 10);
}

export function blockKey(block: RenderBlock): string {
	if (block.type === "tool_call") return `tool:${block.toolCallId}`;
	return `${block.type}:${block.seq}`;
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
