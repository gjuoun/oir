// Session list / swarm-overview data layer.
//
// API facts this module is built around:
// - GET /api/sessions?limit=1000 returns ONLY root sessions
//   (parent_session IS NULL). The daemon clamps limit to 1..1000
//   (default 100), so we always ask for 1000 and, when exactly that
//   many roots come back, show a truncation notice ("showing first
//   1000 roots") — we cannot know whether more roots exist.
// - A SessionSummary has NO status field and NO descendant counts.
//   Status and the descendant tree are derived per root from
//   GET /api/sessions/{rootId}/jobs: TreeNode.job.status is the
//   authoritative job_status for that node's session. When a session
//   has no job (or an empty status) we report "unknown" and mark it
//   derived — we never invent a status the API did not support.
// - Multi-daemon: rows from every connected daemon are merged and
//   every row carries its source daemon label (host[:port] of the
//   daemon base URL). A failing daemon or a failing per-root /jobs
//   fetch never blanks other daemons' (or other roots') data.
import { redactToken } from "./errors.ts";
import type {
	JobInfo,
	JobTreeNode,
	SessionJobsResponse,
	SessionSummary,
	SessionsResponse,
} from "./types.ts";

export const ROOT_SESSION_LIMIT = 1000;

export type StatusSource = "job" | "none";

export interface DerivedStatus {
	status: string;
	derived: boolean;
	source: StatusSource;
}

/**
 * Display status for one session. The job's status (job_status
 * semantics) is authoritative when present; otherwise the display
 * status is the derived placeholder "unknown".
 */
export function deriveSessionStatus(
	job: JobInfo | null | undefined,
): DerivedStatus {
	if (job && typeof job.status === "string" && job.status !== "") {
		return { status: job.status, derived: false, source: "job" };
	}
	return { status: "unknown", derived: true, source: "none" };
}

/** host[:port] of a daemon base URL, used as the human source label. */
export function daemonLabelFor(baseUrl: string): string {
	const raw = (baseUrl ?? "").trim().replace(/\/+$/, "");
	if (!raw) return "daemon";
	try {
		const host = new URL(raw).host;
		return host || raw;
	} catch {
		return raw;
	}
}

export function isTruncatedAtLimit(
	count: number,
	limit: number = ROOT_SESSION_LIMIT,
): boolean {
	return count >= limit;
}

export function truncationNotice(
	count: number,
	daemonLabel?: string,
	limit: number = ROOT_SESSION_LIMIT,
): string | null {
	if (!isTruncatedAtLimit(count, limit)) return null;
	const from = daemonLabel ? ` from ${daemonLabel}` : "";
	return `Showing first ${limit} roots${from} — more roots may exist (truncated at limit=${limit}).`;
}

export interface SwarmNode {
	sessionId: string;
	session: SessionSummary | null;
	job: JobInfo | null;
	title: string;
	status: string;
	statusDerived: boolean;
	statusSource: StatusSource;
	depth: number;
	children: SwarmNode[];
	descendantCount: number;
	directChildCount: number;
	tokensIn: number;
	tokensOut: number;
	costMicro: number;
	subtreeTokensIn: number;
	subtreeTokensOut: number;
	subtreeCostMicro: number;
}

export interface SwarmSummary {
	rootId: string;
	rootNode: SwarmNode;
	/** Other top-level nodes (e.g. missing-parent orphans), never silently dropped. */
	extraTops: SwarmNode[];
	descendantCount: number;
	subtreeTokensIn: number;
	subtreeTokensOut: number;
	subtreeCostMicro: number;
}

function nodeTitle(session: SessionSummary | null, job: JobInfo | null, sessionId: string): string {
	if (session?.title) return session.title;
	if (session?.name) return session.name;
	if (job?.name) return job.name;
	return sessionId || "(no session)";
}

function makeNode(
	session: SessionSummary | null,
	job: JobInfo | null,
	depth: number,
): SwarmNode {
	const sessionId = session?.id ?? job?.session_id ?? job?.root_session ?? "";
	const derived = deriveSessionStatus(job);
	return {
		sessionId,
		session,
		job,
		title: nodeTitle(session, job, sessionId),
		status: derived.status,
		statusDerived: derived.derived,
		statusSource: derived.source,
		depth,
		children: [],
		descendantCount: 0,
		directChildCount: 0,
		tokensIn: session?.tokens_in_total ?? 0,
		tokensOut: session?.tokens_out_total ?? 0,
		costMicro: session?.cost_micro_total ?? 0,
		subtreeTokensIn: 0,
		subtreeTokensOut: 0,
		subtreeCostMicro: 0,
	};
}

