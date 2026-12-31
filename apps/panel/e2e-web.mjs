#!/usr/bin/env bun
// e2e-web.mjs - browser e2e for the embedded panel against a REAL daemon.
// Zero new deps: bun + node:http mock SSE provider + headless Chrome over CDP (bun native WebSocket).
// build --features ui -> temp HOME/config + mock SSE -> seed -p turn -> serve start daemon ->
// headless Chrome opens panel, URL+token HAND-FILLED via CDP mouse/keyboard -> list shows seed ->
// click detail (history + live SSE) -> page stays OPEN, second turn on same session must push
// its unique marker into the DOM via SSE. Prints E2E PASS only if every assertion holds.
import { spawn, spawnSync } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir, homedir } from "node:os";
import { join, dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(here, "..", "..");
const SEED_PROMPT = "hello oir193 e2e seed";
const SPAWN_PROMPT = "e2e-spawn-agent please delegate";
const CHILD_TASK = "e2e child job";
const CHILD_REPLY = "e2e-child-reply-unique";
const marker = "e2e-live-marker-" + Math.random().toString(16).slice(2, 10);
const LIVE_PROMPT = "please echo this live marker " + marker + " verbatim";
const TOOL_ALPHA = "e2e-tool-alpha";
const TOOL_BETA = "e2e-tool-beta";
const MD_BOLD = "e2e-md-bold";
const CODE_TOKEN = "e2eCodeToken";
const SHOT_PATH = process.env.OIR_E2E_SHOT || "/tmp/oir-panel-e2e.png";
let stepNo = 0;
function pass(name) { stepNo += 1; console.log("STEP " + stepNo + " PASS " + name); }
function fail(m) { throw new Error(m); }
async function expectAbsent(cdp, needle, name, counted = true) { const t = await cdp.domText(); if (t.includes(needle)) fail(name + ": unexpected text present: " + needle); if (counted) pass(name); }
async function expectAbsentPattern(cdp, re, name) { const t = await cdp.domText(); if (re.test(t)) fail(name + ": unexpected currency amount match " + re); pass(name); }
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function waitFor(name, ms, fn) {
  const dl = Date.now() + ms; let last = null;
  while (Date.now() < dl) { try { const v = await fn(); if (v) return v; last = v; } catch (e) { last = e; } await sleep(200); }
  fail("timeout waiting for " + name + "; last=" + (last && last.message ? last.message : JSON.stringify(last)));
}
async function findSessionByPrompt(baseUrl, token, sessions, prompt) {
  for (const sess of sessions || []) {
    if (sess.root_session && sess.root_session !== sess.id) continue;
    try {
      const r = await fetch(baseUrl + "/api/sessions/" + sess.id + "/events?since_seq=0&limit=1000", { headers: { Authorization: "Bearer " + token } });
      if (!r.ok) continue;
      const j = await r.json();
      if (JSON.stringify(j.events || []).includes(prompt)) return sess;
    } catch (e) {}
  }
  return null;
}
function extractUserText(body) {
  const msgs = body && Array.isArray(body.messages) ? body.messages : [];
  for (let i = msgs.length - 1; i >= 0; i--) {
    const m = msgs[i]; if (!m || m.role !== "user") continue;
    if (typeof m.content === "string" && m.content.trim()) return m.content;
    if (Array.isArray(m.content)) { const p = m.content.filter((x) => x && typeof x.text === "string").map((x) => x.text); if (p.length) return p.join(" "); }
  }
  return "e2e-ok";
}
function startMock() {
  return new Promise((res) => {
    let requestCount = 0;
    let agentSpawned = false;
    let childServed = false;
    const server = createServer((req, rsp) => {
      let data = ""; req.on("data", (c) => { data += c; });
      req.on("end", () => {
        const fr = (o) => "data: " + JSON.stringify(o) + "\n\n";
        let body = null;
        let userText = "";
        try { userText = extractUserText(JSON.parse(data || "{}")); } catch (e) {}
        if (!agentSpawned && userText.includes("e2e-spawn-agent")) {
          agentSpawned = true;
          body = fr({ id: "e2e", model: "group/flash", choices: [{ delta: { tool_calls: [{ index: 0, id: "call-agent", type: "function", function: { name: "agent_prompt", arguments: JSON.stringify({ task: CHILD_TASK, preset: "worker" }) } }] }, finish_reason: null }], usage: null })
            + fr({ id: "e2e", model: "group/flash", choices: [{ delta: {}, finish_reason: "tool_calls" }], usage: null })
            + fr({ id: "e2e", model: "group/flash", choices: [], usage: { prompt_tokens: 3, completion_tokens: 2 } }) + "data: [DONE]\n\n";
        } else if (!childServed && (userText.includes(CHILD_TASK) || data.includes("e2e worker"))) {
          childServed = true;
          body = fr({ id: "e2e", model: "group/flash", choices: [{ delta: { role: "assistant", content: CHILD_REPLY }, finish_reason: null }], usage: null })
            + fr({ id: "e2e", model: "group/flash", choices: [{ delta: {}, finish_reason: "stop" }], usage: null })
            + fr({ id: "e2e", model: "group/flash", choices: [], usage: { prompt_tokens: 3, completion_tokens: 2 } }) + "data: [DONE]\n\n";
        } else if (requestCount === 0) {
          const mk = (index, id, command) => fr({ id: "e2e", model: "group/flash", choices: [{ delta: { tool_calls: [{ index, id, type: "function", function: { name: "bash", arguments: JSON.stringify({ command }) } }] }, finish_reason: null }], usage: null });
          body = mk(0, "call-alpha", "printf e2e-tool-al''pha") + mk(1, "call-beta", "printf e2e-tool-be''ta")
            + fr({ id: "e2e", model: "group/flash", choices: [{ delta: {}, finish_reason: "tool_calls" }], usage: null })
            + fr({ id: "e2e", model: "group/flash", choices: [], usage: { prompt_tokens: 3, completion_tokens: 2 } }) + "data: [DONE]\n\n";
        } else {
          let reply = "e2e-ok";
          try { reply = extractUserText(JSON.parse(data || "{}")).slice(0, 400) || "e2e-ok"; } catch (e) {}
          reply = reply.split(CHILD_REPLY).join("e2e-child-result-redacted");
          reply += "\n\n**" + MD_BOLD + "**\n\n```ts\nlet " + CODE_TOKEN + " = 1;\n```";
          body = fr({ id: "e2e", model: "group/flash", choices: [{ delta: { role: "assistant", content: reply }, finish_reason: null }], usage: null })
            + fr({ id: "e2e", model: "group/flash", choices: [{ delta: {}, finish_reason: "stop" }], usage: null })
            + fr({ id: "e2e", model: "group/flash", choices: [], usage: { prompt_tokens: 3, completion_tokens: 2 } }) + "data: [DONE]\n\n";
        }
        requestCount += 1;
        setTimeout(() => { rsp.writeHead(200, { "content-type": "text/event-stream", "content-length": Buffer.byteLength(body), connection: "close" }); rsp.end(body); }, 700);
      });
    });
    server.listen(0, "127.0.0.1", () => res({ server, port: server.address().port }));
  });
}
function freePort() { return new Promise((res, rej) => { const s = createServer(); s.on("error", rej); s.listen(0, "127.0.0.1", () => { const p = s.address().port; s.close(() => res(p)); }); }); }
class Cdp {
  constructor(ws) { this.ws = ws; this.id = 0; this.pending = new Map(); this.requests = []; ws.onmessage = (ev) => this.onMsg(ev); }
  onMsg(ev) { let m; try { m = JSON.parse(typeof ev.data === "string" ? ev.data : ""); } catch (e) { return; } if (m.method === "Network.requestWillBeSent" && m.params && m.params.request) this.requests.push(m.params.request.url || ""); if (m.method && (m.method.startsWith("Network.") || m.method.startsWith("Log.") || m.method === "Runtime.consoleAPICalled")) console.log("CDP-EVENT " + m.method + " " + JSON.stringify(m.params).slice(0, 500)); if (m.id && this.pending.has(m.id)) { const p = this.pending.get(m.id); this.pending.delete(m.id); if (m.error) p.reject(new Error(JSON.stringify(m.error))); else p.resolve(m.result || {}); } }
  send(method, params) { const id = ++this.id; params = params || {}; return new Promise((resolve, reject) => { this.pending.set(id, { resolve, reject }); this.ws.send(JSON.stringify({ id, method, params })); setTimeout(() => { if (this.pending.has(id)) { this.pending.delete(id); reject(new Error("CDP timeout " + method)); } }, 15000); }); }
  async evalJs(expr) { const r = await this.send("Runtime.evaluate", { expression: expr, returnByValue: true, awaitPromise: true }); if (r.exceptionDetails) fail("page JS failed: " + JSON.stringify(r.exceptionDetails).slice(0, 600) + " expr=" + expr.slice(0, 120)); return r.result && r.result.value; }
  async clickAt(x, y) { for (const type of ["mousePressed", "mouseReleased"]) await this.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 }); }
  async rightClickAt(x, y) { for (const type of ["mousePressed", "mouseReleased"]) await this.send("Input.dispatchMouseEvent", { type, x, y, button: "right", clickCount: 1 }); }
  async shiftF10() { await this.send("Input.dispatchKeyEvent", { type: "keyDown", key: "F10", code: "F10", windowsVirtualKeyCode: 121, modifiers: 8 }); await this.send("Input.dispatchKeyEvent", { type: "keyUp", key: "F10", code: "F10", windowsVirtualKeyCode: 121, modifiers: 8 }); }
  async tabPair(childLabel, spawnId) { const expr = "(() => { const root = document.querySelector('[aria-label=\"Session conversation\"]'); if (!root) return null; const els = [...root.querySelectorAll('*')]; const txt = (el) => (el.textContent || '').trim(); const isMain = (t) => t === " + JSON.stringify(spawnId) + " || (t.startsWith('e2e-spawn-agent') && t.length < 90); const childCands = els.filter((el) => txt(el) === " + JSON.stringify(childLabel) + " && el.getBoundingClientRect().width > 0); const mainCands = els.filter((el) => isMain(txt(el)) && el.getBoundingClientRect().width > 0); const ancestors = (el) => { const a = []; let n = el; while (n && n !== root) { a.push(n); n = n.parentElement; } return a; }; for (const c of childCands) { for (const m of mainCands) { const cr = c.getBoundingClientRect(), mr = m.getBoundingClientRect(); if (Math.abs(cr.y - mr.y) > 4) continue; const ma = ancestors(m); const common = ancestors(c).find((x) => ma.includes(x) && x !== root && x.getBoundingClientRect().height < 100); if (common) return { ok: true, child: { x: cr.x + cr.width / 2, y: cr.y + cr.height / 2 }, main: { x: mr.x + mr.width / 2, y: mr.y + mr.height / 2 }, mainText: txt(m), childText: txt(c), rowH: common.getBoundingClientRect().height }; } } return { ok: false, childCands: childCands.length, mainCands: mainCands.map((el) => txt(el)).slice(0, 5) }; })()"; return this.evalJs(expr); }
  async settleTabPair(childLabel, spawnId) { let prev = null, last = null; for (let attempt = 0; attempt < 24; attempt++) { last = await this.tabPair(childLabel, spawnId); if (last && last.ok && prev && prev.ok && last.child.x === prev.child.x && last.child.y === prev.child.y && last.main.x === prev.main.x && last.main.y === prev.main.y) return last; prev = last; await sleep(250); } fail("tab rects never settled (sheet still moving?): last=" + JSON.stringify(last)); }
  async sheetContentText(childLabel, spawnId) { const expr = "(() => { const root = document.querySelector('[aria-label=\"Session conversation\"]'); if (!root) return ''; const els = [...root.querySelectorAll('*')]; const txt = (el) => (el.textContent || '').trim(); const isMain = (t) => t === " + JSON.stringify(spawnId) + " || t.startsWith('e2e-spawn-agent'); let row = null; for (const el of els) { if (txt(el) !== " + JSON.stringify(childLabel) + " || !el.getBoundingClientRect().width) continue; let n = el; while (n && n !== root && !row) { n = n.parentElement; if (!n || n === root) break; if (n.getBoundingClientRect().height >= 100) continue; const sub = [...n.querySelectorAll('*')]; if (sub.some((x) => txt(x) === " + JSON.stringify(childLabel) + ") && sub.some((x) => isMain(txt(x)))) row = n; } if (row) break; } const leaves = els.filter((el) => el.children.length === 0 && (!row || !row.contains(el))); return leaves.map((el) => el.textContent || '').join(' '); })()"; return (await this.evalJs(expr)) || ""; }
  async centerOfText(text) { const expr = "(() => { const needle = " + JSON.stringify(text) + "; let best = null; for (const el of document.querySelectorAll('*')) { const t = el.textContent || ''; if (!t.includes(needle)) continue; const r = el.getBoundingClientRect(); if (!r.width || !r.height) continue; const area = r.width * r.height; if (!best || area < best.area) best = { area, x: r.x + r.width / 2, y: r.y + r.height / 2 }; } return best; })()"; return this.evalJs(expr); }
  async centerOfCard(id) { const expr = "(() => { let best = null; for (const el of document.querySelectorAll('*')) { const t = el.textContent || ''; if (!t.includes(" + JSON.stringify(id) + ")) continue; const r = el.getBoundingClientRect(); if (!r.width || r.width < 80 || r.height < 30 || r.y < 80) continue; const area = r.width * r.height; if (!best || area < best.area) best = { area, x: r.x + r.width / 2, y: r.y + r.height / 2 }; } return best; })()"; return this.evalJs(expr); }
  async sheetText() { const expr = "(() => { const el = document.querySelector('[aria-label=\"Session conversation\"]'); return el ? el.innerText : ''; })()"; return (await this.evalJs(expr)) || ""; }
  async domText() { return (await this.evalJs("document.body ? document.body.innerText : ''")) || ""; }
}
function chromeCandidates() {
  const list = []; if (process.env.OIR_E2E_CHROME) list.push(process.env.OIR_E2E_CHROME);
  list.push("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
  const pw = join(homedir(), "Library/Caches/ms-playwright");
  try { for (const e of readdirSync(pw).sort().reverse()) { if (e.startsWith("chromium_headless_shell-")) list.push(join(pw, e, "chrome-headless-shell-mac-arm64/chrome-headless-shell")); if (e.startsWith("chromium-")) list.push(join(pw, e, "chrome-mac/Chromium.app/Contents/MacOS/Chromium")); } } catch (e) {}
  return list.filter((p) => existsSync(p));
}
async function main() {
  const targetDir = process.env.CARGO_TARGET_DIR || join(repoRoot, "target");
  const bin = join(targetDir, "debug", process.platform === "win32" ? "oir.exe" : "oir");
  console.log("STEP 0 build: cargo build -p oir --features ui");
  const build = spawnSync("cargo", ["build", "-p", "oir", "--features", "ui"], { cwd: repoRoot, stdio: "inherit", env: Object.assign({}, process.env, { RUSTC_BOOTSTRAP: process.env.RUSTC_BOOTSTRAP || "1" }) });
  if (build.status !== 0) fail("cargo build failed status=" + build.status);
  if (!existsSync(bin)) fail("binary not at " + bin);
  pass("build real binary with ui feature");
  const root = mkdtempSync(join(tmpdir(), "oir-panel-e2e-"));
  const cfg = join(root, "cfg"), work = join(root, "work");
  mkdirSync(cfg, { recursive: true }); mkdirSync(work, { recursive: true });
  const keep = process.env.OIR_E2E_KEEP === "1";
  const env = Object.assign({}, process.env, { HOME: root, OIR_CONFIG_DIR: cfg, XDG_CONFIG_HOME: join(root, "xdg"), XDG_DATA_HOME: join(root, "data") });
  delete env.OIR_API_TOKEN;
  let mock = null, chrome = null, cdp = null, daemonInfo = null;
  const cleanup = () => {
    try { cdp && cdp.ws.close(); } catch (e) {}
    try { chrome && chrome.kill("SIGTERM"); } catch (e) {}
    try { const s = spawnSync(bin, ["serve", "stop"], { cwd: work, env, timeout: 15000 }); if (s.status !== 0 && daemonInfo) process.kill(daemonInfo.pid, "SIGKILL"); } catch (e) { try { daemonInfo && process.kill(daemonInfo.pid, "SIGKILL"); } catch (e2) {} }
    try { mock && mock.server.close(); } catch (e) {}
    try { chrome && chrome.kill("SIGKILL"); } catch (e) {}
    if (!keep) { try { rmSync(root, { recursive: true, force: true }); } catch (e) {} } else console.log("KEEP temp root: " + root);
  };
  try {
    mock = await startMock();
    writeFileSync(join(cfg, "config.json"), JSON.stringify({ model: "group/flash", providers: { acme: { api: "openai-compatible", base_url: "http://127.0.0.1:" + mock.port + "/v1", api_key: "test-key" } }, models: { "group/flash": { provider: "acme" } } }));
    pass("mock SSE provider on 127.0.0.1:" + mock.port + ", config written under temp config dir");
    // ASYNC spawn (never spawnSync here): the mock provider lives in this
    // process, so a blocking spawn would starve its event loop = deadlock.
    const seed = await new Promise((res2) => { const ch = spawn(bin, ["-p", SEED_PROMPT], { cwd: work, env }); let o = "", e2 = ""; ch.stdout.on("data", (d) => { o += d; }); ch.stderr.on("data", (d) => { e2 += d; }); const t = setTimeout(() => { ch.kill("SIGKILL"); res2({ status: -1, stdout: o, stderr: e2 + " TIMEOUT" }); }, 120000); ch.on("exit", (c) => { clearTimeout(t); res2({ status: c, stdout: o, stderr: e2 }); }); });
    if (seed.status !== 0) fail("seed turn failed status=" + seed.status + " stdout=" + seed.stdout + " stderr=" + seed.stderr);
    mkdirSync(join(work, ".oir", "agents"), { recursive: true });
    writeFileSync(join(work, ".oir", "agents", "worker.md"), "---\ndescription: e2e worker\n---\nYou are an e2e worker.\n");
    pass("seed turn ok");
    const spawnSeed = await new Promise((res2) => { const ch = spawn(bin, ["-p", SPAWN_PROMPT], { cwd: work, env }); let o = "", e2 = ""; ch.stdout.on("data", (d) => { o += d; }); ch.stderr.on("data", (d) => { e2 += d; }); const t = setTimeout(() => { ch.kill("SIGKILL"); res2({ status: -1, stdout: o, stderr: e2 + " TIMEOUT" }); }, 120000); ch.on("exit", (c) => { clearTimeout(t); res2({ status: c, stdout: o, stderr: e2 }); }); });
    if (spawnSeed.status !== 0) fail("spawn-agent seed turn failed status=" + spawnSeed.status + " stdout=" + spawnSeed.stdout + " stderr=" + spawnSeed.stderr);
    pass("spawn-agent seed turn ok (agent_prompt bootstrap)");
    const ss = spawnSync(bin, ["serve", "start"], { cwd: work, env, encoding: "utf8", timeout: 60000 });
    if (ss.status !== 0) fail("serve start failed status=" + ss.status + " " + ss.stdout + " " + ss.stderr);
    daemonInfo = await waitFor("per-config daemon.json with port/token", 15000, () => { try { const v = JSON.parse(readFileSync(join(cfg, "daemon.json"), "utf8")); return v.port > 0 && v.token ? v : null; } catch (e) { return null; } });
    const baseUrl = "http://127.0.0.1:" + daemonInfo.port;
    pass("daemon running pid=" + daemonInfo.pid + " at " + baseUrl);
    const pageRes = await fetch(baseUrl + "/"); const pageText = await pageRes.text();
    if (pageRes.status !== 200 || pageText.indexOf("<") < 0) fail("GET / -> " + pageRes.status + " body: " + pageText.slice(0, 200));
    const noTok = await fetch(baseUrl + "/api/sessions");
    if (noTok.status !== 401) fail("GET /api/sessions without token -> " + noTok.status + " want 401");
    const withTok = await fetch(baseUrl + "/api/sessions", { headers: { Authorization: "Bearer " + daemonInfo.token } });
    const sj = await withTok.json();
    const seedSess = sj && sj.sessions ? await findSessionByPrompt(baseUrl, daemonInfo.token, sj.sessions, SEED_PROMPT) : null;
    const seedId = seedSess && seedSess.id;
    if (!seedId) fail("seeded session not found by title: " + JSON.stringify(sj).slice(0, 500));
    pass("GET / serves panel html; sessions 401 without token / 200 with token; seed=" + seedId);
    const chromeBin = chromeCandidates()[0]; if (!chromeBin) fail("no Chrome/Chromium binary found");
    const cdpPort = await freePort();
    const profileDir = join(root, "chrome-profile"); mkdirSync(profileDir, { recursive: true });
    chrome = spawn(chromeBin, ["--headless=new", "--disable-gpu", "--no-first-run", "--remote-debugging-port=" + cdpPort, "--remote-debugging-address=127.0.0.1", "--user-data-dir=" + profileDir, "about:blank"], { stdio: "ignore" });
    const version = await waitFor("chrome devtools version", 20000, async () => { const r = await fetch("http://127.0.0.1:" + cdpPort + "/json/version"); return r.ok ? await r.json() : null; });
    const targets = await (await fetch("http://127.0.0.1:" + cdpPort + "/json/list")).json();
    const pageTarget = targets.find((t) => t.type === "page"); if (!pageTarget) fail("no page target: " + JSON.stringify(targets).slice(0, 300));
    const ws = new WebSocket(pageTarget.webSocketDebuggerUrl);
    await new Promise((res2, rej2) => { ws.onopen = res2; ws.onerror = rej2; setTimeout(() => rej2(new Error("CDP ws open timeout")), 15000); });
    cdp = new Cdp(ws); await cdp.send("Page.enable"); await cdp.send("Runtime.enable"); await cdp.send("Network.enable"); await cdp.send("Log.enable");
    await cdp.send("Page.navigate", { url: baseUrl + "/" });
    await waitFor("panel top bar", 20000, async () => { const t = await cdp.domText(); return t.includes("OIR Panel") && t.includes("Daemon") ? true : null; }).catch(async (e) => { try { console.log("DOM dump:", (await cdp.evalJs("document.body.innerHTML.slice(0,2000)")) || ""); } catch (e2) {} throw e; });
    pass("headless chrome (" + (version.Browser || chromeBin) + ") opened panel, top bar present");
    const addBtn = await cdp.centerOfText("Daemon");
    if (!addBtn) fail("Daemon button not found");
    await cdp.clickAt(addBtn.x, addBtn.y);
    await waitFor("daemon dialog inputs", 10000, async () => { const n = await cdp.evalJs("document.querySelectorAll('input').length"); return n >= 2 ? true : null; });
    const rects = await cdp.evalJs("Array.from(document.querySelectorAll('input')).slice(0,2).map((el) => { el.focus(); const r = el.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })");
    if (!rects || rects.length < 2) fail("expected 2 inputs got " + JSON.stringify(rects));
    await cdp.clickAt(rects[0].x, rects[0].y); await cdp.send("Input.insertText", { text: baseUrl });
    await cdp.clickAt(rects[1].x, rects[1].y); await cdp.send("Input.insertText", { text: daemonInfo.token });
    const vals = await cdp.evalJs("Array.from(document.querySelectorAll('input')).slice(0,2).map((el) => el.value)");
    if (!vals || vals[0] !== baseUrl || vals[1] !== daemonInfo.token) fail("hand-filled mismatch: " + JSON.stringify(vals));
    const btn = await cdp.centerOfText("Add & connect");
    if (!btn) fail("connect control not found; DOM=" + (await cdp.domText()).slice(0, 500));
    await cdp.clickAt(btn.x, btn.y);
    pass("opened Daemon dialog, hand-filled URL+token via CDP input, clicked Add & connect");
    await waitFor("seeded session in list DOM", 20000, async () => { const t = await cdp.domText(); return t.includes(seedId) ? t : null; }).catch(async (e) => { console.log("DOM at failure:", (await cdp.domText()).slice(0, 1200)); try { const diag = await cdp.evalJs("fetch(" + JSON.stringify(baseUrl + "/api/sessions") + ", { headers: { Authorization: 'Bearer ' + " + JSON.stringify(daemonInfo.token) + " } }).then(async (r) => 'status=' + r.status + ' body=' + (await r.text()).slice(0, 200)).catch((x) => 'FETCH-ERR ' + x.message)"); console.log("IN-PAGE FETCH DIAG:", diag); } catch (e2) { console.log("diag failed", e2.message); } throw e; });
    pass("board shows seeded session card " + seedId);
    await expectAbsentPattern(cdp, /\$\s?\d/, "no currency amount text on board");
    await expectAbsent(cdp, " total", "no cost total text on board");
    const row = await cdp.centerOfCard(seedId); if (!row) fail("session card not clickable");
    await cdp.rightClickAt(row.x, row.y);
    await sleep(300);
    await expectAbsent(cdp, "Open conversation", "no card context menu Open conversation item after real right-click");
    await expectAbsent(cdp, "View swarm", "no card context menu View swarm item after real right-click");
    await cdp.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await cdp.shiftF10();
    await sleep(500);
    await expectAbsent(cdp, "Open conversation", "no card context menu Open conversation item after Shift+F10", false);
    await expectAbsent(cdp, "View swarm", "no card context menu View swarm item after Shift+F10", false);
    await cdp.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await cdp.clickAt(row.x, row.y);
    await sleep(1500);
    await waitFor("conversation sheet with seed prompt event via card left-click", 20000, async () => { const t = await cdp.domText(); return t.includes(SEED_PROMPT) ? t : null; }).catch(async (e) => { console.log("DOM at failure:", (await cdp.domText()).slice(0, 1200)); throw e; });
    pass("conversation sheet opened via card left-click; history event text present");
    await expectAbsent(cdp, TOOL_ALPHA, "tool call detail absent while group collapsed by default");
    await expectAbsent(cdp, "Cost", "no Cost label in sheet");
    await expectAbsentPattern(cdp, /\$\s?\d/, "no currency amount in sheet");
    const histText = await cdp.domText();
    if (!histText.includes(MD_BOLD)) fail("markdown bold text missing in sheet DOM");
    if (histText.includes("**" + MD_BOLD + "**")) fail("markdown bold rendered literally with ** markers");
    pass("assistant markdown rendered (bold text present without literal ** markers)");
    if (!histText.includes(CODE_TOKEN)) fail("fenced code token missing in sheet DOM");
    pass("fenced code block rendered in sheet");
    await waitFor("collapsed tool group trigger", 10000, async () => { const t = await cdp.domText(); return t.includes("2 tool calls") ? true : null; }).catch(async (e) => { console.log("DOM at failure:", (await cdp.domText()).slice(0, 1500)); throw e; });
    const groupBtn = await cdp.centerOfText("2 tool calls"); if (!groupBtn) fail("tool group trigger not clickable");
    await cdp.clickAt(groupBtn.x, groupBtn.y);
    const cardExpr = "(() => { const all = Array.from(document.querySelectorAll('*')); const title = all.find((el) => (el.textContent || '').trim() === '2 tool calls'); if (!title) return null; const tr = title.getBoundingClientRect(); const cands = all.filter((el) => (el.textContent || '').trim() === 'bash').map((el) => { const r = el.getBoundingClientRect(); return { r }; }).filter((c) => c.r.width && c.r.height && c.r.y >= tr.bottom - 1).sort((a, b) => (a.r.width * a.r.height) - (b.r.width * b.r.height)); if (!cands.length) return null; const r = cands[0].r; return { x: r.x + r.width / 2, y: r.y + r.height / 2, count: cands.length }; })()";
    const cardBtn = await waitFor("first tool card after expanding group", 10000, async () => { const v = await cdp.evalJs(cardExpr); return v && v.x ? v : null; }).catch(async (e) => { console.log("DOM at failure:", (await cdp.domText()).slice(0, 1500)); throw e; });
    console.log("FIRST TOOL CARD at:", JSON.stringify(cardBtn));
    if (!cardBtn) fail("first tool card header not clickable after group expand");
    await cdp.clickAt(cardBtn.x, cardBtn.y);
    await waitFor("tool result after expanding tool card", 10000, async () => { const t = await cdp.evalJs("document.body.textContent || ''"); return t && t.includes(TOOL_ALPHA) ? true : null; }).catch(async (e) => { console.log("DOM at failure:", (await cdp.domText()).slice(0, 1500)); throw e; });
    pass("tool group expands on trigger click to reveal tool call details (card result visible)");
    const ariaLabels = await cdp.evalJs("Array.from(document.querySelectorAll('[aria-label]')).map((el) => el.getAttribute('aria-label') + '|' + el.tagName).join('; ')");
    console.log("ARIA LABELS at sheet:", ariaLabels);
    const closeExpr = "(() => { const el = document.querySelector('[aria-label=\"Close\"]'); if (!el) return null; const r = el.getBoundingClientRect(); return r.width && r.height ? { x: r.x + r.width / 2, y: r.y + r.height / 2, rx: r.x, ry: r.y, rw: r.width, rh: r.height } : null; })()";
    let settledClose = null, prevClose = null;
    for (let attempt = 0; attempt < 24 && !settledClose; attempt++) { const cur = await cdp.evalJs(closeExpr); if (cur && prevClose && cur.rx === prevClose.rx && cur.ry === prevClose.ry && cur.rw === prevClose.rw && cur.rh === prevClose.rh) settledClose = cur; prevClose = cur; if (!settledClose) await sleep(250); }
    console.log("CLOSE BTN settled at:", JSON.stringify(settledClose));
    let closePath = "";
    if (settledClose) { for (let attempt = 0; attempt < 3 && !closePath; attempt++) { await cdp.clickAt(settledClose.x, settledClose.y); await sleep(1000); if (!(await cdp.domText()).includes("effort")) closePath = "CDP clickAt at settled rect"; } }
    if (!closePath) { const clicked = await cdp.evalJs("(() => { const el = document.querySelector('[aria-label=\"Close\"]'); if (!el) return 'missing'; el.click(); return 'clicked'; })()"); console.log("CLOSE DOM click fallback:", clicked); await sleep(1000); if (!(await cdp.domText()).includes("effort")) closePath = "DOM click fallback"; }
    if (!closePath) fail("conversation sheet did not close via Close button (settled CDP click and DOM click fallback both missed)");
    await waitFor("conversation sheet closed", 10000, async () => { const t = await cdp.domText(); return !t.includes("effort") ? true : null; }).catch(async (e) => { console.log("DOM at failure:", (await cdp.domText()).slice(0, 1200)); throw e; });
    pass("conversation sheet closed via Close icon button (" + closePath + ")");
    const spawnSessionsRes = await fetch(baseUrl + "/api/sessions", { headers: { Authorization: "Bearer " + daemonInfo.token } });
    const spawnSessionsJson = await spawnSessionsRes.json();
    const spawnSess = await findSessionByPrompt(baseUrl, daemonInfo.token, spawnSessionsJson.sessions || [], SPAWN_PROMPT);
    if (!spawnSess) fail("spawn-agent seed session not found in /api/sessions: " + JSON.stringify(spawnSessionsJson).slice(0, 500));
    const spawnId = spawnSess.id;
    const childInfo = await waitFor("subagent child job in spawn session jobs tree", 30000, async () => {
      const jr = await fetch(baseUrl + "/api/sessions/" + spawnId + "/jobs", { headers: { Authorization: "Bearer " + daemonInfo.token } });
      if (!jr.ok) return null;
      const jj = await jr.json();
      let found = null;
      const walk = (nodes) => { for (const n of nodes || []) { const sid = n.session && n.session.id ? n.session.id : n.job && n.job.session_id; if (sid && sid !== spawnId && !found) found = { id: sid, title: n.session && n.session.title ? n.session.title : CHILD_TASK }; walk(n.children); } };
      walk(jj.tree);
      return found;
    }).catch(async (e) => { console.log("DOM at failure:", (await cdp.domText()).slice(0, 1200)); throw e; });
    pass("subagent child job present in jobs tree child=" + childInfo.id + " title=" + childInfo.title);
    const spawnRow = await cdp.centerOfCard(spawnId); if (!spawnRow) fail("spawn-agent session card not clickable");
    await cdp.clickAt(spawnRow.x, spawnRow.y);
    await waitFor("spawn-agent sheet with subagent tabs", 20000, async () => { const t = await cdp.sheetText(); if (!t.includes(spawnId) || !t.includes(childInfo.title)) return null; const pp = await cdp.tabPair(childInfo.title, spawnId); return pp && pp.ok ? t : null; }).catch(async (e) => { console.log("DOM at failure:", (await cdp.domText()).slice(0, 1200)); throw e; });
    const pair0 = await cdp.settleTabPair(childInfo.title, spawnId);
    console.log("TAB PAIR root sheet:", JSON.stringify(pair0));
    if (!pair0 || !pair0.ok) fail("tab bar structure not proven (main+child labels not siblings in one tab row): " + JSON.stringify(pair0));
    const rootBaseline = ((x) => (x || "").split(/\s+/).join(" "))(await cdp.sheetContentText(childInfo.title, spawnId));
    if (!rootBaseline.includes(SPAWN_PROMPT)) fail("root baseline content missing root prompt before tab switch; content=" + rootBaseline.slice(0, 500));
    if (rootBaseline.includes(CHILD_REPLY)) fail("root baseline content unexpectedly contains child reply before tab switch");
    pass("subagent tabs bar structure proven (main+child labels siblings in one tab row); root baseline content proven (root prompt present, child reply absent)");
    const childReqMark = cdp.requests.length;
    await cdp.clickAt(pair0.child.x, pair0.child.y);
    const childFetch = await waitFor("child session fetch after child tab click", 20000, async () => { const u = cdp.requests.slice(childReqMark).find((x) => x.includes("/api/sessions/" + childInfo.id)); return u || null; });
    console.log("CHILD FETCH after child tab click:", childFetch);
    await waitFor("child conversation content after child tab click", 20000, async () => { const t = await cdp.sheetText(); const c = ((x) => (x || "").split(/\s+/).join(" "))(await cdp.sheetContentText(childInfo.title, spawnId)); return t.includes(childInfo.id + " \u00b7 ") && c.includes(CHILD_REPLY) && !c.includes(SPAWN_PROMPT) && !t.includes("loading\u2026") ? t : null; }).catch(async (e) => { console.log("DOM at failure:", (await cdp.domText()).slice(0, 1500)); throw e; });
    const pair1 = await cdp.settleTabPair(childInfo.title, spawnId);
    if (!pair1 || !pair1.ok) fail("tabs bar not stable while viewing child session: " + JSON.stringify(pair1));
    pass("child tab click switched conversation to child session " + childInfo.id + " (settled: child header present, child reply present, root prompt absent from content, tab bar stable)");
    const rootReqMark = cdp.requests.length;
    await cdp.clickAt(pair1.main.x, pair1.main.y);
    const rootFetch = await waitFor("root refetch after main tab click", 20000, async () => { const u = cdp.requests.slice(rootReqMark).find((x) => x.includes("/api/sessions/" + spawnId + "/events") || x.includes("/api/sessions/" + spawnId + "?") || x.endsWith("/api/sessions/" + spawnId) || x.includes("session_id=" + spawnId)); return u || null; });
    console.log("ROOT REFETCH after main tab click:", rootFetch);
    pass("root refetch observed in CDP trace after main tab click: " + rootFetch);
    await waitFor("root conversation content after main tab click", 20000, async () => { const t = await cdp.sheetText(); const c = ((x) => (x || "").split(/\s+/).join(" "))(await cdp.sheetContentText(childInfo.title, spawnId)); return t.includes(spawnId + " \u00b7 ") && c.includes(SPAWN_PROMPT) && !c.includes(CHILD_REPLY) && !t.includes("loading\u2026") ? t : null; }).catch(async (e) => { console.log("DOM at failure:", (await cdp.domText()).slice(0, 1500)); throw e; });
    pass("main tab click switched conversation back to root session " + spawnId + " (settled: root header present, root prompt present, child reply absent from content)");
    const tabsCloseRect = await cdp.evalJs("(() => { const el = document.querySelector('[aria-label=\"Close\"]'); if (!el) return null; const r = el.getBoundingClientRect(); return r.width && r.height ? { x: r.x + r.width / 2, y: r.y + r.height / 2 } : null; })()");
    if (tabsCloseRect) await cdp.clickAt(tabsCloseRect.x, tabsCloseRect.y);
    await sleep(1000);
    if ((await cdp.sheetText()).includes("effort")) { const tabsClose = await cdp.evalJs("(() => { const el = document.querySelector('[aria-label=\"Close\"]'); if (!el) return 'missing'; el.click(); return 'clicked'; })()"); console.log("TAB SHEET CLOSE DOM click fallback:", tabsClose); await sleep(1000); }
    await waitFor("tabs sheet closed", 10000, async () => { const t = await cdp.sheetText(); return !t.includes("effort") ? true : null; }).catch(async (e) => { console.log("DOM at failure:", (await cdp.domText()).slice(0, 1200)); throw e; });
    const row2 = await cdp.centerOfCard(seedId); if (!row2) fail("session card not clickable after sheet close");
    await cdp.clickAt(row2.x, row2.y);
    await waitFor("conversation sheet with seed prompt event", 20000, async () => { const t = await cdp.domText(); return t.includes(SEED_PROMPT) ? t : null; }).catch(async (e) => { console.log("DOM at failure:", (await cdp.domText()).slice(0, 1200)); throw e; });
    pass("conversation sheet opened via card click; history event text present");
    const before = await cdp.domText(); if (before.includes(marker)) fail("marker present before live turn (bug)");
    const live = spawn(bin, ["-p", "--session=" + seedId, LIVE_PROMPT], { cwd: work, env });
    let liveOut = "", liveErr = ""; live.stdout.on("data", (d) => { liveOut += d; }); live.stderr.on("data", (d) => { liveErr += d; });
    let liveCode = null; live.on("exit", (c) => { liveCode = c; });
    const seenText = await waitFor("live marker in open page DOM via SSE", 30000, async () => { const t = await cdp.domText(); return t.includes(marker) ? t : null; }).catch(async (e) => { console.log("DOM at failure:", (await cdp.domText()).slice(0, 1500)); throw e; });
    await waitFor("live turn exit", 30000, async () => liveCode !== null ? true : null);
    if (liveCode !== 0) fail("live turn exit " + liveCode + ": " + liveOut + " " + liveErr);
    if (!seenText.includes(marker)) fail("live marker missing in final DOM");
    pass("LIVE SSE: marker " + marker + " arrived in open detail DOM while page stayed open (no reload/navigation)");
    const shot = await cdp.send("Page.captureScreenshot", { format: "png" });
    const shotPath = SHOT_PATH;
    writeFileSync(shotPath, Buffer.from(shot.data, "base64"));
    console.log("SCREENSHOT " + shotPath);
    pass("screenshot saved to " + shotPath);
  } catch (e) {
    console.log("E2E FAIL: " + e.message);
    try { if (cdp) console.log("final DOM snippet:", (await cdp.domText()).slice(0, 800)); } catch (e2) {}
    cleanup(); process.exit(1);
  }
  cleanup(); console.log("E2E PASS");
}
main();
