// npm run test:fields: the launcher's real page in a headless Edge/Chrome, with a stand-in for the Rust side, typing into
// the fields of pages that redraw themselves. Uses the local browser (BROWSER=<path> to pick one), no network.
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "vite";

const browser = [
  process.env.BROWSER,
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
].find((p) => p && existsSync(p));
if (!browser) throw new Error("No Edge or Chrome found: set BROWSER=<path>.");

// The Rust side: signed in, one friend, answers at once. window.__events fires what Rust would send.
function standIn() {
  const user = { id: "u2", username: "friend", display_name: "Friend", avatar_url: null };
  const settings = { parallel_downloads: 8, auto_update_launcher: false, auto_update_games: false, share_hardware_info: false, offer_crash_reports: false, assistant_share: true };
  window.__calls = [];
  window.__signedIn = !location.hash.includes("signin");
  window.__inbox = { incoming: [], outgoing: [], friend_requests: 0, server_time: "", key: "" };
  const answers = {
    app_info: () => ({ version: "0.0.0", api_base: "", dev_mode: false, account_url: null, platform: "windows" }),
    restore_session: () => (window.__signedIn ? { id: "u1", display_name: "Tester" } : null),
    get_language: () => ({ locale: "en", set_by: "launcher" }),
    get_settings: () => settings,
    library: () => [], catalog: () => [], pending_crashes: () => [], prereqs_check: () => [],
    social_inbox: () => structuredClone(window.__inbox),
    social_friends: () => ({ friends: [{ ...user, presence: { status: "offline" }, can_invite: false }], incoming: [], outgoing: [] }),
    social_friend_request: () => new Promise((r) => (window.__answerRequest = () => r({ state: "requested" }))),
    sign_in: () => new Promise(() => {}),
    sign_in_link: () => ({ url: "https://example.test/signin", opened: true, detail: "" }),
  };
  const cbs = new Map(), listeners = [];
  let n = 1;
  window.__events = (event, payload) => listeners.filter((l) => l.event === event).forEach((l) => cbs.get(l.handler)?.({ event, id: 1, payload }));
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main", windowLabel: "main" } },
    transformCallback: (cb) => (cbs.set(n, cb), n++),
    unregisterCallback: (id) => cbs.delete(id),
    convertFileSrc: (p) => p,
    invoke: async (cmd, args) => {
      window.__calls.push([cmd, args]);
      if (cmd === "plugin:event|listen") return listeners.push(args), n++;
      return answers[cmd] ? answers[cmd](args) : null;
    },
  };
}

let vite, proc, profile, base, port;
before(async () => {
  vite = await createServer({ configFile: "vite.config.ts", logLevel: "error", server: { port: 14207, strictPort: false } });
  await vite.listen();
  base = vite.resolvedUrls.local[0];
  profile = mkdtempSync(join(tmpdir(), "zl-fields-"));
  proc = spawn(browser, ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--disable-gpu", "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  port = await new Promise((ok, no) => {
    let s = "";
    proc.stderr.on("data", (d) => { const m = /ws:\/\/127\.0\.0\.1:(\d+)/.exec((s += d)); if (m) ok(m[1]); });
    proc.on("exit", () => no(new Error("the browser stopped: " + s)));
  });
});
after(async () => {
  const gone = new Promise((r) => proc.once("exit", r));
  proc.kill();
  await gone;
  await vite.close();
  try { rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }); } catch { /* the temp folder's own clean-up */ }
});

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function open(hash = "") {
  const target = await (await fetch(`http://127.0.0.1:${port}/json/new?about:blank`, { method: "PUT" })).json();
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r) => (ws.onopen = r));
  let id = 0;
  const waiting = new Map();
  ws.onmessage = (m) => { const d = JSON.parse(m.data); waiting.get(d.id)?.(d); waiting.delete(d.id); };
  const send = (method, params = {}) => new Promise((ok, no) => { waiting.set(++id, (d) => (d.error ? no(new Error(d.error.message)) : ok(d.result))); ws.send(JSON.stringify({ id, method, params })); });
  const js = async (expression) => {
    const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    return r.result.value;
  };
  const until = async (expression) => {
    for (let i = 0; i < 100; i++) { if (await js(expression)) return; await sleep(100); }
    throw new Error("never became true: " + expression + "\n" + (await js("document.body.innerText")));
  };
  await send("Page.enable");
  // the page's 15 s timer is driven by hand: window.__poll()
  await send("Page.addScriptToEvaluateOnNewDocument", { source: `(${standIn})(); { const si = window.setInterval; window.setInterval = (f, ms, ...a) => (ms === 15000 ? ((window.__poll = f), 0) : si(f, ms, ...a)); }` });
  await send("Page.navigate", { url: base + hash });
  return { send, js, until, type: (text) => send("Input.insertText", { text }), close: () => send("Page.close").catch(() => {}) };
}
const at = (id) => `(() => { const e = document.querySelector('[data-id="${id}"]'); return e && [e.value, document.activeElement === e, e.selectionStart, e.selectionEnd]; })()`;
/** One round of the 15 s timer, and proof that it redrew the page. */
async function redraw(p, does = "window.__poll()") {
  await p.js(`document.querySelector("#app").firstElementChild.__old = true; ${does}; 0`);
  await p.until(`!document.querySelector("#app").firstElementChild.__old`);
}
async function openFriends(p) {
  await p.until(`!!document.querySelector('[data-id="nav-friends"]')`);
  await p.js(`document.querySelector('[data-id="nav-friends"]').click()`);
  await p.until(`!!document.querySelector('[data-id="friend-name"]')`);
}