/** Post-order fill: descendant counts and subtree token/cost sums (own + all descendants). Cycle-guarded: a back-edge to an ancestor on the current path is skipped (not counted), so a cyclic tree cannot overflow the stack. */
function finalize(node: SwarmNode, path: Set<SwarmNode> = new Set()): SwarmNode {
	if (path.has(node)) return node;
	path.add(node);
	let descendants = 0;
	let tIn = node.tokensIn;
	let tOut = node.tokensOut;
	let cost = node.costMicro;
	let counted = 0;
	for (const child of node.children ?? []) {
		if (path.has(child)) continue;
		finalize(child, path);
		counted++;
		descendants += 1 + child.descendantCount;
		tIn += child.subtreeTokensIn;
		tOut += child.subtreeTokensOut;
		cost += child.subtreeCostMicro;
	}
	path.delete(node);
	node.directChildCount = counted;
	node.descendantCount = descendants;
	node.subtreeTokensIn = tIn;
	node.subtreeTokensOut = tOut;
	node.subtreeCostMicro = cost;
	return node;
}

function fromTreeNode(treeNode: JobTreeNode, depth: number, path: Set<JobTreeNode> = new Set()): SwarmNode {
	const node = makeNode(treeNode.session ?? null, treeNode.job ?? null, depth);
	if (path.has(treeNode)) return node; // cyclic object graph: break the back-edge
	path.add(treeNode);
	node.children = (treeNode.children ?? []).map((c) => fromTreeNode(c, depth + 1, path));
	path.delete(treeNode);
	return node;
}

/**
 * Fallback tree from flat sessions/jobs parent links, used when the
 * payload's `tree` field is empty. Roots are sessions with an empty
 * parent_session; sessions whose parent is absent from the payload
 * become top-level orphans (still visible, never silently dropped),
 * and jobs without a matching session still get a node.
 */
function buildFromFlatLinks(payload: SessionJobsResponse, fallbackRoot?: SessionSummary | null): SwarmNode[] {
	const sessions: SessionSummary[] = [];
	const seen = new Set<string>();
	const addSession = (s: SessionSummary | null | undefined) => {
		if (s && s.id && !seen.has(s.id)) {
			seen.add(s.id);
			sessions.push(s);
		}
	};
	addSession(payload.root ?? fallbackRoot ?? null);
	for (const s of payload.sessions ?? []) addSession(s);
	addSession(fallbackRoot ?? null);

	const jobBySession = new Map<string, JobInfo>();
	for (const job of payload.jobs ?? []) {
		if (job.session_id && !jobBySession.has(job.session_id)) {
			jobBySession.set(job.session_id, job);
		}
	}

	const nodes = new Map<string, SwarmNode>();
	for (const s of sessions) {
		nodes.set(s.id, makeNode(s, jobBySession.get(s.id) ?? null, 0));
	}
	// Jobs whose session is not in the sessions list still appear.
	for (const job of payload.jobs ?? []) {
		const sid = job.session_id;
		if (sid && !nodes.has(sid)) nodes.set(sid, makeNode(null, job, 0));
	}

	const tops: SwarmNode[] = [];
	const parentOf = (node: SwarmNode): string => {
		if (node.session) return node.session.parent_session ?? "";
		return node.job?.parent_session ?? "";
	};
	// Attach under the parent unless that would close a parent cycle:
	// walk the parent's ancestory (by parent links, order-independent);
	// reaching the node itself means the edge is a back-edge, so break
	// it and surface the node as a top instead of building a cycle.
	const wouldCycle = (node: SwarmNode, parent: SwarmNode): boolean => {
		const guard = new Set<SwarmNode>();
		let cur: SwarmNode | undefined = parent;
		while (cur && !guard.has(cur)) {
			if (cur === node) return true;
			guard.add(cur);
			const pid = parentOf(cur);
			cur = pid ? nodes.get(pid) : undefined;
		}
		return false;
	};
	for (const node of nodes.values()) {
		const parentId = parentOf(node);
		const parent = parentId ? nodes.get(parentId) : undefined;
		if (parent && parent !== node && !wouldCycle(node, parent)) {
			parent.children.push(node);
		} else {
			tops.push(node);
		}
	}
	// Deterministic order: keep payload order for tops (Map insertion
	// order already follows sessions order); depths set in finalize walk.
	// Visited-guarded so any residual/shared child cannot overflow.
	const setDepth = (n: SwarmNode, d: number, seen: Set<SwarmNode> = new Set()) => {
		if (seen.has(n)) return;
		seen.add(n);
		n.depth = d;
		for (const c of n.children ?? []) setDepth(c, d + 1, seen);
	};
	for (const t of tops) setDepth(t, 0);
	// Guard against parent cycles silently losing nodes: any node not
	// reachable from a top is promoted to a top.
	const reachable = new Set<SwarmNode>();
	const mark = (n: SwarmNode) => {
		if (reachable.has(n)) return;
		reachable.add(n);
		for (const c of n.children) mark(c);
	};
	for (const t of tops) mark(t);
	for (const n of nodes.values()) {
		if (!reachable.has(n)) {
			n.children = n.children.filter((c) => c !== n);
			setDepth(n, 0);
			tops.push(n);
			mark(n);
		}
	}
	return tops;
}

