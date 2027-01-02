// scripts/e2e-stress.ts — concurrent stress rig (OIR-218 t04).
// Mock completions SSE provider + real daemon over a temp HOME/config tree;
// STRESS_N concurrent one-shot turns against STRESS_SUBSCRIBERS SDK global
// subscribers that disconnect/resume mid-run, then compare against a full
// replay from cursor 0. Prints STRESS_OK only when every assertion passes.
import { existsSync, readFileSync, type Dirent } from "node:fs";
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import {
	OirClient,
	type FetchFn,
	type FetchResponseLike,
	type StreamEvent,
} from "../packages/sdk/src/index.ts";

const root = resolve(import.meta.dir, "..");
const targetDir = process.env.CARGO_TARGET_DIR;
const bin = process.env.OIR_BIN ?? (targetDir ? join(targetDir, "debug/oir") : join(root, "target/debug/oir"));
const N = Number(process.env.STRESS_N ?? "8");
const M = Number(process.env.STRESS_SUBSCRIBERS ?? "4");
const IDLE_MS = 1000;
const GLOBAL_TIMEOUT_MS = 80_000;

function sanitize(text: string): string {
	return text.replace(/\s+/g, " ").trim().slice(0, 600);
}
function errorText(e: unknown): string {
	return e instanceof Error ? e.message : String(e);
}
function progress(line: string): void {
	console.log(line);
}
function sleep(ms: number): Promise<void> {
	return new Promise((resolveSleep) => setTimeout(resolveSleep, ms));
}
function withTimeout<T>(p: Promise<T>, ms: number, label: string): Promise<T> {
	let timer: ReturnType<typeof setTimeout> | null = null;
	const timeout = new Promise<never>((_, reject) => {
		timer = setTimeout(() => reject(new Error(label)), ms);
	});
	return Promise.race([p, timeout]).finally(() => {
		if (timer) clearTimeout(timer);
	}) as Promise<T>;
}

if (!Number.isInteger(N) || N < 1) {
	console.log("STRESS_FAIL invalid STRESS_N");
	process.exit(1);
}
if (!Number.isInteger(M) || M < 1) {
	console.log("STRESS_FAIL invalid STRESS_SUBSCRIBERS");
	process.exit(1);
}
if (!existsSync(bin)) {
	console.log(`STRESS_FAIL binary not found: ${bin} (build debug first or set OIR_BIN)`);
	process.exit(1);
}

// ---------------------------------------------------------------- cleanup state
let mockServer: ReturnType<typeof Bun.serve> | null = null;
let tmpRoot = "";
let childEnv: Record<string, string> = {};
let daemonPid: number | null = null;
let daemonStarted = false;
let workDir = root;
let providerRequests = 0;
const turnProcs: Array<ReturnType<typeof Bun.spawn>> = [];
const activeConns: Array<{ abort: () => void }> = [];

function procExists(pid: number): boolean {
	try {
		return existsSync(`/proc/${pid}`) && readFileSync(`/proc/${pid}/stat`, "utf8").length > 0;
	} catch {
		return false;
	}
}

async function runCmd(
	args: string[],
	env: Record<string, string>,
	cwd: string,
	timeoutMs: number,
): Promise<{ code: number; stdout: string; stderr: string }> {
	const proc = Bun.spawn([bin, ...args], {
		cwd,
		env,
		stdin: "ignore",
		stdout: "pipe",
		stderr: "pipe",
	});
	const timer = setTimeout(() => {
		try {
			proc.kill();
		} catch {
			// already gone
		}
	}, timeoutMs);
	try {
		const [code, stdout, stderr] = await Promise.all([
			proc.exited,
			new Response(proc.stdout).text(),
			new Response(proc.stderr).text(),
		]);
		return { code, stdout, stderr };
	} finally {
		clearTimeout(timer);
	}
}

async function findDaemonProcsForRoot(tempRoot: string): Promise<number[]> {
	const found: number[] = [];
	if (!tempRoot) return found;
	let entries: Dirent<string>[];
	try {
		entries = await readdir("/proc", { withFileTypes: true, encoding: "utf8" });
	} catch {
		return found;
	}
	for (const ent of entries) {
		if (!ent.isDirectory() || !/^\d+$/.test(ent.name)) continue;
		const pid = Number(ent.name);
		if (pid === process.pid) continue;
		try {
			const cmd = await readFile(`/proc/${pid}/cmdline`, "utf8");
			if (!cmd.includes("__daemon")) continue;
			const env = await readFile(`/proc/${pid}/environ`, "utf8");
			if (env.includes(tempRoot)) found.push(pid);
		} catch {
			// process exited or unreadable
		}
	}
	return found;
}

