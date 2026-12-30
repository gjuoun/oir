import { test, expect } from "nsh/test";
import { DaemonClient } from "./client.ts";
import {
	ROOT_SESSION_LIMIT,
	buildSwarmTree,
	daemonLabelFor,
	deriveSessionStatus,
	flattenSwarm,
	formatCostMicro,
	loadAggregatedSessions,
	mergeDaemonRoots,
	summarizeSwarm,
	truncationNotice,
} from "./sessions.ts";
import type {
	FetchFn,
	FetchResponseLike,
	JobInfo,
	SessionJobsResponse,
	SessionSummary,
} from "./client.ts";

function summary(id: string, over: Partial<SessionSummary> = {}): SessionSummary {
	return {
		id,
		created_ns: 1_700_000_000_000_000_000,
		updated_ns: 1_700_000_100_000_000_000,
		head: null,
		head_seq: 1,
		cwd: "/tmp",
		title: `title-${id}`,
		n_events: 10,
		parent_session: "",
		root_session: id,
		spawn_event: null,
		agent: "runner",
		name: id,
		model: "m1",
		effort: "high",
		tokens_in_total: 100,
		tokens_out_total: 10,
		cost_micro_total: 1_000_000,
		...over,
	};
}

function job(sessionId: string, parent: string, status: string, over: Partial<JobInfo> = {}): JobInfo {
	return {
		spawn_event_id: 1,
		session_id: sessionId,
		parent_session: parent,
		root_session: "root1",
		kind: "child",
		agent: "runner",
		name: sessionId,
		status,
		created_ns: 1_700_000_000_000_000_000,
		updated_ns: 1_700_000_100_000_000_000,
		ended_ns: null,
		n_events: 5,
		...over,
	};
}

/** >=2-level tree: root1 -> childA -> grandA, plus root1 -> childB. */
function treePayload(): SessionJobsResponse {
	const root = summary("root1", { tokens_in_total: 100, tokens_out_total: 10, cost_micro_total: 1_000_000 });
	const childA = summary("childA", { parent_session: "root1", root_session: "root1", tokens_in_total: 50, tokens_out_total: 5, cost_micro_total: 500_000 });
	const grandA = summary("grandA", { parent_session: "childA", root_session: "root1", tokens_in_total: 20, tokens_out_total: 2, cost_micro_total: 200_000 });
	const childB = summary("childB", { parent_session: "root1", root_session: "root1", tokens_in_total: 30, tokens_out_total: 3, cost_micro_total: 300_000 });
	return {
		root_session: "root1",
		root,
		sessions: [root, childA, grandA, childB],
		jobs: [
			job("root1", "", "running"),
			job("childA", "root1", "running"),
			job("grandA", "childA", "completed"),
			job("childB", "root1", "failed"),
		],
		tree: [
			{
				job: job("root1", "", "running"),
				session: root,
				children: [
					{
						job: job("childA", "root1", "running"),
						session: childA,
						children: [
							{ job: job("grandA", "childA", "completed"), session: grandA, children: [] },
						],
					},
					{ job: job("childB", "root1", "failed"), session: childB, children: [] },
				],
			},
		],
	};
}