/**
 * Build the swarm tree(s) for one root payload. The payload's `tree`
 * field is preferred; when empty, the tree is rebuilt from the flat
 * sessions/jobs parent links.
 */
export function buildSwarmTree(
	payload: SessionJobsResponse,
	fallbackRoot?: SessionSummary | null,
): SwarmNode[] {
	if (payload.tree && payload.tree.length > 0) {
		return payload.tree.map((t) => finalize(fromTreeNode(t, 0)));
	}
	return buildFromFlatLinks(payload, fallbackRoot).map((n) => finalize(n));
}

/** Summarize one root's swarm: root node plus descendant/token/cost aggregates. */
export function summarizeSwarm(
	payload: SessionJobsResponse,
	fallbackRoot?: SessionSummary | null,
): SwarmSummary | null {
	const tops = buildSwarmTree(payload, fallbackRoot);
	if (tops.length === 0) return null;
	const rootId = payload.root_session || "";
	const rootNode =
		tops.find((t) => t.sessionId === rootId) ??
		tops.find((t) => t.session?.id === rootId) ??
		tops[0];
	return {
		rootId: rootNode.sessionId || rootId,
		rootNode,
		extraTops: tops.filter((t) => t !== rootNode),
		descendantCount: rootNode.descendantCount,
		subtreeTokensIn: rootNode.subtreeTokensIn,
		subtreeTokensOut: rootNode.subtreeTokensOut,
		subtreeCostMicro: rootNode.subtreeCostMicro,
	};
}

/** Pre-order flattening (parent before children), for rendering. Visited-guarded: cyclic/shared children are emitted once, never recursed forever. */
export function flattenSwarm(node: SwarmNode): SwarmNode[] {
	const out: SwarmNode[] = [];
	const seen = new Set<SwarmNode>();
	const visit = (n: SwarmNode) => {
		if (seen.has(n)) return;
		seen.add(n);
		out.push(n);
		for (const c of n.children ?? []) visit(c);
	};
	visit(node);
	return out;
}

export interface RootSessionRow {
	session: SessionSummary;
	daemonLabel: string;
	daemonBaseUrl: string;
	/** Derived from the root's job status when available, else "unknown" (derived). */
	status: string;
	statusDerived: boolean;
	statusSource: StatusSource;
	/** null when the per-root /jobs fetch failed or was not attempted. */
	descendantCount: number | null;
	directChildCount: number | null;
	tokensIn: number;
	tokensOut: number;
	costMicro: number;
	subtreeTokensIn: number | null;
	subtreeTokensOut: number | null;
	subtreeCostMicro: number | null;
	swarm: SwarmSummary | null;
	jobsError?: string;
}

export interface DaemonTruncation {
	daemonLabel: string;
	daemonBaseUrl: string;
	count: number;
	notice: string;
}

export interface DaemonErrorEntry {
	daemonLabel: string;
	daemonBaseUrl: string;
	message: string;
	rootId?: string;
}

export interface AggregatedSessions {
	rows: RootSessionRow[];
	errors: DaemonErrorEntry[];
	truncations: DaemonTruncation[];
	daemonLabels: string[];
}

export interface DaemonSessionsInput {
	baseUrl: string;
	label?: string;
	sessions: readonly SessionSummary[];
	jobsByRootId?: Readonly<Record<string, SessionJobsResponse>>;
	jobsErrorsByRootId?: Readonly<Record<string, string>>;
}

function errorMessage(e: unknown): string {
	const raw = e instanceof Error ? e.message : String(e);
	// DaemonClient errors are already token-redacted; redact any bare
	// "Bearer ..." credential defensively so nothing here can leak one.
	return redactToken(undefined, raw) || "unknown error";
}

