// Session-detail data layer (t05): summary header formatting, full-history
// paging, history->live seam merge, REST/SSE event normalization, tool-call
// pairing, and job-tree flattening. Pure helpers take injected fetch/stream
// functions so they are unit-testable with stub fixtures. Read-only: every
// request here is a GET.
import { redactToken } from "./errors.ts";
import type {
	JobInfo,
	JobTreeNode,
	SessionEvent,
	SessionEventsResponse,
	SessionJobsResponse,
	SessionSummary,
	StreamEvent,
} from "./types.ts";

export function formatTokenCount(n: number): string {
	const v = Number.isFinite(n) ? Math.trunc(n) : 0;
	const sign = v < 0 ? "-" : "";
	const digits = String(Math.abs(v));
	let out = "";
	for (let i = 0; i < digits.length; i++) {
		if (i > 0 && (digits.length - i) % 3 === 0) out += ",";
		out += digits[i];
	}
	return sign + out;
}


export interface HeaderRow {
	label: string;
	value: string;
}

export function headerRows(s: SessionSummary): HeaderRow[] {
	return [
		{ label: "Session", value: s.id },
		{ label: "Title", value: s.title || "—" },
		{ label: "Model", value: s.model || "—" },
		{ label: "Effort", value: s.effort || "—" },
		{ label: "Agent", value: s.agent || "—" },
		{ label: "CWD", value: s.cwd || "—" },
		{ label: "Parent session", value: s.parent_session || "—" },
		{ label: "Root session", value: s.root_session || "—" },
		{ label: "Events", value: formatTokenCount(s.n_events ?? 0) },
		{ label: "Tokens in", value: formatTokenCount(s.tokens_in_total ?? 0) },
		{ label: "Tokens out", value: formatTokenCount(s.tokens_out_total ?? 0) },
		{ label: "Head seq", value: formatTokenCount(s.head_seq ?? 0) },
	];
}

function asRecord(v: unknown): Record<string, unknown> | null {
	return v !== null && typeof v === "object" && !Array.isArray(v)
		? (v as Record<string, unknown>)
		: null;
}

function stringField(obj: Record<string, unknown> | null, keys: readonly string[]): string | undefined {
	if (!obj) return undefined;
	for (const k of keys) {
		const v = obj[k];
		if (typeof v === "string") return v;
		if (typeof v === "number" && Number.isFinite(v)) return String(v);
	}
	return undefined;
}

export function extractPayloadText(payload: unknown): string {
	if (typeof payload === "string") return payload;
	const obj = asRecord(payload);
	const t = stringField(obj, ["content", "text"]);
	if (t !== undefined) return t;
	if (obj || Array.isArray(payload)) {
		try {
			return JSON.stringify(payload) ?? "";
		} catch {
			return "";
		}
	}
	if (payload === null || payload === undefined) return "";
	return String(payload);
}

function valueToText(v: unknown): string {
	if (typeof v === "string") return v;
	if (v === null || v === undefined) return "";
	try {
		return JSON.stringify(v) ?? String(v);
	} catch {
		return String(v);
	}
}

export function toolCallIdFor(payload: unknown, sessionId: string, seq: number): string {
	const fromPayload = stringField(asRecord(payload), ["tool_call_id", "tool_use_id", "toolCallId", "id"]);
	if (fromPayload !== undefined && fromPayload !== "") return fromPayload;
	return `${sessionId}:${seq}`;
}

function toolCallNameFor(payload: unknown): string {
	return stringField(asRecord(payload), ["name", "tool_name", "tool"]) || "tool";
}

export type NormalizedCategory =
	| "text"
	| "tool_call_start"
	| "tool_call_args"
	| "tool_call_result"
	| "run_started"
	| "run_finished"
	| "custom";

export interface NormalizedEvent {
	category: NormalizedCategory;
	seq: number;
	sessionId: string;
	tsNs: number;
	kind: string;
	type: string;
	role?: string;
	text?: string;
	messageId?: string;
	toolCallId?: string;
	toolCallName?: string;
	delta?: string;
	content?: string;
	runId?: string;
	customName?: string;
	customValue?: unknown;
	payload: unknown;
}