test("swarm tree (>=2 levels): descendant counts, per-node token/cost subtree sums, job status", () => {
	const swarm = summarizeSwarm(treePayload());
	expect(swarm).not.toBeNull();
	const root = swarm!.rootNode;
	expect(root.sessionId).toBe("root1");
	expect(root.descendantCount).toBe(3);
	expect(root.directChildCount).toBe(2);
	expect(swarm!.descendantCount).toBe(3);
	// Subtree sums include self + every descendant.
	expect(root.subtreeTokensIn).toBe(200);
	expect(root.subtreeTokensOut).toBe(20);
	expect(root.subtreeCostMicro).toBe(2_000_000);
	expect(formatCostMicro(root.subtreeCostMicro)).toBe("$2.00");

	const flat = flattenSwarm(root);
	expect(flat.map((n) => n.sessionId)).toEqual(["root1", "childA", "grandA", "childB"]);
	const byId = new Map(flat.map((n) => [n.sessionId, n]));
	expect(byId.get("childA")!.descendantCount).toBe(1);
	expect(byId.get("childA")!.subtreeTokensIn).toBe(70);
	expect(byId.get("childA")!.subtreeTokensOut).toBe(7);
	expect(byId.get("childA")!.subtreeCostMicro).toBe(700_000);
	expect(byId.get("grandA")!.depth).toBe(2);
	expect(byId.get("grandA")!.descendantCount).toBe(0);
	expect(byId.get("grandA")!.subtreeTokensIn).toBe(20);
	// Status comes from the job (job_status), not invented.
	expect(byId.get("grandA")!.status).toBe("completed");
	expect(byId.get("grandA")!.statusDerived).toBe(false);
	expect(byId.get("childB")!.status).toBe("failed");
	expect(byId.get("root1")!.status).toBe("running");
});

test("swarm tree fallback: empty tree rebuilt from parent links; jobless node is derived unknown", () => {
	const payload = treePayload();
	payload.tree = [];
	// grandA has no job in this variant.
	payload.jobs = payload.jobs.filter((j) => j.session_id !== "grandA");
	const swarm = summarizeSwarm(payload);
	expect(swarm).not.toBeNull();
	expect(swarm!.rootNode.sessionId).toBe("root1");
	expect(swarm!.rootNode.descendantCount).toBe(3);
	expect(swarm!.rootNode.subtreeTokensIn).toBe(200);
	const byId = new Map(flattenSwarm(swarm!.rootNode).map((n) => [n.sessionId, n]));
	expect(byId.get("childA")!.descendantCount).toBe(1);
	expect(byId.get("grandA")!.status).toBe("unknown");
	expect(byId.get("grandA")!.statusDerived).toBe(true);
	expect(byId.get("grandA")!.statusSource).toBe("none");
	expect(deriveSessionStatus(null)).toEqual({ status: "unknown", derived: true, source: "none" });
	expect(deriveSessionStatus(job("x", "", ""))).toEqual({ status: "unknown", derived: true, source: "none" });
});

test("mergeDaemonRoots: multi-daemon rows carry source labels, sorted by updated desc", () => {
	const payload = treePayload();
	const other = summary("root2", { updated_ns: 1_800_000_000_000_000_000, tokens_in_total: 7 });
	const merged = mergeDaemonRoots([
		{ baseUrl: "http://127.0.0.1:8787", sessions: [treePayload().root!], jobsByRootId: { root1: payload } },
		{ baseUrl: "http://localhost:9999/", sessions: [other] },
	]);
	expect(merged.daemonLabels).toEqual(["127.0.0.1:8787", "localhost:9999"]);
	expect(merged.rows.length).toBe(2);
	// Newer root2 first, despite coming from the second daemon.
	expect(merged.rows[0].session.id).toBe("root2");
	expect(merged.rows[0].daemonLabel).toBe("localhost:9999");
	// No /jobs payload for root2: counts unknown (null), status derived.
	expect(merged.rows[0].descendantCount).toBeNull();
	expect(merged.rows[0].status).toBe("unknown");
	expect(merged.rows[0].statusDerived).toBe(true);
	const r1 = merged.rows[1];
	expect(r1.daemonLabel).toBe("127.0.0.1:8787");
	expect(r1.descendantCount).toBe(3);
	expect(r1.subtreeTokensIn).toBe(200);
	expect(r1.subtreeCostMicro).toBe(2_000_000);
	expect(r1.status).toBe("running");
	expect(daemonLabelFor("http://127.0.0.1:8787/")).toBe("127.0.0.1:8787");
});

