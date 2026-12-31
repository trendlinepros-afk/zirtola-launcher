// Updates end to end, in the real launcher window, against a stand-in server that misbehaves on purpose: silent for a
// minute, gone for longer than the launcher waits, the launcher ended mid-download, the game's files in use, and the
// launcher's own update going silent. Windows only.
//
// It never touches the player's launcher: a debug build with an identifier of its own (so it is not handed to a
// launcher that is already open), its data, logs, settings and games in a folder made for the run, and the mock server
// on 127.0.0.1. Nothing is installed and no launcher setup is ever run (the update it offers has no valid signature).
//
//   npx tauri build --debug --no-bundle --config <file with {"identifier":"com.zirtola.launcher.e2e"}>
//                                                (the exe; also needs zirtola-publish.exe from any build)
//   node scripts/e2e-updates.mjs --exe <zirtola-launcher.exe> --publish <zirtola-publish.exe> [--only silent,kill,...]
//                                [--dir <work folder>] [--expect-launcher-hang]
import { execFileSync, spawn } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const arg = (n, d) => { const i = process.argv.indexOf(`--${n}`); return i < 0 ? d : process.argv[i + 1]; };
const EXE = arg("exe"), PUBLISH = arg("publish");
if (!EXE || !PUBLISH) throw new Error("--exe and --publish are required");
const ONLY = arg("only")?.split(",");
const HANG = process.argv.includes("--expect-launcher-hang"); // a launcher without the limit: shows that the test sees it
const WORK = fs.mkdtempSync(join(arg("dir", tmpdir()), "e2e-updates-"));
const PORT = 18901, MOCK = 18902, CDP = 18903;
const BASE = `http://127.0.0.1:${PORT}`;
const GAME = "dirt-simulator", GAMEDIR = join(WORK, "games", "Dirt Digger");
const PAK = "DirtDigger/Content/Paks/DirtDigger-Windows.pak";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const T0 = Date.now();
const say = (m) => console.log(`${((Date.now() - T0) / 1000).toFixed(1).padStart(7)}  ${m}`);
let failures = 0;
const ok = (c, m) => { say(`${c ? "PASS" : "FAIL"}  ${m}`); if (!c) failures++; };
const own = new Set(); // processes this script started: the only ones it ever ends
const start = (cmd, args, opts) => { const p = spawn(cmd, args, opts); own.add(p); p.on("exit", () => own.delete(p)); return p; };
const kill = (p) => { try { execFileSync("taskkill", ["/PID", String(p.pid), "/T", "/F"], { stdio: "ignore" }); } catch { /* gone */ } };

// ---------------------------------------------------------------- builds: a stand-in game that stays open

const files = {}; // version -> { path: sha256 }
const sha = (p) => crypto.createHash("sha256").update(fs.readFileSync(p)).digest("hex");
function makeBuilds(versions) {
  const csc = join(process.env.WINDIR, "Microsoft.NET", "Framework64", "v4.0.30319", "csc.exe");
  for (const v of versions) {
    const dir = join(WORK, "build", v);
    fs.mkdirSync(join(dir, dirname(PAK)), { recursive: true });
    const src = join(WORK, `game-${v}.cs`);
    fs.writeFileSync(src, `using System; using System.Threading; using System.Windows.Forms;
class G { const string V = "${v}"; [STAThread] static void Main(string[] a) {
  if (Array.IndexOf(a, "-window") >= 0) { Application.Run(new Form { Text = "Stand-in game " + V, Width = 300, Height = 120 }); return; }
  Thread.Sleep(Timeout.Infinite); } }`);
    execFileSync(csc, ["/nologo", "/target:winexe", `/out:${join(dir, "DirtDigger.exe")}`, src]);
    fs.writeFileSync(join(dir, PAK), crypto.randomBytes(60 << 20));
    fs.writeFileSync(join(dir, "DirtDigger", "same.bin"), Buffer.alloc(3 << 20, 7));
    files[v] = Object.fromEntries(["DirtDigger.exe", PAK, "DirtDigger/same.bin"].map((f) => [f, sha(join(dir, f))]));
    execFileSync(PUBLISH, ["build", "--game", GAME, "--version", v, "--exe", "DirtDigger.exe", "--input", dir,
      "--store", join(WORK, "data", "cdn", GAME, "chunks"), "--key", join(WORK, "data", "keys", "manifest-key.json"),
      "--out", join(WORK, "data", "manifests", GAME, `${v}.json`)], { stdio: "ignore" });
    fs.rmSync(dir, { recursive: true });
  }
}
const installed = (v) => Object.entries(files[v]).every(([f, h]) => { try { return sha(join(GAMEDIR, f)) === h; } catch { return false; } });

