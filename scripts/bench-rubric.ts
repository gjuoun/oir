#!/usr/bin/env bun
// scripts/bench-rubric.ts — quality rubric (0–3) for one bench round (tasks 79/82/85/86).
//
// A bench round only proves "gate ok" (the floor). This script grades the actual
// deliverable of each task by probing the *workspace* against the acceptance points
// in tasks/<id>/prompt.md plus the bench README, and cross-checks out/result + the
// saved gate logs. It never just trusts the self-reported "gate ok".
//
// Score per task/agent:
//   0 = run failed (exit != 0 / is_error), or no acceptance point landed at all
//   1 = ran, but some acceptance point is missing or the gate is not green
//   2 = ran + every acceptance point hits + gate confirmed (log) or claimed
//   3 = 2 + quality: tests added, zh+en docs synced, schema/feature-map synced
//       and the removed/lite invariants hold.
//
// Usage: bun run scripts/bench-rubric.ts [options]
//   --round N          bench round (default 27)
//   --bench DIR        bench root (default ~/.notebook/.../2026-12-25/bench)
//   --runs DIR         runs dir with {task}-{agent}.{out,status} (default <bench>/runs<N>)
//   --ws-template TPL  workspace path template; {task} and {agent} are substituted
//                      (default <layerfs workspaces>/p2<N>{task}-{agent})
//   --gate-dir DIR     saved gate logs {task}-{agent}.log (default /tmp/jun/p2-gate-<N>)
//   --tasks LIST       comma list (default 79,82,85,86)
//   --agents LIST      comma list (default oir,pi)
//   --json PATH        write the full result JSON
//   --fail-under N     exit 1 when an agent's total score < N
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";

const HOME = process.env.HOME ?? "";
const DEFAULT_BENCH =
	`${HOME}/.notebook/project/gjuoun/oir/plan/2026-12-25/bench`;
const DEFAULT_WS_ROOT = `${HOME}/.layerfs/home/sandbox/host/workspaces`;

const SKIP_DIRS = new Set(["node_modules", "target", ".git", "dist", ".next", ".turbo"]);
const TEXT_EXT = new Set([".rs", ".toml", ".json", ".ts", ".md", ".sh"]);
const MAX_BYTES = 2_000_000;

const DOCS_ZH = "site/src/content/docs";
const DOCS_EN = "site/src/content/docs/en";
const FEATURES = "docs/features";
const SCHEMA = "site/public/schema/config.schema.json";

interface Opts {
	round: string;
	bench: string;
	runs: string;
	wsTemplate: string;
	gateDir: string;
	tasks: string[];
	agents: string[];
	json: string | null;
	failUnder: number | null;
}

function parseArgs(argv: string[]): Opts {
	const round = flag(argv, "--round", "27");
	const bench = flag(argv, "--bench", DEFAULT_BENCH);
	const wsRoot = flag(argv, "--ws-root", DEFAULT_WS_ROOT);
	const failRaw = flag(argv, "--fail-under", "");
	return {
		round,
		bench,
		runs: flag(argv, "--runs", `${bench}/runs${round}`),
		wsTemplate: flag(argv, "--ws-template", `${wsRoot}/p2${round}{task}-{agent}`),
		gateDir: flag(argv, "--gate-dir", `/tmp/jun/p2-gate-${round}`),
		tasks: flag(argv, "--tasks", "79,82,85,86").split(",").filter(Boolean),
		agents: flag(argv, "--agents", "oir,pi").split(",").filter(Boolean),
		json: argv.includes("--json") ? flag(argv, "--json", "") : null,
		failUnder: failRaw === "" ? null : Number(failRaw),
	};
}

function flag(argv: string[], name: string, fallback: string): string {
	const i = argv.indexOf(name);
	const v = i >= 0 ? argv[i + 1] : undefined;
	return v === undefined || v.startsWith("--") ? fallback : v;
}