test("truncation notice appears only at the 1000-root limit", () => {
	expect(truncationNotice(999, "127.0.0.1:8787")).toBeNull();
	expect(truncationNotice(ROOT_SESSION_LIMIT, "127.0.0.1:8787")).toContain("first 1000 roots");
	expect(truncationNotice(ROOT_SESSION_LIMIT, "127.0.0.1:8787")).toContain("127.0.0.1:8787");
	const many = Array.from({ length: ROOT_SESSION_LIMIT }, (_, i) => summary(`r${i}`));
	const merged = mergeDaemonRoots([{ baseUrl: "http://127.0.0.1:8787", sessions: many }]);
	expect(merged.truncations.length).toBe(1);
	expect(merged.truncations[0].count).toBe(ROOT_SESSION_LIMIT);
});

function stubResponse(opts: { status?: number; json?: unknown; text?: string }): FetchResponseLike {
	const status = opts.status ?? 200;
	return {
		ok: status >= 200 && status < 300,
		status,
		statusText: "",
		text: async () => opts.text ?? (opts.json !== undefined ? JSON.stringify(opts.json) : ""),
		json: async () => opts.json,
		body: null,
	};
}

test("loadAggregatedSessions: limit=1000, per-root jobs, a failing daemon does not blank others", async () => {
	const urls: string[] = [];
	const goodFetch: FetchFn = async (url) => {
		urls.push(String(url));
		if (String(url).endsWith("/jobs")) return stubResponse({ json: treePayload() });
		return stubResponse({ json: { sessions: [treePayload().root!], count: 1 } });
	};
	const badFetch: FetchFn = async () => stubResponse({ status: 401, text: "unauthorized Bearer secret-token-123" });
	const good = new DaemonClient({ baseUrl: "http://127.0.0.1:8787", token: "secret-token-123", fetchFn: goodFetch });
	const bad = new DaemonClient({ baseUrl: "http://127.0.0.1:9999", token: "secret-token-123", fetchFn: badFetch });
	const agg = await loadAggregatedSessions([good, bad]);
	expect(urls.some((u) => u.includes("/api/sessions?limit=1000"))).toBe(true);
	expect(urls.some((u) => u.includes("/api/sessions/root1/jobs"))).toBe(true);
	expect(agg.rows.length).toBe(1);
	expect(agg.rows[0].daemonLabel).toBe("127.0.0.1:8787");
	expect(agg.rows[0].descendantCount).toBe(3);
	expect(agg.errors.length).toBe(1);
	expect(agg.errors[0].daemonLabel).toBe("127.0.0.1:9999");
	// Daemon tokens never leak into surfaced errors.
	expect(JSON.stringify(agg.errors)).not.toContain("secret-token-123");
});

test("loadAggregatedSessions: a failing /jobs fetch keeps the root row with a jobs error", async () => {
	const fetchFn: FetchFn = async (url) => {
		if (String(url).endsWith("/jobs")) return stubResponse({ status: 500, text: "boom" });
		return stubResponse({ json: { sessions: [summary("root9")], count: 1 } });
	};
	const client = new DaemonClient({ baseUrl: "http://127.0.0.1:8787", fetchFn });
	const agg = await loadAggregatedSessions([client]);
	expect(agg.rows.length).toBe(1);
	expect(agg.rows[0].session.id).toBe("root9");
	expect(agg.rows[0].descendantCount).toBeNull();
	expect(agg.rows[0].jobsError).toContain("500");
	expect(agg.rows[0].status).toBe("unknown");
	expect(agg.rows[0].statusDerived).toBe(true);
	expect(agg.errors.length).toBe(1);
	expect(agg.errors[0].rootId).toBe("root9");
});

