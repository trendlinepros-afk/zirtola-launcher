#!/usr/bin/env node
// The Zirtola Launcher's installer and updates live in the private Railway
// bucket, never on GitHub. Layout:
//
//   launcher/<version>/Zirtola.Launcher_<version>_x64-setup.exe    FULL installer, with Microsoft's WebView2
//                                                                   runtime: the download page
//   launcher/<version>/Zirtola.Launcher_<version>_x64-setup.exe.sig
//   launcher/<version>/Zirtola.Launcher_<version>_x64-update.exe   SMALL update bundle, no runtime (since 0.2.11)
//   launcher/<version>/Zirtola.Launcher_<version>_x64-update.exe.sig
//   launcher/<version>/release.json   { version, file, key, sha256, size, signature, notes, pub_date,
//                                       update: { file, key, sha256, size, signature },
//                                       linux?: { appimage: { file, key, sha256, size, signature },
//                                                 deb?: { file, key, sha256, size, signature? } } }
//   launcher/latest.json              copy of the current release.json: THE POINTER
//
// Linux (optional, since the Linux launcher): the AppImage and .deb with their .sig files under
//   launcher/<version>/linux/Zirtola.Launcher_<version>_amd64.AppImage(.sig)
//   launcher/<version>/linux/Zirtola.Launcher_<version>_amd64.deb(.sig)
// and release.json's `linux` entry. For the launcher update feed the AppImage is platform `linux-x86_64` and the
// .deb `linux-x86_64-deb` (the updater plugin looks for `<os>-<arch>-<bundle>` first); the Windows fields above
// are the same with or without it. Windows-only releases don't change at all.
//
// The top-level file/key/sha256/size/signature describe the full installer, so a website that doesn't know
// `update` keeps working (its update feed then serves the full installer). One that knows it gives installed
// launchers the small bundle. scripts/build-launcher.mjs builds both; docs/WEBVIEW2.md says why.
//
// The website (zirtola.com/download/launcher and the launcher update feed)
// only ever reads the pointer. Uploading never touches it; `promote` writes it
// last, in one PUT, so a half-finished upload is never served. Old versions
// stay, so rolling back is `promote <older version>`.
//
//   node scripts/launcher-bucket.mjs upload  --version 0.2.1 [--dir target/release/bundle/nsis] [--notes release-notes/0.2.1.md] [--mandatory "Security fix"]
//                                            [--linux-artifacts <dir>]   # also the Linux AppImage/.deb (+ .sig) from <dir>
//   node scripts/launcher-bucket.mjs upload-linux --version 0.2.1 --dir <dir>
//                                   # add the Linux files to a version already uploaded (CI's Linux job, after Windows)
//   node scripts/launcher-bucket.mjs promote --version 0.2.1     # make it the one players get (or roll back)
//   node scripts/launcher-bucket.mjs list                        # versions in the bucket, * = current
//   node scripts/launcher-bucket.mjs current
//
// Credentials: LAUNCHER_BUCKET_* environment variables (GitHub Actions
// secrets), else %USERPROFILE%\.zirtola-launcher-secrets\railway-bucket.json.
// Nothing here prints them.
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { basename, join } from "node:path";
import { bucketFromEnv, defaultBucketFile, getObject, headObject, listPrefixes, loadBucket, putObject } from "./s3.mjs";

const [cmd, ...rest] = process.argv.slice(2);
const arg = (name, def) => {
  const i = rest.indexOf(`--${name}`);
  return i >= 0 ? rest[i + 1] : def;
};
const fail = (m) => {
  console.error(`launcher-bucket: ${m}`);
  process.exit(1);
};
const SEMVER = /^\d+\.\d+\.\d+([-.][\w.]+)?$/;

function bucket() {
  try {
    return bucketFromEnv() ?? loadBucket(process.env.ZIRTOLA_BUCKET_FILE || defaultBucketFile());
  } catch (e) {
    fail(e.message);
  }
}