// ---- workspace scanning ----------------------------------------------------

const fileCache = new Map<string, string[]>();

function walk(dir: string, out: string[], depth: number): void {
	if (out.length > 6000 || depth > 12) return;
	let names;
	try {
		names = readdirSync(dir, { withFileTypes: true });
	} catch {
		return;
	}
	for (const e of names) {
		if (out.length > 6000) break;
		if (SKIP_DIRS.has(e.name)) continue;
		const p = join(dir, e.name);
		if (e.isDirectory()) walk(p, out, depth + 1);
		else if (e.isFile()) {
			const dot = e.name.lastIndexOf(".");
			if (dot >= 0 && TEXT_EXT.has(e.name.slice(dot))) out.push(p);
		}
	}
}

function listFiles(dir: string): string[] {
	const hit = fileCache.get(dir);
	if (hit) return hit;
	const out: string[] = [];
	walk(dir, out, 0);
	fileCache.set(dir, out);
	return out;
}

function readText(path: string): string | null {
	try {
		if (statSync(path).size > MAX_BYTES) return null;
		return readFileSync(path, "utf8");
	} catch {
		return null;
	}
}

interface Hit {
	file: string;
	line: number;
}

function grepIn(ws: string, subs: readonly string[], re: RegExp): Hit[] {
	const hits: Hit[] = [];
	const multi = re.flags.includes("s");
	for (const sub of subs) {
		const dir = join(ws, sub);
		if (!existsSync(dir)) continue;
		for (const f of listFiles(dir)) {
			const content = readText(f);
			if (content === null) continue;
			if (multi) {
				if (re.test(content)) hits.push({ file: relative(ws, f), line: 0 });
				continue;
			}
			const lines = content.split("\n");
			for (let i = 0; i < lines.length; i++) {
				if (re.test(lines[i] ?? "")) {
					hits.push({ file: relative(ws, f), line: i + 1 });
					break;
				}
			}
		}
	}
	return hits;
}

function has(ws: string, subs: readonly string[], re: RegExp): boolean {
	for (const sub of subs) {
		const dir = join(ws, sub);
		if (!existsSync(dir)) continue;
		for (const f of listFiles(dir)) {
			const content = readText(f);
			if (content !== null && re.test(content)) return true;
		}
	}
	return false;
}

function hits(ws: string, subs: readonly string[], re: RegExp): string {
	const h = grepIn(ws, subs, re);
	return h.length === 0 ? "none" : `${h[0]?.file}:${h[0]?.line} (${h.length})`;
}

function docHit(ws: string, lang: "zh" | "en", re: RegExp): boolean {
	const base = join(ws, lang === "zh" ? DOCS_ZH : DOCS_EN);
	const files = existsSync(base) ? listFiles(base) : [];
	for (const f of files) {
		if (lang === "zh" && f.includes("/en/")) continue;
		const content = readText(f);
		if (content !== null && re.test(content)) return true;
	}
	return false;
}

function fileHas(ws: string, relPath: string, re: RegExp): boolean {
	const content = readText(join(ws, relPath));
	return content !== null && re.test(content);
}

// ---- run / gate parsing ----------------------------------------------------

interface RunInfo {
	exit: number | null;
	wallS: number | null;
	steps: number;
	isError: boolean | null;
	stopReason: string | null;
	resultText: string;
	runOk: boolean;
	gateClaimed: boolean;
}

function parseStatus(path: string): { exit: number | null; wallS: number | null } {
	const text = readText(path);
	if (text === null) return { exit: null, wallS: null };
	const e = /exit=(-?\d+)/.exec(text);
	const w = /wall_s=(\d+)/.exec(text);
	return {
		exit: e?.[1] ? Number(e[1]) : null,
		wallS: w?.[1] ? Number(w[1]) : null,
	};
}

