// capture.ts — OIR-220 multi-turn per-request byte capture rig.
//
// 口径 (handoff baseline design, docs/design/oir-220/bench/README.md):
//   A local Bun.serve mock SSE "openai-compatible" completions provider runs
//   in-process; the real CLI is spawned one-shot, repeatedly, against ONE
//   session in one fresh temp tree per scenario (same HOME/config/work dir
//   for every turn of a scenario). Each provider request body is captured
//   raw via req.text(); every request emits one machine-readable CAPTURE line.
//   oir side: <OIR_BIN> -p <prompt> --output-format json -s <session> --work-dir <work>
//   PI side:  node <cli.js> -p <prompt> --model mock/m --session-id <session>
//   PI 1.6.0 is the main 口径 (set PI_BIN to that bundle; node >= 22.19).
//
// Env:
//   OIR_BIN       oir binary (default: $CARGO_TARGET_DIR/release/oir, else
//                 <repo root>/target/release/oir)
//   PI_BIN        PI cli.js or executable (default:
//                 $HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js)
//   SIDE          oir | pi | both (default oir)
//   SCENARIO      text | tool | all (default all)
//   TURNS_TEXT    text turns (default 8)
//   TURNS_TOOL    tool turns (default 4)
//   SESSION_ID    session id used by both sides (default oir220)
//   CAPTURE_TIMEOUT_MS per spawned one-shot process (default 60000)
//
// Fixtures (pinned; byte-identical across legs):
//   TEXT prompt (207 chars): "turn <t> question: " + repeating
//     "abcdefghijklmnopqrstuvwxyz0123456789" cut to 207 chars (t = 1..N).
//   TEXT reply (403 chars): "reply <t> answer: " + the same repeating
//     pattern cut to 403 chars.
//   TOOL prompt (207 chars): "turn <t> tool read: " + the same repeating
//     pattern cut to 207 chars.
//   TOOL reply (403 chars): same 403-char generator as TEXT reply.
//   big.txt: 1024 lines, each exactly 127 ASCII chars + "\n" = 128 bytes/line
//     = 131072 bytes = 128 KiB exactly. Line i (0-based, 0..1023) is
//     ("row-" + zero-padded 4-digit i + " ") padded to 127 chars with
//     "abcdefghijklmnopqrstuvwxyz0123456789" repeated then sliced. Written in
//     the work dir for every tool scenario run.
//   Work dir: <tmpdir()>/oir-220-capture/work, cleared and recreated per
//     scenario (HOME/config stay fresh mkdtemp dirs). A pinned work dir keeps
//     the system prompt's trailing <cwd> section byte-identical across runs
//     (system_sha256 is a freeze gate); concurrent captures on one host must
//     not share it.
//
// Scenario structure:
//   text : ONE session, TURNS_TEXT sequential turns; each turn = one one-shot
//          process; mock replies plain text; asserts 1 provider request/turn.
//   tool : ONE session, TURNS_TOOL sequential turns; each turn: provider
//          request 1 -> mock returns a tool call read{path:"big.txt"} ->
//          harness executes read -> provider request 2 -> mock returns plain
//          text final reply; asserts 2 provider requests/turn.
//   After each scenario the oir daemon is stopped untimed (serve stop, same
//   HOME/OIR_CONFIG_DIR) before the temp tree is removed.
//
// Capture line field definitions (for EVERY provider request):
//   req_bytes      UTF-8 byte length of the raw HTTP request body (req.text())
//   system_role    role of messages[0] (system or developer)
//   system_chars   byte length of messages[0].content (string)
//   system_sha256  sha256 hex of that content string (UTF-8 bytes)
//   tools_chars    byte length of JSON.stringify(body.tools), 0 if absent
//   tools_sha256   sha256 hex of that serialization; sha256 of "" if absent
//   messages_chars byte length of JSON.stringify(body.messages) (full array,
//                  including messages[0])
//   Line format:
//     CAPTURE side=<s> scenario=<c> turn=<t> req=<r> req_bytes=<n>
//       system_role=<role> system_chars=<n> tools_chars=<n>
//       messages_chars=<n> system_sha256=<hex> tools_sha256=<hex>
//   Summary line per side x scenario:
//     CAPTURE_TOTAL side=<s> scenario=<c> turns=<T> reqs=<n>
//       total_bytes=<n> first_req_bytes=<n> last_req_bytes=<n>
//       slope_bytes_per_turn=<n> first_to_last_delta=<n>
//       est_tokens=<n> slope_est_tokens_per_turn=<n>
//   (slope = linear least squares over turn index 0..T-1 vs that turn's
//    FIRST-request req_bytes; first/last = first turn's first request and
//    last turn's first request; est tokens = bytes/4 on both sides.)
//   Ends with CAPTURE_DONE side=... (or CAPTURE_FAIL <reason>, exit 1).
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "../../../..");
const targetDir = process.env.CARGO_TARGET_DIR;
const oirBin = process.env.OIR_BIN ?? (targetDir ? join(targetDir, "release/oir") : join(root, "target/release/oir"));
const piDefault = join(homedir(), ".oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js");
const piBin = process.env.PI_BIN ?? piDefault;
const sideEnv = process.env.SIDE ?? "oir";
const scenarioEnv = process.env.SCENARIO ?? "all";
const TURNS_TEXT = Number(process.env.TURNS_TEXT ?? "8");
const TURNS_TOOL = Number(process.env.TURNS_TOOL ?? "4");
const sessionId = process.env.SESSION_ID ?? "oir220";
const TIMEOUT_MS = Number(process.env.CAPTURE_TIMEOUT_MS ?? "60000");
const fail = (reason: string): never => {
	console.error(`CAPTURE_FAIL ${reason}`);
	process.exit(1);
};
if (!["oir", "pi", "both"].includes(sideEnv)) fail(`SIDE must be oir|pi|both, got ${sideEnv}`);
if (!["text", "tool", "all"].includes(scenarioEnv)) fail(`SCENARIO must be text|tool|all, got ${scenarioEnv}`);
const sides: Array<"oir" | "pi"> = sideEnv === "both" ? ["oir", "pi"] : [sideEnv as "oir" | "pi"];
if (sides.includes("oir") && !existsSync(oirBin)) fail(`OIR_BIN not found: ${oirBin} (build release first, or set OIR_BIN)`);
if (sides.includes("pi") && !existsSync(piBin)) fail(`PI_BIN not found: ${piBin} (set PI_BIN to the PI cli.js bundle)`);
const piCmd = piBin.endsWith(".js") ? ["node", piBin] : [piBin];

