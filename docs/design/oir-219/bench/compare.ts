// compare.ts — apples-to-apples (same process, same time window) oir vs PI
// turn benchmark (oir-219 t02).
//
// Run after a fresh release build exists:
//   OIR_BIN=/tmp/oir-target/release/oir \
//   PI_BIN=$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js \
//   TURN_N=5 bun docs/design/oir-219/bench/compare.ts
//
// 口径: one Bun.serve mock SSE completions provider runs inside this process;
// both binaries are spawned directly, SERIALLY, in the same process/time
// window, against the same scenario set as code-slim-199 bench/turn.ts (oir)
// and oir-219 bench/pi-turn.ts (PI):
//   text          1 model call, plain text reply (asserts 1 request)
//   tool          3 model calls: read, read, final text (asserts 3 requests)
//   long_history  15 untimed setup turns in ONE session (`-s turnbench` for
//                 oir, `--session-id turnbench` for PI), then one timed 16th
//                 turn (asserts 1 request); oir setup turns may warm a daemon,
//                 PI has no daemon and reloads the session from disk cold.
// Every binary x scenario gets 1 excluded warmup rep, then TURN_N timed reps;
// rep order alternates between binaries (ABBA: oir,pi / pi,oir / ...) so
// time-of-day drift does not favour one side. Every rep uses a fresh temp
// HOME + config + work dir, and oir daemons are stopped (untimed) before the
// temp tree is removed.
//
// Segments (coarse, from mock server request arrival timestamps):
//   spawn_to_first_req_ms = spawn -> first provider request arrival
//                           (process start + config load + session open)
//   first_req_to_exit_ms  = first provider request -> process exit
//                           (model call + tool + finish)
//   version_wall_ms       = `<binary> --version` wall clock (median of 3),
//                           a proxy for pure process startup (evidence: 中).
//
// Env: OIR_BIN (oir release binary), PI_BIN (PI cli.js or executable),
//   TURN_N (timed reps per scenario, default 5, passed to both binaries'
//   runs), TURN_TIMEOUT_MS (default 30000).
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";

const oirBin = process.env.OIR_BIN ?? join(process.env.CARGO_TARGET_DIR ?? "target", "release/oir");
const piBin = process.env.PI_BIN ?? join(homedir(), ".oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js");
const N = Number(process.env.TURN_N ?? "5");
const TIMEOUT_MS = Number(process.env.TURN_TIMEOUT_MS ?? "30000");
if (!existsSync(oirBin)) {
	console.error(`COMPARE_FAIL OIR_BIN not found: ${oirBin} (build release first, or set OIR_BIN)`);
	process.exit(1);
}
if (!existsSync(piBin)) {
	console.error(`COMPARE_FAIL PI_BIN not found: ${piBin} (unpack PI with npm pack, or set PI_BIN)`);
	process.exit(1);
}
// PI's bundled .js CLI runs under node (node >= 22.19); bun crashes on it.
// An executable PI_BIN is spawned directly, same rule as pi-turn.ts.
const piCmd = piBin.endsWith(".js") ? ["node", piBin] : [piBin];

function sseText(text: string): string {
	const chunks = [
		{ id: "cb", model: "m", choices: [{ delta: { content: text }, finish_reason: null }], usage: null },
		{ id: "cb", model: "m", choices: [{ delta: {}, finish_reason: "stop" }], usage: null },
		{ id: "cb", model: "m", choices: [], usage: { prompt_tokens: 3, completion_tokens: 2 } },
	];
	return chunks.map((c) => `data: ${JSON.stringify(c)}\n\n`).join("") + "data: [DONE]\n\n";
}
function sseToolCall(id: string, name: string, args: object): string {
	const argsS = JSON.stringify(args);
	const cut = Math.floor(argsS.length / 2);
	const chunks = [
		{ id: "cb", model: "m", choices: [{ delta: { tool_calls: [{ index: 0, id, type: "function", function: { name, arguments: argsS.slice(0, cut) } }] }, finish_reason: null }], usage: null },
		{ id: "cb", model: "m", choices: [{ delta: { tool_calls: [{ index: 0, function: { arguments: argsS.slice(cut) } }] }, finish_reason: null }], usage: null },
		{ id: "cb", model: "m", choices: [{ delta: {}, finish_reason: "tool_calls" }], usage: null },
		{ id: "cb", model: "m", choices: [], usage: { prompt_tokens: 3, completion_tokens: 2 } },
	];
	return chunks.map((c) => `data: ${JSON.stringify(c)}\n\n`).join("") + "data: [DONE]\n\n";
}

