// Contract-test harness: real oir daemon binary, per-test temp tree,
// explicit child env map, and a tiny mock completions SSE server.
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { OirError, type StreamEvent } from "@oir/sdk";

const REPO_ROOT = resolve(import.meta.dir, "..", "..", "..");
const PATH_VALUE = process.env.PATH ?? "/usr/local/bin:/usr/bin:/bin";

export interface DaemonInfo {
  readonly port: number;
  readonly token: string;
  readonly pid: number;
  readonly baseUrl: string;
}

export interface RunResult {
  readonly exitCode: number;
  readonly stdout: string;
  readonly stderr: string;
}

export interface ContractHarness {
  readonly oirBin: string;
  readonly root: string;
  readonly cfg: string;
  readonly home: string;
  readonly work: string;
  runOir(args: readonly string[]): Promise<RunResult>;
  runPrompt(prompt: string): Promise<void>;
  daemon(): Promise<DaemonInfo>;
}

export interface MockLlm {
  readonly baseUrl: string;
  readonly apiUrl: string;
  stop(): void;
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolveSleep) => {
    setTimeout(resolveSleep, ms);
  });
}

function readText(path: string): string | null {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return null;
  }
}

export function resolveOirBin(): string {
  const candidates: string[] = [];
  const explicit = process.env.OIR_BIN;
  if (explicit) candidates.push(explicit);
  const targetDir = process.env.CARGO_TARGET_DIR;
  if (targetDir) candidates.push(join(targetDir, "debug", "oir"));
  candidates.push(join(REPO_ROOT, "target", "debug", "oir"));
  for (const candidate of candidates) {
    if (existsSync(candidate)) return candidate;
  }
  throw new Error(
    `oir binary not found: set OIR_BIN or build with cargo build -p oir (checked: ${candidates.join(", ")})`,
  );
}

export function startMockLlm(): MockLlm {
  const chunk = (payload: unknown): string => `data: ${JSON.stringify(payload)}\n\n`;
  const sse =
    chunk({
      id: "mock",
      model: "m",
      choices: [{ delta: { role: "assistant", content: "contract-ok" }, finish_reason: null }],
      usage: null,
    }) +
    chunk({
      id: "mock",
      model: "m",
      choices: [{ delta: {}, finish_reason: "stop" }],
      usage: null,
    }) +
    chunk({
      id: "mock",
      model: "m",
      choices: [],
      usage: { prompt_tokens: 3, completion_tokens: 2 },
    }) +
    "data: [DONE]\n\n";
  const server = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    async fetch(req) {
      await req.text();
      return new Response(sse, {
        status: 200,
        headers: { "content-type": "text/event-stream", "cache-control": "no-cache" },
      });
    },
  });
  const origin = `http://127.0.0.1:${server.port}`;
  return {
    baseUrl: origin,
    apiUrl: `${origin}/v1`,
    stop() {
      server.stop(true);
    },
  };
}

async function readDaemonJson(cfg: string, timeoutMs = 5000): Promise<DaemonInfo> {
  const path = join(cfg, "daemon.json");
  const deadline = Date.now() + timeoutMs;
  let last = "missing";
  for (;;) {
    const text = readText(path);
    if (text !== null) {
      try {
        const parsed = JSON.parse(text) as { port?: unknown; token?: unknown; pid?: unknown };
        if (
          typeof parsed.port === "number" &&
          parsed.port > 0 &&
          typeof parsed.token === "string" &&
          parsed.token.length > 0 &&
          typeof parsed.pid === "number"
        ) {
          return {
            port: parsed.port,
            token: parsed.token,
            pid: parsed.pid,
            baseUrl: `http://127.0.0.1:${parsed.port}`,
          };
        }
        last = "incomplete daemon.json";
      } catch (e) {
        last = e instanceof Error ? e.message : String(e);
      }
    }
    if (Date.now() >= deadline) throw new Error(`timed out reading ${path}: ${last}`);
    await sleep(25);
  }
}

function readPidBestEffort(cfg: string): number | null {
  const fromJson = readText(join(cfg, "daemon.json"));
  if (fromJson !== null) {
    try {
      const parsed = JSON.parse(fromJson) as { pid?: unknown };
      if (typeof parsed.pid === "number" && Number.isInteger(parsed.pid) && parsed.pid > 1) {
        return parsed.pid;
      }
    } catch {
      // fall through to the pid file
    }
  }
  const fromPid = readText(join(cfg, "daemon.pid"));
  if (fromPid === null) return null;
  const pid = Number.parseInt(fromPid.trim(), 10);
  return Number.isInteger(pid) && pid > 1 ? pid : null;
}

function isAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

