// Errors and token redaction: a daemon token must never reach an error
// message, a status string, or a log line.

export function redactToken(token: string | undefined | null, text: string): string {
	let out = text;
	if (token) out = out.split(token).join("[redacted]");
	// Catch any Bearer credential even when it is not the configured token.
	out = out.replace(/Bearer\s+[^\s"',;]+/gi, "Bearer [redacted]");
	return out;
}

export class DaemonError extends Error {
	readonly status: number;
	readonly kind: "unauthorized" | "http" | "network" | "invalid";
	constructor(status: number, kind: DaemonError["kind"], message: string) {
		super(message);
		this.name = "DaemonError";
		this.status = status;
		this.kind = kind;
	}
	get unauthorized(): boolean {
		return this.status === 401;
	}
}

export function toDaemonError(token: string | undefined, e: unknown): DaemonError {
	if (e instanceof DaemonError) return e;
	const raw = e instanceof Error ? e.message : String(e);
	return new DaemonError(0, "network", redactToken(token, raw));
}