/** Pure multi-daemon merge of root sessions + their per-root jobs payloads. */
export function mergeDaemonRoots(
	inputs: readonly DaemonSessionsInput[],
): AggregatedSessions {
	const rows: RootSessionRow[] = [];
	const truncations: DaemonTruncation[] = [];
	const daemonLabels: string[] = [];

	for (const input of inputs) {
		const label = input.label ?? daemonLabelFor(input.baseUrl);
		daemonLabels.push(label);
		const notice = truncationNotice(input.sessions.length, label);
		if (notice) {
			truncations.push({
				daemonLabel: label,
				daemonBaseUrl: input.baseUrl,
				count: input.sessions.length,
				notice,
			});
		}
		for (const session of input.sessions) {
			const payload = input.jobsByRootId?.[session.id] ?? null;
			const jobsError = input.jobsErrorsByRootId?.[session.id];
			const swarm = payload ? summarizeSwarm(payload, session) : null;
			const rootMatches = swarm !== null && swarm.rootNode.sessionId === session.id;
			let derived: DerivedStatus;
			if (rootMatches && swarm) {
				derived = {
					status: swarm.rootNode.status,
					derived: swarm.rootNode.statusDerived,
					source: swarm.rootNode.statusSource,
				};
			} else if (payload) {
				const job =
					(payload.jobs ?? []).find((j) => j.session_id === session.id) ?? null;
				derived = deriveSessionStatus(job);
			} else {
				derived = deriveSessionStatus(null);
			}
			rows.push({
				session,
				daemonLabel: label,
				daemonBaseUrl: input.baseUrl,
				status: derived.status,
				statusDerived: derived.derived,
				statusSource: derived.source,
				descendantCount: swarm && rootMatches ? swarm.descendantCount : null,
				directChildCount: swarm && rootMatches ? swarm.rootNode.directChildCount : null,
				tokensIn: session.tokens_in_total ?? 0,
				tokensOut: session.tokens_out_total ?? 0,
				costMicro: session.cost_micro_total ?? 0,
				subtreeTokensIn: rootMatches && swarm ? swarm.subtreeTokensIn : null,
				subtreeTokensOut: rootMatches && swarm ? swarm.subtreeTokensOut : null,
				subtreeCostMicro: rootMatches && swarm ? swarm.subtreeCostMicro : null,
				swarm,
				...(jobsError ? { jobsError } : {}),
			});
		}
	}

	rows.sort((a, b) => {
		if (b.session.updated_ns !== a.session.updated_ns) {
			return b.session.updated_ns - a.session.updated_ns;
		}
		if (a.daemonLabel !== b.daemonLabel) return a.daemonLabel < b.daemonLabel ? -1 : 1;
		return a.session.id < b.session.id ? -1 : a.session.id > b.session.id ? 1 : 0;
	});
	return { rows, errors: [], truncations, daemonLabels };
}

/** Minimal client surface needed to load the aggregated list (DaemonClient satisfies it). */
export interface DaemonClientLike {
	readonly baseUrl: string;
	listSessions(limit?: number): Promise<SessionsResponse>;
	getSessionJobs(id: string): Promise<SessionJobsResponse>;
}

/**
 * Fetch root sessions (explicit limit=1000) plus, per root, that
 * root's /jobs payload from every given daemon. Per-daemon and
 * per-root failures are collected in `errors` (and `row.jobsError`)
 * instead of failing the whole aggregation.
 */
export async function loadAggregatedSessions(
	clients: readonly DaemonClientLike[],
	limit: number = ROOT_SESSION_LIMIT,
): Promise<AggregatedSessions> {
	const errors: DaemonErrorEntry[] = [];
	const inputs: DaemonSessionsInput[] = await Promise.all(
		clients.map(async (client) => {
			const label = daemonLabelFor(client.baseUrl);
			let sessions: SessionSummary[] = [];
			try {
				const list = await client.listSessions(limit);
				sessions = list.sessions ?? [];
			} catch (e) {
				errors.push({ daemonLabel: label, daemonBaseUrl: client.baseUrl, message: errorMessage(e) });
				return { baseUrl: client.baseUrl, label, sessions: [] };
			}
			const jobsByRootId: Record<string, SessionJobsResponse> = {};
			const jobsErrorsByRootId: Record<string, string> = {};
			await Promise.all(
				sessions.map(async (session) => {
					try {
						jobsByRootId[session.id] = await client.getSessionJobs(session.id);
					} catch (e) {
						const message = errorMessage(e);
						jobsErrorsByRootId[session.id] = message;
						errors.push({
							daemonLabel: label,
							daemonBaseUrl: client.baseUrl,
							message,
							rootId: session.id,
						});
					}
				}),
			);
			return { baseUrl: client.baseUrl, label, sessions, jobsByRootId, jobsErrorsByRootId };
		}),
	);
	const merged = mergeDaemonRoots(inputs);
	return { ...merged, errors: [...errors, ...merged.errors] };
}

export function formatUpdatedNs(ns: number): string {
	if (!ns || ns <= 0) return "—";
	const d = new Date(ns / 1_000_000);
	if (Number.isNaN(d.getTime())) return "—";
	return d.toISOString().replace("T", " ").slice(0, 19);
}

export function formatCostMicro(micro: number): string {
	return `$${((micro ?? 0) / 1_000_000).toFixed(2)}`;
}

export function formatStatusLabel(status: string, derived: boolean): string {
	return derived ? `${status} (derived)` : status;
}