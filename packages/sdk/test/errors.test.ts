import { describe, expect, test } from "bun:test";
import { codeForStatus, OirClient, OirError, redactToken } from "../src/index.ts";
import { recordingFetch, stubResponse } from "./support.ts";

const TOKEN = "super-secret-token";

async function clientError(
  status: number,
  body: unknown,
  opts: { token?: string; text?: string } = {},
): Promise<OirError> {
  const client = new OirClient({
    baseUrl: "http://127.0.0.1:8787",
    token: opts.token,
    fetch: recordingFetch(() => stubResponse({ status, text: opts.text ?? JSON.stringify(body) })),
  });
  try {
    await client.version();
  } catch (e) {
    return e as OirError;
  }
  throw new Error("expected OirError");
}

describe("OirError mapping", () => {
  test("status to code table", () => {
    expect(codeForStatus(400)).toBe("bad_request");
    expect(codeForStatus(401)).toBe("unauthorized");
    expect(codeForStatus(404)).toBe("not_found");
    expect(codeForStatus(405)).toBe("method_not_allowed");
    expect(codeForStatus(500)).toBe("server_error");
    expect(codeForStatus(503)).toBe("server_error");
  });

  test("daemon {error} text lands in the message", async () => {
    const e401 = await clientError(401, { error: "invalid token" });
    expect(e401).toBeInstanceOf(OirError);
    expect(e401.status).toBe(401);
    expect(e401.code).toBe("unauthorized");
    expect(e401.message).toContain("invalid token");

    const e404 = await clientError(404, { error: "session not found" });
    expect(e404.status).toBe(404);
    expect(e404.code).toBe("not_found");
    expect(e404.message).toContain("session not found");

    const e400 = await clientError(400, { error: "limit must be 1..1000" });
    expect(e400.status).toBe(400);
    expect(e400.code).toBe("bad_request");
    expect(e400.message).toContain("limit must be 1..1000");

    const e405 = await clientError(405, { error: "method not allowed" });
    expect(e405.status).toBe(405);
    expect(e405.code).toBe("method_not_allowed");
    expect(e405.message).toContain("method not allowed");

    const e500 = await clientError(500, { error: "store unavailable: disk" });
    expect(e500.status).toBe(500);
    expect(e500.code).toBe("server_error");
    expect(e500.message).toContain("store unavailable: disk");
  });

  test("network failure is OirError(0, network) and redacts the token", async () => {
    const client = new OirClient({
      baseUrl: "http://127.0.0.1:8787",
      token: TOKEN,
      fetch: recordingFetch(() => {
        throw new Error(`boom Bearer ${TOKEN}`);
      }),
    });
    let caught: unknown;
    try {
      await client.health();
    } catch (e) {
      caught = e;
    }
    const err = caught as OirError;
    expect(err).toBeInstanceOf(OirError);
    expect(err.status).toBe(0);
    expect(err.code).toBe("network");
    expect(err.message).not.toContain(TOKEN);
    expect(err.message).toContain("[redacted]");
  });

  test("token is redacted from daemon error bodies", async () => {
    const err = await clientError(
      401,
      { error: `bad credential Bearer ${TOKEN}` },
      { token: TOKEN },
    );
    expect(err.message).not.toContain(TOKEN);
    expect(err.message).toContain("Bearer [redacted]");
  });

  test("non-JSON error body is truncated and kept", async () => {
    const err = await clientError(502, null, { text: "gateway exploded" });
    expect(err.status).toBe(502);
    expect(err.code).toBe("server_error");
    expect(err.message).toContain("gateway exploded");
  });

  test("redactToken strips configured token and any Bearer credential", () => {
    expect(redactToken("abc", "token abc here")).toBe("token [redacted] here");
    expect(redactToken(undefined, "Authorization: Bearer xyz")).toBe(
      "Authorization: Bearer [redacted]",
    );
  });
});