// ---------------------------------------------------------------- the server in front of the mock: slow, silent or gone

const net = { mode: "ok", delay: 700, chunks: 0, updateHits: 0, offerUpdate: false };
const front = http.createServer((req, res) => {
  if (net.mode === "gone") return void req.socket.destroy();
  if (net.mode === "silent") return; // the connection stays open and nothing ever comes
  if (req.url.startsWith("/v1/launcher/update")) {
    if (!net.offerUpdate) { res.writeHead(204); return void res.end(); }
    res.writeHead(200, { "Content-Type": "application/json" });
    return void res.end(JSON.stringify({ version: "99.0.0", notes: "- stand-in", pub_date: "2026-12-31T00:00:00Z", platforms: { "windows-x86_64": { url: `${BASE}/setup.exe`, signature: "bm90IGEgc2lnbmF0dXJl" } } }));
  }
  if (req.url === "/setup.exe") { // a third of it, then silence
    net.updateHits++;
    res.writeHead(200, { "Content-Length": 3_000_000 });
    return void res.write(Buffer.alloc(1_000_000));
  }
  const chunk = req.url.startsWith("/cdn/");
  const body = [];
  req.on("data", (d) => body.push(d)).on("end", () => {
    const up = http.request({ host: "127.0.0.1", port: MOCK, path: req.url, method: req.method, headers: { ...req.headers, host: `127.0.0.1:${MOCK}` } }, (r) => {
      const got = [];
      r.on("data", (d) => got.push(d)).on("end", async () => {
        let b = Buffer.concat(got);
        if (chunk) { // in pieces, so that silence and a lost server come in the middle of a chunk
          res.writeHead(r.statusCode, { "Content-Type": "application/octet-stream", "Content-Length": b.length });
          for (let i = 0; i < b.length; i += 256 << 10) {
            await sleep(net.delay);
            if (net.mode === "gone") return void req.socket.destroy();
            if (net.mode === "silent" || res.destroyed) return;
            res.write(b.subarray(i, i + (256 << 10)));
          }
          net.chunks++;
          return void res.end();
        } else b = Buffer.from(b.toString("utf8").replaceAll(`127.0.0.1:${MOCK}`, `127.0.0.1:${PORT}`));
        const h = { ...r.headers, "content-length": b.length }; delete h["transfer-encoding"];
        if (h.location) h.location = h.location.replaceAll(`127.0.0.1:${MOCK}`, `127.0.0.1:${PORT}`);
        res.writeHead(r.statusCode, h); res.end(b);
      });
    });
    up.on("error", () => req.socket.destroy());
    up.end(Buffer.concat(body));
  });
});
const setMode = (m) => { net.mode = m; if (m === "gone") front.closeAllConnections(); say(`-- server: ${m}`); };
const release = (v) => fetch(`http://127.0.0.1:${MOCK}/dev/release`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ game_id: GAME, version: v }) });

// ---------------------------------------------------------------- the launcher's window