type Handler = (n: number) => string;
let handler: Handler = () => sseText("done");
let requests = 0;
// Arrival timestamps (performance.now) of provider requests for the CURRENT
// timed run; reset before each timed run. Setup turns also hit the mock.
let reqTimes: number[] = [];
const server = Bun.serve({
	hostname: "127.0.0.1",
	port: 0,
	async fetch(req) {
		await req.text().catch(() => "");
		requests++;
		reqTimes.push(performance.now());
		const body = handler(requests);
		return new Response(body, { headers: { "content-type": "text/event-stream" } });
	},
});
const baseUrl = `http://127.0.0.1:${server.port}/v1`;

type Tree = { dir: string; work: string; cfg?: string };
async function makeOirTree(): Promise<Tree> {
	const dir = await mkdtemp(join(tmpdir(), "oir-219-cmp-oir-"));
	const cfg = join(dir, "cfg"), work = join(dir, "work");
	await mkdir(cfg, { recursive: true });
	await mkdir(work, { recursive: true });
	await writeFile(join(work, "hello.txt"), "hi\n");
	const config = {
		model: "m",
		providers: { p: { api: "openai-compatible", base_url: baseUrl, api_key: "k" } },
		models: { m: { provider: "p" } },
	};
	await writeFile(join(cfg, "config.json"), JSON.stringify(config));
	return { dir, cfg, work };
}
async function makePiTree(): Promise<Tree> {
	const dir = await mkdtemp(join(tmpdir(), "oir-219-cmp-pi-"));
	const agent = join(dir, ".pi", "agent"), work = join(dir, "work");
	await mkdir(agent, { recursive: true });
	await mkdir(work, { recursive: true });
	await writeFile(join(work, "hello.txt"), "hi\n");
	const models = {
		providers: {
			mock: { baseUrl, api: "openai-completions", apiKey: "k", models: [{ id: "m" }] },
		},
	};
	await writeFile(join(agent, "models.json"), JSON.stringify(models));
	return { dir, work };
}

type Side = "oir" | "pi";
interface Spec {
	side: Side;
	makeTree: () => Promise<Tree>;
	argv: (prompt: string, extra: string[]) => string[];
	env: (tree: Tree) => Record<string, string>;
	daemonCleanup: boolean;
	versionArgv: string[];
}
const specs: Record<Side, Spec> = {
	oir: {
		side: "oir",
		makeTree: makeOirTree,
		argv: (prompt, extra) => [oirBin, "-p", prompt, "--output-format", "json", ...extra],
		env: (tree) => ({ ...process.env, HOME: tree.dir, OIR_CONFIG_DIR: tree.cfg!, COLUMNS: "80" }),
		daemonCleanup: true,
		versionArgv: [oirBin, "--version"],
	},
	pi: {
		side: "pi",
		makeTree: makePiTree,
		argv: (prompt, extra) => [...piCmd, "-p", prompt, "--model", "mock/m", ...extra],
		env: (tree) => ({ ...process.env, HOME: tree.dir, PI_OFFLINE: "1", COLUMNS: "80" }),
		daemonCleanup: false,
		versionArgv: [...piCmd, "--version"],
	},
};

