// pi-turn.ts — PI (@earendil-works/pi-coding-agent) adapter of the
// code-slim-199 turn bench (same mock-SSE test set: text / tool / long_history).
// Run after PI is unpacked (npm pack, NOT global install):
//   PI_BIN=<deps>/pi-1.6.0/package/dist/bundle/cli.js bun docs/design/oir-219/bench/pi-turn.ts
// PI_BIN resolution order: env PI_BIN > $HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js.
// PI_BIN ending in .js is executed with node (node >= 22.19 is mandatory:
// running the bundled CLI under bun crashes); an executable PI_BIN is spawned
// directly. Env: TURN_N = timed reps per scenario (default 5, plus one
// excluded warm-up rep per scenario), TURN_TIMEOUT_MS default 30000.
//
// 口径 (see docs/design/oir-219/pi-discovery.md): every rep spawns a fresh
// cold PI process one-shot (`node <cli.js> -p <prompt> --model mock/m ...`)
// against a local mock SSE completions provider with a fresh temporary HOME
// and work dir. The timer covers spawn -> process exit (process start + config
// load + session load + turn + exit). PI has NO daemon, so long_history loads
// the session file from disk in a cold process on every turn.
// Scenarios:
//   text          1 model call, plain-text reply (--no-session).
//   tool          3 model calls: read tool call, read tool call, final text
//                 (--no-session; asserts 3 provider requests).
//   long_history  15 completed setup turns in ONE session (--session-id
//                 turnbench, same temp tree), each prompt padded and each
//                 reply padded, then one timed final turn in that same session
//                 (the 16th turn). Setup turns are untimed.
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { basename, join } from "node:path";

const defaultBin = join(homedir(), ".oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js");
const bin = process.env.PI_BIN ?? defaultBin;
const N = Number(process.env.TURN_N ?? "5");
const TIMEOUT_MS = Number(process.env.TURN_TIMEOUT_MS ?? "30000");
if (!existsSync(bin)) {
	console.error(`TURN_FAIL PI_BIN not found: ${bin} (npm pack @earendil-works/pi-coding-agent@1.6.0, or set PI_BIN)`);
	process.exit(1);
}
// A .js entry is run through node (node >= 22.19); bun crashes on PI's bundle.
const useNode = bin.endsWith(".js");
const cmd = useNode ? ["node", bin] : [bin];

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
	const dir = await mkdtemp(join(tmpdir(), "oir-219-pi-turn-"));
	const agent = join(dir, ".pi", "agent"), work = join(dir, "work");
	await mkdir(agent, { recursive: true });
	await mkdir(work, { recursive: true });
	await writeFile(join(work, "hello.txt"), "hi\n");
	// PI models.json: provider "mock" speaking openai-completions to the mock SSE server.
	const models = {
		providers: {
			mock: {
				baseUrl,
				api: "openai-completions",
				apiKey: "k",
				models: [{ id: "m" }],
			},
		},
	};
	await writeFile(join(agent, "models.json"), JSON.stringify(models));
	return { dir, agent, work };
}
type Tree = Awaited<ReturnType<typeof makeTree>>;

async function runOnce(tree: Tree, prompt: string, extra: string[] = []) {
	const t0 = performance.now();
	const proc = Bun.spawn([...cmd, "-p", prompt, "--model", "mock/m", ...extra], {
		cwd: tree.work,
		env: { ...process.env, HOME: tree.dir, PI_OFFLINE: "1", COLUMNS: "80" },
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
	if (code !== 0) throw new Error(`pi exit=${code} prompt=${JSON.stringify(prompt.slice(0, 40))}\nstdout:${stdout.slice(0, 500)}\nstderr:${stderr.slice(0, 500)}`);
	return { ms, stdout };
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
		} finally { await rm(tree.dir, { recursive: true, force: true }); }
	};
	await run(); // warm-up, excluded
	const times: number[] = [];
	for (let i = 0; i < N; i++) times.push((await run()).ms);
	console.log(`TURN scenario=${name} median_ms=${median(times).toFixed(2)} n=${N} runs_ms=${times.map((x) => x.toFixed(2)).join(",")}`);
}

try {
	handler = () => sseText("done");
	await scenario("text", ["--no-session"], [], { prompt: "hi", extra: [], expectRequests: 1 });
	handler = (n) => n <= 2 ? sseToolCall(`call_${n}`, "read", { path: "hello.txt" }) : sseText("done");
	await scenario("tool", ["--no-session"], [], { prompt: "read hello twice", extra: [], expectRequests: 3 });
	handler = (n) => sseText(`reply-${n} ${"h".repeat(400)}`);
	const setupPrompts = Array.from({ length: 15 }, (_, i) => `setup turn ${i + 1} ${"p".repeat(200)}`);
	await scenario("long_history", ["--session-id", "turnbench"], setupPrompts, { prompt: "final question", extra: [], expectRequests: 1 });
	console.log(`TURN_DONE binary=${basename(bin)} run_with=${useNode ? "node" : "direct"} n=${N}`);
} finally {
	server.stop(true);
}
