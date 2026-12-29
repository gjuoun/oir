// Fake ACP server fixture: records frames, issues one permission
// request per prompt, emits interleaved session/update notifications,
// and answers session/prompt with {stopReason, usage}.
// Env: FAKE_ACP_RECORD (append JSONL), FAKE_ACP_PIDFILE,
// FAKE_ACP_MODE (set_model | config_options | config_options_id | config_dynamic | config_null_id | error_details | load_refuse | tool_calls | bad_json | oversize | oversize_open | ignore_cancel | steer | busy),
//   steer: a second session/prompt hands the turn over (earlier prompt ends
//   end_turn at once, like agy); busy: a second session/prompt is refused
//   with -32603 while a prompt runs.
// FAKE_ACP_DELAY_MS, FAKE_ACP_STOP.
import { appendFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { createInterface } from "node:readline";

const recordPath = process.env.FAKE_ACP_RECORD || "";
const mode = process.env.FAKE_ACP_MODE || "set_model";
const delayMs = Number(process.env.FAKE_ACP_DELAY_MS || 0);
const gateFile = process.env.FAKE_ACP_GATE_FILE || "";
const stopReason = process.env.FAKE_ACP_STOP || "end_turn";
let cancelled = false;
let permResolve = null;
let promptBusy = false;
let steerTurn = null;

function record(obj) {
  if (recordPath) appendFileSync(recordPath, JSON.stringify(obj) + "\n");
}
// Probe mode: snapshot the workspace kiro MCP config at session start
// so tests can prove oir installed it before session/new|load.
function probeKiroMcp(params) {
  if (!process.env.FAKE_ACP_PROBE_MCP) return;
  try {
    record({ kiro_mcp: JSON.parse(readFileSync(params.cwd + "/.kiro/settings/mcp.json", "utf8")) });
  } catch {
    record({ kiro_mcp: null });
  }
}
if (process.env.FAKE_ACP_PIDFILE) {
  writeFileSync(process.env.FAKE_ACP_PIDFILE, String(process.pid));
}
function send(obj) {
  process.stdout.write(JSON.stringify(obj) + "\n");
}
function respond(id, result) {
  send({ jsonrpc: "2.0", id, result });
}
process.stderr.write("fake-acp stderr ready\n");
function respondError(id, code, message, data) {
  const error = { code, message };
  if (data) error.data = data;
  send({ jsonrpc: "2.0", id, error });
}
function update(params) {
  send({ jsonrpc: "2.0", method: "session/update", params });
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function handlePrompt(id, params) {
  cancelled = false;
  const texts = (params.prompt || [])
    .filter((p) => p.type === "text")
    .map((p) => p.text);
  record({ prompt_texts: texts });
  if (mode === "bad_json") {
    process.stdout.write("this is not json\n");
    return;
  }
  if (mode === "oversize") {
    process.stdout.write("x".repeat(9 * 1024 * 1024) + "\n");
    return;
  }
  if (mode === "oversize_open") {
    process.stdout.write("x".repeat(9 * 1024 * 1024));
    await sleep(60000);
    return;
  }
  // One permission request per prompt; wait for the allow answer.
  const answer = new Promise((resolve) => {
    permResolve = resolve;
  });
  send({
    jsonrpc: "2.0",
    id: 9001,
    method: "session/request_permission",
    params: {
      sessionId: params.sessionId,
      options: [
        { optionId: "allow_always", kind: "allow_always", name: "Allow always" },
        { optionId: "reject", kind: "reject_once", name: "Reject" },
      ],
    },
  });
  await answer;
  update({
    sessionId: params.sessionId,
    update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "FAKE-REPORT:" } },
  });
  if (mode === "tool_calls") {
    update({
      sessionId: params.sessionId,
      update: { sessionUpdate: "agent_thought_chunk", content: { type: "text", text: "FAKE-THOUGHT:" } },
    });
    update({
      sessionId: params.sessionId,
      update: {
        sessionUpdate: "tool_call",
        toolCallId: "tc-1",
        title: "call_mcp_tool",
        rawInput: { ServerName: "oir", ToolName: "peer_prompt", Arguments: { task: "x" } },
      },
    });
    update({
      sessionId: params.sessionId,
      update: { sessionUpdate: "tool_call_update", toolCallId: "tc-1", status: "in_progress" },
    });
    update({
      sessionId: params.sessionId,
      update: {
        sessionUpdate: "tool_call_update",
        toolCallId: "tc-1",
        status: "completed",
        content: [{ type: "content", content: { type: "text", text: "ACK-1" } }],
      },
    });
  }
  while (gateFile && !existsSync(gateFile) && !cancelled) {
    await sleep(10);
  }
  let waited = 0;
  while (waited < delayMs && !cancelled) {
    await sleep(10);
    waited += 10;
  }
  if (cancelled) {
    respond(id, { stopReason: "cancelled", usage: { inputTokens: 11, outputTokens: 7 } });
    return;
  }
  const last = texts[texts.length - 1] || "";
  update({
    sessionId: params.sessionId,
    update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: last } },
  });
  update({
    sessionId: params.sessionId,
    update: {
      sessionUpdate: "usage_update",
      usage: { inputTokens: 11, outputTokens: 7, cacheReadTokens: 3, cacheWriteTokens: 0 },
    },
  });
  respond(id, {
    stopReason,
    usage: { inputTokens: 11, outputTokens: 7, cacheReadTokens: 3, cacheWriteTokens: 0 },
  });
}