const SSE_TYPES: ReadonlySet<string> = new Set([
	"TEXT_MESSAGE_CONTENT",
	"TOOL_CALL_START",
	"TOOL_CALL_ARGS",
	"TOOL_CALL_RESULT",
	"RUN_STARTED",
	"RUN_FINISHED",
	"CUSTOM",
]);

function restCategory(kind: string): NormalizedCategory | null {
	switch (kind) {
		case "user":
		case "assistant":
			return "text";
		case "tool_use":
		case "tool_call":
			return "tool_call_start";
		case "tool_call_args":
		case "tool_call_update":
			return "tool_call_args";
		case "tool_result":
			return "tool_call_result";
		case "turn_start":
		case "run_started":
			return "run_started";
		case "turn_end":
		case "run_finished":
			return "run_finished";
		default:
			return null;
	}
}

export function normalizeRestEvent(ev: SessionEvent): NormalizedEvent {
	const kind = ev.kind ?? "";
	const payload = ev.payload;
	const obj = asRecord(payload);
	const sessionId = ev.session_id ?? "";
	const seq = ev.seq ?? 0;
	const messageId = `${sessionId}:${seq}`;
	const base: NormalizedEvent = {
		category: "custom",
		seq,
		sessionId,
		tsNs: ev.ts_ns ?? 0,
		kind,
		type: "",
		messageId,
		payload,
	};
	const cat = restCategory(kind);
	if (cat === "text") {
		return { ...base, category: "text", role: kind, text: extractPayloadText(payload) };
	}
	if (cat === "tool_call_start") {
		return {
			...base,
			category: cat,
			toolCallId: toolCallIdFor(payload, sessionId, seq),
			toolCallName: toolCallNameFor(payload),
		};
	}
	if (cat === "tool_call_args") {
		const delta =
			stringField(obj, ["delta", "args"]) ??
			(typeof obj?.input !== "undefined" ? valueToText(obj.input) : undefined) ??
			extractPayloadText(payload);
		return { ...base, category: cat, toolCallId: toolCallIdFor(payload, sessionId, seq), delta };
	}
	if (cat === "tool_call_result") {
		const content =
			stringField(obj, ["content", "text", "result", "output"]) ??
			extractPayloadText(payload);
		return { ...base, category: cat, toolCallId: toolCallIdFor(payload, sessionId, seq), toolCallName: toolCallNameFor(payload), content, role: "tool" };
	}
	if (cat === "run_started" || cat === "run_finished") {
		const runId = stringField(obj, ["runId", "run_id", "id"]) ?? messageId;
		return { ...base, category: cat, runId };
	}
	return { ...base, category: "custom", customName: kind, customValue: payload };
}