async function spawnTimed(argv: string[], env: Record<string, string>, cwd: string) {
	const t0 = performance.now();
	const proc = Bun.spawn(argv, { cwd, env, stdin: "ignore", stdout: "pipe", stderr: "pipe" });
	const timer = setTimeout(() => { try { proc.kill(); } catch { /* already exited */ } }, TIMEOUT_MS);
	const [code, stdout, stderr] = await Promise.all([
		proc.exited,
		new Response(proc.stdout).text(),
		new Response(proc.stderr).text(),
	]);
	const tExit = performance.now();
	clearTimeout(timer);
	return { code, stdout, stderr, t0, tExit, ms: tExit - t0 };
}

// A one-shot oir run may leave a daemon for this HOME behind; stop it (untimed,
// after the timed run returned) so no oir __daemon processes leak out.
async function cleanupDaemon(tree: Tree) {
	try {
		const proc = Bun.spawn([oirBin, "serve", "stop"], {
			cwd: tree.work,
			env: { ...process.env, HOME: tree.dir, OIR_CONFIG_DIR: tree.cfg! },
			stdin: "ignore", stdout: "pipe", stderr: "pipe",
		});
		const timer = setTimeout(() => { try { proc.kill(); } catch { /* already exited */ } }, 5000);
		await Promise.all([proc.exited, new Response(proc.stdout).text(), new Response(proc.stderr).text()]);
		clearTimeout(timer);
	} catch { /* daemon may not be running; best effort */ }
}

interface Scenario {
	name: string;
	handler: Handler;
	setupPrompts: string[];
	prompt: string;
	extraFor: Record<Side, string[]>;
	expectRequests: number;
}
const setupPrompts = Array.from({ length: 15 }, (_, i) => `setup turn ${i + 1} ${"p".repeat(200)}`);
const scenarios: Scenario[] = [
	{
		name: "text",
		handler: () => sseText("done"),
		setupPrompts: [],
		prompt: "hi",
		extraFor: { oir: [], pi: ["--no-session"] },
		expectRequests: 1,
	},
	{
		name: "tool",
		handler: (n) => n <= 2 ? sseToolCall(`call_${n}`, "read", { path: "hello.txt" }) : sseText("done"),
		setupPrompts: [],
		prompt: "read hello twice",
		extraFor: { oir: [], pi: ["--no-session"] },
		expectRequests: 3,
	},
	{
		name: "long_history",
		handler: (n) => sseText(`reply-${n} ${"h".repeat(400)}`),
		setupPrompts,
		prompt: "final question",
		extraFor: { oir: ["-s", "turnbench"], pi: ["--session-id", "turnbench"] },
		expectRequests: 1,
	},
];

interface RepResult { ms: number; spawnToFirstMs: number; firstToExitMs: number }

async function runRep(spec: Spec, sc: Scenario): Promise<RepResult> {
	const tree = await spec.makeTree();
	try {
		const extra = sc.extraFor[spec.side];
		for (const p of sc.setupPrompts) {
			requests = 0;
			reqTimes = [];
			const r = await spawnTimed(spec.argv(p, extra), spec.env(tree), tree.work);
			if (r.code !== 0) throw new Error(`${spec.side}/${sc.name} setup exit=${r.code}\nstdout:${r.stdout.slice(0, 300)}\nstderr:${r.stderr.slice(0, 300)}`);
		}
		requests = 0;
		reqTimes = [];
		const r = await spawnTimed(spec.argv(sc.prompt, extra), spec.env(tree), tree.work);
		if (r.code !== 0) {
			throw new Error(`${spec.side}/${sc.name} exit=${r.code} prompt=${JSON.stringify(sc.prompt.slice(0, 40))}\nstdout:${r.stdout.slice(0, 500)}\nstderr:${r.stderr.slice(0, 500)}`);
		}
		if (requests !== sc.expectRequests) {
			throw new Error(`${spec.side}/${sc.name}: provider requests=${requests}, expected ${sc.expectRequests}`);
		}
		const first = reqTimes[0];
		if (first === undefined) throw new Error(`${spec.side}/${sc.name}: no provider request recorded`);
		return {
			ms: r.ms,
			spawnToFirstMs: first - r.t0,
			firstToExitMs: r.tExit - first,
		};
	} finally {
		if (spec.daemonCleanup) await cleanupDaemon(tree);
		await rm(tree.dir, { recursive: true, force: true });
	}
}

