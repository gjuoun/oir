#!/usr/bin/env bun
// scripts/guardrail.ts — repo guardrail rule engine + shrink-only baseline ledger (OIR-194).
//
// Pure rule functions take a file { path, text } and return violations; RULES is
// the auditable list; the selftest proves every rule and the ratchet go red on
// positive samples. The ledger scripts/guardrail-baseline.json holds
// [{ rule, file, count }] and is shrink-only:
//   actual > ledger  -> FAIL (new violation / raise)
//   actual < ledger  -> FAIL stale-baseline (lower the ledger)
//   --baseline       -> rewrite ledger, refusing a raise or a new row for an
//                       already-tracked rule (a brand-new rule can be seeded once,
//                       then only shrink).
//
// Scan rules (from OIR-172 lessons, all zero in the current tree):
//   no-external-checkout      apps/, scripts/, .github/workflows/, docs/ and
//                             AGENTS.md/package.json must not reference an external
//                             checkout (env var or sibling repo path).
//   no-local-paths            tracked text files must not contain macOS user-dir
//                             or Windows drive absolute paths.
//   no-ignore-without-reason  apps/**/*.rs `#[ignore` must carry `= "reason"`.
//   no-test-real-home         test files (tests/**, *_tests.rs, tests.rs, tests/**)
//                             must not pass HOME / OIR_CONFIG_DIR / XDG_CONFIG_HOME
//                             literals to std::env::var / var_os (env maps and temp
//                             HOME argument passing stay allowed).
//
// Doc/map drift rules (hard zero, NOT ledger-tracked; each has a selftest):
//   verify-pointer-exists     every `verify:` pointer in docs/features/**/*.ts must
//                             point at a file that exists in the repo;
//   map-gaps-shape            every `gaps:` value must be a non-empty string array;
//   user-version-consistent   schema.rs `PRAGMA user_version = N` must equal every
//                             value mentioned in docs/architecture.md,
//                             docs/features/areas/session.ts and both apps/site
//                             architecture docs (zh + en);
//   version-consistent        Cargo.toml [workspace.package] version must equal the
//                             `version = "X"` literal in docs/features/areas/flags.ts,
//                             every `oir X` in docs/features/map.ts and both apps/site
//                             cli.md docs (zh + en).
//
// Usage: bun run scripts/guardrail.ts [--baseline]
import { existsSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";

export interface ScanFile {
	readonly path: string;
	readonly text: string;
}

export interface Violation {
	readonly rule: string;
	readonly file: string;
	readonly line: number;
}

export interface LedgerRow {
	readonly rule: string;
	readonly file: string;
	readonly count: number;
}

export interface DriftIssue {
	readonly rule: string;
	readonly file: string;
	readonly line: number;
	readonly detail: string;
}

export const RULES: readonly string[] = [
	"no-external-checkout",
	"no-local-paths",
	"no-ignore-without-reason",
	"no-test-real-home",
];

const BASELINE_PATH = "scripts/guardrail-baseline.json";
const SKIP_PREFIXES: readonly string[] = [
	".git/",
	"node_modules/",
	"target/",
	"apps/site/node_modules/",
	"apps/site/dist/",
	"apps/site/.astro/",
];
const TEXT_EXTENSIONS: readonly string[] = [
	".rs",
	".ts",
	".tsx",
	".js",
	".mjs",
	".json",
	".md",
	".toml",
	".yml",
	".yaml",
	".sh",
	".sql",
	".astro",
	".css",
	".html",
	".txt",
	".lock",
];

// Tokens/patterns are assembled from pieces so this file does not trip its own rules.
const EXTERNAL_CHECKOUT_PATTERNS: readonly RegExp[] = [
	new RegExp("\\bOI" + "_SRC\\b"),
	new RegExp("sibling" + " oi\\b"),
	new RegExp("同级" + " oi\\b"),
	new RegExp("~/" + "code/gjuoun/oi\\b"),
];
const LOCAL_PATH_PATTERN = new RegExp("/" + "Users/|(?:^|[\\s\"'\`(\\[])[A-Z]:" + "\\\\");
const TEST_HOME_ENV_PATTERN = new RegExp(
	'env::var(?:_os)?\\s*\\(\\s*"(?:HOME|OIR_CONFIG_DIR|XDG_CONFIG_HOME)"',
);
const IGNORE_ATTR_PATTERN = /#\[ignore/;
const IGNORE_REASON_PATTERN = /#\[ignore\s*=\s*"[^"]+"\]/;

function linesOf(text: string): string[] {
	return text.split("\n");
}

function lineNumberAt(text: string, index: number): number {
	let line = 1;
	for (let i = 0; i < index && i < text.length; i++) {
		if (text[i] === "\n") line++;
	}
	return line;
}

function isCodeOrDocs(path: string): boolean {
	return (
		path.startsWith("apps/") ||
		path.startsWith("scripts/") ||
		path.startsWith(".github/workflows/") ||
		path.startsWith("docs/") ||
		path === "AGENTS.md" ||
		path === "package.json"
	);
}

export function isTestFile(path: string): boolean {
	if (path.startsWith("tests/")) return true;
	if (/(^|\/)tests\//.test(path)) return true;
	const base = path.slice(path.lastIndexOf("/") + 1);
	return base === "tests.rs" || base.endsWith("_tests.rs");
}

export function ruleNoExternalCheckout(file: ScanFile): Violation[] {
	if (!isCodeOrDocs(file.path)) return [];
	const out: Violation[] = [];
	const lines = linesOf(file.text);
	for (let i = 0; i < lines.length; i++) {
		const line = lines[i] ?? "";
		if (EXTERNAL_CHECKOUT_PATTERNS.some((p) => p.test(line))) {
			out.push({ rule: "no-external-checkout", file: file.path, line: i + 1 });
		}
	}
	return out;
}

export function ruleNoLocalPaths(file: ScanFile): Violation[] {
	const out: Violation[] = [];
	const lines = linesOf(file.text);
	for (let i = 0; i < lines.length; i++) {
		if (LOCAL_PATH_PATTERN.test(lines[i] ?? "")) {
			out.push({ rule: "no-local-paths", file: file.path, line: i + 1 });
		}
	}
	return out;
}

export function ruleNoIgnoreWithoutReason(file: ScanFile): Violation[] {
	if (!file.path.startsWith("apps/") || !file.path.endsWith(".rs")) return [];
	const out: Violation[] = [];
	const lines = linesOf(file.text);
	for (let i = 0; i < lines.length; i++) {
		const line = lines[i] ?? "";
		if (line.trimStart().startsWith("//")) continue;
		if (!IGNORE_ATTR_PATTERN.test(line)) continue;
		if (!IGNORE_REASON_PATTERN.test(line)) {
			out.push({ rule: "no-ignore-without-reason", file: file.path, line: i + 1 });
		}
	}
	return out;
}

export function ruleNoTestRealHome(file: ScanFile): Violation[] {
	if (!isTestFile(file.path)) return [];
	const out: Violation[] = [];
	const lines = linesOf(file.text);
	for (let i = 0; i < lines.length; i++) {
		const line = lines[i] ?? "";
		if (line.trimStart().startsWith("//")) continue;
		if (TEST_HOME_ENV_PATTERN.test(line)) {
			out.push({ rule: "no-test-real-home", file: file.path, line: i + 1 });
		}
	}
	return out;
}

export function applyRule(rule: string, file: ScanFile): Violation[] {
	switch (rule) {
		case "no-external-checkout":
			return ruleNoExternalCheckout(file);
		case "no-local-paths":
			return ruleNoLocalPaths(file);
		case "no-ignore-without-reason":
			return ruleNoIgnoreWithoutReason(file);
		case "no-test-real-home":
			return ruleNoTestRealHome(file);
		default:
			return [];
	}
}

type FileLookup = (path: string) => string | undefined;

export function checkUserVersion(get: FileLookup): DriftIssue[] {
	const issues: DriftIssue[] = [];
	const schemaPath = "apps/oir/src/kernel/store/schema.rs";
	const schema = get(schemaPath) ?? "";
	const expectedMatch = /PRAGMA\s+user_version\s*=\s*(\d+)/.exec(schema);
	if (!expectedMatch) {
		issues.push({
			rule: "user-version-consistent",
			file: schemaPath,
			line: 1,
			detail: "missing PRAGMA user_version = N",
		});
		return issues;
	}
	const expected = expectedMatch[1] ?? "";
	const targets = [
		"docs/architecture.md",
		"docs/features/areas/session.ts",
		"apps/site/src/content/docs/architecture.md",
		"apps/site/src/content/docs/en/architecture.md",
	];
	for (const path of targets) {
		const text = get(path);
		if (text === undefined) {
			issues.push({
				rule: "user-version-consistent",
				file: path,
				line: 1,
				detail: "missing file",
			});
			continue;
		}
		const pattern = /user_version\s*(?:=\s*|是\s*|为\s*)?(\d+)/g;
		let seen = false;
		for (const m of text.matchAll(pattern)) {
			seen = true;
			if ((m[1] ?? "") !== expected) {
				issues.push({
					rule: "user-version-consistent",
					file: path,
					line: lineNumberAt(text, m.index ?? 0),
					detail: `user_version ${m[1] ?? ""} != schema ${expected}`,
				});
			}
		}
		if (!seen) {
			issues.push({
				rule: "user-version-consistent",
				file: path,
				line: 1,
				detail: `no user_version value (expected ${expected})`,
			});
		}
	}
	return issues;
}

export function checkVersionConsistent(get: FileLookup): DriftIssue[] {
	const issues: DriftIssue[] = [];
	const cargoPath = "Cargo.toml";
	const cargo = get(cargoPath) ?? "";
	const section = /\[workspace\.package\][\s\S]*?(?=\n\[|$)/.exec(cargo);
	const versionMatch = section ? /^\s*version\s*=\s*"([^"]+)"/m.exec(section[0]) : null;
	if (!versionMatch) {
		issues.push({
			rule: "version-consistent",
			file: cargoPath,
			line: 1,
			detail: "missing [workspace.package] version",
		});
		return issues;
	}
	const expected = versionMatch[1] ?? "";

	const flagsPath = "docs/features/areas/flags.ts";
	const flagsText = get(flagsPath);
	if (flagsText === undefined) {
		issues.push({
			rule: "version-consistent",
			file: flagsPath,
			line: 1,
			detail: "missing file",
		});
	} else {
		const matches = [...flagsText.matchAll(/version = "([^"]+)"/g)];
		if (matches.length === 0) {
			issues.push({
				rule: "version-consistent",
				file: flagsPath,
				line: 1,
				detail: `no version = "X" literal (expected ${expected})`,
			});
		}
		for (const m of matches) {
			if ((m[1] ?? "") !== expected) {
				issues.push({
					rule: "version-consistent",
					file: flagsPath,
					line: lineNumberAt(flagsText, m.index ?? 0),
					detail: `version ${m[1] ?? ""} != Cargo ${expected}`,
				});
			}
		}
	}

	const oirTargets = [
		"docs/features/map.ts",
		"apps/site/src/content/docs/cli.md",
		"apps/site/src/content/docs/en/cli.md",
	];
	for (const path of oirTargets) {
		const text = get(path);
		if (text === undefined) {
			issues.push({
				rule: "version-consistent",
				file: path,
				line: 1,
				detail: "missing file",
			});
			continue;
		}
		const matches = [...text.matchAll(/oir (\d+\.\d+\.\d+)/g)];
		if (matches.length === 0) {
			issues.push({
				rule: "version-consistent",
				file: path,
				line: 1,
				detail: `no oir X.Y.Z mention (expected ${expected})`,
			});
		}
		for (const m of matches) {
			if ((m[1] ?? "") !== expected) {
				issues.push({
					rule: "version-consistent",
					file: path,
					line: lineNumberAt(text, m.index ?? 0),
					detail: `oir ${m[1] ?? ""} != Cargo ${expected}`,
				});
			}
		}
	}
	return issues;
}

export function checkMapPointers(
	get: FileLookup,
	listFiles: () => readonly string[],
	exists: (path: string) => boolean,
): DriftIssue[] {
	const issues: DriftIssue[] = [];
	for (const path of listFiles()) {
		if (!path.startsWith("docs/features/") || !path.endsWith(".ts")) continue;
		const text = get(path);
		if (text === undefined) continue;

		const verifyPattern = /verify:\s*(?:"([^"]+)"|\{[^}]*?file:\s*"([^"]+)")/g;
		const matches = [...text.matchAll(verifyPattern)];
		const verifyKeys = [...text.matchAll(/\bverify\s*:/g)];
		if (matches.length !== verifyKeys.length) {
			issues.push({
				rule: "verify-pointer-exists",
				file: path,
				line: 1,
				detail: "verify must be a string pointer or { file, symbol? }",
			});
		}
		for (const m of matches) {
			const ptr = (m[1] ?? m[2] ?? "").split("#")[0] ?? "";
			if (ptr === "" || !exists(ptr)) {
				issues.push({
					rule: "verify-pointer-exists",
					file: path,
					line: lineNumberAt(text, m.index ?? 0),
					detail: `verify pointer missing: ${ptr}`,
				});
			}
		}

		for (const g of text.matchAll(/gaps:\s*\[((?:"(?:[^"\\]|\\.)*"|[^\]])*)\]/g)) {
			const body = g[1] ?? "";
			const strings = [...body.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((x) => x[1] ?? "");
			const leftover = body
				.replace(/"(?:[^"\\]|\\.)*"/g, "")
				.replace(/[,\s]/g, "");
			if (leftover !== "" || strings.length === 0 || strings.some((s) => s.trim() === "")) {
				issues.push({
					rule: "map-gaps-shape",
					file: path,
					line: lineNumberAt(text, g.index ?? 0),
					detail: "gaps must be a non-empty string array",
				});
			}
		}
	}
	return issues;
}

function parseLedger(text: string): Map<string, number> {
	const counts = new Map<string, number>();
	let parsed: unknown;
	try {
		parsed = JSON.parse(text);
	} catch {
		return counts;
	}
	if (!Array.isArray(parsed)) return counts;
	for (const row of parsed) {
		if (row === null || typeof row !== "object") continue;
		const rec: Record<string, unknown> = { ...row };
		const rule = typeof rec.rule === "string" ? rec.rule : "";
		const file = typeof rec.file === "string" ? rec.file : "";
		const count = typeof rec.count === "number" ? rec.count : 0;
		if (rule === "" || file === "" || count <= 0) continue;
		counts.set(rule + "|" + file, count);
	}
	return counts;
}

function renderLedger(counts: ReadonlyMap<string, number>): string {
	const rows: LedgerRow[] = [];
	for (const [key, count] of counts) {
		if (count <= 0) continue;
		const sep = key.indexOf("|");
		rows.push({ rule: key.slice(0, sep), file: key.slice(sep + 1), count });
	}
	rows.sort((a, b) => (a.rule + "|" + a.file).localeCompare(b.rule + "|" + b.file));
	if (rows.length === 0) return "[]\n";
	return JSON.stringify(rows, null, 2) + "\n";
}

export function compareCounts(
	actual: ReadonlyMap<string, number>,
	ledger: ReadonlyMap<string, number>,
): string[] {
	const keys = new Set<string>();
	for (const key of actual.keys()) keys.add(key);
	for (const key of ledger.keys()) keys.add(key);
	const failures: string[] = [];
	for (const key of [...keys].sort()) {
		const a = actual.get(key) ?? 0;
		const b = ledger.get(key) ?? 0;
		const label = key.replace("|", " ");
		if (a > b) failures.push("FAIL: " + label + " actual=" + a + " baseline=" + b);
		else if (a < b) {
			failures.push(
				"FAIL: stale-baseline " + label + " actual=" + a + " baseline=" + b + " (lower the ledger)",
			);
		}
	}
	return failures;
}

export function baselineRaises(
	next: ReadonlyMap<string, number>,
	old: ReadonlyMap<string, number>,
): string[] {
	const trackedRules = new Set<string>();
	for (const key of old.keys()) {
		trackedRules.add(key.slice(0, key.indexOf("|")));
	}
	const out: string[] = [];
	for (const key of [...next.keys()].sort()) {
		const count = next.get(key) ?? 0;
		const sep = key.indexOf("|");
		const label = key.replace("|", " ");
		const prev = old.get(key);
		if (prev === undefined) {
			if (trackedRules.has(key.slice(0, sep))) {
				out.push("FAIL: baseline-raise " + label + " new-row actual=" + count + " rule-tracked");
			}
			continue;
		}
		if (count > prev) {
			out.push("FAIL: baseline-raise " + label + " actual=" + count + " baseline=" + prev);
		}
	}
	return out;
}

function check(label: string, ok: boolean): boolean {
	console.log((ok ? "PASS: selftest " : "FAIL: selftest ") + label);
	return ok;
}

export function runSelftest(): boolean {
	let ok = true;

	const extBad: ScanFile = {
		path: "scripts/x.ts",
		text: 'const src = process.env.' + "OI" + "_SRC;\n",
	};
	ok = check("no-external-checkout flags external env var", ruleNoExternalCheckout(extBad).length === 1) && ok;
	const siblingBad: ScanFile = {
		path: "docs/x.md",
		text: "path " + "sibling" + " oi" + "/crates\n",
	};
	ok =
		check("no-external-checkout flags sibling repo mention", ruleNoExternalCheckout(siblingBad).length === 1) && ok;
	const cnBad: ScanFile = {
		path: "apps/oir/src/x.rs",
		text: "// " + "同级" + " oi" + " checkout\n",
	};
	ok = check("no-external-checkout flags Chinese sibling mention", ruleNoExternalCheckout(cnBad).length === 1) && ok;
	const extClean: ScanFile = { path: "docs/x.md", text: "local crate only\n" };
	ok = check("no-external-checkout accepts clean docs", ruleNoExternalCheckout(extClean).length === 0) && ok;
	const extOutOfScope: ScanFile = {
		path: "README.md",
		text: "process.env." + "OI" + "_SRC\n",
	};
	ok =
		check("no-external-checkout ignores out-of-scope files", ruleNoExternalCheckout(extOutOfScope).length === 0) &&
		ok;

	const macBad: ScanFile = { path: "docs/x.md", text: "/" + "Users/me/x\n" };
	ok = check("no-local-paths flags macOS home path", ruleNoLocalPaths(macBad).length === 1) && ok;
	const winBad: ScanFile = { path: "docs/x.md", text: "D" + ":" + "\\" + "code\\x\n" };
	ok = check("no-local-paths flags Windows drive path", ruleNoLocalPaths(winBad).length === 1) && ok;
	const pathClean: ScanFile = { path: "docs/x.md", text: "relative/path/file.rs\n" };
	ok = check("no-local-paths accepts relative paths", ruleNoLocalPaths(pathClean).length === 0) && ok;

	const ignoreBad: ScanFile = { path: "apps/oir/src/x.rs", text: "#[ignore]\nfn t() {}\n" };
	ok =
		check(
			"no-ignore-without-reason flags bare #[ignore]",
			ruleNoIgnoreWithoutReason(ignoreBad).length === 1,
		) && ok;
	const ignoreGood: ScanFile = {
		path: "apps/oir/src/x.rs",
		text: '#[ignore = "live gateway"]\nfn t() {}\n',
	};
	ok =
		check(
			"no-ignore-without-reason accepts a reasoned #[ignore]",
			ruleNoIgnoreWithoutReason(ignoreGood).length === 0,
		) && ok;
	const ignoreNonRs: ScanFile = { path: "scripts/x.ts", text: "#[ignore]\n" };
	ok =
		check(
			"no-ignore-without-reason ignores non-Rust files",
			ruleNoIgnoreWithoutReason(ignoreNonRs).length === 0,
		) && ok;

	const homeBad: ScanFile = {
		path: "apps/oir/src/kernel/config/tests.rs",
		text: 'let h = std::env::var("HOME").unwrap();\n',
	};
	ok = check("no-test-real-home flags env::var HOME in a test file", ruleNoTestRealHome(homeBad).length === 1) && ok;
	const homeBad2: ScanFile = {
		path: "apps/oir/tests/foo.rs",
		text: 'let h = std::env::var_os("OIR_CONFIG_DIR");\n',
	};
	ok =
		check(
			"no-test-real-home flags env::var_os OIR_CONFIG_DIR under tests/",
			ruleNoTestRealHome(homeBad2).length === 1,
		) && ok;
	const homeMap: ScanFile = {
		path: "apps/oir/src/kernel/config/tests.rs",
		text: 'let env = ("HOME".to_string(), dir.display().to_string());\n',
	};
	ok =
		check(
			"no-test-real-home allows explicit env maps",
			ruleNoTestRealHome(homeMap).length === 0,
		) && ok;
	const homeProd: ScanFile = {
		path: "apps/oir/src/tools/files/path.rs",
		text: 'std::env::var_os("HOME");\n',
	};
	ok =
		check(
			"no-test-real-home ignores non-test files",
			ruleNoTestRealHome(homeProd).length === 0,
		) && ok;

	const up = compareCounts(new Map([["no-local-paths|x.ts", 2]]), new Map([["no-local-paths|x.ts", 1]]));
	ok = check("ratchet rejects over-baseline", up.length === 1) && ok;
	const stale = compareCounts(new Map([["no-local-paths|x.ts", 0]]), new Map([["no-local-paths|x.ts", 1]]));
	ok = check("ratchet rejects stale ledger (shrink-only)", stale.length === 1) && ok;
	const equal = compareCounts(new Map([["no-local-paths|x.ts", 1]]), new Map([["no-local-paths|x.ts", 1]]));
	ok = check("ratchet accepts exact match", equal.length === 0) && ok;
	const raiseRejected = baselineRaises(new Map([["no-test-real-home|x.rs", 2]]), new Map([["no-test-real-home|x.rs", 1]]));
	ok = check("baseline write rejects a raised count", raiseRejected.length === 1) && ok;
	const newRowRejected = baselineRaises(
		new Map([["no-test-real-home|y.rs", 1]]),
		new Map([["no-test-real-home|x.rs", 1]]),
	);
	ok = check("baseline write rejects a new row for a tracked rule", newRowRejected.length === 1) && ok;
	const newRuleAllowed = baselineRaises(new Map([["fresh-rule|y.rs", 3]]), new Map([["no-test-real-home|x.rs", 1]]));
	ok = check("baseline write allows seeding a new rule once", newRuleAllowed.length === 0) && ok;

	const uvBase: Record<string, string> = {
		"apps/oir/src/kernel/store/schema.rs": "PRAGMA user_version = 2;\n",
		"docs/architecture.md": "user_version=2\n",
		"docs/features/areas/session.ts": "user_version=2\n",
		"apps/site/src/content/docs/architecture.md": "PRAGMA user_version = 2\n",
		"apps/site/src/content/docs/en/architecture.md": "PRAGMA user_version = 2\n",
	};
	const uvGet = (overrides: Record<string, string> = {}): FileLookup => {
		const merged = { ...uvBase, ...overrides };
		return (p: string) => merged[p];
	};
	ok = check("user-version-consistent accepts matching docs", checkUserVersion(uvGet()).length === 0) && ok;
	const uvBad = checkUserVersion(uvGet({ "docs/architecture.md": "user_version=1\n" }));
	ok = check("user-version-consistent flags drifted doc", uvBad.length === 1) && ok;
	const uvMissing = checkUserVersion(uvGet({ "docs/architecture.md": "no mention\n" }));
	ok = check("user-version-consistent flags a doc with no value", uvMissing.length === 1) && ok;

	const verBase: Record<string, string> = {
		"Cargo.toml": '[workspace.package]\nversion = "1.2.3"\n',
		"docs/features/areas/flags.ts": '\t\tapi: \'version = "1.2.3"\',\n',
		"docs/features/map.ts": '\t\texpect: "oir --version → oir 1.2.3",\n',
		"apps/site/src/content/docs/cli.md": "version (`oir 1.2.3`)\n",
		"apps/site/src/content/docs/en/cli.md": "version (`oir 1.2.3`)\n",
	};
	const verGet = (overrides: Record<string, string> = {}): FileLookup => {
		const merged = { ...verBase, ...overrides };
		return (p: string) => merged[p];
	};
	ok = check("version-consistent accepts matching versions", checkVersionConsistent(verGet()).length === 0) && ok;
	const verFlags = checkVersionConsistent(verGet({ "docs/features/areas/flags.ts": 'api: \'version = "1.2.4"\'\n' }));
	ok = check("version-consistent flags flags.ts drift", verFlags.length === 1) && ok;
	const verSite = checkVersionConsistent(verGet({ "apps/site/src/content/docs/en/cli.md": "(`oir 1.2.4`)\n" }));
	ok = check("version-consistent flags site cli.md drift", verSite.length === 1) && ok;
	const verMap = checkVersionConsistent(verGet({ "docs/features/map.ts": "prints oir 1.2.4\n" }));
	ok = check("version-consistent flags map.ts drift", verMap.length === 1) && ok;

	const mapGood = {
		"docs/features/map.ts": '\tverify: "docs/guardrails.md",\n\tgaps: ["one open gap"],\n',
	};
	const mapGet = (files: Record<string, string>): FileLookup => (p: string) => files[p];
	const listOf = (files: Record<string, string>) => (): readonly string[] => Object.keys(files);
	const existsOk = (p: string): boolean => p === "docs/guardrails.md";
	ok =
		check(
			"verify-pointer-exists accepts an existing pointer and valid gaps",
			checkMapPointers(mapGet(mapGood), listOf(mapGood), existsOk).length === 0,
		) && ok;
	const mapBadVerify = {
		"docs/features/map.ts": '\tverify: "docs/missing.md",\n\tgaps: ["one open gap"],\n',
	};
	ok =
		check(
			"verify-pointer-exists flags a missing file",
			checkMapPointers(mapGet(mapBadVerify), listOf(mapBadVerify), existsOk).length === 1,
		) && ok;
	const mapBadGaps = {
		"docs/features/map.ts": '\tverify: "docs/guardrails.md",\n\tgaps: [],\n',
	};
	ok =
		check(
			"map-gaps-shape flags an empty gaps array",
			checkMapPointers(mapGet(mapBadGaps), listOf(mapBadGaps), existsOk).length === 1,
		) && ok;
	const mapEmptyString = {
		"docs/features/map.ts": '\tverify: "docs/guardrails.md",\n\tgaps: ["  "],\n',
	};
	ok =
		check(
			"map-gaps-shape flags a blank gap string",
			checkMapPointers(mapGet(mapEmptyString), listOf(mapEmptyString), existsOk).length === 1,
		) && ok;

	return ok;
}

function readText(full: string): string {
	if (!existsSync(full)) return "";
	const value: unknown = readFileSync(full, "utf8");
	return typeof value === "string" ? value : "";
}

function collectFiles(root: string): string[] {
	const glob = new Bun.Glob("**/*");
	const all: string[] = [...glob.scanSync({ cwd: root, onlyFiles: true, dot: true })];
	return all
		.map((p: string) => p.replace(/\\/g, "/"))
		.filter((p: string) => !SKIP_PREFIXES.some((prefix) => p.startsWith(prefix)))
		.filter((p: string) => TEXT_EXTENSIONS.some((ext) => p.endsWith(ext)))
		.sort();
}

async function runScan(root: string, writeBaseline: boolean): Promise<boolean> {
	const files = collectFiles(root);
	const texts = new Map<string, string>();
	for (const path of files) texts.set(path, readText(join(root, path)));

	const counts = new Map<string, number>();
	const perRule = new Map<string, number>();
	for (const rule of RULES) perRule.set(rule, 0);

	if (!writeBaseline) {
		let driftFail = false;
		const get: FileLookup = (p: string) => texts.get(p);
		const driftIssues: DriftIssue[] = [
			...checkMapPointers(get, () => files, (p: string) => existsSync(join(root, p))),
			...checkUserVersion(get),
			...checkVersionConsistent(get),
		];
		for (const issue of driftIssues) {
			console.log(`FAIL: ${issue.rule} ${issue.file}:${issue.line} ${issue.detail}`);
			driftFail = true;
		}
		if (!driftFail) console.log("PASS: drift checks verify-pointer-exists map-gaps-shape user-version-consistent version-consistent");
		if (driftFail) return false;
	}

	for (const path of files) {
		const text = texts.get(path) ?? "";
		const file: ScanFile = { path, text };
		for (const rule of RULES) {
			const violations = applyRule(rule, file);
			if (violations.length === 0) continue;
			perRule.set(rule, (perRule.get(rule) ?? 0) + violations.length);
			const key = rule + "|" + path;
			counts.set(key, (counts.get(key) ?? 0) + violations.length);
		}
	}

	if (writeBaseline) {
		const oldLedger = parseLedger(readText(join(root, BASELINE_PATH)));
		const raises = baselineRaises(counts, oldLedger);
		if (raises.length > 0) {
			for (const line of raises) console.log(line);
			return false;
		}
		await Bun.write(join(root, BASELINE_PATH), renderLedger(counts));
		console.log("WROTE: baseline " + BASELINE_PATH + " rows=" + counts.size);
		return true;
	}

	const ledger = parseLedger(readText(join(root, BASELINE_PATH)));
	const failures = compareCounts(counts, ledger);
	if (failures.length > 0) {
		for (const line of failures) console.log(line);
		return false;
	}
	console.log(
		"PASS: guardrail scan files=" +
			files.length +
			" rules=" +
			RULES.length +
			" baseline_rows=" +
			ledger.size,
	);
	for (const rule of RULES) {
		console.log("PASS: rule " + rule + " violations=" + (perRule.get(rule) ?? 0));
	}
	for (const [key, count] of [...ledger.entries()].sort()) {
		console.log("PASS: baseline " + key.replace("|", " ") + " count=" + count);
	}
	return true;
}

const args: string[] = Bun.argv.slice(2);
const root = resolve(process.cwd());
const selftestOk = runSelftest();
const scanOk = await runScan(root, args.includes("--baseline"));
if (selftestOk && scanOk) {
	console.log("GUARDRAIL PASS");
	process.exit(0);
} else {
	console.log("GUARDRAIL FAIL");
	process.exit(1);
}