async function upload() {
  const version = arg("version");
  if (!SEMVER.test(version ?? "")) fail("--version x.y.z is required");
  const dir = arg("dir", "target/release/bundle/nsis");
  const local = readdirSync(dir).find((f) => f.endsWith(`${version}_x64-setup.exe`));
  if (!local) fail(`no *${version}_x64-setup.exe in ${dir}`);
  const sigFile = join(dir, `${local}.sig`);
  if (!existsSync(sigFile)) fail(`${local}.sig is missing: build with createUpdaterArtifacts and TAURI_SIGNING_PRIVATE_KEY`);
  const file = local.replace(/ /g, ".");
  const data = readFileSync(join(dir, local));
  // The small update bundle (scripts/build-launcher.mjs). --no-update-bundle uploads the full installer only.
  const noUpd = rest.includes("--no-update-bundle");
  const localUpd = noUpd ? undefined : readdirSync(dir).find((f) => f.endsWith(`${version}_x64-update.exe`));
  if (!noUpd && !localUpd) fail(`no *${version}_x64-update.exe in ${dir} (build with scripts/build-launcher.mjs, or pass --no-update-bundle)`);
  let update;
  if (localUpd) {
    const updSig = join(dir, `${localUpd}.sig`);
    if (!existsSync(updSig)) fail(`${localUpd}.sig is missing`);
    const updFile = localUpd.replace(/ /g, ".");
    const updData = readFileSync(join(dir, localUpd));
    update = {
      file: updFile,
      key: `launcher/${version}/${updFile}`,
      sha256: createHash("sha256").update(updData).digest("hex"),
      size: updData.length,
      signature: readFileSync(updSig, "utf8").trim(),
    };
    update.data = updData;
  }
  const notesFile = arg("notes", `release-notes/${version}.md`);
  const notesText = existsSync(notesFile) ? readFileSync(notesFile, "utf8") : "";
  // A "Mandatory: <reason>" line in the notes (or --mandatory "<reason>") makes
  // it a required update; the line itself isn't shown to players.
  const notesMandatory = /^Mandatory:\s*(.*)$/im.exec(notesText);
  const rel = {
    version,
    file,
    key: `launcher/${version}/${file}`,
    sha256: createHash("sha256").update(data).digest("hex"),
    size: statSync(join(dir, local)).size,
    signature: readFileSync(sigFile, "utf8").trim(),
    notes: notesText.replace(/^Mandatory:.*$\n?/im, "").trim(),
    pub_date: new Date().toISOString(),
    // --mandatory "<reason>": installed launchers can't postpone this update.
    ...(rest.includes("--mandatory") || notesMandatory
      ? { mandatory: true, mandatory_reason: (rest.includes("--mandatory") && !String(arg("mandatory", "") ?? "").startsWith("--") ? String(arg("mandatory", "")) : notesMandatory?.[1] ?? "").trim().slice(0, 200) }
      : {}),
    ...(update ? { update: { file: update.file, key: update.key, sha256: update.sha256, size: update.size, signature: update.signature } } : {}),
  };
  // --linux-artifacts <dir>: the Linux AppImage/.deb go in the same version (opt-in; without it nothing changes).
  const linux = rest.includes("--linux-artifacts") ? linuxArtifacts(arg("linux-artifacts"), version) : undefined;
  if (linux) rel.linux = linuxJson(linux);
  const b = bucket();
  console.log(`launcher-bucket: uploading ${version} to ${b.bucket} (pointer unchanged)`);
  await putObject(b, rel.key, data, "application/vnd.microsoft.portable-executable");
  await putObject(b, `${rel.key}.sig`, Buffer.from(rel.signature), "text/plain");
  if (update) {
    await putObject(b, update.key, update.data, "application/vnd.microsoft.portable-executable");
    await putObject(b, `${update.key}.sig`, Buffer.from(update.signature), "text/plain");
  }
  if (linux) await putLinux(b, linux);
  // release.json last: its presence means the version is complete.
  await putObject(b, `launcher/${version}/release.json`, Buffer.from(JSON.stringify(rel, null, 2)), "application/json");
  console.log(`launcher-bucket: ${file} (${(rel.size / 1048576).toFixed(1)} MB, sha256 ${rel.sha256}) uploaded. Make it live with: promote --version ${version}`);
  if (update) console.log(`launcher-bucket: update bundle ${update.file} (${(update.size / 1048576).toFixed(1)} MB, sha256 ${update.sha256}) uploaded.`);
}

// ---------------------------------------------------------------- Linux

/** Files in `dir`, its direct subfolders (target/release/bundle has appimage/ and deb/) included. */
function filesUnder(dir) {
  const out = [];
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    if (e.isFile()) out.push(join(dir, e.name));
    else if (e.isDirectory()) for (const f of readdirSync(join(dir, e.name), { withFileTypes: true })) if (f.isFile()) out.push(join(dir, e.name, f.name));
  }
  return out;
}

/** The Linux launcher files for `version` in `dir`: the AppImage (its .sig required: it is what installed AppImage
 *  launchers update from) and the .deb (its .sig used when present). Returns the release.json entry plus the bytes. */
function linuxArtifacts(dir, version) {
  if (!dir || !existsSync(dir)) fail(`--linux-artifacts / --dir: ${dir} doesn't exist`);
  const files = filesUnder(dir);
  const pick = (suffix) => files.find((f) => basename(f).endsWith(`${version}_amd64.${suffix}`));
  const entry = (local, sigRequired) => {
    const sigFile = `${local}.sig`;
    if (sigRequired && !existsSync(sigFile)) fail(`${basename(local)}.sig is missing: build with createUpdaterArtifacts and TAURI_SIGNING_PRIVATE_KEY`);
    const file = basename(local).replace(/ /g, ".");
    const data = readFileSync(local);
    return {
      file,
      key: `launcher/${version}/linux/${file}`,
      sha256: createHash("sha256").update(data).digest("hex"),
      size: data.length,
      ...(existsSync(sigFile) ? { signature: readFileSync(sigFile, "utf8").trim() } : {}),
      data,
    };
  };
  const appimage = pick("AppImage");
  if (!appimage) fail(`no *${version}_amd64.AppImage in ${dir}`);
  const deb = pick("deb");
  return { appimage: entry(appimage, true), ...(deb ? { deb: entry(deb, false) } : {}) };
}

