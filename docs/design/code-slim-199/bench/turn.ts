// turn.ts — end-to-end mock-SSE turn latency (code-slim-199 baseline bench).
// Run after a release build exists:
//   OIR_BIN=/tmp/oir-target/release/oir bun docs/design/code-slim-199/bench/turn.ts
// Binary resolution order: env OIR_BIN > $CARGO_TARGET_DIR/release/oir >
//   <repo root>/target/release/oir.
// Env: TURN_N = timed reps per scenario (default 5, the official baseline口径
//   also used by scripts/score.sh; raise it for tighter medians);
//   TURN_TIMEOUT_MS default 30000.
//
// 口径: every rep spawns the real release binary one-shot
// (`oir -p <prompt> --output-format json`) against a local mock SSE provider
// (completions wire, "openai-compatible") with a fresh temporary HOME +
// OIR_CONFIG_DIR + work dir. The timer covers spawn -> process exit, i.e.
// process start + config load + session open + turn + exit, NOT a pure
// in-process turn. One warm-up rep per scenario runs first and is excluded.
// Scenarios:
//   text          1 model call, replies with plain text.
//   tool          3 model calls: read tool call, read tool call, final text
//                 (multi-step tool turn; asserts 3 provider requests).
//   long_history  15 completed setup turns in ONE session (`-s turnbench`,
//                 same temp tree), each prompt padded and each reply padded,
//                 then one timed final turn in that same session. Setup
//                 turns are untimed; the timed turn is the 16th turn.
//                 Caveat: setup turns may leave a daemon running for that
//                 temporary HOME, so the timed long-history turn can hit a
//                 warm-daemon path that text/tool (fresh HOME per rep) do not.
//                 The daemon is stopped (serve stop, untimed) before each
//                 temporary tree is deleted, so no daemon processes leak.
// This complements (does not replace) the #[ignore] cargo probes in the repo,
// which measure in-process micro-costs.
//
// Note: numbers are only comparable within the same host/load conditions.
// See README.md in this directory for run/env, portability and baselines.
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "../../../..");
const targetDir = process.env.CARGO_TARGET_DIR;
const bin = process.env.OIR_BIN ?? (targetDir ? join(targetDir, "release/oir") : join(root, "target/release/oir"));
const N = Number(process.env.TURN_N ?? "5");
const TIMEOUT_MS = Number(process.env.TURN_TIMEOUT_MS ?? "30000");
if (!existsSync(bin)) {
	console.error(`TURN_FAIL binary not found: ${bin} (build release first, or set OIR_BIN)`);
	process.exit(1);
}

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
const server = Bun.serve({
	hostname: "127.0.0.1",
	port: 0,
	async fetch(req) {
		await req.text().catch(() => "");
		requests++;
		const body = handler(requests);
		return new Response(body, { headers: { "content-type": "text/event-stream" } });
	},
});
const baseUrl = `http://127.0.0.1:${server.port}/v1`;

async function makeTree() {
	const dir = await mkdtemp(join(tmpdir(), "oir-199-turn-"));
	const cfg = join(dir, "cfg"), work = join(dir, "work");
	await mkdir(cfg, { recursive: true }); await mkdir(work, { recursive: true });
	await writeFile(join(work, "hello.txt"), "hi\n");
	const config = {
		model: "m",
		providers: { p: { api: "openai-compatible", base_url: baseUrl, api_key: "k" } },
		models: { m: { provider: "p" } },
	};
	await writeFile(join(cfg, "config.json"), JSON.stringify(config));
	return { dir, cfg, work };
}
type Tree = Awaited<ReturnType<typeof makeTree>>;

