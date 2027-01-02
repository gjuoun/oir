import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import Ajv2020 from "ajv/dist/2020";

const SITE_ROOT = join(import.meta.dir, "..");
const SCHEMA_PATH = join(SITE_ROOT, "public", "schema", "config.schema.json");
const DOCS_ROOT = join(SITE_ROOT, "src", "content", "docs");

interface DocExample {
  file: string;
  line: number;
  value: unknown;
}

function markdownFiles(dir: string): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...markdownFiles(full));
    else if (entry.name.endsWith(".md")) out.push(full);
  }
  return out.sort();
}

function extractJsonExamples(file: string): DocExample[] {
  const lines = readFileSync(file, "utf8").split(/\r?\n/);
  const out: DocExample[] = [];
  let start = -1;
  let buf: string[] = [];
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    if (start < 0) {
      if (line.trimStart().startsWith("```json")) {
        start = i + 1;
        buf = [];
      }
      continue;
    }
    if (line.trimStart().startsWith("```")) {
      const text = buf.join("\n");
      let value: unknown;
      try {
        value = JSON.parse(text);
      } catch (err) {
        throw new Error(`${relative(SITE_ROOT, file)}:${start + 1}: invalid JSON example (${err})`);
      }
      out.push({ file: relative(SITE_ROOT, file), line: start + 1, value });
      start = -1;
      buf = [];
      continue;
    }
    buf.push(line);
  }
  if (start >= 0) {
    throw new Error(`${relative(SITE_ROOT, file)}:${start + 1}: unclosed json block`);
  }
  return out;
}

const schema = JSON.parse(readFileSync(SCHEMA_PATH, "utf8")) as object;
const ajv = new Ajv2020({ strict: true, allErrors: true });
const validate = ajv.compile(schema);

const failures: string[] = [];

const examples = markdownFiles(DOCS_ROOT).flatMap(extractJsonExamples);
if (examples.length === 0) failures.push("no JSON examples extracted from docs");
for (const ex of examples) {
  if (!validate(ex.value)) {
    failures.push(
      `${ex.file}:${ex.line}: doc JSON example failed schema: ${ajv.errorsText(validate.errors)}`,
    );
  }
}

const provider = {
  api: "openai-compatible",
  base_url: "https://api.example.test/v1",
  api_key_env: "EXAMPLE_API_KEY",
};