export function normalizeStreamEvent(
	data: unknown,
	meta?: { seq?: number; sessionId?: string; eventName?: string },
): NormalizedEvent | null {
	const obj = asRecord(data);
	const type =
		(obj && typeof obj.type === "string" ? obj.type : undefined) ??
		(meta?.eventName && SSE_TYPES.has(meta.eventName) ? meta.eventName : undefined);
	const seq = typeof obj?.seq === "number" ? obj.seq : meta?.seq ?? 0;
	const sessionId =
		(typeof obj?.session_id === "string" ? obj.session_id : undefined) ??
		(typeof obj?.threadId === "string" ? obj.threadId : undefined) ??
		meta?.sessionId ??
		"";
	const tsNs = typeof obj?.ts_ns === "number" ? obj.ts_ns : 0;
	const kind = typeof obj?.kind === "string" ? obj.kind : "";
	const payload = obj && "payload" in obj ? obj.payload : data;
	const messageId =
		typeof obj?.messageId === "string" ? obj.messageId : `${sessionId}:${seq}`;
	const base: NormalizedEvent = {
		category: "custom",
		seq,
		sessionId,
		tsNs,
		kind,
		type: type ?? "",
		messageId,
		payload,
	};
	if (type !== undefined && SSE_TYPES.has(type)) {
		switch (type) {
			case "TEXT_MESSAGE_CONTENT": {
				const role = typeof obj?.role === "string" ? obj.role : "assistant";
				const text =
					stringField(obj, ["contentDelta", "content", "text"]) ??
					extractPayloadText(payload);
				return { ...base, category: "text", role, text };
			}
			case "TOOL_CALL_START":
				return {
					...base,
					category: "tool_call_start",
					toolCallId:
						stringField(obj, ["toolCallId", "tool_call_id", "tool_use_id"]) ?? toolCallIdFor(payload, sessionId, seq),
					toolCallName: stringField(obj, ["toolCallName", "name", "tool_name", "tool"]) ?? "tool",
				};
			case "TOOL_CALL_ARGS":
				return {
					...base,
					category: "tool_call_args",
					toolCallId:
						stringField(obj, ["toolCallId", "tool_call_id", "tool_use_id"]) ?? toolCallIdFor(payload, sessionId, seq),
					delta: stringField(obj, ["delta"]) ?? extractPayloadText(payload),
				};
			case "TOOL_CALL_RESULT": {
				const content =
					stringField(obj, ["content", "result", "output"]) ??
					(obj && "content" in obj ? valueToText(obj.content) : extractPayloadText(payload));
				return {
					...base,
					category: "tool_call_result",
					toolCallId:
						stringField(obj, ["toolCallId", "tool_call_id", "tool_use_id"]) ?? toolCallIdFor(payload, sessionId, seq),
					toolCallName: stringField(obj, ["toolCallName", "name", "tool_name", "tool"]) ?? toolCallNameFor(payload),
					content,
					role: "tool",
				};
			}
			case "RUN_STARTED":
			case "RUN_FINISHED":
				return {
					...base,
					category: type === "RUN_STARTED" ? "run_started" : "run_finished",
					runId: stringField(obj, ["runId", "run_id"]) ?? messageId,
				};
			case "CUSTOM":
				return {
					...base,
					category: "custom",
					customName: typeof obj?.name === "string" ? obj.name : kind || "CUSTOM",
					customValue: obj && "value" in obj ? obj.value : payload,
				};
		}
	}
	if (kind && restCategory(kind)) {
		return normalizeRestEvent({
			id: typeof obj?.id === "number" ? obj.id : 0,
			parent_id: typeof obj?.parent_id === "number" ? obj.parent_id : null,
			session_id: sessionId,
			seq,
			depth: typeof obj?.depth === "number" ? obj.depth : 0,
			ts_ns: tsNs,
			kind,
			job_status: typeof obj?.job_status === "string" ? obj.job_status : null,
			job_ref: typeof obj?.job_ref === "string" ? obj.job_ref : null,
			tokens_in: 0,
			tokens_out: 0,
			cost_micro: 0,
			tainted: false,
			payload,
		});
	}
	if (type !== undefined) {
		return {
			...base,
			category: "custom",
			customName: type,
			customValue: obj && "value" in obj ? obj.value : data,
		};
	}
	return null;
}

export function normalizeAnyEvent(raw: unknown): NormalizedEvent | null {
	if (raw === null || typeof raw !== "object") return null;
	const rec = raw as Record<string, unknown>;
	if ("data" in rec && "event" in rec && !("payload" in rec) && !("kind" in rec)) {
		return normalizeStreamEvent(rec.data, {
			seq: typeof rec.seq === "number" ? rec.seq : undefined,
			sessionId: typeof rec.sessionId === "string" ? rec.sessionId : undefined,
			eventName: typeof rec.event === "string" ? rec.event : undefined,
		});
	}
	if (typeof rec.kind === "string" && "seq" in rec && "payload" in rec) {
		return normalizeRestEvent(raw as unknown as SessionEvent);
	}
	return normalizeStreamEvent(raw, {
		seq: typeof rec.seq === "number" ? rec.seq : undefined,
		sessionId: typeof rec.session_id === "string" ? rec.session_id : undefined,
	});
}

export function normalizeStreamFrame(ev: StreamEvent): NormalizedEvent | null {
	return normalizeStreamEvent(ev.data, {
		seq: ev.seq,
		sessionId: ev.sessionId,
		eventName: ev.event,
	});
}

export function dedupeAndSortBySeq<T extends { seq: number }>(events: readonly T[]): T[] {
	const seen = new Set<number>();
	const out: T[] = [];
	const unsequenced: T[] = [];
	for (const e of events) {
		if (e.seq > 0) {
			if (seen.has(e.seq)) continue;
			seen.add(e.seq);
			out.push(e);
		} else {
			unsequenced.push(e);
		}
	}
	out.sort((a, b) => a.seq - b.seq);
	return [...out, ...unsequenced];
}

