// Quickstart consumer of @oir/sdk: prints version/health and sessions.list.
import { readFile } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";
import { OirClient } from "@oir/sdk";

interface DaemonFile {
  addr?: string;
  port?: number;
  token?: string;
}

interface Endpoint {
  baseUrl: string;
  token: string;
}

const USAGE =
  "usage: bun run src/index.ts <baseUrl> <token> (or set OIR_BASE_URL / OIR_TOKEN, or start a daemon so daemon.json exists)";

function daemonPort(daemon: DaemonFile): string | null {
  if (typeof daemon.port === "number" && Number.isInteger(daemon.port) && daemon.port > 0) {
    return String(daemon.port);
  }
  if (typeof daemon.addr === "string") {
    const port = daemon.addr.slice(daemon.addr.lastIndexOf(":") + 1);
    if (/^[0-9]+$/.test(port)) {
      return port;
    }
  }
  return null;
}

async function readDaemon(path: string): Promise<Endpoint | null> {
  let raw: string;
  try {
    raw = await readFile(path, "utf8");
  } catch {
    return null;
  }
  try {
    const daemon = JSON.parse(raw) as DaemonFile;
    const port = daemonPort(daemon);
    if (port === null) {
      return null;
    }
    return { baseUrl: `http://127.0.0.1:${port}`, token: daemon.token ?? "" };
  } catch {
    return null;
  }
}

async function discover(): Promise<Endpoint | null> {
  const home = homedir();
  const profile = process.env.OIR_PROFILE ?? "default";
  const candidates = [
    join(home, ".oir", "profile", profile, "daemon.json"),
    join(home, ".oir", "daemon.json"),
  ];
  for (const path of candidates) {
    const endpoint = await readDaemon(path);
    if (endpoint) {
      return endpoint;
    }
  }
  return null;
}

async function resolveEndpoint(args: string[]): Promise<Endpoint> {
  const argBaseUrl = args[0];
  const argToken = args[1];
  const envBaseUrl = process.env.OIR_BASE_URL;
  const envToken = process.env.OIR_TOKEN;
  const explicitBaseUrl = argBaseUrl ?? envBaseUrl;
  if (explicitBaseUrl) {
    let token = argToken ?? envToken;
    if (token === undefined) {
      const found = await discover();
      token = found?.token ?? "";
    }
    if (!token) {
      throw new Error(`no token given; ${USAGE}`);
    }
    return { baseUrl: explicitBaseUrl, token };
  }
  const found = await discover();
  if (!found) {
    const profile = process.env.OIR_PROFILE ?? "default";
    throw new Error(
      `no baseUrl given and no daemon.json found (~/.oir/profile/${profile}/daemon.json, ~/.oir/daemon.json); ${USAGE}`,
    );
  }
  const token = argToken ?? envToken ?? found.token;
  if (!token) {
    throw new Error(`no token found in daemon.json; ${USAGE}`);
  }
  return { baseUrl: found.baseUrl, token };
}

async function main(): Promise<void> {
  const { baseUrl, token } = await resolveEndpoint(process.argv.slice(2));
  const client = new OirClient({ baseUrl, token });
  const version = await client.version();
  const health = await client.health();
  const sessions = await client.sessions.list();
  const summary = {
    version,
    health,
    count: sessions.count,
    sessions: sessions.sessions.map((s) => ({ id: s.id, title: s.title })),
  };
  process.stdout.write(`${JSON.stringify(summary, null, 2)}\n`);
}

main().catch((err: unknown) => {
  const message = err instanceof Error ? err.message : String(err);
  process.stderr.write(`sdk-example: ${message}\n`);
  process.exitCode = 1;
});
