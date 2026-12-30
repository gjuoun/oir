// Daemon REST client + fragment bootstrap. Entry point of the client lib:
// re-exports the types, SSE machinery, storage helpers and the store.
import { DaemonError, redactToken } from "./errors.ts";
import {
	getTokenForOrigin,
	parseFragmentToken,
	setTokenForOrigin,
	stripFragment,
	upsertConnection,
	defaultStorage,
} from "./storage.ts";
import { StreamConnection, normalizeBaseUrl, stripTrailingSlashes, type StreamConnectionOptions } from "./sse.ts";
import type {
	FetchFn,
	SessionEventsResponse,
	SessionJobsResponse,
	SessionSummary,
	SessionsResponse,
	StorageLike,
} from "./types.ts";

export * from "./types.ts";
export * from "./errors.ts";
export * from "./storage.ts";
export { SseParser, parseSseFrames, buildStreamRequest, backoffDelay, StreamConnection, DEFAULT_BACKOFF } from "./sse.ts";
export { normalizeBaseUrl };
export type { StreamConnectionOptions, StreamStatusListener } from "./sse.ts";
export { ConnectionStore } from "./store.ts";
export * from "./detail.ts";
export type { ConnectionState, StoreDeps } from "./store.ts";

// normalizeBaseUrl is defined in sse.ts (imported + re-exported above)
// so both DaemonClient and StreamConnection constructors share the
// one implementation that drops any ?query/#fragment from baseUrl.

export function originOf(url: string): string {
	try {
		return new URL(url).origin;
	} catch {
		return stripTrailingSlashes(url);
	}
}

export interface DaemonClientOptions {
	baseUrl: string;
	token?: string;
	fetchFn?: FetchFn;
}

export class DaemonClient {
	readonly baseUrl: string;
	// #private (not just TS-private): the credential must not be an
	// enumerable/accessible property if the client object is logged
	// or dumped. Only headers()/stream() below read it.
	#token: string | undefined;
	private readonly fetchFn: FetchFn;

	constructor(opts: DaemonClientOptions) {
		this.baseUrl = normalizeBaseUrl(opts.baseUrl);
		this.#token = opts.token || undefined;
		this.fetchFn = opts.fetchFn ?? ((url, init) => fetch(url, init));
	}

	private headers(): Record<string, string> {
		const headers: Record<string, string> = { Accept: "application/json" };
		if (this.#token) headers.Authorization = `Bearer ${this.#token}`;
		return headers;
	}

	private async requestJson(path: string): Promise<unknown> {
		const url = `${this.baseUrl}${path}`;
		let resp: Awaited<ReturnType<FetchFn>>;
		try {
			resp = await this.fetchFn(url, { method: "GET", headers: this.headers() });
		} catch (e) {
			const raw = e instanceof Error ? e.message : String(e);
			throw new DaemonError(0, "network", redactToken(this.#token, `network error: ${raw}`));
		}
		if (!resp.ok) {
			const body = await resp.text().catch(() => "");
			const msg = redactToken(this.#token, body ? body.slice(0, 200) : resp.statusText ?? "");
			if (resp.status === 401) {
				throw new DaemonError(401, "unauthorized", `unauthorized (401)${msg ? `: ${msg}` : ""}`);
			}
			throw new DaemonError(resp.status, "http", `request failed (${resp.status})${msg ? `: ${msg}` : ""}`);
		}
		try {
			return await resp.json();
		} catch {
			return JSON.parse(await resp.text()) as unknown;
		}
	}

	async listSessions(limit?: number): Promise<SessionsResponse> {
		const qs = limit !== undefined ? `?limit=${encodeURIComponent(String(limit))}` : "";
		return (await this.requestJson(`/api/sessions${qs}`)) as SessionsResponse;
	}

	async getSession(id: string): Promise<SessionSummary> {
		return (await this.requestJson(`/api/sessions/${encodeURIComponent(id)}`)) as SessionSummary;
	}

	async getSessionEvents(
		id: string,
		opts?: { sinceSeq?: number; limit?: number },
	): Promise<SessionEventsResponse> {
		const params = new URLSearchParams();
		if (opts?.sinceSeq !== undefined) params.set("since_seq", String(opts.sinceSeq));
		if (opts?.limit !== undefined) params.set("limit", String(opts.limit));
		const qs = params.toString();
		return (await this.requestJson(
			`/api/sessions/${encodeURIComponent(id)}/events${qs ? `?${qs}` : ""}`,
		)) as SessionEventsResponse;
	}

	async getSessionJobs(id: string): Promise<SessionJobsResponse> {
		return (await this.requestJson(
			`/api/sessions/${encodeURIComponent(id)}/jobs`,
		)) as SessionJobsResponse;
	}

	/** Open the SSE stream for this daemon (fetch streaming, see sse.ts). */
	stream(opts?: Omit<StreamConnectionOptions, "baseUrl" | "token" | "fetchFn">): StreamConnection {
		return new StreamConnection({
			...opts,
			baseUrl: this.baseUrl,
			token: this.#token,
			fetchFn: this.fetchFn,
		});
	}
}

export interface LocationLike {
	href: string;
	origin?: string;
	/** `history.replaceState` equivalent: swaps the URL without reloading. */
	replaceState?: (url: string) => void;
}

export interface BootstrapResult {
	token: string;
	origin: string;
	baseUrl: string;
	cleanedUrl: string;
}

/**
 * Fragment bootstrap: read `#token=…`, store it against the page origin
 * (the daemon origin when `oir ui` opens `/#token=`, and register the
 * connection for persistence), then strip the fragment via replaceState
 * so the token never sits in the address bar or history. A `?token=`
 * query parameter is ignored by design. Returns null when there is no
 * fragment token.
 */
export function bootstrapFromFragment(
	location: LocationLike,
	storage: StorageLike = defaultStorage(),
): BootstrapResult | null {
	const token = parseFragmentToken(location.href);
	if (!token) return null;
	const origin = location.origin ?? originOf(location.href);
	setTokenForOrigin(storage, origin, token);
	upsertConnection(storage, { baseUrl: origin, token });
	const cleanedUrl = stripFragment(location.href);
	location.replaceState?.(cleanedUrl);
	return { token, origin, baseUrl: origin, cleanedUrl };
}

/**
 * The browser's current location, when running in one. The NSH web
 * runtime has no real `location`/`history` globals (it can surface a
 * bogus href/origin such as `"null"`), so reject anything that is not
 * an absolute http(s) URL with a real origin instead of letting it
 * poison the connection list. App code should prefer `UrlScheme`.
 */
export function browserLocation(): LocationLike | null {
	const g = globalThis as {
		location?: { href: string; origin: string };
		history?: { replaceState?: (data: unknown, unused: string, url?: string) => void };
	};
	const href = g.location?.href;
	if (!href || !/^https?:\/\//i.test(href)) return null;
	const origin = originOf(href);
	if (!origin || origin === "null") return null;
	return {
		href,
		origin: g.location?.origin && g.location.origin !== "null" ? g.location.origin : origin,
		replaceState: (url) => g.history?.replaceState?.(null, "", url),
	};
}

/**
 * Same-origin self-connection: the persisted token for this origin, if
 * any. Manual multi-daemon entries live in the connection list instead.
 */
export function sameOriginConnection(
	location: LocationLike,
	storage: StorageLike = defaultStorage(),
): { baseUrl: string; token: string } {
	const origin = location.origin ?? originOf(location.href);
	return { baseUrl: origin, token: getTokenForOrigin(storage, origin) ?? "" };
}