async function versionWall(spec: Spec): Promise<number> {
	const times: number[] = [];
	for (let i = 0; i < 3; i++) {
		const r = await spawnTimed(spec.versionArgv, { ...process.env, HOME: tmpdir(), COLUMNS: "80" }, tmpdir());
		if (r.code !== 0) console.error(`WARN ${spec.side} --version exit=${r.code}: ${r.stderr.slice(0, 120)}`);
		times.push(r.ms);
	}
	return median(times);
}

function median(xs: number[]): number {
	if (xs.length === 0) return 0;
	const s = [...xs].sort((a, b) => a - b);
	const m = Math.floor(s.length / 2);
	return s.length % 2 ? (s[m] ?? 0) : ((s[m - 1] ?? 0) + (s[m] ?? 0)) / 2;
}
const f2 = (x: number) => x.toFixed(2);

try {
	if (N < 1) throw new Error(`TURN_N must be >= 1, got ${N}`);
	const versionWallMs: Record<Side, number> = {
		oir: await versionWall(specs.oir),
		pi: await versionWall(specs.pi),
	};
	console.error(`COMPARE_ENV TURN_N=${N} TURN_TIMEOUT_MS=${TIMEOUT_MS} version_wall_ms oir=${f2(versionWallMs.oir)} pi=${f2(versionWallMs.pi)}`);
	for (const sc of scenarios) {
		handler = sc.handler;
		// One excluded warmup rep per binary x scenario.
		await runRep(specs.oir, sc);
		await runRep(specs.pi, sc);
		const reps: Record<Side, RepResult[]> = { oir: [], pi: [] };
		for (let i = 0; i < N; i++) {
			// ABBA alternation: even rep oir->pi, odd rep pi->oir.
			const order: Side[] = i % 2 === 0 ? ["oir", "pi"] : ["pi", "oir"];
			for (const side of order) reps[side].push(await runRep(specs[side], sc));
		}
		const oirMs = reps.oir.map((r) => r.ms);
		const piMs = reps.pi.map((r) => r.ms);
		const oirMed = median(oirMs);
		const piMed = median(piMs);
		console.log(`RUNS binary=oir scenario=${sc.name} n=${N} runs_ms=${oirMs.map(f2).join(",")}`);
		console.log(`RUNS binary=pi scenario=${sc.name} n=${N} runs_ms=${piMs.map(f2).join(",")}`);
		console.log(
			`COMPARE scenario=${sc.name} oir_median_ms=${f2(oirMed)} pi_median_ms=${f2(piMed)} ratio=${(oirMed / piMed).toFixed(3)} winner=${oirMed <= piMed ? "oir" : "pi"} n=${N}`,
		);
		for (const side of ["oir", "pi"] as const) {
			const rs = reps[side];
			console.log(
				`SEGMENT binary=${side} scenario=${sc.name} spawn_to_first_req_ms=${f2(median(rs.map((r) => r.spawnToFirstMs)))} first_req_to_exit_ms=${f2(median(rs.map((r) => r.firstToExitMs)))} version_wall_ms=${f2(versionWallMs[side])}`,
			);
		}
	}
	console.log(`COMPARE_DONE oir_bin=${oirBin} pi_bin=${piBin} pi_runner=${piCmd.length > 1 ? piCmd[0] : "direct"} n=${N}`);
} finally {
	server.stop(true);
}