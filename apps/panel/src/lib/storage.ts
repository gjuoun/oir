// Persistence of daemon connections in `localStorage` (injected in tests).
import type { StorageLike, StoredConnection } from "./types.ts";

export class MemoryStorage implements StorageLike {
	private map = new Map<string, string>();
	getItem(key: string): string | null {
		return this.map.get(key) ?? null;
	}
	setItem(key: string, value: string): void {
		this.map.set(key, value);
	}
	removeItem(key: string): void {
		this.map.delete(key);
	}
}

export const CONNECTIONS_KEY = "oir.daemons.v1";
export function tokenKeyForOrigin(origin: string): string {
	return `oir.daemon.token:${origin}`;
}

/** Browser `localStorage` when present, otherwise an in-memory store. */
export function defaultStorage(): StorageLike {
	const ls = (globalThis as { localStorage?: StorageLike }).localStorage;
	if (ls) {
		try {
			ls.getItem("oir.probe");
			return ls;
		} catch {
			// Storage blocked (private mode etc.): fall through to memory.
		}
	}
	return new MemoryStorage();
}

export function loadConnections(storage: StorageLike): StoredConnection[] {
	try {
		const raw = storage.getItem(CONNECTIONS_KEY);
		if (!raw) return [];
		const parsed: unknown = JSON.parse(raw);
		if (!Array.isArray(parsed)) return [];
		const out: StoredConnection[] = [];
		for (const item of parsed) {
			if (item && typeof item === "object") {
				const rec = item as Record<string, unknown>;
				if (typeof rec.baseUrl === "string" && rec.baseUrl) {
					out.push({
						baseUrl: rec.baseUrl,
						token: typeof rec.token === "string" ? rec.token : "",
					});
				}
			}
		}
		return out;
	} catch {
		return [];
	}
}

export function saveConnections(storage: StorageLike, list: readonly StoredConnection[]): void {
	storage.setItem(CONNECTIONS_KEY, JSON.stringify(list));
}

/** Insert or replace one connection, persisting the whole list. */
export function upsertConnection(
	storage: StorageLike,
	conn: StoredConnection,
): StoredConnection[] {
	const list = loadConnections(storage).filter((c) => c.baseUrl !== conn.baseUrl);
	list.push(conn);
	saveConnections(storage, list);
	return list;
}

export function removeConnection(storage: StorageLike, baseUrl: string): StoredConnection[] {
	const list = loadConnections(storage).filter((c) => c.baseUrl !== baseUrl);
	saveConnections(storage, list);
	return list;
}

export function getTokenForOrigin(storage: StorageLike, origin: string): string | null {
	return storage.getItem(tokenKeyForOrigin(origin));
}

export function setTokenForOrigin(storage: StorageLike, origin: string, token: string): void {
	storage.setItem(tokenKeyForOrigin(origin), token);
}

/**
 * The token from a URL *fragment* (`#token=…`) only. A `?token=` query
 * parameter is deliberately ignored: query strings leak into logs and
 * history, fragments do not reach the server.
 */
export function parseFragmentToken(input: string): string | null {
	const hashIdx = input.indexOf("#");
	if (hashIdx < 0) return null;
	const fragment = input.slice(hashIdx + 1);
	if (!fragment) return null;
	const params = new URLSearchParams(fragment);
	const token = params.get("token");
	return token ? token : null;
}

/** The same URL with its fragment removed (token stripped after bootstrap). */
export function stripFragment(url: string): string {
	const idx = url.indexOf("#");
	return idx >= 0 ? url.slice(0, idx) : url;
}