const negatives: [string, unknown][] = [
  ["provider missing api", { providers: { p: { base_url: "https://x.test", api_key: "k" } } }],
  [
    "unknown api openai",
    { providers: { p: { api: "openai", base_url: "https://x.test", api_key: "k" } } },
  ],
  [
    "both api_key and api_key_env",
    { providers: { p: { ...provider, api_key: "k", api_key_env: "K" } } },
  ],
  [
    "neither api_key nor api_key_env",
    { providers: { p: { api: "anthropic", base_url: "https://x.test" } } },
  ],
  ["model missing provider", { models: { m: { reasoning: true } } }],
  ["effort empty", { effort: "" }],
  ["removed key prompt_cache", { prompt_cache: "1h" }],
  ["removed key permission_mode", { permission_mode: "yolo" }],
  ["removed key mode", { mode: "yolo" }],
  ["removed key permissions", { permissions: { allow: ["read"] } }],
  ["removed key write_roots", { write_roots: ["/tmp"] }],
  ["removed key skills", { skills: { shared_roots: false } }],
  ["removed key db", { db: "oir.db" }],
  ["removed key budget_usd", { budget_usd: 10 }],
  ["removed key auto_mode", { auto_mode: true }],
  ["removed top-level base_url", { base_url: "https://x.test/v1" }],
  ["removed key compact_threshold", { compact_threshold: 1000 }],
  ["removed key bash_timeout_ms", { bash_timeout_ms: 200 }],
  ["removed key subagent_max_depth", { subagent_max_depth: 1 }],
  ["removed key max_steps", { max_steps: 200 }],
  ["subagents false", { subagents: false }],
  ["subagents off", { subagents: "off" }],
  ["model input audio", { models: { m: { provider: "p", input: ["audio"] } } }],
  ["model input empty", { models: { m: { provider: "p", input: [] } } }],
  ["model maxTokens zero", { models: { m: { provider: "p", maxTokens: 0 } } }],
  ["model contextWindow string", { models: { m: { provider: "p", contextWindow: "big" } } }],
  ["model cost input negative", { models: { m: { provider: "p", cost: { input: -1 } } } }],
  ["model cost output string", { models: { m: { provider: "p", cost: { output: "x" } } } }],
  [
    "model thinkingLevelMap empty value",
    { models: { m: { provider: "p", thinkingLevelMap: { medium: "" } } } },
  ],
  [
    "model thinkingLevelMap unknown level",
    { models: { m: { provider: "p", thinkingLevelMap: { weird: "x" } } } },
  ],
  [
    "model compat maxTokensField unknown",
    { models: { m: { provider: "p", compat: { maxTokensField: "max_tokens_x" } } } },
  ],
  [
    "model compat sessionAffinityFormat invalid",
    { models: { m: { provider: "p", compat: { sessionAffinityFormat: "bogus" } } } },
  ],
  [
    "model compat promptCacheKeyMode invalid",
    { models: { m: { provider: "p", compat: { promptCacheKeyMode: "bogus" } } } },
  ],
  [
    "model compat supportsLongCacheRetention string",
    { models: { m: { provider: "p", compat: { supportsLongCacheRetention: "yes" } } } },
  ],
  [
    "model compat supportsDeveloperRole string",
    { models: { m: { provider: "p", compat: { supportsDeveloperRole: "yes" } } } },
  ],
  [
    "both append_system_prompt and append_system_prompt_file",
    { append_system_prompt: "x", append_system_prompt_file: "persona.md" },
  ],
  ["append_system_prompt number", { append_system_prompt: 42 }],
  ["append_system_prompt_file empty", { append_system_prompt_file: "" }],
  ["media_read unknown kind", { media_read: { pdf: "m" } }],
  ["media_read image empty", { media_read: { image: "" } }],
  ["media_read image number", { media_read: { image: 42 } }],
  ["media_read array", { media_read: [] }],
  [
    "mcp server with both url and command",
    { mcp: { servers: { a: { url: "https://x.test/mcp", command: "srv" } } } },
  ],
  [
    "mcp server unknown type",
    { mcp: { servers: { a: { type: "websocket", url: "https://x.test/mcp" } } } },
  ],
  ["mcp stdio server missing command", { mcp: { servers: { a: { type: "stdio", args: ["x"] } } } }],
  [
    "mcp http server with env",
    { mcp: { servers: { a: { type: "http", url: "https://x.test/mcp", env: { K: "v" } } } } },
  ],
  [
    "mcp header env object reference",
    {
      mcp: {
        servers: {
          a: { url: "https://x.test/mcp", headers: { Authorization: { env: "MCP_TOKEN" } } },
        },
      },
    },
  ],
  [
    "mcp stdio env object reference",
    {
      mcp: {
        servers: { a: { command: "srv", env: { API_KEY: { env: "MY_API_KEY" } } } },
      },
    },
  ],
];

for (const [label, value] of negatives) {
  if (validate(value)) failures.push(`negative case passed but must fail: ${label}`);
}

const minimal = {
  model: "m",
  providers: { p: { api: "anthropic", base_url: "https://api.anthropic.com/v1", api_key: "k" } },
  models: { m: { provider: "p" } },
};