// The window is driven through its debugging port. The launcher passes its own switches to WebView2, which then ignores
// the ones in the environment, so the port goes into a copy of the exe, in place of switches the test doesn't need.
const TEST_EXE = join(WORK, "launcher-under-test.exe");
{
  const exe = fs.readFileSync(EXE), was = Buffer.from("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection");
  if (!exe.includes(was)) throw new Error("the exe's WebView2 switches are not where the test expects them");
  for (let i; (i = exe.indexOf(was)) >= 0; ) exe.write(`--remote-debugging-port=${CDP}`.padEnd(was.length), i, "latin1");
  fs.writeFileSync(TEST_EXE, exe);
}
let launcher, ws, seq = 0;
const waiting = new Map();
const local = join(WORK, "local");
async function openLauncher() {
  launcher = start(TEST_EXE, [], { stdio: ["ignore", fs.openSync(join(WORK, "launcher.log"), "a"), fs.openSync(join(WORK, "launcher.log"), "a")], env: {
    ...process.env, LOCALAPPDATA: local, APPDATA: join(WORK, "roaming"), ZIRTOLA_DEV_DATA_DIR: join(WORK, "launcher"), ZIRTOLA_API_BASE: BASE, ZIRTOLA_NO_BROWSER: "1" } });
  for (let i = 0; ; i++) {
    try {
      const page = (await (await fetch(`http://127.0.0.1:${CDP}/json`)).json()).find((p) => p.type === "page");
      if (page) { ws = new WebSocket(page.webSocketDebuggerUrl); break; }
    } catch { /* not up yet */ }
    if (i > 60) throw new Error("the launcher's window did not come up");
    await sleep(500);
  }
  await new Promise((r) => (ws.onopen = r));
  ws.onmessage = (m) => { const d = JSON.parse(m.data); waiting.get(d.id)?.(d.result); waiting.delete(d.id); };
  await until(() => js("!!document.querySelector('.titlebar, #app *')"), 20, "the page");
}
const cdp = (method, params = {}) => new Promise((r) => { waiting.set(++seq, r); ws.send(JSON.stringify({ id: seq, method, params })); });
async function js(expression) {
  const r = await cdp("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (r?.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
  return r?.result?.value;
}
const invoke = (cmd, args = {}) => js(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args)})`);
const has = (id) => js(`!!document.querySelector('[data-id="${id}"]:not(:disabled)')`);
const click = async (id) => { await until(() => has(id), 20, `the ${id} button`); await js(`document.querySelector('[data-id="${id}"]:not(:disabled)').click()`); say(`click ${id}`); };
const shot = async (name) => fs.writeFileSync(join(WORK, `${name}.png`), Buffer.from((await cdp("Page.captureScreenshot", { format: "png" })).data, "base64"));
async function until(f, secs, what) {
  const end = Date.now() + secs * 1000;
  for (;;) {
    const v = await f();
    if (v) return v;
    if (Date.now() > end) throw new Error(`no ${what} within ${secs} s`);
    await sleep(300);
  }
}
/** The page again, as after a start: what is on offer is asked for afresh, windows over the page are gone. */
async function reload() {
  await js("window.__old = 1, location.reload()");
  await until(() => js("!window.__old && !!document.querySelector('.actions, .progress-panel')").catch(() => false), 40, "library after a reload");
  await sleep(1500);
  await js("document.querySelectorAll('.modal-backdrop').forEach((m) => m.remove())");
}
const panel = () => js(`(() => { const q = (c) => document.querySelector('.progress-panel ' + c)?.textContent ?? ''; return document.querySelector('.progress-panel') ? { label: q('.p-label'), pct: parseFloat(q('.p-pct')) || 0, detail: q('.p-detail') } : null })()`);
const toasts = () => js("[...document.querySelectorAll('.toast')].map((t) => t.className + ': ' + t.textContent)");
/** Follows the job to its end; returns what was said and the longest time the bar stood still with nothing said. */
async function follow(secs, each = () => {}) {
  const end = Date.now() + secs * 1000, seen = [], details = new Set();
  let last = -1, since = Date.now(), mute = 0;
  for (;;) {
    const p = await panel();
    for (const t of await toasts()) if (!seen.includes(t)) { seen.push(t); say(`   ${t}`); }
    if (p) {
      if (!details.has(p.detail) && /No connection/.test(p.detail)) { say(`   ${p.pct}%  ${p.detail}`); details.add(p.detail); }
      if (p.pct !== last || /No connection/.test(p.detail) || p.label === "Finishing up") { last = p.pct; since = Date.now(); }
      mute = Math.max(mute, Date.now() - since);
      await each(p);
    } else if (seen.length) return { seen, details: [...details], mute: mute / 1000 };
    if (Date.now() > end) throw new Error(`the job did not end within ${secs} s (${JSON.stringify(p)})`);
    await sleep(400);
  }
}
const failed = (r) => r.seen.find((t) => t.includes("error")) ?? "";
const at = (pct) => until(async () => ((await panel())?.pct ?? 0) >= pct, 60, `${pct}%`);
const log = () => fs.readFileSync(join(local, "Zirtola Launcher", "logs", "startup.log"), "utf8");

// ---------------------------------------------------------------- the cases

const cases = {
  async silent() {
    await click("install");
    await until(() => has("install-path"), 10, "the install window");
    await js(`(() => { const i = document.querySelector('[data-id="install-path"]'); i.value = ${JSON.stringify(GAMEDIR)}; i.dispatchEvent(new Event('change')); })()`);
    await sleep(1000);
    await click("do-install");
    await at(25);
    setMode("silent");
    setTimeout(() => setMode("ok"), 60_000);
    setTimeout(() => void shot("silent"), 45_000);
    const r = await follow(240);
    ok(!failed(r) && installed("1.0.0"), "silent for a minute: the install goes on by itself and every file is right");
    ok(r.details.length > 0, "it said that there was no connection");
    say(`   bar still with nothing said: ${r.mute.toFixed(0)} s at the longest`);
  },
  async kill() {
    await release("1.0.1"); await reload();
    net.chunks = 0;
    await click("update");
    await at(40);
    say("-- launcher ended (taskkill)");
    kill(launcher); await sleep(2000);
    const before = net.chunks, noted = Object.values(JSON.parse(fs.readFileSync(join(GAMEDIR, ".zirtola", "pending.json"))).done).reduce((n, d) => n + d.length, 0);
    ok(installed("1.0.0"), "the installed version is untouched");
    net.chunks = 0;
    await openLauncher(); await reload();
    const label = await js(`document.querySelector('[data-id="update"]')?.textContent`);
    ok(/1\.0\.1/.test(label ?? ""), `started again, it offers to go on: "${label}"`);
    await click("update");
    const r = await follow(120);
    ok(!failed(r) && installed("1.0.1"), "the update finishes and every file is right");
    const want = JSON.parse(Buffer.from(JSON.parse(fs.readFileSync(join(WORK, "data", "manifests", GAME, "1.0.1.json"))).manifest, "base64url")).files.filter((f) => f.path !== "DirtDigger/same.bin").reduce((n, f) => n + f.chunks.length, 0);
    say(`   ${want} chunks in all: ${before} sent before, ${noted} of them noted as done, ${net.chunks} sent after`);
    ok(noted > 0 && net.chunks <= want - noted, "what was noted as done is not downloaded again");
  },
  async window() {
    await release("1.0.2"); await reload();
    const game = start(join(GAMEDIR, "DirtDigger.exe"), ["-window"]);
    await sleep(1500);
    await click("update");
    const r = await follow(120);
    ok(/still open/.test(failed(r)), "the game is open: said so");
    ok(game.exitCode === null, "the open game is left alone");
    ok(sha(join(GAMEDIR, "DirtDigger.exe")) === files["1.0.1"]["DirtDigger.exe"], "its program is still the old one");
    await shot("game-open");
    kill(game); await sleep(1000);
    net.chunks = 0;
    await reload(); await click("update");
    const r2 = await follow(60);
    ok(!failed(r2) && installed("1.0.2") && net.chunks === 0, `closed, the update finishes with nothing downloaded again (${net.chunks} chunks)`);
  },
  async leftover() {
    await release("1.0.3"); await reload();
    const game = start(join(GAMEDIR, "DirtDigger.exe"), []);
    const t = Date.now();
    net.delay = 50;
    await click("update");
    const r = await follow(50);
    ok(/starting or still closing/.test(failed(r)), "a game with no window, just started: asks to wait");
    await sleep(Math.max(0, 63_000 - (Date.now() - t)));
    await reload(); await click("update");
    const r2 = await follow(60);
    ok(!failed(r2) && installed("1.0.3"), "left behind for over a minute: it is ended and the update finishes");
    ok(game.exitCode !== null || game.signalCode !== null, "the leftover is gone");
    net.delay = 700;
  },
  async locked() {
    await release("1.0.4"); await reload();
    const ps = start("powershell", ["-NoProfile", "-Command", `$f=[IO.File]::Open('${join(GAMEDIR, PAK)}','Open','Read','Read'); Start-Sleep 600`]);
    await sleep(2500);
    net.delay = 50;
    await click("update");
    const r = await follow(90);
    ok(/would not let the launcher replace/.test(failed(r)) && failed(r).includes("DirtDigger-Windows.pak"), "a file held by another program, no game running: named");
    kill(ps); await sleep(1000);
    net.chunks = 0;
    await reload(); await click("update");
    const r2 = await follow(60);
    ok(!failed(r2) && installed("1.0.4") && net.chunks === 0, "let go, the update finishes with nothing downloaded again");
    net.delay = 700;
  },
  async gone() {
    await release("1.0.5"); await reload();
    await click("update");
    await at(30);
    setMode("gone");
    const r = await follow(420);
    ok(/The download stopped/.test(failed(r)), "no server for over 5 minutes: ends with a message");
    ok(/FAILED \(connection_lost\)/.test(log()), "and startup.log says why");
    await shot("gone");
    ok(!(await panel()) && (await has("update")), "the button to go on is there, with the server still away");
    setMode("ok");
    await reload(); await click("update");
    const r2 = await follow(120);
    ok(!failed(r2) && installed("1.0.5"), "back again, the update finishes");
  },
  async launcher() {
    net.offerUpdate = true;
    await reload();
    await click("launcher-update");
    await sleep(800);
    const t = Date.now();
    await js(`(() => { const b = [...document.querySelectorAll('.modal-backdrop button')].find((b) => b.classList.contains('primary')); b.click(); })()`);
    await until(() => net.updateHits > 0, 15, "request for the launcher's setup");
    await sleep(3000);
    say(`   shown: ${await js(`document.querySelector('[data-id="launcher-update"]')?.textContent`)}`);
    const freed = await until(() => has("launcher-update"), 90, "end of the launcher's own update").catch(() => false);
    const s = ((Date.now() - t) / 1000).toFixed(0);
    if (HANG) ok(!freed, `without the limit it still stands there after ${s} s`);
    else {
      ok(freed, `the launcher's own update gone silent ends after ${s} s and can be started again`);
      say(`   ${(await toasts()).join(" | ")}`);
    }
    net.offerUpdate = false;
  },
};