async function handleSteerPrompt(id, params) {
  cancelled = false;
  const texts = (params.prompt || [])
    .filter((p) => p.type === "text")
    .map((p) => p.text);
  record({ prompt_texts: texts });
  const text = texts[texts.length - 1] || "";
  if (steerTurn) {
    respond(steerTurn.id, { stopReason: "end_turn", usage: {} });
  }
  const turn = { id, text };
  steerTurn = turn;
  let waited = 0;
  while (waited < delayMs && !cancelled) {
    await sleep(10);
    waited += 10;
  }
  if (steerTurn !== turn) return;
  steerTurn = null;
  if (cancelled) {
    respond(id, { stopReason: "cancelled", usage: { inputTokens: 11, outputTokens: 7 } });
    return;
  }
  update({
    sessionId: params.sessionId,
    update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text } },
  });
  respond(id, {
    stopReason,
    usage: { inputTokens: 11, outputTokens: 7, cacheReadTokens: 3, cacheWriteTokens: 0 },
  });
}

const rl = createInterface({ input: process.stdin });
for await (const line of rl) {
  if (!line.trim()) continue;
  let frame;
  try {
    frame = JSON.parse(line);
  } catch {
    continue;
  }
  if (frame.id === 9001 && frame.result) {
    record({ permission_response: frame.result });
    if (permResolve) permResolve(frame.result);
    continue;
  }
  if (frame.method === "session/cancel") {
    if (mode !== "ignore_cancel") cancelled = true;
    record({ method: "session/cancel", params: frame.params });
    continue;
  }
  if (frame.id == null || !frame.method) continue;
  record({ method: frame.method, id: frame.id, params: frame.params });
  const id = frame.id;
  const params = frame.params || {};
  switch (frame.method) {
    case "initialize":
      respond(id, { protocolVersion: 1, agentInfo: { name: "fake-acp", version: "0" } });
      break;
    case "session/new": {
      probeKiroMcp(params);
      let configOptions = [];
      if (mode === "config_options") {
        configOptions = [
          { configId: "model", type: "select", options: [{ value: "fake-model" }] },
          { configId: "effort", type: "select", options: [{ value: "low" }] },
          { configId: "mode", type: "select", options: [{ value: "build" }] },
        ];
      } else if (mode === "config_options_id") {
        // kiro v3 shape: identifier field is `id`, effort is `effortLevel`.
        configOptions = [
          { id: "model", type: "select", options: [{ value: "fake-model" }] },
          { id: "effortLevel", type: "select", options: [{ value: "low" }] },
          { id: "mode", type: "select", options: [{ value: "build" }] },
        ];
      } else if (mode === "config_dynamic") {
        // Default model "auto": effortLevel only appears after set_config_option.
        configOptions = [{ id: "model", type: "select", options: [{ value: "auto" }] }];
      } else if (mode === "config_null_id") {
        configOptions = [
          { configId: null, id: "model", type: "select", options: [{ value: "fake-model" }] },
          { configId: null, id: "effortLevel", type: "select", options: [{ value: "low" }] },
          { configId: null, id: "mode", type: "select", options: [{ value: "build" }] },
        ];
      }
      respond(id, { sessionId: "fake-acp-1", configOptions });
      break;
    }
    case "session/set_model":
      if (mode === "error_details") {
        respondError(id, -32603, "Internal error", {
          details: "Ext method session/set_model has no persistence classification.",
        });
      } else {
        respond(id, {});
      }
      break;
    case "session/set_config_option":
      if (mode === "config_dynamic" && params.configId === "model") {
        respond(id, {
          configOptions: [
            { id: "model", type: "select", options: [{ value: "claude-haiku-5.5" }] },
            { id: "effortLevel", type: "select", options: [{ value: "low" }] },
            { id: "mode", type: "select", options: [{ value: "build" }] },
          ],
        });
      } else {
        respond(id, {});
      }
      break;
    case "session/load":
      probeKiroMcp(params);
      if (mode === "load_refuse") {
        respondError(id, -32601, "session/load unsupported");
      } else {
        respond(id, { sessionId: params.sessionId || "fake-acp-1", configOptions: [] });
      }
      break;
    case "session/prompt":
      if (mode === "steer") {
        void handleSteerPrompt(id, params);
      } else if (mode === "busy" && promptBusy) {
        record({ rejected_prompt: true });
        respondError(id, -32603, "prompt already in progress");
      } else {
        if (mode === "busy") promptBusy = true;
        void handlePrompt(id, params).finally(() => {
          promptBusy = false;
        });
      }
      break;
    default:
      respondError(id, -32601, "unknown method " + frame.method);
  }
}
