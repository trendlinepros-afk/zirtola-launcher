#!/usr/bin/env node
// Builds the launcher's two Windows setups for one version (docs/WEBVIEW2.md):
//
//   target/release/bundle/nsis/Zirtola Launcher_<v>_x64-setup.exe(.sig)    FULL: with Microsoft's fixed-version
//       WebView2 runtime (about 320 MB). For zirtola.com/download/launcher, i.e. new installs and reinstalls.
//   target/release/bundle/nsis/Zirtola Launcher_<v>_x64-update.exe(.sig)   SMALL: no runtime (about 4 MB). The
//       update bundle installed launchers download; it leaves a runtime that is already installed in place.
//
// Both are signed for the updater (TAURI_SIGNING_PRIVATE_KEY[_PASSWORD], else the key in
// %USERPROFILE%\.zirtola-launcher-secrets\updater.key). Authenticode signing happens through
// bundle.windows.signCommand as usual.
//
//   node scripts/build-launcher.mjs --version 0.2.11 [--only full|update]
//
// The small one is built first and renamed, because both builds write the same *-setup.exe name.

import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { FOLDER } from "./fetch-webview2.mjs";

const ROOT = join(fileURLToPath(import.meta.url), "..", "..");
const args = process.argv.slice(2);
const value = (n) => {
  const i = args.indexOf(`--${n}`);
  return i >= 0 ? args[i + 1] : undefined;
};
const log = (m) => console.log(`[build-launcher] ${m}`);
const fail = (m) => {
  console.error(`[build-launcher] ${m}`);
  process.exit(1);
};

const version = value("version") ?? "";
if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version)) fail("--version x.y.z is required");
const pkgVersion = JSON.parse(readFileSync(join(ROOT, "package.json"), "utf8")).version;
if (pkgVersion !== version) fail(`package.json is at ${pkgVersion}, not ${version} (bump it first, e.g. with release-launcher.mjs)`);
const only = value("only");
if (only && only !== "full" && only !== "update") fail("--only must be full or update");

const env = { ...process.env };
if (!env.TAURI_SIGNING_PRIVATE_KEY) {
  const keyFile = env.TAURI_SIGNING_PRIVATE_KEY_FILE ?? join(env.USERPROFILE ?? "", ".zirtola-launcher-secrets", "updater.key");
  if (!existsSync(keyFile)) fail(`no TAURI_SIGNING_PRIVATE_KEY and no key at ${keyFile}`);
  env.TAURI_SIGNING_PRIVATE_KEY = readFileSync(keyFile, "utf8");
  if (env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD === undefined) {
    env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD = existsSync(`${keyFile}.password`) ? readFileSync(`${keyFile}.password`, "utf8").trim() : "";
  }
}

const dir = join(ROOT, "target", "release", "bundle", "nsis");
const setup = join(dir, `Zirtola Launcher_${version}_x64-setup.exe`);
const update = join(dir, `Zirtola Launcher_${version}_x64-update.exe`);
mkdirSync(join(ROOT, "target"), { recursive: true });

// Config overrides go in files: a JSON argument loses its quotes in a shell.
function build(name, override) {
  const file = join(ROOT, "target", `launcher-${name}.conf.json`);
  writeFileSync(file, JSON.stringify(override, null, 2));
  log(`building the ${name} setup`);
  const r = spawnSync("npx", ["tauri", "build", "--bundles", "nsis", "--config", `"${file}"`], { cwd: ROOT, stdio: "inherit", env, shell: true });
  if (r.status !== 0) fail(`tauri build (${name}) failed`);
  if (!existsSync(setup) || !existsSync(`${setup}.sig`)) fail(`tauri build (${name}) made no signed ${setup}`);
}

if (only !== "full") {
  for (const f of [update, `${update}.sig`]) rmSync(f, { force: true });
  build("update", { bundle: { createUpdaterArtifacts: true } });
  renameSync(setup, update);
  renameSync(`${setup}.sig`, `${update}.sig`);
}
if (only !== "update") {
  build("full", {
    build: { beforeBuildCommand: "node scripts/fetch-webview2.mjs && npm run build:ui" },
    bundle: {
      createUpdaterArtifacts: true,
      // (the override is merged into tauri.conf.json as a JSON merge patch: null removes the base's "silent")
      windows: { webviewInstallMode: { type: "fixedRuntime", path: `./${FOLDER}/`, silent: null } },
    },
  });
}

const mb = (f) => (existsSync(f) ? `${(statSync(f).size / 1048576).toFixed(1)} MB` : "not built");
log(`full   (download page): ${setup}  ${mb(setup)}`);
log(`update (update bundle): ${update}  ${mb(update)}`);