async function countZombies(): Promise<number> {
	let count = 0;
	if (daemonPid !== null && procExists(daemonPid)) count++;
	if (tmpRoot) {
		const pids = await findDaemonProcsForRoot(tmpRoot);
		for (const pid of pids) {
			if (pid !== daemonPid) count++;
		}
	}
	return count;
}

async function cleanupAll(): Promise<void> {
	for (const conn of activeConns) {
		try {
			conn.abort();
		} catch {
			// ignore
		}
	}
	for (const proc of turnProcs) {
		try {
			if (proc.exitCode === null) proc.kill();
		} catch {
			// already exited
		}
	}
	if (daemonStarted && childEnv) {
		try {
			await runCmd(["serve", "stop"], childEnv, workDir, 6000);
		} catch {
			// best effort; force kill below
		}
	}
	if (daemonPid !== null) {
		for (let i = 0; i < 30 && procExists(daemonPid); i++) await sleep(100);
	}
	if (tmpRoot) {
		try {
			const pids = await findDaemonProcsForRoot(tmpRoot);
			for (const pid of pids) {
				try {
					process.kill(pid, "SIGKILL");
				} catch {
					// gone
				}
			}
		} catch {
			// ignore
		}
	}
	if (daemonPid !== null && procExists(daemonPid)) {
		try {
			process.kill(daemonPid, "SIGKILL");
		} catch {
			// ignore
		}
	}
	if (mockServer) {
		try {
			mockServer.stop(true);
		} catch {
			// ignore
		}
		mockServer = null;
	}
	if (tmpRoot) {
		try {
			await rm(tmpRoot, { recursive: true, force: true });
		} catch {
			// ignore
		}
	}
}

// ---------------------------------------------------------------- SDK transport
interface AbortableConn {
	fetchFn: FetchFn;
	ready: Promise<void>;
	abort: () => void;
}

function makeConn(): AbortableConn {
	const ac = new AbortController();
	let resolveReady: () => void = () => {};
	let rejectReady: (e: unknown) => void = () => {};
	const ready = new Promise<void>((res, rej) => {
		resolveReady = res;
		rejectReady = rej;
	});
	ready.catch(() => {});
	const fetchFn: FetchFn = async (url, init) => {
		let resp: Response;
		try {
			resp = await fetch(url, {
				method: init?.method ?? "GET",
				headers: init?.headers,
				signal: ac.signal,
			});
		} catch (e) {
			rejectReady(e);
			throw e;
		}
		if (resp.ok) resolveReady();
		else rejectReady(new Error(`stream request failed status=${resp.status}`));
		const body = resp.body;
		const wrapped: FetchResponseLike = {
			ok: resp.ok,
			status: resp.status,
			statusText: resp.statusText,
			text: () => resp.text(),
			json: () => resp.json(),
			body: body
				? {
						getReader() {
							const reader = body.getReader();
							return {
								read: () => reader.read(),
								cancel: async (reason?: unknown) => {
									try {
										ac.abort();
									} catch {
										// ignore
									}
									try {
										await reader.cancel(reason);
									} catch {
										// already closed
									}
								},
							};
						},
					}
				: null,
		};
		return wrapped;
	};
	return {
		fetchFn,
		ready,
		abort: () => {
			try {
				ac.abort();
			} catch {
				// ignore
			}
		},
	};
}

type NextOutcome =
	| { kind: "next"; r: IteratorResult<StreamEvent> }
	| { kind: "err"; e: unknown };

function pendingNext(iter: AsyncIterator<StreamEvent>): Promise<NextOutcome> {
	return iter.next().then(
		(r) => ({ kind: "next" as const, r }),
		(e) => ({ kind: "err" as const, e }),
	);
}

function eventId(ev: StreamEvent | undefined, label: string): number {
	if (!ev) throw new Error(`${label}: missing event`);
	const raw = ev.globalId ?? (ev.id !== undefined ? Number(ev.id) : Number.NaN);
	if (!Number.isInteger(raw) || raw <= 0) {
		throw new Error(`${label}: event without global id (event=${ev.event} id=${String(ev.id)})`);
	}
	return raw;
}

