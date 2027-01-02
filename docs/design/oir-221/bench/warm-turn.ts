// warm-turn.ts — OIR-221 warm-session benchmark: oir warm daemon vs PI 1.6.0
// persistent rpc process, SAME scripted 16-turn dialogue on BOTH sides.
//
// Run (fresh release oir binary built with the 219 flags):
//   OIR_BIN=/tmp/oir-221-target-<mount>/release/oir \
//   PI_BIN=$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js \
//   RUN=1 RUN_ORDER=oir-pi OUT_JSONL=docs/design/oir-221/raw/run1.jsonl \
//   bun docs/design/oir-221/bench/warm-turn.ts
//
// 口径 (full rule also in bench/README.md):
// - ONE Bun.serve mock SSE provider (openai-completions wire identical to
//   219 bench/pi-turn.ts / compare.ts: content/tool_calls deltas split across
//   2 chunks, finish_reason stop|tool_calls, usage-only chunk choices:[],
//   data:[DONE]).
// - 16-turn scripted dialogue (TURNS = 16), identical prompt text per turn for
//   both sides. Odd turns (1,3,...,15) = text turn (1 provider request ->
//   sseText final reply); even turns (2,4,...,16) = tool turn (provider
//   request #1 -> sseToolCall("read",{path:"big.txt"}), #2 -> sseText final
//   reply). Work dir holds big.txt of exactly 131072 bytes (128 KiB) as a real
//   file. req_count per turn is asserted (1 text / 2 tool; 24 total per side)
//   and the run aborts on mismatch.
// - Both sides start ALREADY WARM (warm-start is untimed and recorded
//   separately in the WARM_START summary lines):
//   * oir: pre-start the per-config-dir daemon with 'oir serve start'
//     (untimed), then run 16 turns, each a FRESH CLI client process
//     'oir -p <prompt> --output-format json -s <session-id>' against that
//     pre-started daemon and the same session id. t0 = just before CLI spawn,
//     t1 = CLI process exit (wall_ms = t1 - t0); the daemon pid is captured
//     before/after and asserted unchanged (DAEMON_PROOF line).
//   * PI: start ONE persistent 'node cli.js --mode rpc --model mock/m
//     --session-id <id>' process (PI_OFFLINE=1, temp HOME); untimed warm-start
//     = spawn -> first get_state response; then 16 prompt commands over
//     stdin, reading stdout JSON lines until the turn's agent_settled event
//     (which follows agent_end). t0 = just before the stdin prompt line
//     write, t1 = agent_settled received (wall_ms = t1 - t0).
//   Session creation happens on turn 1 for both sides (warm-start excludes
//   only process/daemon start, not session creation).
// - ttft_ms = prompt issue (t0) -> mock server timestamp when it writes the
//   FIRST delta chunk of the turn's first provider request (content OR
//   tool_calls; a tool turn's first delta is its tool_calls chunk). The mock
//   is zero latency, so this measures the pre-model path. Enforced
//   ttft_ms <= wall_ms.
// - Request body segmentation (per request, raw body parsed as JSON, all byte
//   lengths are UTF-8 byte length):
//     req_bytes_total   = byte length of the raw request body
//     req_bytes_tools   = bytes of JSON.stringify(body.tools) (0 if absent)
//     req_bytes_system  = bytes of JSON.stringify(messages[0]) when
//                         messages[0].role is "system" or "developer", else 0
//     req_bytes_history = bytes of JSON.stringify(remaining messages)
//     req_bytes_envelope= total - system - tools - history (model, stream,
//                         stream_options, etc. remainder, >= 0)
//   Per-turn aggregation over ALL provider requests in the turn (1 for text,
//   2 for tool): req_count, req_bytes_total, req_bytes_system,
//   req_bytes_tools, req_bytes_history, req_bytes_envelope are ALL SUMMED
//   over the turn's requests (a true partition: sum of the four segments
//   equals req_bytes_total exactly, no plug; carried context is billed once
//   per request, which is the correct multi-turn token accounting).
//   req_bytes_last_total = raw body byte length of the turn's LAST provider
//   request (context size at the end of the turn; text turn = its only
//   request) — this is the field that grows monotonically across turns 1..16.
// - completion_bytes = UTF-8 bytes of the completion payload the mock
//   actually emits for that turn (summed over its requests): text delta
//   content strings + tool_calls id/name/arguments strings (NOT SSE framing).
//   Replies are fixed, so completion bytes are identical on both sides.
// - Token estimate rule (same on both sides): est_prompt_tokens =
//   ceil(req_bytes_total / 4), est_completion_tokens = ceil(completion_bytes /
//   4), est_total_tokens = est_prompt_tokens + est_completion_tokens;
//   cumulative_prompt_tokens / cumulative_total_tokens are running sums over
//   turns 1..16.
// - Order/ABBA: RUN (1|2 or run1|run2) is the run label recorded in every
//   JSONL record and must match the OUT_JSONL filename run<N>.jsonl;
//   RUN_ORDER=oir-pi|pi-oir picks which side runs first (run 1 = oir-pi, run 2
//   = pi-oir). Fresh temp HOME + config + work per side per run; the oir
//   daemon is stopped ('oir serve stop', untimed) and the PI process is
//   killed at the end of each side; temp trees are removed.
// - Output: per-turn JSONL records written to OUT_JSONL (file truncated at
//   start), plus machine-readable ENV_ID / WARM_START / REQ_SHAPE / TURN /
//   MEDIAN / TOTAL / DONE lines. Per-turn load = 1-min /proc/loadavg captured
//   when the turn record is built (formal runs require load < 20).
// Env: OIR_BIN, PI_BIN, RUN (default 1), RUN_ORDER (default oir-pi),
//   OUT_JSONL (default ./run<N>.jsonl), TURN_TIMEOUT_MS (default 30000),
//   DEBUG_PI (optional: dump PI rpc event types to stderr).
import { appendFileSync, readFileSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { basename, join } from "node:path";

const TURNS = 16;
const BIG_BYTES = 131072;
const SESSION_ID = "warmbench";
const oirBin = process.env.OIR_BIN ?? join(process.env.CARGO_TARGET_DIR ?? "target", "release/oir");
const piBin = process.env.PI_BIN ?? join(homedir(), ".oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js");
const RUN_ORDER = process.env.RUN_ORDER ?? "oir-pi";
const TIMEOUT_MS = Number(process.env.TURN_TIMEOUT_MS ?? "30000");
const DEBUG_PI = process.env.DEBUG_PI === "1";
const piCmd = piBin.endsWith(".js") ? ["node", piBin] : [piBin];

function die(msg: string): never {
	console.error(`WARM_FAIL ${msg}`);
	process.exit(1);
}
function fail(msg: string): never {
	throw new Error(msg);
}
for (const [name, p] of [["OIR_BIN", oirBin], ["PI_BIN", piBin]] as const) {
	try { readFileSync(p); } catch { die(`${name} not found: ${p}`); }
}
if (RUN_ORDER !== "oir-pi" && RUN_ORDER !== "pi-oir") die(`RUN_ORDER must be oir-pi|pi-oir, got ${RUN_ORDER}`);
// run label: "run<N>" matching OUT_JSONL basename run<N>.jsonl
const rawRunEnv = process.env.RUN ?? "";
let RUN = rawRunEnv === "" ? "" : (/^\d+$/.test(rawRunEnv) ? `run${rawRunEnv}` : rawRunEnv);
const OUT_JSONL = process.env.OUT_JSONL ?? join(process.cwd(), `${RUN || "run1"}.jsonl`);
if (RUN === "") {
	const m = /^(run\d+)\.jsonl$/.exec(basename(OUT_JSONL));
	RUN = m ? m[1]! : "run1";
}
if (!/^run\d+$/.test(RUN)) die(`RUN must normalize to run<N>, got "${RUN}" (env RUN=${rawRunEnv})`);
{
	const m = /^(run\d+)\.jsonl$/.exec(basename(OUT_JSONL));
	if (m && m[1] !== RUN) die(`RUN=${RUN} does not match OUT_JSONL basename ${basename(OUT_JSONL)}`);
}

const ceil4 = (bytes: number) => Math.ceil(bytes / 4);
const bytesOf = (v: unknown) => Buffer.byteLength(JSON.stringify(v));
const sha256 = (data: string | Uint8Array) => createHash("sha256").update(data).digest("hex");
const enc = new TextEncoder();

// ---- mock SSE wire (identical to 219 bench/pi-turn.ts and compare.ts) ----
function sseChunksText(text: string): { chunks: string[]; payloadBytes: number } {
	const chunks = [
		{ id: "cb", model: "m", choices: [{ delta: { content: text }, finish_reason: null }], usage: null },
		{ id: "cb", model: "m", choices: [{ delta: {}, finish_reason: "stop" }], usage: null },
		{ id: "cb", model: "m", choices: [], usage: { prompt_tokens: 3, completion_tokens: 2 } },
	];
	return {
		chunks: [...chunks.map((c) => `data: ${JSON.stringify(c)}\n\n`), "data: [DONE]\n\n"],
		payloadBytes: Buffer.byteLength(text),
	};
}
function sseChunksToolCall(id: string, name: string, args: object): { chunks: string[]; payloadBytes: number } {
	const argsS = JSON.stringify(args);
	const cut = Math.floor(argsS.length / 2);
	const chunks = [
		{ id: "cb", model: "m", choices: [{ delta: { tool_calls: [{ index: 0, id, type: "function", function: { name, arguments: argsS.slice(0, cut) } }] }, finish_reason: null }], usage: null },
		{ id: "cb", model: "m", choices: [{ delta: { tool_calls: [{ index: 0, function: { arguments: argsS.slice(cut) } }] }, finish_reason: null }], usage: null },
		{ id: "cb", model: "m", choices: [{ delta: {}, finish_reason: "tool_calls" }], usage: null },
		{ id: "cb", model: "m", choices: [], usage: { prompt_tokens: 3, completion_tokens: 2 } },
	];
	return {
		chunks: [...chunks.map((c) => `data: ${JSON.stringify(c)}\n\n`), "data: [DONE]\n\n"],
		payloadBytes: Buffer.byteLength(id) + Buffer.byteLength(name) + Buffer.byteLength(argsS),
	};
}

interface ReqRec {
	req_bytes_total: number; req_bytes_system: number; req_bytes_tools: number; req_bytes_history: number; req_bytes_envelope: number;
	completion_bytes: number; t_arrive: number; t_first_chunk: number; roles: string; tools_count: number;
}
interface TurnCtx { side: "oir" | "pi"; turn: number; kind: "text" | "tool"; reqs: ReqRec[]; }
let active: TurnCtx | null = null;

const server = Bun.serve({
	hostname: "127.0.0.1",
	port: 0,
	async fetch(req) {
		const raw = await req.text().catch(() => "");
		const tArrive = performance.now();
		const ctx = active;
		if (!ctx) return new Response("no active turn", { status: 500 });
		const nInTurn = ctx.reqs.length + 1;
		let body: any = null;
		try { body = JSON.parse(raw); } catch { /* treated as empty body */ }
		const messages: any[] = Array.isArray(body?.messages) ? body.messages : [];
		const firstIsSystem = messages.length > 0 && (messages[0]?.role === "system" || messages[0]?.role === "developer");
		const rest = firstIsSystem ? messages.slice(1) : messages;
		const total = Buffer.byteLength(raw);
		const sys = firstIsSystem ? bytesOf(messages[0]) : 0;
		const tools = body?.tools === undefined ? 0 : bytesOf(body.tools);
		const hist = bytesOf(rest);
		const rec: ReqRec = {
			req_bytes_total: total, req_bytes_system: sys, req_bytes_tools: tools, req_bytes_history: hist,
			req_bytes_envelope: total - sys - tools - hist,
			completion_bytes: 0, t_arrive: tArrive, t_first_chunk: 0,
			roles: messages.map((m: any) => String(m?.role)).join(","), tools_count: Array.isArray(body?.tools) ? body.tools.length : 0,
		};
		if (rec.req_bytes_envelope < 0) fail(`negative envelope ${rec.req_bytes_envelope} for ${ctx.side} turn ${ctx.turn}`);
		ctx.reqs.push(rec);
		let out: { chunks: string[]; payloadBytes: number };
		if (ctx.kind === "text") out = sseChunksText(`reply-t${ctx.turn} ${"r".repeat(64)}`);
		else if (nInTurn === 1) out = sseChunksToolCall(`call_t${ctx.turn}`, "read", { path: "big.txt" });
		else out = sseChunksText(`reply-t${ctx.turn} ${"r".repeat(64)}`);
		rec.completion_bytes = out.payloadBytes;
		const parts = out.chunks;
		const stream = new ReadableStream({
			start(controller) {
				// zero-latency mock: timestamp the write of the first delta chunk
				// (content for text requests, tool_calls for a tool turn's first request)
				rec.t_first_chunk = performance.now();
				controller.enqueue(enc.encode(parts[0]!));
				for (let i = 1; i < parts.length; i++) controller.enqueue(enc.encode(parts[i]!));
				controller.close();
			},
		});
		return new Response(stream, { headers: { "content-type": "text/event-stream" } });
	},
});
const baseUrl = `http://127.0.0.1:${server.port}/v1`;

// ---- scripted 16-turn dialogue (identical prompt text per turn both sides) ----
interface TurnSpec { turn: number; kind: "text" | "tool"; prompt: string; expectRequests: number; }
const TURN_SPECS: TurnSpec[] = Array.from({ length: TURNS }, (_, i) => {
	const turn = i + 1;
	const kind: "text" | "tool" = turn % 2 === 1 ? "text" : "tool";
	const prompt = kind === "text"
		? `turn ${turn}: say a short status line for the warm session bench`
		: `turn ${turn}: read big.txt and then report done`;
	return { turn, kind, prompt, expectRequests: kind === "text" ? 1 : 2 };
});
const PROMPT_SET_SHA256 = sha256(TURN_SPECS.map((t) => t.prompt).join("\n"));

function loadAvg1(): number {
	try { return Number(readFileSync("/proc/loadavg", "utf8").split(" ")[0]); } catch { return NaN; }
}
function median(xs: number[]): number {
	const s = [...xs].sort((a, b) => a - b);
	const m = Math.floor(s.length / 2);
	return s.length % 2 ? (s[m] ?? 0) : ((s[m - 1] ?? 0) + (s[m] ?? 0)) / 2;
}
// real 128 KiB file content (deterministic, line-structured)
const bigContent = Buffer.from(Array.from({ length: BIG_BYTES }, (_, i) => (i % 64 === 63 ? 10 : 97 + (i % 26))));
const BIG_SHA256 = sha256(bigContent);

// ---- temp trees ----
async function makeTree(side: "oir" | "pi") {
	const dir = await mkdtemp(join(tmpdir(), `oir-221-warm-${side}-`));
	const work = join(dir, "work");
	await mkdir(work, { recursive: true });
	await writeFile(join(work, "big.txt"), bigContent);
	if (side === "oir") {
		const cfg = join(dir, "cfg");
		await mkdir(cfg, { recursive: true });
		const config = {
			model: "m",
			providers: { p: { api: "openai-compatible", base_url: baseUrl, api_key: "k" } },
			models: { m: { provider: "p" } },
		};
		await writeFile(join(cfg, "config.json"), JSON.stringify(config));
		return { dir, cfg, work };
	}
	const agent = join(dir, ".pi", "agent");
	await mkdir(agent, { recursive: true });
	const models = { providers: { mock: { baseUrl, api: "openai-completions", apiKey: "k", models: [{ id: "m" }] } } };
	await writeFile(join(agent, "models.json"), JSON.stringify(models));
	return { dir, cfg: "", work };
}
type Tree = Awaited<ReturnType<typeof makeTree>>;

async function oirServe(tree: Tree, action: "start" | "stop" | "status"): Promise<{ ms: number; out: string }> {
	const t0 = performance.now();
	const proc = Bun.spawn([oirBin, "serve", action], {
		cwd: tree.work, env: { ...process.env, HOME: tree.dir, OIR_CONFIG_DIR: tree.cfg, COLUMNS: "80" }, stdin: "ignore", stdout: "pipe", stderr: "pipe",
	});
	const timer = setTimeout(() => { try { proc.kill(); } catch { /* gone */ } }, TIMEOUT_MS);
	const [code, out, err] = await Promise.all([proc.exited, new Response(proc.stdout).text(), new Response(proc.stderr).text()]);
	clearTimeout(timer);
	const ms = performance.now() - t0;
	if (code !== 0) fail(`oir serve ${action} exit=${code} out=${out.slice(0, 200)} err=${err.slice(0, 200)}`);
	return { ms, out: out.trim() };
}
function parsePid(text: string): string {
	const m = /pid=(\d+)/.exec(text);
	return m ? m[1]! : "";
}

interface JsonlRec {
	side: "oir" | "pi"; run: string; turn: number; kind: "text" | "tool"; wall_ms: number; ttft_ms: number;
	req_count: number; req_bytes_total: number; req_bytes_system: number; req_bytes_tools: number; req_bytes_history: number; req_bytes_envelope: number; req_bytes_last_total: number;
	completion_bytes: number; est_prompt_tokens: number; est_completion_tokens: number; est_total_tokens: number;
	cumulative_prompt_tokens: number; cumulative_total_tokens: number; load: number; ts: string;
}
const records: JsonlRec[] = [];
writeFileSync(OUT_JSONL, "");
const cumBySide: Record<"oir" | "pi", { p: number; t: number; lastTotal: number }> = { oir: { p: 0, t: 0, lastTotal: -1 }, pi: { p: 0, t: 0, lastTotal: -1 } };

function emitRecord(r: JsonlRec) {
	records.push(r);
	appendFileSync(OUT_JSONL, JSON.stringify(r) + "\n");
	console.log(`TURN side=${r.side} run=${r.run} turn=${r.turn} kind=${r.kind} wall_ms=${r.wall_ms.toFixed(2)} ttft_ms=${r.ttft_ms.toFixed(2)} req_count=${r.req_count} req_bytes_total=${r.req_bytes_total} req_bytes_system=${r.req_bytes_system} req_bytes_tools=${r.req_bytes_tools} req_bytes_history=${r.req_bytes_history} req_bytes_envelope=${r.req_bytes_envelope} req_bytes_last_total=${r.req_bytes_last_total} completion_bytes=${r.completion_bytes} est_total_tokens=${r.est_total_tokens} cumulative_prompt_tokens=${r.cumulative_prompt_tokens} cumulative_total_tokens=${r.cumulative_total_tokens} load=${r.load}`);
}

function buildRecord(side: "oir" | "pi", spec: TurnSpec, ctx: TurnCtx, tIssue: number, tEnd: number): JsonlRec {
	if (ctx.reqs.length !== spec.expectRequests) fail(`${side} turn ${spec.turn} (${spec.kind}): provider requests=${ctx.reqs.length}, expected ${spec.expectRequests}`);
	const sum = (f: (r: ReqRec) => number) => ctx.reqs.reduce((a, r) => a + f(r), 0);
	const req_bytes_total = sum((r) => r.req_bytes_total);
	const req_bytes_system = sum((r) => r.req_bytes_system);
	const req_bytes_tools = sum((r) => r.req_bytes_tools);
	const req_bytes_history = sum((r) => r.req_bytes_history);
	const req_bytes_envelope = sum((r) => r.req_bytes_envelope);
	const req_bytes_last_total = ctx.reqs[ctx.reqs.length - 1]!.req_bytes_total;
	const completion_bytes = sum((r) => r.completion_bytes);
	const firstChunk = ctx.reqs[0]!.t_first_chunk;
	const wall_ms = tEnd - tIssue;
	const ttft_ms = Math.max(0, firstChunk - tIssue);
	if (ttft_ms > wall_ms) fail(`${side} turn ${spec.turn}: ttft_ms=${ttft_ms} > wall_ms=${wall_ms}`);
	if (req_bytes_envelope < 0) fail(`${side} turn ${spec.turn}: env<0`);
	if (req_bytes_system + req_bytes_tools + req_bytes_history + req_bytes_envelope !== req_bytes_total) fail(`${side} turn ${spec.turn}: segments do not partition total`);
	const cum = cumBySide[side];
	if (req_bytes_last_total < cum.lastTotal) fail(`${side} turn ${spec.turn}: req_bytes_last_total decreased ${req_bytes_last_total} < ${cum.lastTotal}`);
	const est_prompt_tokens = ceil4(req_bytes_total);
	const est_completion_tokens = ceil4(completion_bytes);
	const est_total_tokens = est_prompt_tokens + est_completion_tokens;
	const r: JsonlRec = {
		side, run: RUN, turn: spec.turn, kind: spec.kind,
		wall_ms: Number(wall_ms.toFixed(3)), ttft_ms: Number(ttft_ms.toFixed(3)),
		req_count: ctx.reqs.length, req_bytes_total, req_bytes_system, req_bytes_tools, req_bytes_history, req_bytes_envelope, req_bytes_last_total,
		completion_bytes, est_prompt_tokens, est_completion_tokens, est_total_tokens,
		cumulative_prompt_tokens: cum.p + est_prompt_tokens,
		cumulative_total_tokens: cum.t + est_total_tokens,
		load: loadAvg1(), ts: new Date().toISOString(),
	};
	cum.p = r.cumulative_prompt_tokens;
	cum.t = r.cumulative_total_tokens;
	cum.lastTotal = req_bytes_last_total;
	for (let i = 0; i < ctx.reqs.length; i++) {
		const q = ctx.reqs[i]!;
		console.log(`REQ_SHAPE side=${side} turn=${spec.turn} req=${i + 1} bytes=${q.req_bytes_total} sys=${q.req_bytes_system} tools=${q.req_bytes_tools} hist=${q.req_bytes_history} env=${q.req_bytes_envelope} n_tools=${q.tools_count} roles=${q.roles}`);
	}
	return r;
}

async function runOirSide(tree: Tree) {
	const warm = await oirServe(tree, "start");
	const pidBefore = parsePid(warm.out);
	console.log(`WARM_START side=oir ms=${warm.ms.toFixed(2)} out="${warm.out}"`);
	try {
		for (const spec of TURN_SPECS) {
			const ctx: TurnCtx = { side: "oir", turn: spec.turn, kind: spec.kind, reqs: [] };
			active = ctx;
			const tIssue = performance.now();
			const proc = Bun.spawn([oirBin, "-p", spec.prompt, "--output-format", "json", "-s", SESSION_ID], {
				cwd: tree.work, env: { ...process.env, HOME: tree.dir, OIR_CONFIG_DIR: tree.cfg, COLUMNS: "80" }, stdin: "ignore", stdout: "pipe", stderr: "pipe",
			});
			const timer = setTimeout(() => { try { proc.kill(); } catch { /* gone */ } }, TIMEOUT_MS);
			const [code, out, err] = await Promise.all([proc.exited, new Response(proc.stdout).text(), new Response(proc.stderr).text()]);
			clearTimeout(timer);
			const tEnd = performance.now();
			active = null;
			if (code !== 0) fail(`oir turn ${spec.turn} exit=${code} out=${out.slice(0, 300)} err=${err.slice(0, 300)}`);
			const lastJson = out.split("\n").filter((l) => l.trim().startsWith("{")).pop();
			if (!lastJson) fail(`oir turn ${spec.turn}: no json result line, out=${out.slice(0, 300)}`);
			emitRecord(buildRecord("oir", spec, ctx, tIssue, tEnd));
		}
		// prove the per-turn CLI clients all used the SAME pre-started daemon
		const st = await oirServe(tree, "status");
		const pidAfter = parsePid(st.out);
		if (!pidBefore || pidBefore !== pidAfter) fail(`oir daemon pid changed: before=${pidBefore} after=${pidAfter} status=${st.out}`);
		console.log(`DAEMON_PROOF side=oir pid_before=${pidBefore} pid_after=${pidAfter} same=true status="${st.out}"`);
	} finally {
		active = null;
		try { const stop = await oirServe(tree, "stop"); console.log(`SERVE_STOP side=oir ms=${stop.ms.toFixed(2)} out="${stop.out}"`); } catch (e) { console.error("serve stop failed: " + e); }
	}
}

async function runPiSide(tree: Tree) {
	const tSpawn = performance.now();
	const proc = Bun.spawn([...piCmd, "--mode", "rpc", "--model", "mock/m", "--session-id", SESSION_ID], {
		cwd: tree.work, env: { ...process.env, HOME: tree.dir, PI_OFFLINE: "1", COLUMNS: "80" }, stdin: "pipe", stdout: "pipe", stderr: "pipe",
	});
	const lines: string[] = [];
	interface LineWaiter { resolve: (l: string) => void; reject: (e: Error) => void; timer: ReturnType<typeof setTimeout>; }
	const waiters: LineWaiter[] = [];
	let buf = "";
	const dec = new TextDecoder();
	const readerTask = (async () => {
		try {
			for await (const chunk of proc.stdout) {
				buf += dec.decode(chunk, { stream: true });
				let i;
				while ((i = buf.indexOf("\n")) >= 0) {
					const line = buf.slice(0, i);
					buf = buf.slice(i + 1);
					const w = waiters.shift();
					if (w) { clearTimeout(w.timer); w.resolve(line); } else lines.push(line);
				}
			}
		} catch { /* stream closed */ }
		for (const w of waiters.splice(0)) { clearTimeout(w.timer); w.reject(new Error("PI rpc stdout closed")); }
	})();
	const stderrP = new Response(proc.stderr).text();
	function nextLine(deadline: number, label: string): Promise<string> {
		if (lines.length > 0) return Promise.resolve(lines.shift()!);
		const remaining = deadline - performance.now();
		if (remaining <= 0) return Promise.reject(new Error(`timeout waiting for PI rpc line (${label})`));
		return new Promise<string>((resolve, reject) => {
			const entry: LineWaiter = {
				resolve, reject,
				timer: setTimeout(() => {
					const i = waiters.indexOf(entry);
					if (i >= 0) waiters.splice(i, 1);
					reject(new Error(`timeout waiting for PI rpc line (${label})`));
				}, remaining),
			};
			waiters.push(entry);
		});
	}
	const send = async (obj: any) => {
		proc.stdin.write(JSON.stringify(obj) + "\n");
		await proc.stdin.flush();
	};
	// untimed warm-start: send get_state and wait for its response line
	let warmDone = false;
	try {
		await send({ type: "get_state", id: "warm0" });
		const deadline = performance.now() + TIMEOUT_MS;
		while (true) {
			const l = await nextLine(deadline, "warm0");
			let o: any; try { o = JSON.parse(l); } catch { continue; }
			if (o.type === "response" && o.id === "warm0") {
				const warmMs = performance.now() - tSpawn;
				console.log(`WARM_START side=pi ms=${warmMs.toFixed(2)} sessionId=${o.data?.sessionId} model=${o.data?.model?.provider}/${o.data?.model?.id} pid=${proc.pid}`);
				warmDone = true;
				break;
			}
		}
	} catch (e) {
		if (!warmDone) { try { proc.kill(); } catch { /* gone */ } fail(`PI rpc warm-start failed: ${e} stderr=${(await stderrP).slice(0, 500)}`); }
	}
	try {
		for (const spec of TURN_SPECS) {
			const ctx: TurnCtx = { side: "pi", turn: spec.turn, kind: spec.kind, reqs: [] };
			active = ctx;
			const tIssue = performance.now();
			await send({ type: "prompt", id: `turn${spec.turn}`, message: spec.prompt });
			const deadline = tIssue + TIMEOUT_MS;
			const types: string[] = [];
			while (true) {
				const logStart = performance.now();
				const l = await nextLine(deadline, `turn${spec.turn}`);
				let o: any; try { o = JSON.parse(l); } catch { continue; }
				const tag = o.type + (o.type === "response" ? `:${o.command}:${o.success}` : "");
				if (DEBUG_PI) console.error(`PI_EVENT +${(performance.now() - logStart).toFixed(1)}ms ${tag}`);
				types.push(tag);
				if (o.type === "agent_settled") {
					const tEnd = performance.now();
					active = null;
					if (!types.includes("agent_end")) fail(`PI turn ${spec.turn}: agent_settled without agent_end, types=${types.join(",")}`);
					if (DEBUG_PI) console.error(`PI_TURN ${spec.turn} types=${types.join(",")}`);
					emitRecord(buildRecord("pi", spec, ctx, tIssue, tEnd));
					break;
				}
			}
		}
	} finally {
		active = null;
		try { proc.stdin.end(); } catch { /* closed */ }
		const killTimer = setTimeout(() => { try { proc.kill(); } catch { /* gone */ } }, 3000);
		await proc.exited.catch(() => {});
		clearTimeout(killTimer);
		try { proc.kill(); } catch { /* gone */ }
		await readerTask.catch(() => {});
		console.log("PI_STDERR=" + JSON.stringify((await stderrP).slice(0, 500)));
	}
}

function summarize(side: "oir" | "pi") {
	const rs = records.filter((r) => r.side === side);
	for (const kind of ["text", "tool", "all"] as const) {
		const sel = kind === "all" ? rs : rs.filter((r) => r.kind === kind);
		if (sel.length === 0) continue;
		console.log(`MEDIAN side=${side} kind=${kind} n=${sel.length} wall_ms=${median(sel.map((r) => r.wall_ms)).toFixed(2)} ttft_ms=${median(sel.map((r) => r.ttft_ms)).toFixed(2)} req_bytes_total=${median(sel.map((r) => r.req_bytes_total)).toFixed(0)} est_total_tokens=${median(sel.map((r) => r.est_total_tokens)).toFixed(0)}`);
	}
	const marginal = rs.filter((r) => r.turn >= 2);
	console.log(`MEDIAN side=${side} kind=marginal_turn2..16 n=${marginal.length} wall_ms=${median(marginal.map((r) => r.wall_ms)).toFixed(2)} ttft_ms=${median(marginal.map((r) => r.ttft_ms)).toFixed(2)}`);
	const last = rs[rs.length - 1];
	console.log(`TOTAL side=${side} total_wall_ms=${rs.reduce((a, r) => a + r.wall_ms, 0).toFixed(2)} ttft_sum_ms=${rs.reduce((a, r) => a + r.ttft_ms, 0).toFixed(2)} req_count=${rs.reduce((a, r) => a + r.req_count, 0)} cumulative_prompt_tokens=${last?.cumulative_prompt_tokens ?? 0} cumulative_total_tokens=${last?.cumulative_total_tokens ?? 0} completion_bytes=${rs.reduce((a, r) => a + r.completion_bytes, 0)}`);
}

// ---- environment identity (for leg-02 raw/meta.json) ----
function runOut(cmd: string[]): string {
	try { const r = Bun.spawnSync(cmd, { stdout: "pipe", stderr: "pipe" }); return (r.stdout?.toString() ?? "").trim(); } catch { return ""; }
}
const nodeVersion = runOut(["node", "--version"]);
const piVersion = runOut(["node", piBin, "--version"]);
const oirSize = readFileSync(oirBin).length;
const oirSha = sha256(readFileSync(oirBin));
console.log(`ENV_ID node=${nodeVersion} bun=${Bun.version} pi_version=${piVersion} pi_bin=${piBin} oir_bin=${oirBin} oir_version=${runOut([oirBin, "--version"])} oir_sha256=${oirSha} oir_size=${oirSize} big_txt_sha256=${BIG_SHA256} big_txt_size=${BIG_BYTES} prompt_set_sha256=${PROMPT_SET_SHA256} session_id=${SESSION_ID}`);
console.log(`WARM_START_ENV RUN=${RUN} RUN_ORDER=${RUN_ORDER} TURNS=${TURNS} OUT_JSONL=${OUT_JSONL} LOAD_BEFORE=${loadAvg1()} START_UTC=${new Date().toISOString()}`);

const order = RUN_ORDER === "oir-pi" ? (["oir", "pi"] as const) : (["pi", "oir"] as const);
try {
	for (const side of order) {
		const tree = await makeTree(side);
		try {
			if (side === "oir") await runOirSide(tree);
			else await runPiSide(tree);
		} finally {
			await rm(tree.dir, { recursive: true, force: true });
		}
		summarize(side);
	}
	console.log(`DONE run=${RUN} order=${RUN_ORDER} records=${records.length} oir=${records.filter((r) => r.side === "oir").length} pi=${records.filter((r) => r.side === "pi").length} out=${OUT_JSONL} LOAD_AFTER=${loadAvg1()} END_UTC=${new Date().toISOString()}`);
	server.stop(true);
	process.exit(0);
} catch (e) {
	console.error(`WARM_FAIL ${e instanceof Error ? e.stack : String(e)}`);
	server.stop(true);
	process.exit(1);
}