// ----------------------------------------------------------------

let mock;
try {
  say(`work folder ${WORK}`);
  const { ensureKey } = await (process.env.MOCK_DATA_DIR = join(WORK, "data"), import("../mock-server/lib.mjs"));
  ensureKey(join(WORK, "data", "keys", "manifest-key.json"), "mock-manifest-1", "manifest");
  makeBuilds(["1.0.0", "1.0.1", "1.0.2", "1.0.3", "1.0.4", "1.0.5"]);
  fs.writeFileSync(join(WORK, "data", "releases.json"), JSON.stringify({ [GAME]: { live: "1.0.0", notes: {} } }));
  await new Promise((r) => front.listen(PORT, "127.0.0.1", r));
  mock = start(process.execPath, [join(ROOT, "mock-server", "server.mjs")], { stdio: "ignore", env: { ...process.env, MOCK_PORT: String(MOCK), MOCK_DATA_DIR: join(WORK, "data"), MOCK_AUTO_APPROVE: "acct_miner" } });
  await until(() => fetch(`${BASE}/v1/config`).then((r) => r.ok, () => false), 20, "mock server");
  await openLauncher();
  await invoke("set_language", { locale: "en" });
  await js("localStorage.setItem('zirtola.requirementsSeen', '1')");
  const link = invoke("sign_in").catch((e) => say(`sign-in: ${e.message}`));
  const l = await until(() => invoke("sign_in_link"), 20, "sign-in link");
  await fetch(l.url);
  await link;
  await reload();
  for (const [name, run] of Object.entries(cases)) {
    if (ONLY && !ONLY.includes(name)) continue;
    say(`== ${name}`);
    try { await run(); } catch (e) { ok(false, `${name}: ${e.message}`); await shot(`failed-${name}`).catch(() => {}); setMode("ok"); }
  }
} catch (e) {
  ok(false, e.stack);
} finally {
  await invoke("sign_out").catch(() => {}); // (removes the test sign-in from Windows' credential store)
  for (const p of [...own]) kill(p);
  front.close(); front.closeAllConnections();
}
say(failures ? `${failures} FAILED` : "all passed");
process.exit(failures ? 1 : 0);
