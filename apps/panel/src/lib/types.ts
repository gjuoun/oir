// Wire types for the loopback daemon HTTP API (apps/oir/src/client/daemon/*).

export interface SessionSummary {
	id: string;
	created_ns: number;
	updated_ns: number;
	head: number | null;
	head_seq: number;
	cwd: string;
	title: string;
	n_events: number;
	/** Empty string for a root session (not null). */
	parent_session: string;
	root_session: string;
	spawn_event: number | null;
	agent: string;
	name: string;
	model: string;
	effort: string;
	tokens_in_total: number;
	tokens_out_total: number;
	cost_micro_total: number;
}

export interface SessionEvent {
	id: number;
	parent_id: number | null;
	session_id: string;
	seq: number;
	depth: number;
	ts_ns: number;
	kind: string;
	job_status: string | null;
	job_ref: string | null;
	tokens_in: number;
	tokens_out: number;
	cost_micro: number;
	tainted: boolean;
	/** Parsed JSON when the stored payload was valid JSON, else the raw string. */
	payload: unknown;
}

export interface SessionsResponse {
	sessions: SessionSummary[];
	count: number;
}

export interface SessionEventsResponse {
	session_id: string;
	since_seq: number;
	events: SessionEvent[];
	next_since_seq: number;
	has_more: boolean;
}

export interface JobInfo {
	spawn_event_id: number;
	session_id: string | null;
	parent_session: string;
	root_session: string;
	kind: string;
	agent: string;
	name: string;
	status: string;
	created_ns: number;
	updated_ns: number;
	ended_ns: number | null;
	n_events: number;
}

export interface JobTreeNode {
	job: JobInfo;
	session: SessionSummary | null;
	children: JobTreeNode[];
}

export interface SessionJobsResponse {
	root_session: string;
	root: SessionSummary | null;
	sessions: SessionSummary[];
	jobs: JobInfo[];
	tree: JobTreeNode[];
}

/** One raw SSE frame as it arrived (`data:` still a string). */
export interface SseFrame {
	id?: string;
	event: string;
	data: string;
}

/** One dispatched stream event: `data` JSON-parsed when possible. */
export interface StreamEvent {
	/** Global SSE `id:` of the frame, when present. */
	id?: string;
	globalId?: number;
	event: string;
	data: unknown;
	raw: string;
	sessionId?: string;
	seq?: number;
}

export type ConnectionStatus = "disconnected" | "connecting" | "connected" | "error";

export interface StoredConnection {
	baseUrl: string;
	token: string;
}

/** `localStorage`-shaped synchronous storage (the browser panel's store). */
export interface StorageLike {
	getItem(key: string): string | null;
	setItem(key: string, value: string): void;
	removeItem(key: string): void;
}

export interface FetchResponseLike {
	ok: boolean;
	status: number;
	statusText?: string;
	text(): Promise<string>;
	json(): Promise<unknown>;
	body: {
		getReader(): {
			read(): Promise<{ done: boolean; value?: unknown }>;
			cancel?(reason?: unknown): Promise<void>;
		};
	} | null;
}

export type FetchFn = (
	url: string,
	init?: { method?: string; headers?: Record<string, string>; signal?: AbortSignal },
) => Promise<FetchResponseLike>;

export type SleepFn = (ms: number) => Promise<void>;

export interface BackoffOptions {
	initialMs?: number;
	maxMs?: number;
	factor?: number;
}

export interface StreamResume {
	/** Global cursor (`since_id=` / `Last-Event-ID`). */
	sinceId?: number | string;
	/** Same cursor, preferred spelling (header semantics). */
	lastEventId?: number | string;
	/** Per-session mode: requires `sinceSeq` to be meaningful, never bare. */
	sessionId?: string;
	sinceSeq?: number;
}