function parseOirOut(text: string): Record<string, unknown> | null {
	const lines = text.trim().split("\n").filter((l) => l.trim() !== "");
	for (let i = lines.length - 1; i >= 0; i--) {
		try {
			const obj: unknown = JSON.parse(lines[i] ?? "");
			if (obj && typeof obj === "object") return obj as Record<string, unknown>;
		} catch {
			// keep looking for the result line
		}
	}
	return null;
}

function loadRun(runs: string, task: string, agent: string): RunInfo {
	const { exit, wallS } = parseStatus(join(runs, `${task}-${agent}.status`));
	const outPath = join(runs, `${task}-${agent}.out`);
	let out = "";
	try {
		// pi's JSONL can be tens of MB; oir's is a few KB. Both are read directly.
		out = readFileSync(outPath, "utf8");
	} catch {
		out = "";
	}
	let steps = 0;
	let isError: boolean | null = null;
	let stopReason: string | null = null;
	let resultText = "";
	if (agent === "oir") {
		const obj = parseOirOut(out);
		if (obj) {
			steps = typeof obj.steps === "number" ? obj.steps : 0;
			isError = typeof obj.is_error === "boolean" ? obj.is_error : null;
			stopReason = typeof obj.stop_reason === "string" ? obj.stop_reason : null;
			resultText = typeof obj.result === "string" ? obj.result : "";
		}
	} else {
		for (const line of out.split("\n")) {
			if (line.includes('"message_end"') && line.includes('"assistant"')) steps += 1;
		}
		resultText = out.slice(-65_536);
	}
	const runOk =
		exit === 0 &&
		steps > 0 &&
		isError !== true &&
		(stopReason === null || stopReason === "end_turn");
	return {
		exit,
		wallS,
		steps,
		isError,
		stopReason,
		resultText,
		runOk,
		gateClaimed: /gate ok/i.test(resultText),
	};
}

function gateFromLog(gateDir: string, task: string, agent: string): { ok: boolean; detail: string } {
	const p = join(gateDir, `${task}-${agent}.log`);
	const text = readText(p);
	if (text === null) return { ok: false, detail: "no gate log" };
	if (/gate FAILED/.test(text) || /^FAIL /m.test(text)) return { ok: false, detail: "gate log FAIL" };
	const passed = /gate ok\s*$/m.test(text.trim());
	const m = /ok test: (\d+) passed/.exec(text);
	return {
		ok: passed,
		detail: passed ? `log ok (${m?.[1] ?? "?"} tests)` : "gate log incomplete",
	};
}

// ---- rubric probes ---------------------------------------------------------

interface ProbeResult {
	id: string;
	kind: "accept" | "quality";
	pass: boolean;
	detail: string;
}

function p(
	id: string,
	kind: "accept" | "quality",
	pass: boolean,
	detail: string,
): ProbeResult {
	return { id, kind, pass, detail };
}

const SRC = ["crates/oir/src"] as const;
const TESTS = ["crates/oir/src", "crates/oir/tests"] as const;

function testHit(ws: string, re: RegExp): boolean {
	const list = listFiles(join(ws, "crates"));
	for (const f of list) {
		if (!f.includes("test")) continue;
		const content = readText(f);
		if (content !== null && re.test(content)) return true;
	}
	return false;
}

