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

let aborted = false;
let muted = false;
function sanitize(text: string): string {
	return text.replace(/\s+/g, " ").trim().slice(0, 600);
}
function errorText(e: unknown): string {
	return e instanceof Error ? e.message : String(e);
}
function progress(line: string): void {
	if (muted) return;
	console.log(line);
}
function checkAborted(): void {
	if (aborted) throw new Error("aborted");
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

function failEarly(message: string): never {
	console.log(`STRESS_FAIL ${sanitize(message)}`);
	process.exit(1);
}

function envPositiveInt(name: string, fallback: number): number {
	const raw = process.env[name];
	if (raw === undefined || raw.trim() === "") return fallback;
	const text = raw.trim();
	if (!/^\d+$/.test(text)) failEarly(`invalid ${name}=${raw} (must be a positive integer)`);
	const value = Number(text);
	if (!Number.isSafeInteger(value) || value <= 0) failEarly(`invalid ${name}=${raw} (must be a positive integer)`);
	return value;
}

const IDLE_MS = envPositiveInt("STRESS_IDLE_MS", 3000);
const GLOBAL_TIMEOUT_MS = envPositiveInt("STRESS_GLOBAL_TIMEOUT_MS", 240000);
const PROCESS_STARTED_AT_MS = Date.now();

// Every stage timeout is a strict fraction of the global budget with no
// millisecond floor (shares sum to 0.9, plus a second control replay at the
// CONTROL_MS share brings the sequential worst case to 0.96), so for every
// positive global budget the sum of stage budgets stays below the global
// timeout and the single global race remains the last bounded line of
// defence. A tiny global budget floors some stages to 0ms, which fails fast
// through the ordinary stage timeouts instead of overshooting the global.
function stageBudget(fraction: number, capMs: number): number {
	return Math.min(capMs, Math.floor(GLOBAL_TIMEOUT_MS * fraction));
}

function globalRemainingMs(): number {
	return Math.max(0, GLOBAL_TIMEOUT_MS - (Date.now() - PROCESS_STARTED_AT_MS));
}

// Idle waits are bounded by the idle window itself, the owning stage
// deadline (when known) and the remaining global budget, so no idle sleep
// can outlive its stage or the global timeout.
function idleRemainingMs(
	idleStartedAt: number,
	stageDeadlineAt: number,
	windowMs: number = IDLE_MS,
): number {
	return Math.max(
		0,
		Math.min(
			windowMs - (Date.now() - idleStartedAt),
			stageDeadlineAt - Date.now(),
			globalRemainingMs(),
		),
	);
}

// Confirmation replays/drains demand a longer silence than the first
// replay's IDLE_MS convergence window, so a stall that truncates the first
// replay at some prefix does not deterministically truncate the confirming
// replay/drain at the same prefix: the confirming window must fully elapse
// (still under its stage deadline) or the confirmation throws.
const CONFIRM_IDLE_MS = 3 * IDLE_MS;

// Cap for stream-close (iter.return) races: bounded by the owning stage
// deadline (when armed) and the remaining global budget alike.
function streamCloseCapMs(stageDeadlineAt: number): number {
	return Math.max(0, Math.min(500, globalRemainingMs(), stageDeadlineAt - Date.now()));
}
const SERVE_START_MS = stageBudget(0.2, 20_000);
const DAEMON_JSON_MS = stageBudget(0.08, 10_000);
const SUBS_READY_MS = stageBudget(0.08, 12_000);
const TURNS_MS = stageBudget(0.3, 60_000);
const DRAIN_MS = stageBudget(0.1, 20_000);
const CONTROL_MS = stageBudget(0.06, 12_000);
const STOP_MS = stageBudget(0.06, 10_000);
const ZOMBIE_MS = stageBudget(0.02, 5_000);

if (!Number.isInteger(N) || N < 1) failEarly("invalid STRESS_N");
if (!Number.isInteger(M) || M < 1) failEarly("invalid STRESS_SUBSCRIBERS");
if (!existsSync(bin)) failEarly(`binary not found: ${bin} (build debug first or set OIR_BIN)`);

progress(`stress: budgets N=${N} subscribers=${M} idle_ms=${IDLE_MS} global_timeout_ms=${GLOBAL_TIMEOUT_MS}`);

// ---------------------------------------------------------------- cleanup state
let mockServer: ReturnType<typeof Bun.serve> | null = null;
let tmpRoot = "";
let childEnv: Record<string, string> = {};
let daemonPid: number | null = null;
let daemonStarted = false;
let workDir = root;
let providerRequests = 0;
const turnProcs: Array<ReturnType<typeof Bun.spawn>> = [];
const helperProcs = new Set<ReturnType<typeof Bun.spawn>>();
const activeConns: Array<{ abort: () => void }> = [];
let rssSampler: ReturnType<typeof setInterval> | null = null;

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
	helperProcs.add(proc);
	const timer = setTimeout(() => {
		try {
			if (proc.pid) process.kill(proc.pid, "SIGKILL");
			else proc.kill();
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
		helperProcs.delete(proc);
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

const TURN_KILL_BOUND_MS = 2000;
const HELPER_KILL_BOUND_MS = 2000;
const CLEANUP_STOP_MS = 3000;

async function killAndAwaitProcs(
	procs: Array<ReturnType<typeof Bun.spawn>>,
	boundMs: number,
): Promise<void> {
	const alive = procs.filter((p) => p.exitCode === null);
	if (alive.length === 0) return;
	for (const p of alive) {
		try {
			p.kill();
		} catch {
			// already exited
		}
	}
	const first = await Promise.all(
		alive.map((p) =>
			Promise.race([
				p.exited.then(() => true),
				sleep(boundMs).then(() => p.exitCode !== null),
			]),
		),
	);
	const stragglers = alive.filter((p, i) => !first[i] && p.exitCode === null);
	for (const p of stragglers) {
		try {
			if (p.pid) process.kill(p.pid, "SIGKILL");
		} catch {
			// gone
		}
	}
	if (stragglers.length > 0) {
		await Promise.all(
			stragglers.map((p) =>
				Promise.race([
					p.exited.then(() => true),
					sleep(boundMs).then(() => p.exitCode !== null),
				]),
			),
		);
	}
}

async function cleanupAll(): Promise<void> {
	for (const conn of activeConns.splice(0)) {
		try {
			conn.abort();
		} catch {
			// ignore
		}
	}
	// Turn procs: kill -> await Promise.race([proc.exited, sleep(bound)]) -> SIGKILL -> await exited.
	const aliveTurns = turnProcs.filter((proc) => proc.exitCode === null);
	for (const proc of aliveTurns) {
		try {
			proc.kill();
		} catch {
			// already exited
		}
	}
	const turnFirst = await Promise.all(
		aliveTurns.map((proc) =>
			Promise.race([
				proc.exited.then(() => true),
				sleep(TURN_KILL_BOUND_MS).then(() => proc.exitCode !== null),
			]),
		),
	);
	const turnStragglers = aliveTurns.filter((proc, idx) => !turnFirst[idx] && proc.exitCode === null);
	for (const proc of turnStragglers) {
		try {
			if (proc.pid) process.kill(proc.pid, "SIGKILL");
		} catch {
			// gone
		}
	}
	if (turnStragglers.length > 0) {
		await Promise.all(
			turnStragglers.map((proc) =>
				Promise.race([
					proc.exited.then(() => true),
					sleep(TURN_KILL_BOUND_MS).then(() => proc.exitCode !== null),
				]),
			),
		);
	}
	// Helper commands (serve start/stop) still in flight are reaped next.
	await killAndAwaitProcs([...helperProcs], HELPER_KILL_BOUND_MS);
	// Only after every child has exited do we touch the daemon / temp root.
	if (daemonStarted && Object.keys(childEnv).length > 0) {
		try {
			await runCmd(["serve", "stop"], childEnv, workDir, CLEANUP_STOP_MS);
		} catch {
			// best effort; force kill below
		}
	}
	if (daemonPid !== null) {
		const deadline = Date.now() + 3000;
		while (procExists(daemonPid) && Date.now() < deadline) await sleep(100);
	}
	if (tmpRoot) {
		const scanDeadline = Date.now() + 3000;
		for (;;) {
			let pids: number[] = [];
			try {
				pids = (await findDaemonProcsForRoot(tmpRoot)).filter((pid) => procExists(pid));
			} catch {
				pids = [];
			}
			if (pids.length === 0) break;
			for (const pid of pids) {
				try {
					process.kill(pid, "SIGKILL");
				} catch {
					// gone
				}
			}
			if (Date.now() >= scanDeadline) break;
			await sleep(100);
		}
	}
	if (daemonPid !== null && procExists(daemonPid)) {
		try {
			process.kill(daemonPid, "SIGKILL");
		} catch {
			// ignore
		}
		const killDeadline = Date.now() + 2000;
		while (procExists(daemonPid) && Date.now() < killDeadline) await sleep(50);
	}
	if (rssSampler) {
		clearInterval(rssSampler);
		rssSampler = null;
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
	preResumeCount: number;
	lastSeenAtDisconnect: number;
	postResumeEvents: number;
}

async function driveSubscriber(
	index: number,
	conn1: AbortableConn,
	iter1: AsyncIterator<StreamEvent>,
	firstPending: Promise<NextOutcome>,
	turnsDoneP: Promise<void>,
	controlDoneP: Promise<void>,
	share: { turnsDone: boolean; controlReady: boolean; controlCount: number },
	isAnyTurnRunning: () => boolean,
): Promise<SubResult> {
	const label = `sub${index}`;
	const disconnectAt = 1 + (index % 3);
	const reconnectDelay = 150 + (index % 4) * 100;
	const ids: number[] = [];
	let resumes = 0;
	let disconnectedEarly = false;
	let bufferedViaGrace = false;

	await withTimeout(conn1.ready, SUBS_READY_MS, `${label} initial stream not ready`);

	let pending = firstPending;
	while (ids.length < disconnectAt) {
		checkAborted();
		const outcome = await Promise.race([
			pending.then((o) => ({ tag: "next" as const, o })),
			turnsDoneP.then(() => ({ tag: "turnsDone" as const })),
		]);
		if (outcome.tag === "turnsDone") {
			// Grace-poll for every shortfall, not only ids==0. Delivery-window
			// semantics: this polls a fresh DRAIN_MS window after turnsDone for
			// any event delivered before or immediately at turn exit, including
			// post-exit flush/delivery inside the window, not only events
			// already buffered at the turnsDone instant. Such events were still
			// generated by this run's turns and remain subject to all downstream
			// integrity assertions (continuity, ids==control replay); consuming
			// up to disconnectAt here is consumption lag, so bufferedViaGrace
			// is judged by stream content, not by the consumption clock.
			// Strictly mid-run delivery is not proven by grace alone. The
			// grace wait is bounded by DRAIN_MS and the remaining global budget.
			const graceExhausted = (): Error =>
				new Error(
					ids.length === 0
						? `${label} initial stream reached only 0/${disconnectAt} events before turns exited and no buffered events arrived within the grace budget (strict mid-run disconnect intended)`
						: `${label} initial stream reached only ${ids.length}/${disconnectAt} events before turns exited; grace budget exhausted after ${ids.length} buffered event(s) arrived/consumed within the grace window, still short of ${disconnectAt} (strict mid-run disconnect intended)`,
				);
			const graceDeadlineAt = Math.min(
				Date.now() + DRAIN_MS,
				PROCESS_STARTED_AT_MS + GLOBAL_TIMEOUT_MS,
			);
			while (ids.length < disconnectAt) {
				const graceRemaining = graceDeadlineAt - Date.now();
				if (graceRemaining <= 0) throw graceExhausted();
				const grace = await Promise.race([
					pending.then((o) => ({ tag: "next" as const, o })),
					sleep(graceRemaining).then(() => ({ tag: "grace" as const })),
				]);
				if (grace.tag === "grace") throw graceExhausted();
				if (grace.o.kind === "err") throw new Error(`${label} initial stream error: ${errorText(grace.o.e)}`);
				if (grace.o.r.done) {
					throw new Error(
						`${label} initial stream ended after ${ids.length}/${disconnectAt} events during grace (strict mid-run disconnect intended)`,
					);
				}
				ids.push(eventId(grace.o.r.value, label));
				if (ids.length < disconnectAt) pending = pendingNext(iter1);
			}
			// Reaching disconnectAt solely via grace means those events were
			// delivered before/immediately at turn exit (see delivery-window
			// semantics above) and merely consumed after the turns exited;
			// that delivery, not consumption time, decides disconnectedEarly.
			bufferedViaGrace = true;
			break;
		}
		const out = outcome.o;
		if (out.kind === "err") throw new Error(`${label} initial stream error: ${errorText(out.e)}`);
		if (out.r.done) throw new Error(`${label} initial stream ended before ${disconnectAt} events`);
		ids.push(eventId(out.r.value, label));
		if (ids.length >= disconnectAt) break;
		pending = pendingNext(iter1);
	}
	const lastSeenAtDisconnect = ids[ids.length - 1]!;
	const preResumeCount = ids.length;
	disconnectedEarly = isAnyTurnRunning() || bufferedViaGrace;
	conn1.abort();
	try {
		// No stage deadline is armed for this initial-stream close yet, so
		// the race is capped by the global deadline timestamp (and, via
		// streamCloseCapMs, by globalRemainingMs()).
		await Promise.race([
			iter1.return?.() ?? Promise.resolve(),
			sleep(streamCloseCapMs(PROCESS_STARTED_AT_MS + GLOBAL_TIMEOUT_MS)),
		]);
	} catch {
		// stream already closed
	}
	checkAborted();
	await sleep(Math.min(reconnectDelay, globalRemainingMs()));
	checkAborted();

	const conn2 = makeConn();
	activeConns.push(conn2);
	const client2 = new OirClient({ baseUrl: daemonBaseUrl!, token: daemonToken!, fetch: conn2.fetchFn });
	const iter2 = client2.events.subscribe({ resume: { lastEventId: lastSeenAtDisconnect } })[Symbol.asyncIterator]();
	let p2 = pendingNext(iter2);
	await withTimeout(conn2.ready, DRAIN_MS, `${label} resume subscription not ready`);
	// A resume only counts once the resumed subscription is actually ready.
	resumes++;
	// Armed lazily at controlReady below (fresh DRAIN_MS window for the
	// confirm phase). Until then there is no owning stage deadline, so
	// closeResume falls back to the global deadline timestamp; once armed,
	// its close race is capped by the DRAIN_MS deadline as well.
	let drainDeadlineAt = Number.POSITIVE_INFINITY;
	const closeResume = async (): Promise<void> => {
		conn2.abort();
		try {
			const effectiveDeadlineAt = Number.isFinite(drainDeadlineAt)
				? drainDeadlineAt
				: PROCESS_STARTED_AT_MS + GLOBAL_TIMEOUT_MS;
			await Promise.race([
				iter2.return?.() ?? Promise.resolve(),
				sleep(streamCloseCapMs(effectiveDeadlineAt)),
			]);
		} catch {
			// stream already closed
		}
	};

	try {
		let idleStart = Date.now();
		let tailConfirmed = false;
		for (;;) {
			checkAborted();
			if (share.controlReady) {
				if (!Number.isFinite(drainDeadlineAt)) drainDeadlineAt = Date.now() + DRAIN_MS;
				if (ids.length >= share.controlCount) {
					if (tailConfirmed) break;
					// Reaching controlCount alone proves nothing if the control
					// replay itself was truncated by a >IDLE_MS stall: confirm
					// with the widened CONFIRM_IDLE_MS (3 * IDLE_MS) window that
					// no further events arrive before ending. The confirming
					// window must fully elapse; if the drain/global deadline
					// cuts it short, throw instead of confirming a truncated
					// prefix. Any extra event is collected so the downstream
					// ids==control check fails loudly instead of passing on a
					// shared truncated prefix.
					const win = idleRemainingMs(idleStart, drainDeadlineAt, CONFIRM_IDLE_MS);
					if (win <= 0) {
						if (Date.now() - idleStart >= CONFIRM_IDLE_MS) {
							tailConfirmed = true;
							break;
						}
						throw new Error(
							`${label} drain confirm exceeded drain/global budget before idle confirmation`,
						);
					}
					const confirm = await Promise.race([
						p2.then((o) => ({ tag: "next" as const, o })),
						sleep(win).then(() => ({ tag: "idle" as const })),
					]);
					if (confirm.tag === "idle") {
						if (Date.now() - idleStart >= CONFIRM_IDLE_MS) {
							tailConfirmed = true;
						} else {
							throw new Error(
								`${label} drain confirm exceeded drain/global budget before idle confirmation`,
							);
						}
						break;
					}
					const extra = confirm.o;
					if (extra.kind === "err") throw new Error(`${label} drain confirm stream error: ${errorText(extra.e)}`);
					if (extra.r.done) throw new Error(`${label} drain confirm stream ended unexpectedly`);
					ids.push(eventId(extra.r.value, label));
					p2 = pendingNext(iter2);
					idleStart = Date.now();
					continue;
				}
			}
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
				// Poll to the known terminal count (control replay total) with the
				// adjustable idle window as bounded fallback.
				const remaining = idleRemainingMs(idleStart, drainDeadlineAt);
				const racers: Array<
					Promise<{ tag: "next"; o: NextOutcome } | { tag: "idle" } | { tag: "control" }>
				> = [
					p2.then((o): { tag: "next"; o: NextOutcome } => ({ tag: "next", o })),
					sleep(remaining).then((): { tag: "idle" } => ({ tag: "idle" })),
				];
				if (!share.controlReady) {
					racers.push(controlDoneP.then((): { tag: "control" } => ({ tag: "control" })));
				}
				const outcome = await Promise.race(racers);
				if (outcome.tag === "idle") {
					// A stage/global-capped short sleep is not convergence.
					if (Date.now() - idleStart >= IDLE_MS) break;
					throw new Error(
						`${label} drain idle wait ended before the IDLE_MS window elapsed (stage/global budget exhausted)`,
					);
				}
				if (outcome.tag === "control") {
					idleStart = Date.now();
					continue;
				}
				const out = outcome.o;
				if (out.kind === "err") throw new Error(`${label} drain stream error: ${errorText(out.e)}`);
				if (out.r.done) throw new Error(`${label} drain stream ended unexpectedly`);
				ids.push(eventId(out.r.value, label));
				p2 = pendingNext(iter2);
				idleStart = Date.now();
			}
		}
	} finally {
		await closeResume();
	}
	const postResumeEvents = ids.length - preResumeCount;
	return { index, ids, resumes, disconnectedEarly, preResumeCount, lastSeenAtDisconnect, postResumeEvents };
}

let daemonBaseUrl: string | null = null;
let daemonToken: string | null = null;

async function controlReplay(
	baseUrl: string,
	token: string,
	idleWindowMs: number = IDLE_MS,
): Promise<number[]> {
	const conn = makeConn();
	activeConns.push(conn);
	const client = new OirClient({ baseUrl, token, fetch: conn.fetchFn });
	const iter = client.events.subscribe({ resume: { lastEventId: 0 } })[Symbol.asyncIterator]();
	let pending = pendingNext(iter);
	await conn.ready;
	const ids: number[] = [];
	let idleStart = Date.now();
	const controlDeadlineAt = Date.now() + CONTROL_MS;
	const closeStream = async (): Promise<void> => {
		conn.abort();
		try {
			await Promise.race([
				iter.return?.() ?? Promise.resolve(),
				sleep(streamCloseCapMs(controlDeadlineAt)),
			]);
		} catch {
			// stream already closed
		}
	};
	for (;;) {
		checkAborted();
		// Poll to convergence: each event resets the idle window
		// (IDLE_MS for the first replay, the widened CONFIRM_IDLE_MS for the
		// confirmation replay), bounded by this replay's CONTROL_MS stage
		// deadline and the global budget. Convergence requires the full
		// idle window to have actually elapsed with no event arriving
		// (Date.now() - idleStart >= idleWindowMs); a stage/global-capped
		// short sleep does not count. Exhausting a budget deadline before
		// the window elapses throws instead of returning a silently
		// truncated prefix as if the replay had converged.
		const stageRemaining = controlDeadlineAt - Date.now();
		if (stageRemaining <= 0) {
			if (Date.now() - idleStart >= idleWindowMs) break;
			throw new Error(`control replay timed out after ${CONTROL_MS}ms with ${ids.length} events`);
		}
		if (globalRemainingMs() <= 0) {
			if (Date.now() - idleStart >= idleWindowMs) break;
			throw new Error("control replay aborted: global budget exhausted");
		}
		const remaining = idleRemainingMs(idleStart, controlDeadlineAt, idleWindowMs);
		if (remaining <= 0) {
			const converged = Date.now() - idleStart >= idleWindowMs;
			await closeStream();
			if (converged) break;
			throw new Error(
				`control replay budget exhausted before the ${idleWindowMs}ms idle window elapsed (stage/global deadline) with ${ids.length} events`,
			);
		}
		const outcome = await Promise.race([
			pending.then((o) => ({ tag: "next" as const, o })),
			sleep(remaining).then(() => ({ tag: "idle" as const })),
		]);
		if (outcome.tag === "idle") {
			const converged = Date.now() - idleStart >= idleWindowMs;
			await closeStream();
			if (converged) break;
			throw new Error(
				`control replay idle sleep ended before the ${idleWindowMs}ms idle window elapsed (stage/global-capped) with ${ids.length} events`,
			);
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
interface StressSummary {
	turnsOk: number;
	readyBeforeTurns: number;
	resumes: number;
	events: number;
	rssPeakMb: number;
	minPostResumeEvents: number;
	startedAt: number;
}

async function main(): Promise<StressSummary> {
	const startedAt = Date.now();
	checkAborted();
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
	checkAborted();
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
	checkAborted();
	progress(
		`stress: mock provider port=${providerPort} binary=${bin} N=${N} subscribers=${M} idle_ms=${IDLE_MS} global_timeout_ms=${GLOBAL_TIMEOUT_MS}`,
	);

	checkAborted();
	const startRes = await withTimeout(
		runCmd(["serve", "start"], childEnv, workDir, SERVE_START_MS),
		SERVE_START_MS,
		"serve start timed out",
	);
	if (startRes.code !== 0) {
		throw new Error(`serve start exit=${startRes.code}: ${sanitize(startRes.stderr).slice(0, 300)}`);
	}
	daemonStarted = true;
	checkAborted();

	const daemonJsonPath = join(cfgDir, "daemon.json");
	type DaemonInfo = { port?: number; token?: string; pid?: number };
	let info: DaemonInfo | null = null;
	const daemonJsonDeadline = Date.now() + DAEMON_JSON_MS;
	while (!info && Date.now() < daemonJsonDeadline) {
		try {
			info = JSON.parse(await readFile(daemonJsonPath, "utf8")) as DaemonInfo;
		} catch {
			await sleep(Math.max(0, Math.min(100, daemonJsonDeadline - Date.now())));
		}
	}
	if (!info) throw new Error(`daemon.json missing or unreadable at ${daemonJsonPath}`);
	checkAborted();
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
	rssSampler = setInterval(() => {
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

	const share = { turnsDone: false, controlReady: false, controlCount: 0 };
	let resolveTurnsDone: () => void = () => {};
	const turnsDoneP = new Promise<void>((res) => {
		resolveTurnsDone = res;
	});
	let resolveControlDone: () => void = () => {};
	const controlDoneP = new Promise<void>((res) => {
		resolveControlDone = res;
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
			controlDoneP,
			share,
			() => turnProcs.some((p) => p.exitCode === null),
		);
		done.catch(() => {});
		subs.push({ ready: conn.ready, done });
	}
	await withTimeout(Promise.all(subs.map((s) => s.ready)), SUBS_READY_MS, "subscribers not ready before turns");
	checkAborted();
	const readyBeforeTurns = subs.length;
	progress(`stress: subscribers ready=${readyBeforeTurns}/${M} before any turn`);

	const turnsStart = Date.now();
	checkAborted();
	const turns = Array.from({ length: N }, (_, i) => {
		checkAborted();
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
		TURNS_MS,
		"turns timed out",
	);
	share.turnsDone = true;
	resolveTurnsDone();
	checkAborted();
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

	// Control replay from cursor 0 converges on "no new events for IDLE_MS";
	// its total id count is the known terminal state for every subscriber drain.
	const controlIds = await withTimeout(
		controlReplay(daemonBaseUrl, token),
		CONTROL_MS,
		"control replay timed out",
	);
	checkAborted();
	// Cross-check the terminal total with a second replay from cursor 0: a
	// first replay truncated by a >IDLE_MS stall would otherwise cap every
	// subscriber at the same prefix and let ids==control pass vacuously.
	// The confirmation replay therefore demands the widened CONFIRM_IDLE_MS
	// (3 * IDLE_MS) silence, still under its CONTROL_MS stage deadline: if
	// that deadline cuts the confirming window short, controlReplay throws
	// rather than returning a truncated prefix, so both replays truncating
	// at the same position now requires a stall longer than the widened
	// window. No events==2*N anchor is hardcoded (wire events per turn can
	// change); the two totals (and every subscriber total checked below,
	// whose drain confirm uses the same widened window) must agree.
	const controlConfirmIds = await withTimeout(
		controlReplay(daemonBaseUrl, token, CONFIRM_IDLE_MS),
		CONTROL_MS,
		"control confirm replay timed out",
	);
	checkAborted();
	if (
		controlConfirmIds.length !== controlIds.length ||
		controlConfirmIds.some((id, i) => id !== controlIds[i])
	) {
		throw new Error(
			`control replay unstable: first replay events=${controlIds.length} confirm replay events=${controlConfirmIds.length} (possible truncated replay)`,
		);
	}
	progress(`stress: control confirm replay events=${controlConfirmIds.length}`);
	share.controlCount = controlIds.length;
	share.controlReady = true;
	resolveControlDone();
	progress(`stress: control replay events=${controlIds.length}`);

	const subResults = await withTimeout(Promise.all(subs.map((s) => s.done)), DRAIN_MS, "subscribers did not drain");
	checkAborted();
	if (rssSampler) {
		clearInterval(rssSampler);
		rssSampler = null;
	}
	const totalResumes = subResults.reduce((acc, r) => acc + r.resumes, 0);
	const minPostResumeEvents =
		subResults.length > 0 ? Math.min(...subResults.map((r) => r.postResumeEvents)) : 0;
	progress(
		`stress: subscribers drained resumes=${totalResumes} min_post_resume_events=${minPostResumeEvents}`,
	);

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
		if (r.postResumeEvents < 1) {
			gaps++;
			anomalies.push(`${label} post-resume events=${r.postResumeEvents}`);
		} else {
			const firstPost = r.ids[r.preResumeCount];
			if (firstPost === undefined || firstPost <= r.lastSeenAtDisconnect) {
				gaps++;
				anomalies.push(
					`${label} first post-resume id=${String(firstPost)} <= lastSeen=${r.lastSeenAtDisconnect}`,
				);
			}
			for (let i = r.preResumeCount + 1; i < r.ids.length; i++) {
				const prev = r.ids[i - 1]!;
				const cur = r.ids[i]!;
				if (cur !== prev + 1) {
					gaps++;
					anomalies.push(`${label} post-resume discontinuity ${prev}->${cur}`);
					break;
				}
			}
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
		const same = r.ids.length === controlIds.length && r.ids.every((id, i) => id === controlIds[i]);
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

	checkAborted();
	const stopRes = await withTimeout(
		runCmd(["serve", "stop"], childEnv, workDir, STOP_MS),
		STOP_MS,
		"serve stop timed out",
	);
	if (stopRes.code !== 0) {
		throw new Error(`serve stop exit=${stopRes.code}: ${sanitize(stopRes.stderr).slice(0, 300)}`);
	}
	daemonStarted = false;
	checkAborted();
	let zombie = await countZombies();
	const stopDeadline = Date.now() + ZOMBIE_MS;
	while (zombie > 0 && Date.now() < stopDeadline) {
		await sleep(Math.max(0, Math.min(100, stopDeadline - Date.now())));
		checkAborted();
		zombie = await countZombies();
	}
	if (zombie !== 0) throw new Error(`zombie __daemon processes remain for temp root: ${zombie}`);
	checkAborted();
	progress(`stress: daemon stopped zombie=0 rss_peak_mb=${rssPeakMb} elapsed_ms=${Date.now() - startedAt}`);

	return {
		turnsOk,
		readyBeforeTurns,
		resumes: totalResumes,
		events,
		rssPeakMb,
		minPostResumeEvents,
		startedAt,
	};
}

let failed = false;
let conclusionCount = 0;
function emitConclusion(line: string): void {
	if (conclusionCount > 0) return;
	conclusionCount++;
	console.log(line);
}

let timeoutTimer: ReturnType<typeof setTimeout> | null = null;
const timeoutP = new Promise<never>((_, reject) => {
	timeoutTimer = setTimeout(() => {
		aborted = true;
		muted = true;
		reject(new Error(`global timeout after ${GLOBAL_TIMEOUT_MS}ms`));
	}, GLOBAL_TIMEOUT_MS);
});
try {
	const summary = await Promise.race([main(), timeoutP]);
	if (timeoutTimer) {
		clearTimeout(timeoutTimer);
		timeoutTimer = null;
	}
	if (aborted) throw new Error("aborted before completion");
	emitConclusion(
		`STRESS_OK turns=${N} turns_ok=${summary.turnsOk} subscribers=${M} ready_before_turns=${summary.readyBeforeTurns} resumes=${summary.resumes} events=${summary.events} gaps=0 zombie=0 rss_peak_mb=${summary.rssPeakMb} min_post_resume_events=${summary.minPostResumeEvents} elapsed_ms=${Date.now() - summary.startedAt}`,
	);
} catch (e) {
	failed = true;
	aborted = true;
	muted = true;
	emitConclusion(`STRESS_FAIL ${sanitize(errorText(e))}`);
} finally {
	if (timeoutTimer) clearTimeout(timeoutTimer);
	await cleanupAll();
}
process.exit(failed ? 1 : 0);
