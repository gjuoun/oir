import type { FetchFn, FetchResponseLike } from "./client.ts";

export const TOKEN = "secret-token-123";

export interface Call { url: string; headers: Record<string, string>; }

export function stubResponse(opts: { status?: number; json?: unknown; text?: string; chunks?: unknown[] }): FetchResponseLike {
	const status = opts.status ?? 200;
	let i = 0;
	return {
		ok: status >= 200 && status < 300,
		status,
		statusText: "",
		text: async () => opts.text ?? (opts.json !== undefined ? JSON.stringify(opts.json) : ""),
		json: async () => opts.json,
		body: opts.chunks !== undefined ? {
			getReader: () => ({
				read: async () => i >= opts.chunks!.length ? { done: true, value: undefined } : { done: false, value: opts.chunks![i++] },
				cancel: async () => {},
			}),
		} : null,
	};
}

export function recordingFetch(handler: (call: Call, n: number) => Promise<FetchResponseLike>, calls: Call[]): FetchFn {
	let n = 0;
	return async (url, init) => {
		const call: Call = { url: String(url), headers: init?.headers ?? {} };
		calls.push(call);
		return handler(call, n++);
	};
}