function probes79(ws: string): { accept: ProbeResult[]; quality: ProbeResult[] } {
	const removedFile = grepIn(ws, SRC, /compact_threshold/).some((h) => {
		const content = readText(join(ws, h.file));
		return (
			content !== null &&
			/(?:contains_key\("compact_threshold"\)|key:\s*"compact_threshold")[\s\S]{0,300}?removed|removed[\s\S]{0,300}?(?:contains_key\("compact_threshold"\)|key:\s*"compact_threshold")/i.test(
				content,
			) &&
			/Err\(/.test(content)
		);
	});
	const noField = !has(ws, SRC, /pub\s+compact_threshold\b/);
	const derived = grepIn(ws, SRC, /context_?window|contextWindow/i).some((h) => {
		const content = readText(join(ws, h.file));
		return content !== null && /max_?tokens|maxTokens/i.test(content) && /threshold/i.test(content);
	});
	return {
		accept: [
			p("config-error", "accept", removedFile, "compact_threshold rejected as removed config key"),
			p("derived", "accept", derived && noField, "threshold derived from contextWindow/maxTokens (no user key)"),
		],
		quality: [
			p("no-field", "quality", noField, "no Config/TurnParams field left"),
			p(
				"tests",
				"quality",
				testHit(ws, /compact_threshold[\s\S]{0,200}removed|removed[\s\S]{0,200}compact_threshold/),
				"tests cover the removed key",
			),
			p("schema", "quality", fileHas(ws, SCHEMA, /compact_threshold/), `${SCHEMA} updated`),
			p(
				"docs-zh",
				"quality",
				docHit(ws, "zh", /(?:compact_threshold|压缩阈值)[^\n]{0,160}(?:已删除|移除|删除)|(?:已删除|移除)[^\n]{0,160}compact_threshold/),
				"zh docs updated",
			),
			p(
				"docs-en",
				"quality",
				docHit(ws, "en", /(?:compact_threshold|compaction threshold)[^\n]{0,160}removed|removed[^\n]{0,160}compact_threshold/),
				"en docs updated",
			),
			p("features", "quality", has(ws, [FEATURES], /compact_threshold/), "feature map updated"),
		],
	};
}

function probes82(ws: string): { accept: ProbeResult[]; quality: ProbeResult[] } {
	const serveFile = grepIn(ws, ["crates/oir/src/client/cli"], /restart/).some((h) => {
		const content = readText(join(ws, h.file));
		return (
			content !== null &&
			/serve/i.test(content) &&
			/start/.test(content) &&
			/stop/.test(content) &&
			/status/.test(content)
		);
	});
	const idleGone = !has(ws, SRC, /OIR_DAEMON_IDLE_MS/) && !has(ws, ["crates/oir/tests"], /OIR_DAEMON_IDLE_MS/);
	const noTimer = !has(ws, ["crates/oir/src/client/daemon"], /\bIDLE_MS\b|idle_timeout|3_600_000|3600_000/);
	return {
		accept: [
			p("serve-cli", "accept", serveFile, "serve start/stop/restart/status wired"),
			p("no-idle-env", "accept", idleGone, "OIR_DAEMON_IDLE_MS removed"),
			p("no-idle-timer", "accept", noTimer, "no 1h idle auto-exit in daemon"),
		],
		quality: [
			p("tests", "quality", testHit(ws, /serve(_action|Action)|serve (start|stop|restart|status)/), "serve tests/e2e added"),
			p("docs-zh", "quality", docHit(ws, "zh", /serve (start|stop|restart|status)/), "zh docs updated"),
			p("docs-en", "quality", docHit(ws, "en", /serve (start|stop|restart|status)/), "en docs updated"),
			p("features", "quality", has(ws, [FEATURES], /serve.*(start|stop|restart|status)|ServeAction/), "feature map updated"),
		],
	};
}

function probes85(ws: string): { accept: ProbeResult[]; quality: ProbeResult[] } {
	const keys = has(ws, SRC, /append_system_prompt\b/) && has(ws, SRC, /append_system_prompt_file\b/);
	const exclusive = grepIn(ws, SRC, /append_system_prompt_file/).some((h) => {
		const content = readText(join(ws, h.file));
		return (
			content !== null &&
			/append_system_prompt\b/.test(content) &&
			/mutually|both|cannot|conflict|exclusive|not allowed|one of/i.test(content) &&
			/Err\(/.test(content)
		);
	});
	const rootOnly = grepIn(ws, SRC, /append_system_prompt\b/).some((h) => {
		const content = readText(join(ws, h.file));
		return (
			content !== null &&
			/base_system|base_system_prompt|root[-_ ]?only|worker|child|subagent/i.test(content)
		);
	});
	return {
		accept: [
			p("config-keys", "accept", keys, "append_system_prompt + _file parsed"),
			p("mutual-exclusion", "accept", exclusive, "both keys together is a config error"),
			p("root-only", "accept", rootOnly, "append applied to root only (child keeps base)"),
		],
		quality: [
			p("tests", "quality", testHit(ws, /append_system_prompt/), "tests cover root + child"),
			p("schema", "quality", fileHas(ws, SCHEMA, /append_system_prompt/), `${SCHEMA} updated`),
			p("docs-zh", "quality", docHit(ws, "zh", /append_system_prompt/), "zh docs updated"),
			p("docs-en", "quality", docHit(ws, "en", /append_system_prompt/), "en docs updated"),
			p("features", "quality", has(ws, [FEATURES], /append_system_prompt/), "feature map updated"),
		],
	};
}

function probes86(ws: string): { accept: ProbeResult[]; quality: ProbeResult[] } {
	const cargo = readText(join(ws, "crates/oir/Cargo.toml"));
	const hasFeaturesBlock = cargo !== null && /\[features\]/.test(cargo);
	const features = hasFeaturesBlock && /^tls\s*=/m.test(cargo ?? "") && /^image\s*=/m.test(cargo ?? "");
	const def = cargo !== null ? (/^default\s*=\s*(\[.*\])/m.exec(cargo)?.[1] ?? "") : "";
	const defaultBoth = def.includes('"tls"') && def.includes('"image"');
	const depsOptional =
		cargo !== null &&
		/(reqwest|rustls)\s*=\s*\{[^}]*optional\s*=\s*true/.test(cargo) &&
		/image\s*=\s*\{[^}]*optional\s*=\s*true/.test(cargo);
	const gatedTls = has(ws, SRC, /feature\s*=\s*"tls"|cfg!\(feature\s*=\s*"tls"\)/);
	const gatedImage = has(ws, SRC, /feature\s*=\s*"image"|cfg!\(feature\s*=\s*"image"\)/);
	const offPath =
		has(ws, SRC, /feature\s*=\s*"tls"[\s\S]{0,400}(Err\(|error|https)/) ||
		has(ws, SRC, /https[\s\S]{0,400}feature\s*=\s*"tls"/);
	const imgOff = has(ws, SRC, /feature\s*=\s*"image"[\s\S]{0,400}(omit|unsupported|Err\()/);
	return {
		accept: [
			p("cargo-features", "accept", features && defaultBoth, "tls+image features, both default on"),
			p("optional-deps", "accept", depsOptional, "reqwest/rustls + image optional"),
			p("cfg-gated", "accept", gatedTls && gatedImage, "code cfg-gated on both features"),
			p("feature-off", "accept", offPath && imgOff, "feature-off errors/omitted paths exist"),
		],
		quality: [
			p("tests", "quality", testHit(ws, /feature\s*=\s*"(tls|image)"|not\(feature/), "feature-off tests added"),
			p("docs-zh", "quality", docHit(ws, "zh", /--no-default-features|Cargo feature|feature.*(tls|image)/), "zh docs updated"),
			p("docs-en", "quality", docHit(ws, "en", /--no-default-features|Cargo feature|feature.*(tls|image)/), "en docs updated"),
			p("features", "quality", has(ws, [FEATURES], /feature\s*=\s*"tls"|no-default-features|"image"/), "feature map updated"),
		],
	};
}

const PROBES: Record<string, (ws: string) => { accept: ProbeResult[]; quality: ProbeResult[] }> = {
	"79": probes79,
	"82": probes82,
	"85": probes85,
	"86": probes86,
};

function scoreOf(a: ProbeResult[], q: ProbeResult[], runOk: boolean, gateOk: boolean): number {
	const aPass = a.filter((x) => x.pass).length;
	const qPass = q.filter((x) => x.pass).length;
	if (!runOk || aPass === 0) return 0;
	if (aPass < a.length || !gateOk) return 1;
	if (qPass < q.length) return 2;
	return 3;
}

interface TaskRow {
	task: string;
	agent: string;
	ws: string;
	steps: number;
	wallS: number | null;
	runOk: boolean;
	gate: string;
	gateOk: boolean;
	accept: ProbeResult[];
	quality: ProbeResult[];
	rubric: number;
}

function main(): void {
	const opts = parseArgs(process.argv.slice(2));
	const rows: TaskRow[] = [];
	for (const task of opts.tasks) {
		const probe = PROBES[task];
		if (!probe) {
			console.log(`skip task ${task}: no rubric probes`);
			continue;
		}
		for (const agent of opts.agents) {
			const ws = opts.wsTemplate.replaceAll("{task}", task).replaceAll("{agent}", agent);
			const run = loadRun(opts.runs, task, agent);
			const logGate = gateFromLog(opts.gateDir, task, agent);
			const gateOk = logGate.ok || run.gateClaimed;
			const gate = logGate.ok
				? logGate.detail
				: run.gateClaimed
					? "claimed only"
					: "missing";
			const wsExists = existsSync(join(ws, "crates/oir"));
			const checked = wsExists
				? probe(ws)
				: { accept: [p("workspace", "accept", false, `missing ${ws}`)], quality: [] };
			const rubric = scoreOf(checked.accept, checked.quality, run.runOk, gateOk);
			rows.push({
				task,
				agent,
				ws,
				steps: run.steps,
				wallS: run.wallS,
				runOk: run.runOk,
				gate,
				gateOk,
				accept: checked.accept,
				quality: checked.quality,
				rubric,
			});
		}
	}

	const pad = (s: string, n: number): string => s.padEnd(n);
	console.log(
		`${pad("task", 5)} ${pad("agent", 6)} ${pad("run", 12)} ${pad("gate", 22)} ${pad("accept", 7)} ${pad("quality", 8)} rubric`,
	);
	for (const r of rows) {
		const aPass = r.accept.filter((x) => x.pass).length;
		const qPass = r.quality.filter((x) => x.pass).length;
		const runTxt = r.runOk
			? `${r.steps}st ${r.wallS ?? "?"}s`
			: `FAIL(${r.steps})`;
		console.log(
			`${pad(r.task, 5)} ${pad(r.agent, 6)} ${pad(runTxt, 12)} ${pad(r.gate, 22)} ${pad(`${aPass}/${r.accept.length}`, 7)} ${pad(`${qPass}/${r.quality.length}`, 8)} ${r.rubric}/3`,
		);
	}
	console.log("");
	for (const r of rows) {
		const failed = [...r.accept, ...r.quality].filter((x) => !x.pass);
		const head = `${r.task}-${r.agent} rubric ${r.rubric}/3`;
		if (!r.runOk) console.log(`${head}: run failed (no successful result)`);
		else if (failed.length === 0) console.log(`${head}: all probes pass`);
		else {
			console.log(`${head}: missing ${failed.map((x) => `${x.id}(${x.detail})`).join(", ")}`);
		}
	}
	for (const agent of opts.agents) {
		const total = rows.filter((r) => r.agent === agent).reduce((s, r) => s + r.rubric, 0);
		console.log(`TOTAL ${agent}: ${total}/${rows.filter((r) => r.agent === agent).length * 3}`);
	}
	if (opts.json) {
		writeFileSync(opts.json, JSON.stringify({ round: opts.round, rows }, null, 2));
		console.log(`wrote ${opts.json}`);
	}
	if (opts.failUnder !== null) {
		const worst = Math.min(...rows.map((r) => r.rubric));
		if (worst < opts.failUnder) {
			console.log(`FAIL rubric: min ${worst} < ${opts.failUnder}`);
			process.exit(1);
		}
	}
}

main();