async function runOnce(tree: Tree, prompt: string, extra: string[] = []) {
	const t0 = performance.now();
	const proc = Bun.spawn([bin, "-p", prompt, "--output-format", "json", ...extra], {
		cwd: tree.work,
		env: { ...process.env, HOME: tree.dir, OIR_CONFIG_DIR: tree.cfg, COLUMNS: "80" },
		stdin: "ignore", stdout: "pipe", stderr: "pipe",
	});
	const timer = setTimeout(() => { try { proc.kill(); } catch { /* already exited */ } }, TIMEOUT_MS);
	const [code, stdout, stderr] = await Promise.all([
		proc.exited,
		new Response(proc.stdout).text(),
		new Response(proc.stderr).text(),
	]);
	clearTimeout(timer);
	const ms = performance.now() - t0;
	if (code !== 0) throw new Error(`oir exit=${code} prompt=${JSON.stringify(prompt.slice(0, 40))}\nstdout:${stdout.slice(0, 500)}\nstderr:${stderr.slice(0, 500)}`);
	const lastJson = stdout.split("\n").filter((l) => l.trim().startsWith("{")).pop();
	return { ms, stdout, lastJson: lastJson ? JSON.parse(lastJson) : null };
}

// A one-shot run may leave a daemon for this HOME behind; stop it (untimed,
// after the timed run has returned) so no oir __daemon processes leak out.
async function cleanupDaemon(tree: Tree) {
	try {
		const proc = Bun.spawn([bin, "serve", "stop"], {
			cwd: tree.work,
			env: { ...process.env, HOME: tree.dir, OIR_CONFIG_DIR: tree.cfg },
			stdin: "ignore", stdout: "pipe", stderr: "pipe",
		});
		const timer = setTimeout(() => { try { proc.kill(); } catch { /* already exited */ } }, 5000);
		await Promise.all([proc.exited, new Response(proc.stdout).text(), new Response(proc.stderr).text()]);
		clearTimeout(timer);
	} catch { /* daemon may not be running; best effort */ }
}

function median(xs: number[]): number {
	const s = [...xs].sort((a, b) => a - b);
	const m = Math.floor(s.length / 2);
	return s.length % 2 ? (s[m] ?? 0) : ((s[m - 1] ?? 0) + (s[m] ?? 0)) / 2;
}

interface Plan { prompt: string; extra: string[]; expectRequests: number }
async function scenario(name: string, sessionExtra: string[], setupPrompts: string[], plan: Plan) {
	const run = async () => {
		const tree = await makeTree();
		try {
			for (const p of setupPrompts) { requests = 0; await runOnce(tree, p, sessionExtra); }
			requests = 0;
			const r = await runOnce(tree, plan.prompt, [...sessionExtra, ...plan.extra]);
			if (requests !== plan.expectRequests) throw new Error(`${name}: provider requests=${requests}, expected ${plan.expectRequests}`);
			return r;
		} finally { await cleanupDaemon(tree); await rm(tree.dir, { recursive: true, force: true }); }
	};
	await run(); // warm-up, excluded
	const times: number[] = [];
	for (let i = 0; i < N; i++) times.push((await run()).ms);
	console.log(`TURN scenario=${name} median_ms=${median(times).toFixed(2)} n=${N} runs_ms=${times.map((x) => x.toFixed(2)).join(",")}`);
}

try {
	handler = () => sseText("done");
	await scenario("text", [], [], { prompt: "hi", extra: [], expectRequests: 1 });
	handler = (n) => n <= 2 ? sseToolCall(`call_${n}`, "read", { path: "hello.txt" }) : sseText("done");
	await scenario("tool", [], [], { prompt: "read hello twice", extra: [], expectRequests: 3 });
	handler = (n) => sseText(`reply-${n} ${"h".repeat(400)}`);
	const setupPrompts = Array.from({ length: 15 }, (_, i) => `setup turn ${i + 1} ${"p".repeat(200)}`);
	await scenario("long_history", ["-s", "turnbench"], setupPrompts, { prompt: "final question", extra: [], expectRequests: 1 });
	console.log(`TURN_DONE binary=release/oir n=${N}`);
} finally {
	server.stop(true);
}