interface SubResult {
	index: number;
	ids: number[];
	resumes: number;
	disconnectedEarly: boolean;
}

async function driveSubscriber(
	index: number,
	conn1: AbortableConn,
	iter1: AsyncIterator<StreamEvent>,
	firstPending: Promise<NextOutcome>,
	turnsDoneP: Promise<void>,
	share: { turnsDone: boolean },
	isAnyTurnRunning: () => boolean,
): Promise<SubResult> {
	const label = `sub${index}`;
	const disconnectAt = 1 + (index % 3);
	const reconnectDelay = 150 + (index % 4) * 100;
	const ids: number[] = [];
	let resumes = 0;
	let disconnectedEarly = false;

	await conn1.ready;

	let pending = firstPending;
	while (ids.length < disconnectAt) {
		const out = await pending;
		if (out.kind === "err") throw new Error(`${label} initial stream error: ${errorText(out.e)}`);
		if (out.r.done) throw new Error(`${label} initial stream ended before ${disconnectAt} events`);
		ids.push(eventId(out.r.value, label));
		if (ids.length >= disconnectAt) break;
		pending = pendingNext(iter1);
	}
	const lastSeen = ids[ids.length - 1]!;
	disconnectedEarly = isAnyTurnRunning();
	conn1.abort();
	try {
		await Promise.race([iter1.return?.() ?? Promise.resolve(), sleep(500)]);
	} catch {
		// stream already closed
	}
	await sleep(reconnectDelay);

	resumes++;
	const conn2 = makeConn();
	activeConns.push(conn2);
	const client2 = new OirClient({ baseUrl: daemonBaseUrl!, token: daemonToken!, fetch: conn2.fetchFn });
	const iter2 = client2.events.subscribe({ resume: { lastEventId: lastSeen } })[Symbol.asyncIterator]();
	let p2 = pendingNext(iter2);
	await conn2.ready;

	let idleStart = Date.now();
	for (;;) {
		if (!share.turnsDone) {
			const outcome = await Promise.race([
				p2.then((o) => ({ tag: "next" as const, o })),
				turnsDoneP.then(() => ({ tag: "turnsDone" as const })),
			]);
			if (outcome.tag === "turnsDone") {
				idleStart = Date.now();
				continue;
			}
			const out = outcome.o;
			if (out.kind === "err") throw new Error(`${label} resume stream error: ${errorText(out.e)}`);
			if (out.r.done) throw new Error(`${label} resume stream ended unexpectedly`);
			ids.push(eventId(out.r.value, label));
			p2 = pendingNext(iter2);
			idleStart = Date.now();
		} else {
			const remaining = Math.max(10, IDLE_MS - (Date.now() - idleStart));
			const outcome = await Promise.race([
				p2.then((o) => ({ tag: "next" as const, o })),
				sleep(remaining).then(() => ({ tag: "idle" as const })),
			]);
			if (outcome.tag === "idle") {
				conn2.abort();
				try {
					await Promise.race([iter2.return?.() ?? Promise.resolve(), sleep(500)]);
				} catch {
					// stream already closed
				}
				break;
			}
			const out = outcome.o;
			if (out.kind === "err") throw new Error(`${label} drain stream error: ${errorText(out.e)}`);
			if (out.r.done) throw new Error(`${label} drain stream ended unexpectedly`);
			ids.push(eventId(out.r.value, label));
			p2 = pendingNext(iter2);
			idleStart = Date.now();
		}
	}
	return { index, ids, resumes, disconnectedEarly };
}

let daemonBaseUrl: string | null = null;
let daemonToken: string | null = null;