export function mergeBySeq<T extends { seq: number }>(existing: readonly T[], incoming: readonly T[]): T[] {
	return dedupeAndSortBySeq([...existing, ...incoming]);
}

export function maxSeqOf(events: readonly { seq: number }[], fallback = 0): number {
	let m = fallback;
	for (const e of events) if (e.seq > m) m = e.seq;
	return m;
}

export function findSeqGaps(events: readonly { seq: number }[]): { from: number; to: number }[] {
	const seqs = dedupeAndSortBySeq(events).filter((e) => e.seq > 0).map((e) => e.seq);
	const gaps: { from: number; to: number }[] = [];
	for (let i = 1; i < seqs.length; i++) {
		if (seqs[i] > seqs[i - 1] + 1) gaps.push({ from: seqs[i - 1] + 1, to: seqs[i] - 1 });
	}
	return gaps;
}

export type FetchEventsPageFn = (
	sinceSeq: number,
	limit: number,
) => Promise<SessionEventsResponse>;

export const HISTORY_PAGE_LIMIT = 1000;

export interface HistoryResult {
	events: SessionEvent[];
	nextSinceSeq: number;
	pages: number;
}

export async function fetchAllHistory(
	fetchPage: FetchEventsPageFn,
	opts?: { sinceSeq?: number; limit?: number; maxPages?: number },
): Promise<HistoryResult> {
	const limit = Math.min(1000, Math.max(1, Math.trunc(opts?.limit ?? HISTORY_PAGE_LIMIT) || 1));
	const maxPages = opts?.maxPages ?? 10_000;
	let since = opts?.sinceSeq ?? 0;
	const all: SessionEvent[] = [];
	let pages = 0;
	for (;;) {
		if (pages >= maxPages) {
			throw new Error(`history paging exceeded ${maxPages} pages at since_seq=${since} (refusing to truncate)`);
		}
		const page = await fetchPage(since, limit);
		pages++;
		for (const e of page.events ?? []) all.push(e);
		if (!page.has_more) {
			const events = dedupeAndSortBySeq(all);
			return { events, nextSinceSeq: Math.max(page.next_since_seq ?? since, maxSeqOf(events, since)), pages };
		}
		const next = page.next_since_seq;
		if (typeof next !== "number" || !Number.isFinite(next) || next <= since) {
			throw new Error(
				`history paging stalled: has_more=true but next_since_seq=${String(next)} <= since_seq=${since} (refusing to truncate)`,
			);
		}
		since = next;
	}
}

export type RenderBlock =
	| { type: "text"; role: string; text: string; seq: number; seqs: number[] }
	| {
			type: "tool_call";
			toolCallId: string;
			name: string;
			args: string;
			result?: string;
			startSeq: number;
			seqs: number[];
			complete: boolean;
			unpaired: boolean;
	  }
	| { type: "run_started" | "run_finished"; runId: string; seq: number }
	| { type: "custom"; name: string; value: unknown; seq: number };