const PATTERN = "abcdefghijklmnopqrstuvwxyz0123456789";
const pad = (prefix: string, n: number): string => {
	let s = prefix;
	while (s.length < n) s += PATTERN;
	return s.slice(0, n);
};
const promptText = (t: number): string => pad(`turn ${t} question: `, 207);
const promptTool = (t: number): string => pad(`turn ${t} tool read: `, 207);
const replyText = (t: number): string => pad(`reply ${t} answer: `, 403);
const BIG_NAME = "big.txt";
const BIG_LINES = 1024;
const BIG_LINE_CHARS = 127;
const bigLine = (i: number): string => pad(`row-${String(i).padStart(4, "0")} `, BIG_LINE_CHARS);
const bigContent = (): string => Array.from({ length: BIG_LINES }, (_, i) => bigLine(i) + "\n").join("");
if (Buffer.byteLength(bigContent(), "utf8") !== 128 * 1024) fail("big.txt fixture is not 128 KiB");

function sha256(text: string): string {
	return createHash("sha256").update(Buffer.from(text, "utf8")).digest("hex");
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

type Handler = (turn: number, reqInTurn: number) => string;
let handler: Handler = () => sseText("done");
let currentTurn = 0;
let reqInTurn = 0;
let activeSide = "oir";
let activeScenario = "text";
type Rec = { turn: number; req: number; reqBytes: number; sysChars: number; sysSha: string; sysRole: string; toolsChars: number; toolsSha: string; msgsChars: number };
let records: Rec[] = [];

const server = Bun.serve({
	hostname: "127.0.0.1",
	port: 0,
	async fetch(req) {
		const raw = await req.text().catch(() => "");
		reqInTurn++;
		const body = JSON.parse(raw) as Record<string, unknown>;
		const messages = Array.isArray(body.messages) ? (body.messages as Array<Record<string, unknown>>) : [];
		const sys = messages[0] ?? {};
		const sysRole = typeof sys.role === "string" ? sys.role : "none";
		const sysContent = typeof sys.content === "string" ? sys.content : JSON.stringify(sys.content ?? "");
		const toolsSerialized = body.tools === undefined ? "" : JSON.stringify(body.tools);
		const msgsSerialized = JSON.stringify(body.messages ?? []);
		const rec: Rec = {
			turn: currentTurn,
			req: reqInTurn,
			reqBytes: Buffer.byteLength(raw, "utf8"),
			sysChars: Buffer.byteLength(sysContent, "utf8"),
			sysSha: sha256(sysContent),
			sysRole,
			toolsChars: Buffer.byteLength(toolsSerialized, "utf8"),
			toolsSha: sha256(toolsSerialized),
			msgsChars: Buffer.byteLength(msgsSerialized, "utf8"),
		};
		records.push(rec);
		console.log(
			`CAPTURE side=${activeSide} scenario=${activeScenario} turn=${rec.turn} req=${rec.req} req_bytes=${rec.reqBytes} system_role=${rec.sysRole} system_chars=${rec.sysChars} tools_chars=${rec.toolsChars} messages_chars=${rec.msgsChars} system_sha256=${rec.sysSha} tools_sha256=${rec.toolsSha}`,
		);
		const sse = handler(currentTurn, reqInTurn);
		return new Response(sse, { headers: { "content-type": "text/event-stream" } });
	},
});
const baseUrl = `http://127.0.0.1:${server.port}/v1`;

type Tree = { dir: string; work: string; cfg?: string };
const WORK_DIR = join(tmpdir(), "oir-220-capture", "work");
async function makeTree(side: "oir" | "pi", withBig: boolean): Promise<Tree> {
	const dir = await mkdtemp(join(tmpdir(), `oir-220-cap-${side}-`));
	await rm(WORK_DIR, { recursive: true, force: true });
	const work = WORK_DIR;
	await mkdir(work, { recursive: true });
	if (withBig) await writeFile(join(work, BIG_NAME), bigContent());
	if (side === "oir") {
		const cfg = join(dir, "cfg");
		await mkdir(cfg, { recursive: true });
		const config = {
			model: "m",
			providers: { p: { api: "openai-compatible", base_url: baseUrl, api_key: "k" } },
			models: { m: { provider: "p" } },
		};
		await writeFile(join(cfg, "config.json"), JSON.stringify(config));
		return { dir, work, cfg };
	}
	const agent = join(dir, ".pi", "agent");
	await mkdir(agent, { recursive: true });
	const models = {
		providers: { mock: { baseUrl, api: "openai-completions", apiKey: "k", models: [{ id: "m" }] } },
	};
	await writeFile(join(agent, "models.json"), JSON.stringify(models));
	return { dir, work };
}

async function spawnOnce(side: "oir" | "pi", tree: Tree, prompt: string): Promise<{ code: number; stdout: string; stderr: string }> {
	const argv = side === "oir"
		? [oirBin, "-p", prompt, "--output-format", "json", "-s", sessionId, "--work-dir", tree.work]
		: [...piCmd, "-p", prompt, "--model", "mock/m", "--session-id", sessionId];
	const env = side === "oir"
		? { ...process.env, HOME: tree.dir, OIR_CONFIG_DIR: tree.cfg!, COLUMNS: "80" }
		: { ...process.env, HOME: tree.dir, PI_OFFLINE: "1", COLUMNS: "80" };
	const proc = Bun.spawn(argv, { cwd: tree.work, env, stdin: "ignore", stdout: "pipe", stderr: "pipe" });
	const timer = setTimeout(() => { try { proc.kill(); } catch { /* exited */ } }, TIMEOUT_MS);
	const [code, stdout, stderr] = await Promise.all([
		proc.exited,
		new Response(proc.stdout).text(),
		new Response(proc.stderr).text(),
	]);
	clearTimeout(timer);
	return { code, stdout, stderr };
}

async function stopDaemon(tree: Tree) {
	try {
		const proc = Bun.spawn([oirBin, "serve", "stop"], {
			cwd: tree.work,
			env: { ...process.env, HOME: tree.dir, OIR_CONFIG_DIR: tree.cfg! },
			stdin: "ignore", stdout: "pipe", stderr: "pipe",
		});
		const timer = setTimeout(() => { try { proc.kill(); } catch { /* exited */ } }, 5000);
		await Promise.all([proc.exited, new Response(proc.stdout).text(), new Response(proc.stderr).text()]);
		clearTimeout(timer);
	} catch { /* best effort */ }
}

function slope(ys: number[]): number {
	const n = ys.length;
	if (n < 2) return 0;
	const mx = (n - 1) / 2;
	const my = ys.reduce((a, b) => a + b, 0) / n;
	let num = 0;
	let den = 0;
	for (let i = 0; i < n; i++) {
		num += (i - mx) * ((ys[i] ?? 0) - my);
		den += (i - mx) * (i - mx);
	}
	return den === 0 ? 0 : num / den;
}

const f2 = (x: number) => x.toFixed(2);
const scenarioRuns = scenarioEnv === "all" ? (["text", "tool"] as const) : ([scenarioEnv] as Array<"text" | "tool">);

try {
	if (scenarioRuns.includes("text") && TURNS_TEXT < 1) throw new Error(`TURNS_TEXT must be >= 1, got ${TURNS_TEXT}`);
	if (scenarioRuns.includes("tool") && TURNS_TOOL < 1) throw new Error(`TURNS_TOOL must be >= 1, got ${TURNS_TOOL}`);
	console.log(`CAPTURE_INFO sides=${sides.join(",")} scenarios=${scenarioRuns.join(",")} turns_text=${TURNS_TEXT} turns_tool=${TURNS_TOOL} session=${sessionId} oir_bin=${sides.includes("oir") ? oirBin : "-"} pi_bin=${sides.includes("pi") ? piBin : "-"}`);
	for (const side of sides) {
		for (const sc of scenarioRuns) {
			const turns = sc === "text" ? TURNS_TEXT : TURNS_TOOL;
			handler = sc === "text"
				? (t) => sseText(replyText(t))
				: (_t, r) => (r === 1 ? sseToolCall(`call_${_t}_1`, "read", { path: BIG_NAME }) : sseText(replyText(_t)));
			activeSide = side;
			activeScenario = sc;
			const tree = await makeTree(side, sc === "tool");
			const firstPerTurn: number[] = [];
			let totalBytes = 0;
			try {
				for (let t = 1; t <= turns; t++) {
					currentTurn = t;
					reqInTurn = 0;
					const recStart = records.length;
					const prompt = sc === "text" ? promptText(t) : promptTool(t);
					const r = await spawnOnce(side, tree, prompt);
					if (r.code !== 0) {
						throw new Error(`${side}/${sc} turn ${t} exit=${r.code} stderr=${r.stderr.slice(0, 400)} stdout=${r.stdout.slice(0, 200)}`);
					}
					const want = sc === "text" ? 1 : 2;
					if (reqInTurn !== want) throw new Error(`${side}/${sc} turn ${t}: provider requests=${reqInTurn}, expected ${want}`);
					const turnRecs = records.slice(recStart);
					const firstRec = turnRecs[0];
					if (!firstRec) throw new Error(`${side}/${sc} turn ${t}: no request recorded`);
					firstPerTurn.push(firstRec.reqBytes);
					for (const rec of turnRecs) totalBytes += rec.reqBytes;
				}
				const reqs = records.length;
				const expectTotal = turns * (sc === "text" ? 1 : 2);
				if (reqs !== expectTotal) throw new Error(`${side}/${sc}: total requests=${reqs}, expected ${expectTotal}`);
				const firstBytes = firstPerTurn[0] ?? 0;
				const lastBytes = firstPerTurn[firstPerTurn.length - 1] ?? 0;
				const sl = slope(firstPerTurn);
				console.log(
					`CAPTURE_TOTAL side=${side} scenario=${sc} turns=${turns} reqs=${reqs} total_bytes=${totalBytes} first_req_bytes=${firstBytes} last_req_bytes=${lastBytes} slope_bytes_per_turn=${f2(sl)} first_to_last_delta=${lastBytes - firstBytes} est_tokens=${Math.round(totalBytes / 4)} slope_est_tokens_per_turn=${f2(sl / 4)}`,
				);
			} finally {
				if (side === "oir") await stopDaemon(tree);
				await rm(tree.dir, { recursive: true, force: true });
				await rm(WORK_DIR, { recursive: true, force: true });
				records = [];
			}
		}
	}
	console.log(`CAPTURE_DONE sides=${sides.join(",")} scenarios=${scenarioRuns.join(",")}`);
} catch (err) {
	const msg = err instanceof Error ? err.message : String(err);
	console.error(`CAPTURE_FAIL ${msg}`);
	process.exitCode = 1;
} finally {
	server.stop(true);
}