async function controlReplay(baseUrl: string, token: string): Promise<number[]> {
	const conn = makeConn();
	activeConns.push(conn);
	const client = new OirClient({ baseUrl, token, fetch: conn.fetchFn });
	const iter = client.events.subscribe({ resume: { lastEventId: 0 } })[Symbol.asyncIterator]();
	let pending = pendingNext(iter);
	await conn.ready;
	const ids: number[] = [];
	let idleStart = Date.now();
	for (;;) {
		const remaining = Math.max(10, IDLE_MS - (Date.now() - idleStart));
		const outcome = await Promise.race([
			pending.then((o) => ({ tag: "next" as const, o })),
			sleep(remaining).then(() => ({ tag: "idle" as const })),
		]);
		if (outcome.tag === "idle") {
			conn.abort();
			try {
				await Promise.race([iter.return?.() ?? Promise.resolve(), sleep(500)]);
			} catch {
				// stream already closed
			}
			break;
		}
		const out = outcome.o;
		if (out.kind === "err") throw new Error(`control replay stream error: ${errorText(out.e)}`);
		if (out.r.done) throw new Error("control replay stream ended unexpectedly");
		ids.push(eventId(out.r.value, "control"));
		pending = pendingNext(iter);
		idleStart = Date.now();
	}
	return ids;
}