test("friends: a name typed slowly stays through the refreshes, with focus and cursor", async () => {
  const p = await open();
  await openFriends(p);
  await p.js(`document.querySelector('[data-id="friend-name"]').focus()`);
  await p.type("some");
  await redraw(p);
  assert.deepEqual(await p.js(at("friend-name")), ["some", true, 4, 4]);
  await p.type("body");
  await p.js(`document.activeElement.setSelectionRange(2, 5)`);
  await redraw(p);
  assert.deepEqual(await p.js(at("friend-name")), ["somebody", true, 2, 5]);
  await p.close();
});

test("friends: sending clears the name even when a refresh came in between", async () => {
  const p = await open();
  await openFriends(p);
  await p.js(`document.querySelector('[data-id="friend-name"]').focus()`);
  await p.type("somebody");
  await p.js(`document.querySelector('[data-id="friend-add"]').click()`);
  await p.until(`!!window.__answerRequest`);
  await redraw(p);
  assert.equal((await p.js(at("friend-name")))[0], "somebody");
  await p.js(`window.__answerRequest()`);
  await p.until(`document.querySelector('[data-id="friend-name"]').value === ""`);
  assert.deepEqual(await p.js(`window.__calls.filter((c) => c[0] === "social_friend_request").map((c) => c[1].username)`), ["somebody"]);
  await p.close();
});

test("redeem a key: the box keeps its text and focus while the page behind it refreshes", async () => {
  const p = await open();
  await openFriends(p);
  await p.js(`document.querySelector('[data-id="nav-redeem"]').click()`);
  await p.until(`document.activeElement?.dataset.id === "key-input"`);
  await p.type("ABCD-12");
  await redraw(p);
  assert.deepEqual((await p.js(at("key-input"))).slice(0, 2), ["ABCD-12", true]);
  await p.close();
});

test("assistant: a question and the chat search stay through a redraw, with focus and cursor", async () => {
  const p = await open();
  await p.until(`!!document.querySelector('[data-id="nav-assistant"]')`);
  await p.js(`document.querySelector('[data-id="nav-assistant"]').click()`);
  for (const [i, id] of ["as-input", "as-search"].entries()) {
    await p.until(`!!document.querySelector('[data-id="${id}"]')`);
    // (the stand-in has no assistant to talk to, so its box is switched off: switch it on to type)
    await p.js(`(() => { const e = document.querySelector('[data-id="${id}"]'); e.disabled = false; e.focus(); })()`);
    await p.type("how do I");
    await p.js(`document.activeElement.setSelectionRange(3, 3)`);
    await redraw(p, `window.__inbox.friend_requests = ${i + 1}; window.__poll()`);
    assert.deepEqual(await p.js(at(id)), ["how do I", true, 3, 3], id);
  }
  await p.close();
});

test("sign in: the pasted address keeps focus and cursor when the page redraws", async () => {
  const p = await open("#signin");
  await p.until(`!!document.querySelector('[data-id="signin"]')`);
  await p.js(`document.querySelector('[data-id="signin"]').click()`);
  await p.until(`!!document.querySelector("#signin-paste")`);
  await p.js(`document.querySelector("#signin-paste").focus()`);
  await p.type("http://127");
  await redraw(p, `window.__events("sign-in-link", { url: "https://example.test/2", opened: true, detail: "" })`);
  assert.deepEqual(await p.js(`(() => { const e = document.querySelector("#signin-paste"); return [e.value, document.activeElement === e, e.selectionStart]; })()`), ["http://127", true, 10]);
  await p.close();
});
