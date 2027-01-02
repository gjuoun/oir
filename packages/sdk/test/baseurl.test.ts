import { describe, expect, test } from "bun:test";
import { normalizeBaseUrl, OirClient, OirError } from "../src/index.ts";

describe("baseUrl normalization", () => {
  test("defaults to http:// and strips trailing slashes", () => {
    expect(normalizeBaseUrl("127.0.0.1:8787")).toBe("http://127.0.0.1:8787");
    expect(normalizeBaseUrl("http://localhost:8787///")).toBe("http://localhost:8787");
    expect(normalizeBaseUrl("  http://127.0.0.1:8787/  ")).toBe("http://127.0.0.1:8787");
  });

  test("keeps path but drops query and fragment so no token rides the URL", () => {
    expect(normalizeBaseUrl("http://localhost:8787/base/?token=secret#frag")).toBe(
      "http://localhost:8787/base",
    );
    expect(normalizeBaseUrl("http://localhost:8787?token=abc")).toBe("http://localhost:8787");
    expect(normalizeBaseUrl("localhost:8787#token=abc")).toBe("http://localhost:8787");
  });

  test("rejects empty and unparsable URLs with OirError(0, invalid)", () => {
    for (const bad of ["", "   ", "http://", "http://:8787"]) {
      let caught: unknown;
      try {
        normalizeBaseUrl(bad);
      } catch (e) {
        caught = e;
      }
      expect(caught).toBeInstanceOf(OirError);
      const err = caught as OirError;
      expect(err.status).toBe(0);
      expect(err.code).toBe("invalid");
    }
  });

  test("OirClient stores the normalized baseUrl and never sends query/fragment", async () => {
    const client = new OirClient({ baseUrl: "127.0.0.1:8787/?token=leak#x" });
    expect(client.baseUrl).toBe("http://127.0.0.1:8787");
  });
});