test("spot-check regression: 2-node parent cycle surfaces both nodes, no stack overflow, merge does not throw", () => {
	const a = summary("cycA", { parent_session: "cycB", root_session: "cycA" });
	const b = summary("cycB", { parent_session: "cycA", root_session: "cycA" });
	const payload: SessionJobsResponse = {
		root_session: "cycA",
		root: a,
		sessions: [a, b],
		jobs: [job("cycA", "cycB", "running"), job("cycB", "cycA", "running")],
		tree: [],
	};
	const tops = buildSwarmTree(payload);
	expect(tops.map((t) => t.sessionId).sort()).toEqual(["cycA", "cycB"]);
	expect(tops.map((t) => t.depth)).toEqual([0, 0]);
	for (const t of tops) expect(flattenSwarm(t).length).toBe(1);
	const swarm = summarizeSwarm(payload);
	expect(swarm).not.toBeNull();
	expect(swarm!.rootNode.sessionId).toBe("cycA");
	expect(swarm!.extraTops.map((t) => t.sessionId)).toEqual(["cycB"]);
	const merged = mergeDaemonRoots([
		{ baseUrl: "http://127.0.0.1:8787", sessions: [a], jobsByRootId: { cycA: payload } },
	]);
	expect(merged.rows.length).toBe(1);
	// Cyclic API-tree object graph: flattenSwarm terminates, each node once.
	const cyclic = buildSwarmTree(treePayload())[0];
	const grand = cyclic.children[0].children[0];
	grand.children.push(cyclic);
	expect(flattenSwarm(cyclic).map((n) => n.sessionId)).toEqual(["root1", "childA", "grandA", "childB"]);
});

test("spot-check regression: missing-parent orphans surface as extra tops, not dropped", () => {
	const root = summary("root1", { parent_session: "" });
	const child = summary("child1", { parent_session: "root1", root_session: "root1" });
	const orphan = summary("orphan1", { parent_session: "ghost", root_session: "root1" });
	const orphanChild = summary("orphanChild1", { parent_session: "orphan1", root_session: "root1" });
	const payload: SessionJobsResponse = {
		root_session: "root1",
		root,
		sessions: [root, child, orphan, orphanChild],
		jobs: [
			job("root1", "", "running"),
			job("child1", "root1", "running"),
			job("orphan1", "ghost", "running"),
			job("orphanChild1", "orphan1", "completed"),
		],
		tree: [],
	};
	const swarm = summarizeSwarm(payload);
	expect(swarm).not.toBeNull();
	expect(swarm!.rootNode.sessionId).toBe("root1");
	expect(swarm!.extraTops.map((t) => t.sessionId)).toEqual(["orphan1"]);
	const all = [
		...flattenSwarm(swarm!.rootNode),
		...swarm!.extraTops.flatMap((t) => flattenSwarm(t)),
	];
	expect(all.map((n) => n.sessionId)).toEqual(["root1", "child1", "orphan1", "orphanChild1"]);
	expect(all.map((n) => n.depth)).toEqual([0, 1, 0, 1]);
	// Root aggregates count only the root subtree; the orphan is surfaced separately.
expect(swarm!.descendantCount).toBe(1);
});

test("spot-check regression: row descendantCount is null when swarm root does not match the row (like subtree sums)", () => {
	const rowRoot = summary("rowRoot", { parent_session: "" });
	const other = summary("otherRoot", { parent_session: "" });
	const otherChild = summary("otherChild", { parent_session: "otherRoot", root_session: "otherRoot" });
	const payload: SessionJobsResponse = {
		root_session: "otherRoot",
		root: other,
		sessions: [other, otherChild],
		jobs: [job("otherRoot", "", "running"), job("otherChild", "otherRoot", "running")],
		tree: [
			{
				job: job("otherRoot", "", "running"),
				session: other,
				children: [
					{ job: job("otherChild", "otherRoot", "running"), session: otherChild, children: [] },
				],
			},
		],
	};
	const merged = mergeDaemonRoots([
		{ baseUrl: "http://127.0.0.1:8787", sessions: [rowRoot], jobsByRootId: { rowRoot: payload } },
	]);
	expect(merged.rows.length).toBe(1);
	expect(merged.rows[0].descendantCount).toBeNull();
	expect(merged.rows[0].directChildCount).toBeNull();
	expect(merged.rows[0].subtreeTokensIn).toBeNull();
	expect(merged.rows[0].subtreeTokensOut).toBeNull();
	expect(merged.rows[0].subtreeCostMicro).toBeNull();
});
test("buildSwarmTree on empty payload yields no tops", () => {
	expect(buildSwarmTree({ root_session: "x", root: null, sessions: [], jobs: [], tree: [] })).toEqual([]);
});