// ---------------------------------------------------------------- main
async function main(): Promise<void> {
	const startedAt = Date.now();
	const runId = Math.random().toString(36).slice(2, 8);
	tmpRoot = await mkdtemp(join(tmpdir(), "oir-218-stress-"));
	const cfgDir = join(tmpRoot, "cfg");
	workDir = join(tmpRoot, "work");
	const xdgConfig = join(tmpRoot, "xdg-config");
	const xdgData = join(tmpRoot, "xdg-data");
	await Promise.all([
		mkdir(cfgDir, { recursive: true }),
		mkdir(workDir, { recursive: true }),
		mkdir(xdgConfig, { recursive: true }),
		mkdir(xdgData, { recursive: true }),
	]);
	childEnv = {
		...(process.env as Record<string, string>),
		HOME: tmpRoot,
		OIR_CONFIG_DIR: cfgDir,
		XDG_CONFIG_HOME: xdgConfig,
		XDG_DATA_HOME: xdgData,
	};

	mockServer = Bun.serve({
		hostname: "127.0.0.1",
		port: 0,
		async fetch(req) {
			await req.text().catch(() => "");
			providerRequests++;
			const n = providerRequests;
			const delay = 50 + ((n - 1) % 5) * 25;
			await sleep(delay);
			const text = `stress-reply ${runId} req ${n}`;
			const chunks = [
				{
					id: `stress-${n}`,
					model: "m",
					choices: [{ delta: { content: text }, finish_reason: null }],
					usage: null,
				},
				{ id: `stress-${n}`, model: "m", choices: [{ delta: {}, finish_reason: "stop" }], usage: null },
				{ id: `stress-${n}`, model: "m", choices: [], usage: { prompt_tokens: 4, completion_tokens: 2 } },
			];
			const body = chunks.map((c) => `data: ${JSON.stringify(c)}\n\n`).join("") + "data: [DONE]\n\n";
			return new Response(body, { headers: { "content-type": "text/event-stream" } });
		},
	});
	const providerPort = mockServer.port ?? 0;
	if (!providerPort) throw new Error("mock provider port not assigned");
	const providerBaseUrl = `http://127.0.0.1:${providerPort}/v1`;

	await writeFile(
		join(cfgDir, "config.json"),
		JSON.stringify({
			model: "m",
			providers: { p: { api: "openai-compatible", base_url: providerBaseUrl, api_key: "k" } },
			models: { m: { provider: "p" } },
		}),
	);
	progress(`stress: mock provider port=${providerPort} binary=${bin} N=${N} subscribers=${M}`);

	const startRes = await withTimeout(runCmd(["serve", "start"], childEnv, workDir, 15_000), 20_000, "serve start timed out");
	if (startRes.code !== 0) {
		throw new Error(`serve start exit=${startRes.code}: ${sanitize(startRes.stderr).slice(0, 300)}`);
	}
	daemonStarted = true;

	const daemonJsonPath = join(cfgDir, "daemon.json");
	type DaemonInfo = { port?: number; token?: string; pid?: number };
	let info: DaemonInfo | null = null;
	for (let i = 0; i < 50 && !info; i++) {
		try {
			info = JSON.parse(await readFile(daemonJsonPath, "utf8")) as DaemonInfo;
		} catch {
			await sleep(100);
		}
	}
	if (!info) throw new Error(`daemon.json missing or unreadable at ${daemonJsonPath}`);
	const dPort = info.port;
	const token = info.token;
	const pid = info.pid;
	if (!Number.isInteger(dPort) || !dPort || dPort <= 0) throw new Error(`daemon.json invalid port=${String(dPort)}`);
	if (typeof token !== "string" || token.length === 0) throw new Error("daemon.json missing token");
	if (!Number.isInteger(pid) || !pid || pid <= 0) throw new Error(`daemon.json invalid pid=${String(pid)}`);
	daemonPid = pid;
	daemonBaseUrl = `http://127.0.0.1:${dPort}`;
	daemonToken = token;
	progress(`stress: daemon pid=${daemonPid} http_port=${dPort}`);

	const trackedPids = new Set<number>();
	trackedPids.add(daemonPid);
	let rssPeakKb = 0;
	const sampler = setInterval(() => {
		let totalKb = 0;
		for (const p of trackedPids) {
			try {
				const status = readFileSync(`/proc/${p}/status`, "utf8");
				const m = status.match(/^VmRSS:\s+(\d+)\s+kB/m);
				if (m?.[1]) totalKb += Number(m[1]);
			} catch {
				// process not running
			}
		}
		if (totalKb > rssPeakKb) rssPeakKb = totalKb;
	}, 100);

	const share = { turnsDone: false };
	let resolveTurnsDone: () => void = () => {};
	const turnsDoneP = new Promise<void>((res) => {
		resolveTurnsDone = res;
	});

	// Subscribers must all be ready (stream response ok) before any turn starts.
	const subs: Array<{ ready: Promise<void>; done: Promise<SubResult> }> = [];
	for (let i = 0; i < M; i++) {
		const conn = makeConn();
		activeConns.push(conn);
		const client = new OirClient({ baseUrl: daemonBaseUrl, token, fetch: conn.fetchFn });
		const iter = client.events.subscribe({ resume: { lastEventId: 0 } })[Symbol.asyncIterator]();
		const pending = pendingNext(iter);
		const done = driveSubscriber(
			i,
			conn,
			iter,
			pending,
			turnsDoneP,
			share,
			() => turnProcs.some((p) => p.exitCode === null),
		);
		done.catch(() => {});
		subs.push({ ready: conn.ready, done });
	}
	await withTimeout(Promise.all(subs.map((s) => s.ready)), 10_000, "subscribers not ready before turns");
	const readyBeforeTurns = subs.length;
	progress(`stress: subscribers ready=${readyBeforeTurns}/${M} before any turn`);

	const turnsStart = Date.now();
	const turns = Array.from({ length: N }, (_, i) => {
		const prompt = `stress turn ${i} run=${runId}`;
		const proc = Bun.spawn([bin, "-p", prompt, "--output-format", "json"], {
			cwd: workDir,
			env: childEnv,
			stdin: "ignore",
			stdout: "pipe",
			stderr: "pipe",
		});
		turnProcs.push(proc);
		if (proc.pid) trackedPids.add(proc.pid);
		return {
			i,
			proc,
			outP: new Response(proc.stdout).text(),
			errP: new Response(proc.stderr).text(),
		};
	});
	const turnResults = await withTimeout(
		Promise.all(
			turns.map(async (t) => {
				const [code, out, err] = await Promise.all([t.proc.exited, t.outP, t.errP]);
				return { i: t.i, code, out, err };
			}),
		),
		45_000,
		"turns timed out",
	);
	share.turnsDone = true;
	resolveTurnsDone();
	const turnsElapsed = Date.now() - turnsStart;
	const failedTurns = turnResults.filter((r) => r.code !== 0);
	if (failedTurns.length > 0) {
		const f = failedTurns[0]!;
		throw new Error(
			`turn ${f.i} exit=${f.code} stderr=${sanitize(f.err).slice(0, 300)} stdout=${sanitize(f.out).slice(0, 200)}`,
		);
	}
	const turnsOk = turnResults.length;
	progress(`stress: turns exited ok=${turnsOk}/${N} provider_requests=${providerRequests} elapsed_ms=${turnsElapsed}`);

	const subResults = await withTimeout(Promise.all(subs.map((s) => s.done)), 20_000, "subscribers did not drain");
	clearInterval(sampler);
	const totalResumes = subResults.reduce((acc, r) => acc + r.resumes, 0);
	progress(`stress: subscribers drained resumes=${totalResumes}`);

	const controlIds = await withTimeout(
		controlReplay(daemonBaseUrl, token),
		15_000,
		"control replay timed out",
	);
	progress(`stress: control replay events=${controlIds.length}`);

	let gaps = 0;
	const anomalies: string[] = [];
	for (let i = 0; i < controlIds.length; i++) {
		if (i > 0 && controlIds[i] !== controlIds[i - 1]! + 1) {
			gaps++;
			anomalies.push(`control discontinuity ${controlIds[i - 1]}->${controlIds[i]}`);
		}
	}
	if (controlIds.length === 0) {
		gaps++;
		anomalies.push("control replay returned no events");
	}
	for (const r of subResults) {
		const label = `sub${r.index}`;
		if (r.resumes < 1) {
			gaps++;
			anomalies.push(`${label} resumes=${r.resumes}`);
		}
		const seen = new Set<number>();
		for (let i = 0; i < r.ids.length; i++) {
			const id = r.ids[i]!;
			if (seen.has(id)) {
				gaps++;
				anomalies.push(`${label} duplicate id=${id}`);
			}
			seen.add(id);
			if (i > 0) {
				const prev = r.ids[i - 1]!;
				if (id <= prev) {
					gaps++;
					anomalies.push(`${label} non-increasing ${prev}->${id}`);
				} else if (id !== prev + 1) {
					gaps++;
					anomalies.push(`${label} gap ${prev}->${id}`);
				}
			}
		}
		const same =
			r.ids.length === controlIds.length && r.ids.every((id, i) => id === controlIds[i]);
		if (!same) {
			gaps++;
			anomalies.push(`${label} ids differ from control replay`);
		}
	}
	if (totalResumes < M) {
		gaps++;
		anomalies.push(`resumes=${totalResumes} < subscribers=${M}`);
	}
	const lateDisconnects = subResults.filter((r) => !r.disconnectedEarly);
	if (lateDisconnects.length > 0) {
		gaps++;
		anomalies.push(
			`subscribers disconnected only after all turns exited: ${lateDisconnects.map((r) => r.index).join(",")}`,
		);
	}
	if (gaps > 0 || anomalies.length > 0) {
		throw new Error(`event integrity failed gaps=${gaps}: ${anomalies.slice(0, 6).join("; ")}`);
	}
	const events = controlIds.length;

	const rssPeakMb = Math.round(rssPeakKb / 1024);
	if (rssPeakKb <= 0) throw new Error("rss sampler observed no daemon RSS");
	if (providerRequests < N) {
		throw new Error(`mock provider served only ${providerRequests} requests for ${N} turns`);
	}

	const stopRes = await withTimeout(
		runCmd(["serve", "stop"], childEnv, workDir, 8000),
		10_000,
		"serve stop timed out",
	);
	if (stopRes.code !== 0) {
		throw new Error(`serve stop exit=${stopRes.code}: ${sanitize(stopRes.stderr).slice(0, 300)}`);
	}
	daemonStarted = false;
	let zombie = await countZombies();
	const stopDeadline = Date.now() + 5000;
	while (zombie > 0 && Date.now() < stopDeadline) {
		await sleep(100);
		zombie = await countZombies();
	}
	if (zombie !== 0) throw new Error(`zombie __daemon processes remain for temp root: ${zombie}`);
	progress(`stress: daemon stopped zombie=0 rss_peak_mb=${rssPeakMb} elapsed_ms=${Date.now() - startedAt}`);

	console.log(
		`STRESS_OK turns=${N} turns_ok=${turnsOk} subscribers=${M} ready_before_turns=${readyBeforeTurns} resumes=${totalResumes} events=${events} gaps=0 zombie=0 rss_peak_mb=${rssPeakMb}`,
	);
}

let failed = false;
let timeoutTimer: ReturnType<typeof setTimeout> | null = null;
const timeoutP = new Promise<never>((_, reject) => {
	timeoutTimer = setTimeout(() => reject(new Error(`global timeout after ${GLOBAL_TIMEOUT_MS}ms`)), GLOBAL_TIMEOUT_MS);
});
try {
	await Promise.race([main(), timeoutP]);
} catch (e) {
	failed = true;
	console.log(`STRESS_FAIL ${sanitize(errorText(e))}`);
} finally {
	if (timeoutTimer) clearTimeout(timeoutTimer);
	await cleanupAll();
}
process.exit(failed ? 1 : 0);