const full = {
  $schema: "https://oir.qqntt.com/schema/config.schema.json",
  model: "m",
  providers: {
    p1: { api: "openai-compatible", base_url: "https://a.test/v1", api_key: "k" },
    p2: { api: "anthropic", base_url: "https://b.test/v1", api_key_env: "B_KEY" },
    p3: { api: "responses", base_url: "https://c.test/v1", api_key: "k" },
    p4: { api: "gemini", base_url: "https://d.test/v1", api_key_env: "D_KEY" },
  },
  models: {
    m: {
      provider: "p1",
      name: "Model One",
      reasoning: true,
      efforts: ["low", "high"],
      fast: "service_tier",
      fast_tier: "priority",
      contextWindow: 200000,
      maxTokens: 16384,
      input: ["text", "image"],
      cost: { input: 2, output: 6, cacheRead: 0.25, cacheWrite: 0.5 },
      thinkingLevelMap: { low: "low", medium: "high", high: null, xhigh: "max" },
      compat: {
        maxTokensField: "max_completion_tokens",
        supportsDeveloperRole: true,
        supportsReasoningEffort: false,
        supportsUsageInStreaming: false,
        supportsStrictMode: true,
        sendSessionAffinityHeaders: true,
        sessionAffinityFormat: "openrouter",
        promptCacheKeyMode: "enabled",
        supportsLongCacheRetention: false,
      },
    },
    m2: { provider: "p2", reasoning: false, fast: "speed" },
  },
  mcp: {
    servers: {
      "local-tools": {
        url: "http://127.0.0.1:8080/mcp",
        headers: { TOKEN: "literal", KEY: "$" + "{MCP_KEY}" },
      },
    },
    mcpServers: {
      "remote-1": {
        url: "https://mcp.example.test/mcp",
        headers: { Authorization: "Bearer literal", "X-Key": "$" + "{MCP_KEY}" },
        type: "http",
      },
    },
  },
  session: "sess-1",
  continue_last: false,
  max_tokens: 0,
  effort: "high",
  fast: "on",
  subagents: "explicit",
  subagent_max_parallel: 6,
  media_read: { image: "m" },
  hooks: {
    session_start: ["echo start"],
    user_prompt: [{ command: "echo prompt", matcher: "*", timeout_ms: 5000 }],
    before_tool: [{ command: "./guard.sh", matcher: "bash|write" }],
    after_tool: ["echo done"],
    stop: [{ command: "./stop.sh" }],
    notification: ["echo note"],
  },
  append_system_prompt: "You are running inside a harness; keep answers terse.",
};

const extras = {
  unknown_top: { nested: true },
  providers: { p: { ...provider, custom_provider_field: 1 } },
  models: { m: { provider: "p", custom_model_field: "x" } },
  mcp: {
    servers: {
      s: { url: "http://127.0.0.1:9/mcp", custom_server_field: true },
    },
  },
};

const positives: [string, unknown][] = [
  ["minimal config", minimal],
  ["full-key config", full],
  ["config with unknown extra keys", extras],
  [
    "provider mixed-case api",
    { providers: { p: { api: "OpenAI-Compatible", base_url: "https://x.test", api_key: "k" } } },
  ],
  [
    "provider uppercase api",
    { providers: { p: { api: "ANTHROPIC", base_url: "https://x.test", api_key: "k" } } },
  ],
  ["fast boolean", { fast: true, subagents: true }],
  ["append_system_prompt_file", { append_system_prompt_file: "persona.md" }],
  [
    "model with pi-aligned fields",
    {
      models: {
        m: {
          provider: "p",
          name: "Flash",
          contextWindow: 128000,
          maxTokens: 16384,
          input: ["text", "image"],
          cost: { input: 1, output: 2, cacheRead: 0.1, cacheWrite: 0 },
          thinkingLevelMap: {
            off: null,
            minimal: "min",
            low: "low",
            medium: "medium",
            high: "high",
            xhigh: "max",
            max: "max",
          },
          compat: {
            maxTokensField: "max_tokens",
            supportsDeveloperRole: false,
            supportsReasoningEffort: true,
            supportsUsageInStreaming: true,
            supportsStrictMode: false,
            sendSessionAffinityHeaders: false,
            sessionAffinityFormat: "openai-nosession",
            promptCacheKeyMode: "auto",
            supportsLongCacheRetention: true,
            futureCompatKey: true,
          },
        },
      },
    },
  ],
];

for (const [label, value] of positives) {
  if (!validate(value)) {
    failures.push(`positive case failed schema: ${label}: ${ajv.errorsText(validate.errors)}`);
  }
}

if (failures.length > 0) {
  for (const line of failures) console.error(`FAIL: ${line}`);
  process.exit(1);
}

console.log(
  `ok: config schema — schema compiles; ${examples.length} doc examples pass; ${negatives.length} negatives rejected; ${positives.length} positives accepted`,
);
