// Fetches Microsoft's fixed-version WebView2 runtime that the launcher ships with (see docs/WEBVIEW2.md).
//
// Downloads the x64 CAB from Microsoft's own download server, checks its SHA-256, unpacks it with Windows'
// expand.exe into src-tauri/<FOLDER> (git-ignored) and checks the runtime's exe is there. Runs as part of
// `tauri build` (beforeBuildCommand); does nothing when the right version is already unpacked.
//
//   node scripts/fetch-webview2.mjs            fetch + unpack if needed
//   node scripts/fetch-webview2.mjs --check    exit 1 if it isn't unpacked (no download)
//
// To move to a newer runtime: change VERSION, URL and SHA256 here, the folder name in
// src-tauri/tauri.conf.json (bundle.windows.webviewInstallMode.path) and docs/WEBVIEW2.md.

import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { createReadStream, createWriteStream, existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { Readable } from "node:stream";
import { pipeline } from "node:stream/promises";
import { fileURLToPath, pathToFileURL } from "node:url";

export const VERSION = "158.0.4370.33";
export const FOLDER = `Microsoft.WebView2.FixedVersionRuntime.${VERSION}.x64`;
export const URL =
  "https://msedge.sf.dl.delivery.mp.microsoft.com/filestreamingservice/files/ecc2761e-1380-46ee-9552-995b039e4e47/" +
  `${FOLDER}.cab`;
export const SHA256 = "835da387df67797f710881f553bb6934d98f24d08e370456f48d38ed4e072b62";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const DEST = join(ROOT, "src-tauri", FOLDER);
const CACHE = join(ROOT, "target", "webview2");
const CAB = join(CACHE, `${FOLDER}.cab`);
// (kept outside the runtime folder: everything inside it is installed on players' PCs)
const STAMP = join(CACHE, `${FOLDER}.unpacked`);

const log = (m) => console.log(`[webview2] ${m}`);
const fail = (m) => {
  console.error(`[webview2] ${m}`);
  process.exit(1);
};

async function sha256(file) {
  const h = createHash("sha256");
  await pipeline(createReadStream(file), h);
  return h.digest("hex");
}

function unpacked() {
  return existsSync(join(DEST, "msedgewebview2.exe")) && existsSync(STAMP) && readFileSync(STAMP, "utf8").trim() === SHA256;
}

async function main() {
  if (process.platform !== "win32") {
    log("not Windows: nothing to fetch");
    return;
  }
  if (unpacked()) {
    log(`${FOLDER} already unpacked`);
    return;
  }
  if (process.argv.includes("--check")) fail(`${FOLDER} is not unpacked in src-tauri (run: node scripts/fetch-webview2.mjs)`);

  mkdirSync(CACHE, { recursive: true });
  if (!existsSync(CAB) || (await sha256(CAB)) !== SHA256) {
    log(`downloading ${URL}`);
    const res = await fetch(URL);
    if (!res.ok || !res.body) fail(`download failed: HTTP ${res.status}`);
    const part = `${CAB}.part`;
    await pipeline(Readable.fromWeb(res.body), createWriteStream(part));
    const got = await sha256(part);
    if (got !== SHA256) {
      rmSync(part, { force: true });
      fail(`SHA-256 mismatch: expected ${SHA256}, got ${got}`);
    }
    renameSync(part, CAB);
  }
  log(`CAB verified (SHA-256 ${SHA256})`);

  // expand.exe writes <out>\<FOLDER>\...: unpack next to src-tauri in a temp folder, then move into place.
  const tmp = join(CACHE, "unpack");
  rmSync(tmp, { recursive: true, force: true });
  mkdirSync(tmp, { recursive: true });
  const r = spawnSync("expand.exe", [CAB, "-F:*", tmp], { stdio: ["ignore", "ignore", "inherit"] });
  if (r.status !== 0) fail(`expand.exe failed (${r.status ?? r.error})`);
  const out = join(tmp, FOLDER);
  if (!existsSync(join(out, "msedgewebview2.exe"))) fail(`unpacked CAB has no ${FOLDER}\\msedgewebview2.exe`);
  rmSync(DEST, { recursive: true, force: true });
  renameSync(out, DEST);
  writeFileSync(STAMP, SHA256);
  rmSync(tmp, { recursive: true, force: true });
  log(`unpacked to ${DEST}`);
}

// (run as a script; importing it only gives the constants above)
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main().catch((e) => fail(e?.stack || String(e)));
