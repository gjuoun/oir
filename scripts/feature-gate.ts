#!/usr/bin/env bun
// scripts/feature-gate.ts — the repo's own feature-map gate (H1-T9 / OIR-47).
//
// `domain-ts drift` has three blind spots (measured by the plan's probe): an `api`
// string that only exists inside docs/ still passes, a `--flag` api can never pass,
// and an array `ui` is never checked. This script closes them, walking the map with
// its own nesting (no SDK internals):
//   a. every node needs an `entry` (a string or { file, symbol? }, `#anchor` stripped)
//      whose file exists in the repo, and whose `symbol` (when given) is found in that
//      file; `ui`, when present, must be a string[] and every file in it must exist;
//   b. every `api` and every `fields: ["flag: --x"]` must be found by rg OUTSIDE
//      docs/, apps/site/, .github/, node_modules/ and target/ — "the literal is still in the code";
//   c. node total >= min-total, every required area present, no empty area.
//
// Usage: bun run scripts/feature-gate.ts [repo-root] [min-total] [area,area,...]
// Prints `FAIL feature-gate: ...` per problem (exit 1) or one `ok features:gate: ...` line.
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

interface Def {
	status: string;
	does: string;
	entry?: unknown;
	ui?: unknown;
	api?: unknown;
	fields?: readonly string[];
	children?: Nodes;
}

interface Nodes {
	readonly [segment: string]: Def;
}

interface Area {
	readonly name: string;
	readonly nodes: Nodes;
}

type FeatureMap = { readonly [area: string]: Area };

const [repoArg = ".", minArg = "0", areasArg = ""] = process.argv.slice(2);
const repo = resolve(repoArg);
const minTotal = Number(minArg);
const requiredAreas = areasArg.split(",").map((s) => s.trim()).filter(Boolean);

const failures: string[] = [];
const fail = (msg: string): void => {
	failures.push(msg);
	console.error(`FAIL feature-gate: ${msg}`);
};

const mapPath = join(repo, "docs", "features", "map.ts");
if (!existsSync(mapPath)) {
	console.error(`FAIL feature-gate: no map at ${mapPath}`);
	process.exit(1);
}
const mod = (await import(pathToFileURL(mapPath).href)) as { map?: FeatureMap };
if (!mod.map) {
	console.error(`FAIL feature-gate: no \`map\` export in ${mapPath}`);
	process.exit(1);
}

interface Row {
	key: string;
	area: string;
	def: Def;
}
const rows: Row[] = [];
const walk = (nodes: Nodes, area: string, prefix: string): void => {
	for (const segment of Object.keys(nodes)) {
		const def = nodes[segment];
		const key = prefix ? `${prefix}-${segment}` : `${area}-${segment}`;
		rows.push({ key, area, def });
		if (def.children) walk(def.children, area, key);
	}
};
for (const area of Object.keys(mod.map)) walk(mod.map[area].nodes, area, "");

// a. entry and ui pointers exist in the repo: entry required (string or { file, symbol? }),
//    ui optional but must be a string[].
interface EntryParts {
	file: string;
	symbol?: string;
}
const entryParts = (entry: unknown): EntryParts | undefined => {
	if (typeof entry === "string") return { file: entry.split("#")[0] };
	if (entry !== null && typeof entry === "object" && !Array.isArray(entry)) {
		const file = (entry as { file?: unknown }).file;
		const symbol = (entry as { symbol?: unknown }).symbol;
		if (typeof file === "string" && (symbol === undefined || typeof symbol === "string")) {
			return { file: file.split("#")[0], symbol };
		}
	}
	return undefined;
};
const inFile = (rel: string, symbol: string): boolean => {
	const hit = spawnSync("rg", ["-q", "-F", "-e", symbol, "--", rel], { cwd: repo, stdio: "ignore" });
	if (hit.error) {
		fail(`rg failed: ${hit.error.message}`);
		return false;
	}
	return hit.status === 0;
};
for (const r of rows) {
	if (r.def.entry === undefined) {
		fail(`missing entry: ${r.key}`);
	} else {
		const parts = entryParts(r.def.entry);
		if (parts === undefined) fail(`entry must be a string or { file, symbol }: ${r.key}`);
		else if (!existsSync(join(repo, parts.file))) fail(`missing entry file: ${r.key} -> ${parts.file}`);
		else if (parts.symbol !== undefined && !inFile(parts.file, parts.symbol))
			fail(`entry symbol not found: ${r.key} -> ${parts.file} :: ${parts.symbol}`);
	}
	if (r.def.ui !== undefined) {
		if (!Array.isArray(r.def.ui) || r.def.ui.some((x) => typeof x !== "string")) {
			fail(`ui must be a string[]: ${r.key}`);
		} else {
			for (const ui of r.def.ui as string[]) {
				const rel = ui.split("#")[0];
				if (!existsSync(join(repo, rel))) fail(`missing ui file: ${r.key} -> ${ui}`);
			}
		}
	}
}

// b. api / flag literals must still be in the code (outside docs, deps and build output).
const RG_EXCLUDES = [
	"--glob",
	"!docs/**",
	"--glob",
	"!apps/site/**",
	"--glob",
	"!.github/**",
	"--glob",
	"!node_modules/**",
	"--glob",
	"!target/**",
];
const inCode = (needle: string): boolean => {
	const hit = spawnSync("rg", ["-q", "-F", "-e", needle, ...RG_EXCLUDES, "."], { cwd: repo, stdio: "ignore" });
	if (hit.error) {
		fail(`rg failed: ${hit.error.message}`);
		return false;
	}
	return hit.status === 0;
};
for (const r of rows) {
	if (r.def.api !== undefined && typeof r.def.api !== "string") fail(`api must be a string: ${r.key}`);
	if (typeof r.def.api === "string" && !inCode(r.def.api)) {
		fail(`api not found in code (outside docs/): ${r.key} -> ${r.def.api}`);
	}
	for (const f of r.def.fields ?? []) {
		if (!f.startsWith("flag: ")) continue;
		const flag = f.slice("flag:".length).trim();
		if (!inCode(flag)) fail(`flag not found in code (outside docs/): ${r.key} -> ${flag}`);
	}
}

// c. coverage: total floor, required areas, no empty area.
const perArea = new Map<string, number>();
for (const r of rows) perArea.set(r.area, (perArea.get(r.area) ?? 0) + 1);
for (const area of Object.keys(mod.map)) {
	if (!perArea.has(area)) fail(`empty area: ${area}`);
}
if (!(rows.length >= minTotal)) fail(`total ${rows.length} < min ${minTotal}`);
for (const area of requiredAreas) {
	if (!(area in mod.map)) fail(`required area missing: ${area}`);
}

if (failures.length > 0) {
	console.error(`FAIL feature-gate: ${failures.length} problem(s)`);
	process.exit(1);
}
const summary = Object.keys(mod.map)
	.map((area) => `${area}=${perArea.get(area) ?? 0}`)
	.join(" ");
console.log(`ok features:gate: ${rows.length} nodes ${summary}`);