async function putLinux(b, linux) {
  const types = { appimage: "application/vnd.appimage", deb: "application/vnd.debian.binary-package" };
  for (const [kind, a] of Object.entries(linux)) {
    await putObject(b, a.key, a.data, types[kind]);
    if (a.signature) await putObject(b, `${a.key}.sig`, Buffer.from(a.signature), "text/plain");
    console.log(`launcher-bucket: Linux ${kind} ${a.file} (${(a.size / 1048576).toFixed(1)} MB, sha256 ${a.sha256}${a.signature ? ", signed" : ""}) uploaded.`);
  }
}

/** release.json's `linux` entry: the files' descriptions without their bytes. */
const linuxJson = (linux) => Object.fromEntries(Object.entries(linux).map(([k, { data, ...rest }]) => [k, rest]));

/** CI's Linux job: add the Linux files to a version whose Windows files are already uploaded (release.json there).
 *  The Windows fields of release.json are kept as they are; the pointer is not touched. */
async function uploadLinux() {
  const version = arg("version");
  if (!SEMVER.test(version ?? "")) fail("--version x.y.z is required");
  const linux = linuxArtifacts(arg("dir"), version);
  const b = bucket();
  const relKey = `launcher/${version}/release.json`;
  const relBuf = await getObject(b, relKey);
  if (!relBuf) fail(`${relKey} isn't in the bucket: upload the Windows release of ${version} first`);
  const rel = JSON.parse(relBuf.toString("utf8"));
  if (rel.version !== version) fail("release.json doesn't match its version");
  console.log(`launcher-bucket: uploading the Linux files of ${version} to ${b.bucket} (pointer unchanged)`);
  await putLinux(b, linux);
  rel.linux = linuxJson(linux);
  await putObject(b, relKey, Buffer.from(JSON.stringify(rel, null, 2)), "application/json");
  console.log(`launcher-bucket: release.json of ${version} now lists the Linux files. Promote (or promote again) to serve them.`);
}

async function promote() {
  const version = arg("version");
  if (!SEMVER.test(version ?? "")) fail("--version x.y.z is required");
  const b = bucket();
  const relBuf = await getObject(b, `launcher/${version}/release.json`);
  if (!relBuf) fail(`launcher/${version}/release.json isn't in the bucket: upload ${version} first`);
  const rel = JSON.parse(relBuf.toString("utf8"));
  if (rel.version !== version || rel.key !== `launcher/${version}/${rel.file}`) fail("release.json doesn't match its version");
  const inst = await headObject(b, rel.key);
  if (!inst.exists || inst.size !== rel.size) fail(`${rel.key} is missing or incomplete: upload ${version} again`);
  if (rel.update) {
    if (rel.update.key !== `launcher/${version}/${rel.update.file}`) fail("release.json's update bundle doesn't match its version");
    const upd = await headObject(b, rel.update.key);
    if (!upd.exists || upd.size !== rel.update.size) fail(`${rel.update.key} is missing or incomplete: upload ${version} again`);
  }
  for (const [kind, a] of Object.entries(rel.linux ?? {})) {
    if (a.key !== `launcher/${version}/linux/${a.file}`) fail(`release.json's Linux ${kind} doesn't match its version`);
    const h = await headObject(b, a.key);
    if (!h.exists || h.size !== a.size) fail(`${a.key} is missing or incomplete: upload the Linux files of ${version} again`);
  }
  const before = await getObject(b, "launcher/latest.json");
  await putObject(b, "launcher/latest.json", relBuf, "application/json");
  const was = before ? JSON.parse(before.toString("utf8")).version : "nothing";
  console.log(`launcher-bucket: latest is now ${version} (was ${was}). zirtola.com serves it within a minute.`);
}

async function current() {
  const b = bucket();
  const cur = await getObject(b, "launcher/latest.json");
  return cur ? JSON.parse(cur.toString("utf8")) : null;
}

async function list() {
  const b = bucket();
  const cur = await current();
  const versions = (await listPrefixes(b, "launcher/")).map((p) => p.slice("launcher/".length).replace(/\/$/, "")).filter((v) => SEMVER.test(v));
  versions.sort((a, z) => a.localeCompare(z, undefined, { numeric: true }));
  if (!versions.length) console.log("launcher-bucket: no launcher versions in the bucket yet");
  for (const v of versions) console.log(`${v === cur?.version ? "*" : " "} ${v}`);
}

if (cmd === "upload") await upload();
else if (cmd === "upload-linux") await uploadLinux();
else if (cmd === "promote") await promote();
else if (cmd === "list") await list();
else if (cmd === "current") console.log((await current())?.version ?? "no launcher release is live yet");
else fail("usage: upload --version x.y.z [--linux-artifacts <dir>] | upload-linux --version x.y.z --dir <dir> | promote --version x.y.z | list | current");
