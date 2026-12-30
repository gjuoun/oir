// Connection store: per-daemon status (connecting/connected/error),
// persisted connections, and stream-event dispatch to subscribers.
import { DaemonClient, bootstrapFromFragment, browserLocation, normalizeBaseUrl, sameOriginConnection, type LocationLike } from "./client.ts";
import { redactToken } from "./errors.ts";
import { StreamConnection } from "./sse.ts";
import {
	defaultStorage,
	loadConnections,
	removeConnection,
	upsertConnection,
} from "./storage.ts";
import type {
	ConnectionStatus,
	FetchFn,
	SleepFn,
	BackoffOptions,
	StoredConnection,
	StorageLike,
	StreamEvent,
	StreamResume,
} from "./types.ts";

export interface ConnectionState {
	baseUrl: string;
	status: ConnectionStatus;
	/** Redacted, token-free error text; absent unless status is error. */
	error?: string;
	lastEventId?: string;
}

export interface StoreDeps {
	storage?: StorageLike;
	fetchFn?: FetchFn;
	sleep?: SleepFn;
	backoff?: BackoffOptions;
}

export class ConnectionStore {
	private readonly storage: StorageLike;
	private readonly fetchFn?: FetchFn;
	private readonly sleep?: SleepFn;
	private readonly backoff?: BackoffOptions;
	private readonly states = new Map<string, ConnectionState>();
	private readonly streams = new Map<string, StreamConnection>();
	private readonly stateListeners = new Set<(states: ConnectionState[]) => void>();
	private readonly eventListeners = new Set<(baseUrl: string, event: StreamEvent) => void>();

	constructor(deps: StoreDeps = {}) {
		this.storage = deps.storage ?? defaultStorage();
		this.fetchFn = deps.fetchFn;
		this.sleep = deps.sleep;
		this.backoff = deps.backoff;
		for (const conn of loadConnections(this.storage)) {
			this.states.set(conn.baseUrl, { baseUrl: conn.baseUrl, status: "disconnected" });
		}
	}

	getSnapshot(): ConnectionState[] {
		return [...this.states.values()].map((s) => ({ ...s }));
	}

	subscribe(listener: (states: ConnectionState[]) => void): () => void {
		this.stateListeners.add(listener);
		return () => this.stateListeners.delete(listener);
	}

	onEvent(listener: (baseUrl: string, event: StreamEvent) => void): () => void {
		this.eventListeners.add(listener);
		return () => this.eventListeners.delete(listener);
	}

	listConnections(): StoredConnection[] {
		return loadConnections(this.storage);
	}

	private setState(baseUrl: string, patch: Partial<ConnectionState>): void {
		const prev = this.states.get(baseUrl) ?? { baseUrl, status: "disconnected" as ConnectionStatus };
		const next: ConnectionState = { ...prev, ...patch, baseUrl };
		if (next.status !== "error") delete next.error;
		this.states.set(baseUrl, next);
		for (const fn of this.stateListeners) fn(this.getSnapshot());
	}

	/** Persist a manually entered daemon (URL + token) and register it. */
	addConnection(baseUrl: string, token: string): ConnectionState {
		const normalized = normalizeBaseUrl(baseUrl);
		upsertConnection(this.storage, { baseUrl: normalized, token: token ?? "" });
		this.setState(normalized, { status: this.states.get(normalized)?.status ?? "disconnected" });
		return this.states.get(normalized)!;
	}

	removeConnection(baseUrl: string): void {
		const normalized = stripSafe(baseUrl);
		this.disconnect(normalized);
		removeConnection(this.storage, normalized);
		this.states.delete(normalized);
		for (const fn of this.stateListeners) fn(this.getSnapshot());
	}

	/**
	 * Fragment bootstrap, then same-origin self-connect from whatever
	 * token is stored for this origin. No-op outside a browser location.
	 */
	bootstrap(location?: LocationLike): ConnectionState[] {
		const loc = location ?? browserLocation();
		if (!loc) return this.getSnapshot();
		const bootstrapped = bootstrapFromFragment(loc, this.storage);
		if (bootstrapped) {
			this.states.set(bootstrapped.baseUrl, {
				baseUrl: bootstrapped.baseUrl,
				status: "disconnected",
			});
		}
		const self = sameOriginConnection(loc, this.storage);
		if (bootstrapped || self.token) {
			this.addConnection(self.baseUrl, self.token || bootstrapped?.token || "");
		} else if (!this.states.has(self.baseUrl)) {
			// Register the same-origin daemon even before a token is added:
			// the form can then fill it in without retyping the URL.
			this.states.set(self.baseUrl, { baseUrl: self.baseUrl, status: "disconnected" });
		}
		for (const fn of this.stateListeners) fn(this.getSnapshot());
		return this.getSnapshot();
	}

	/** Start (or restart) the SSE stream for one persisted connection. */
	connect(baseUrl: string, resume?: StreamResume): StreamConnection {
		const normalized = normalizeBaseUrl(baseUrl);
		const conn =
			loadConnections(this.storage).find((c) => c.baseUrl === normalized) ??
			// Same-origin defaults to the origin itself as base URL.
			{ baseUrl: normalized, token: "" };
		this.disconnect(normalized);
		const token = conn.token || undefined;
		const stream = new StreamConnection({
			baseUrl: normalized,
			token,
			fetchFn: this.fetchFn,
			sleep: this.sleep,
			backoff: this.backoff,
			resume,
			onStatus: (status, error) => {
				if (status === "error") {
					this.setState(normalized, {
						status: "error",
						error: redactToken(token, error ?? "stream error"),
					});
				} else {
					this.setState(normalized, { status });
				}
			},
			onEvent: (event) => {
				if (event.id !== undefined) {
					this.setState(normalized, { status: "connected", lastEventId: event.id });
				}
				for (const fn of this.eventListeners) fn(normalized, event);
			},
		});
		this.streams.set(normalized, stream);
		const running = stream.start();
		running.catch((e: unknown) => {
			const raw = e instanceof Error ? e.message : String(e);
			this.setState(normalized, {
				status: "error",
				error: redactToken(token, raw),
			});
		});
		return stream;
	}

	connectStored(resume?: StreamResume): StreamConnection[] {
		return this.listConnections().map((c) => this.connect(c.baseUrl, resume));
	}

	disconnect(baseUrl: string): void {
		const normalized = stripSafe(baseUrl);
		const stream = this.streams.get(normalized);
		if (stream) {
			stream.stop();
			this.streams.delete(normalized);
		}
		if (this.states.has(normalized)) {
			this.setState(normalized, { status: "disconnected" });
		}
	}

	/** A REST client for one connection (token kept inside the client). */
	clientFor(baseUrl: string): DaemonClient {
		const normalized = normalizeBaseUrl(baseUrl);
		const conn = loadConnections(this.storage).find((c) => c.baseUrl === normalized);
		return new DaemonClient({
			baseUrl: normalized,
			token: conn?.token || undefined,
			fetchFn: this.fetchFn,
		});
	}
}

function stripSafe(url: string): string {
	try {
		return normalizeBaseUrl(url);
	} catch {
		return url.replace(/\/+$/, "");
	}
}