export function buildRenderBlocks(events: readonly NormalizedEvent[]): RenderBlock[] {
	const sorted = dedupeAndSortBySeq(events);
	const blocks: RenderBlock[] = [];
	const toolById = new Map<string, Extract<RenderBlock, { type: "tool_call" }>>();
	const textByMessage = new Map<string, Extract<RenderBlock, { type: "text" }>>();
	for (const ev of sorted) {
		switch (ev.category) {
			case "text": {
				const key = ev.messageId ?? `${ev.sessionId}:${ev.seq}`;
				const existing = textByMessage.get(key);
				if (existing && existing.role === (ev.role ?? "assistant")) {
					existing.text += ev.text ?? "";
					existing.seqs.push(ev.seq);
				} else {
					const block: RenderBlock = {
						type: "text",
						role: ev.role ?? "assistant",
						text: ev.text ?? "",
						seq: ev.seq,
						seqs: [ev.seq],
					};
					blocks.push(block);
					textByMessage.set(key, block);
				}
				break;
			}
			case "tool_call_start": {
				const id = ev.toolCallId ?? `${ev.sessionId}:${ev.seq}`;
				let block = toolById.get(id);
				if (!block) {
					block = {
						type: "tool_call",
						toolCallId: id,
						name: ev.toolCallName ?? "tool",
						args: "",
						startSeq: ev.seq,
						seqs: [ev.seq],
						complete: false,
						unpaired: false,
					};
					toolById.set(id, block);
					blocks.push(block);
				} else {
					block.seqs.push(ev.seq);
					if (ev.toolCallName && ev.toolCallName !== "tool") block.name = ev.toolCallName;
				}
				break;
			}
			case "tool_call_args": {
				const id = ev.toolCallId ?? `${ev.sessionId}:${ev.seq}`;
				let block = toolById.get(id);
				if (!block) {
					block = {
						type: "tool_call",
						toolCallId: id,
						name: "tool",
						args: "",
						startSeq: ev.seq,
						seqs: [],
						complete: false,
						unpaired: true,
					};
					toolById.set(id, block);
					blocks.push(block);
				}
				block.args += ev.delta ?? "";
				block.seqs.push(ev.seq);
				break;
			}
			case "tool_call_result": {
				const id = ev.toolCallId ?? `${ev.sessionId}:${ev.seq}`;
				let block = toolById.get(id);
				if (!block) {
					block = {
						type: "tool_call",
						toolCallId: id,
						name: ev.toolCallName ?? "tool",
						args: "",
						result: ev.content ?? "",
						startSeq: ev.seq,
						seqs: [ev.seq],
						complete: true,
						unpaired: true,
					};
					toolById.set(id, block);
					blocks.push(block);
				} else {
					if (ev.toolCallName && ev.toolCallName !== "tool") block.name = ev.toolCallName;
					block.result = ev.content ?? "";
					block.complete = true;
					block.seqs.push(ev.seq);
				}
				break;
			}
			case "run_started":
			case "run_finished":
				blocks.push({
					type: ev.category,
					runId: ev.runId ?? `${ev.sessionId}:${ev.seq}`,
					seq: ev.seq,
				});
				break;
			case "custom":
				blocks.push({
					type: "custom",
					name: ev.customName ?? ev.kind ?? "CUSTOM",
					value: ev.customValue,
					seq: ev.seq,
				});
				break;
		}
	}
	return blocks;
}

export type ToolCallBlock = Extract<RenderBlock, { type: "tool_call" }>;

export type DisplayBlock =
	| RenderBlock
	| { type: "tool_group"; key: string; blocks: ToolCallBlock[]; complete: boolean };

export function isStreamingTail(blocks: readonly RenderBlock[], historyMaxSeq: number): boolean {
	const last = blocks[blocks.length - 1];
	if (!last || last.type !== "text" || last.role !== "assistant") return false;
	const lastSeq = last.seqs.length > 0 ? Math.max(...last.seqs) : last.seq;
	return lastSeq > historyMaxSeq;
}

export function groupRenderBlocks(blocks: readonly RenderBlock[]): DisplayBlock[] {
	const out: DisplayBlock[] = [];
	let i = 0;
	while (i < blocks.length) {
		const b = blocks[i];
		if (b.type !== "tool_call") {
			out.push(b);
			i += 1;
			continue;
		}
		let j = i + 1;
		while (j < blocks.length && blocks[j].type === "tool_call") j += 1;
		const run = blocks.slice(i, j) as ToolCallBlock[];
		if (run.length >= 2) {
			out.push({
				type: "tool_group",
				key: `toolgroup:${run[0].startSeq}`,
				blocks: run,
				complete: run.every((x) => x.complete),
			});
		} else {
			out.push(run[0]);
		}
		i = j;
	}
	return out;
}

export interface JobTreeFlatRow {
	node: JobTreeNode;
	depth: number;
	sessionId: string;
	title: string;
	status: string;
	job: JobInfo;
	session: SessionSummary | null;
}