function tryKill(pid: number, signal: "SIGTERM" | "SIGKILL"): boolean {
  try {
    process.kill(pid, signal);
    return true;
  } catch {
    return false;
  }
}

function signalGroup(pid: number, signal: "SIGTERM" | "SIGKILL"): void {
  if (!tryKill(-pid, signal)) tryKill(pid, signal);
}

async function stopDaemon(pid: number): Promise<void> {
  if (!Number.isInteger(pid) || pid <= 1) return;
  signalGroup(pid, "SIGTERM");
  const deadline = Date.now() + 3000;
  while (Date.now() < deadline) {
    if (!isAlive(pid)) return;
    await sleep(25);
  }
  signalGroup(pid, "SIGKILL");
  const killDeadline = Date.now() + 1000;
  while (Date.now() < killDeadline) {
    if (!isAlive(pid)) return;
    await sleep(25);
  }
}

export async function withContract(
  run: (harness: ContractHarness) => Promise<void>,
): Promise<void> {
  const oirBin = resolveOirBin();
  const root = mkdtempSync(join(tmpdir(), "oir-sdk-contract-"));
  const cfg = join(root, "cfg");
  const home = join(root, "home");
  const work = join(root, "work");
  mkdirSync(cfg, { recursive: true });
  mkdirSync(home, { recursive: true });
  mkdirSync(work, { recursive: true });
  const mock = startMockLlm();
  let daemonPid: number | null = null;
  const childEnv: Record<string, string> = { PATH: PATH_VALUE, HOME: home, OIR_CONFIG_DIR: cfg };
  const runOir = async (args: readonly string[]): Promise<RunResult> => {
    const proc = Bun.spawn([oirBin, ...args], {
      cwd: work,
      env: childEnv,
      stdin: "ignore",
      stdout: "pipe",
      stderr: "pipe",
      timeout: 30_000,
    });
    const [stdout, stderr, exitCode] = await Promise.all([
      new Response(proc.stdout).text(),
      new Response(proc.stderr).text(),
      proc.exited,
    ]);
    return { exitCode, stdout, stderr };
  };
  const harness: ContractHarness = {
    oirBin,
    root,
    cfg,
    home,
    work,
    runOir,
    async runPrompt(prompt: string): Promise<void> {
      const result = await runOir(["-p", prompt]);
      if (result.exitCode !== 0) {
        throw new Error(`oir -p failed (${result.exitCode}): ${result.stderr}`);
      }
    },
    async daemon(): Promise<DaemonInfo> {
      const info = await readDaemonJson(cfg);
      daemonPid = info.pid;
      return info;
    },
  };
  try {
    writeFileSync(
      join(cfg, "config.json"),
      JSON.stringify({
        model: "m",
        providers: { p: { api: "openai-compatible", base_url: mock.apiUrl, api_key: "k" } },
        models: { m: { provider: "p" } },
      }),
    );
    await run(harness);
  } finally {
    mock.stop();
    const pid = daemonPid ?? readPidBestEffort(cfg);
    if (pid !== null) await stopDaemon(pid);
    rmSync(root, { recursive: true, force: true });
  }
}

export async function expectOirError(run: () => Promise<unknown>): Promise<OirError> {
  try {
    await run();
  } catch (e) {
    if (e instanceof OirError) return e;
    throw e;
  }
  throw new Error("expected an OirError, but the call resolved");
}

function nextWithTimeout(
  iterator: AsyncIterator<StreamEvent>,
  label: string,
  timeoutMs: number,
): Promise<IteratorResult<StreamEvent>> {
  return new Promise<IteratorResult<StreamEvent>>((resolveNext, rejectNext) => {
    const timer = setTimeout(() => {
      rejectNext(new Error(`timed out after ${timeoutMs}ms waiting for ${label}`));
    }, timeoutMs);
    iterator.next().then(
      (result) => {
        clearTimeout(timer);
        resolveNext(result);
      },
      (err: unknown) => {
        clearTimeout(timer);
        rejectNext(err);
      },
    );
  });
}

async function closeIterator(iterator: AsyncIterator<StreamEvent>): Promise<void> {
  const ret = iterator.return;
  if (!ret) return;
  try {
    await Promise.race([ret.call(iterator), sleep(500)]);
  } catch {
    return;
  }
}

export async function takeEvents(
  iterable: AsyncIterable<StreamEvent>,
  count: number,
  label: string,
  timeoutMs = 8000,
): Promise<StreamEvent[]> {
  const out: StreamEvent[] = [];
  const iterator = iterable[Symbol.asyncIterator]();
  try {
    while (out.length < count) {
      const next = await nextWithTimeout(iterator, label, timeoutMs);
      if (next.done) break;
      out.push(next.value);
    }
  } finally {
    await closeIterator(iterator);
  }
  return out;
}