export function flattenJobTree(tree: readonly JobTreeNode[] | null | undefined): JobTreeFlatRow[] {
	const out: JobTreeFlatRow[] = [];
	const visit = (node: JobTreeNode, depth: number) => {
		const sessionId = node.session?.id ?? node.job?.session_id ?? "";
		const title = node.session?.title || node.session?.name || node.job?.name || sessionId || "(no session)";
		out.push({
			node,
			depth,
			sessionId,
			title,
			status: node.job?.status || "unknown",
			job: node.job,
			session: node.session ?? null,
		});
		for (const child of node.children ?? []) visit(child, depth + 1);
	};
	for (const top of tree ?? []) visit(top, 0);
	return out;
}

export function jobTreeRows(payload: SessionJobsResponse | null | undefined): JobTreeFlatRow[] {
	return flattenJobTree(payload?.tree ?? []);
}

export interface SessionTab {
	sessionId: string;
	label: string;
	status: string;
}

export function tabsFromJobs(mainId: string, payload: SessionJobsResponse | null | undefined): SessionTab[] {
	const rows = jobTreeRows(payload);
	const rootRow = rows.find((r) => r.sessionId === mainId);
	const mainLabel = rootRow?.title || payload?.root?.title || mainId;
	const tabs: SessionTab[] = [{ sessionId: mainId, label: mainLabel, status: rootRow?.status ?? "" }];
	const seen = new Set<string>([mainId]);
	for (const row of rows) {
		if (!row.sessionId || seen.has(row.sessionId)) continue;
		seen.add(row.sessionId);
		tabs.push({ sessionId: row.sessionId, label: row.title || row.sessionId, status: row.status });
	}
	return tabs;
}

export interface SessionDetailClientLike {
	getSession(id: string): Promise<SessionSummary>;
	getSessionEvents(id: string, opts?: { sinceSeq?: number; limit?: number }): Promise<SessionEventsResponse>;
	getSessionJobs(id: string): Promise<SessionJobsResponse>;
}

export interface SessionDetailData {
	summary: SessionSummary;
	history: SessionEvent[];
	normalized: NormalizedEvent[];
	blocks: RenderBlock[];
	jobs: SessionJobsResponse | null;
	jobsError?: string;
	nextSinceSeq: number;
}

export async function loadSessionDetail(
	client: SessionDetailClientLike,
	sessionId: string,
	opts?: { limit?: number; rootSessionId?: string },
): Promise<SessionDetailData> {
	const [summary, history, jobsResult] = await Promise.all([
		client.getSession(sessionId),
		fetchAllHistory(
			(sinceSeq, limit) => client.getSessionEvents(sessionId, { sinceSeq, limit }),
			{ limit: opts?.limit },
		),
		client.getSessionJobs(opts?.rootSessionId ?? sessionId).then(
			(jobs) => ({ jobs, error: undefined as string | undefined }),
			(e: unknown) => ({
				jobs: null,
				error: redactToken(undefined, e instanceof Error ? e.message : String(e)) || "jobs unavailable",
			}),
		),
	]);
	const normalized = history.events.map(normalizeRestEvent);
	return {
		summary,
		history: history.events,
		normalized,
		blocks: buildRenderBlocks(normalized),
		jobs: jobsResult.jobs,
		...(jobsResult.error ? { jobsError: jobsResult.error } : {}),
		nextSinceSeq: history.nextSinceSeq,
	};
}

export class SessionEventFeed {
	private events: NormalizedEvent[];
	private cursor: number;

	constructor(history: readonly NormalizedEvent[], historyCursor = 0) {
		this.events = dedupeAndSortBySeq(history);
		this.cursor = Math.max(historyCursor, maxSeqOf(this.events, historyCursor));
	}

	addLive(ev: NormalizedEvent | null): boolean {
		if (!ev) return false;
		const before = this.events.length;
		this.events = mergeBySeq(this.events, [ev]);
		if (ev.seq > this.cursor) this.cursor = ev.seq;
		return this.events.length !== before || ev.seq > 0;
	}

	addLiveRaw(raw: unknown): boolean {
		return this.addLive(normalizeAnyEvent(raw));
	}

	addLiveFrame(frame: StreamEvent): boolean {
		return this.addLive(normalizeStreamFrame(frame));
	}

	getEvents(): NormalizedEvent[] {
		return this.events;
	}

	getBlocks(): RenderBlock[] {
		return buildRenderBlocks(this.events);
	}

	resumeSeq(): number {
		return this.cursor;
	}
}
