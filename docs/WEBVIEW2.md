# WebView2: the launcher ships its own

The launcher's window is drawn by Microsoft Edge WebView2. Up to 0.2.10 it used the WebView2 installed in
Windows (Evergreen) and the installer only ran Microsoft's bootstrapper if none was found. On PCs where that
install is missing or broken (seen on Windows 10 Home 22H2: `GetAvailableCoreWebView2BrowserVersionString`
fails with `0x80070002`, "The system cannot find the file specified", even after running the Evergreen
installer again) the launcher could not open at all.

From 0.2.11 the full installer (zirtola.com/download/launcher) carries Microsoft's **fixed-version WebView2
runtime** and the launcher uses it, so it no longer depends on the system install. The system's WebView2 is still
the fallback. Updates stay small: they come as a separate setup without the runtime (below).

## The runtime we ship

| | |
|---|---|
| Version | 158.0.4370.33 (x64) |
| Source | Microsoft's WebView2 download page, https://developer.microsoft.com/microsoft-edge/webview2/ (Fixed Version, x64) |
| File | `Microsoft.WebView2.FixedVersionRuntime.158.0.4370.33.x64.cab`, 437,849,994 bytes |
| URL | https://msedge.sf.dl.delivery.mp.microsoft.com/filestreamingservice/files/ecc2761e-1380-46ee-9552-995b039e4e47/Microsoft.WebView2.FixedVersionRuntime.158.0.4370.33.x64.cab |
| SHA-256 | `835da387df67797f710881f553bb6934d98f24d08e370456f48d38ed4e072b62` |
| Authenticode | Valid, signed by Microsoft Corporation (checked 2026-11-23) |
| Unpacked | 258 files, about 945 MB |

Microsoft is the vendor of this component and allows apps to redistribute the fixed-version runtime with them
(see "Distribute your app and the WebView2 Runtime" on learn.microsoft.com). Fixed-version runtimes are not
updated by Windows; we move to a newer one ourselves (below), about every few months or for a security fix.

## Two setups per version: full installer and small update

Tauri's Windows updater has no delta updates and can't leave files out: the update **is** an NSIS setup `.exe`,
run in passive update mode. A setup carrying the runtime would make every launcher update about 320 MB. So each
version is built twice by `scripts/build-launcher.mjs --version <v>` (also used by the Release workflow and
`release-launcher.mjs --local-build`):

| File (target/release/bundle/nsis) | What | For |
|---|---|---|
| `Zirtola Launcher_<v>_x64-setup.exe` (+ `.sig`) | **full**: with the fixed WebView2 runtime | zirtola.com/download/launcher: new installs, reinstalls |
| `Zirtola Launcher_<v>_x64-update.exe` (+ `.sig`) | **small**: no runtime | the update feed: installed launchers |

- The small one is the base config (`src-tauri/tauri.conf.json`, `webviewInstallMode` `downloadBootstrapper`),
  so plain `cargo build` / `cargo test` / `tauri dev` don't need the runtime at all.
- The full one adds a config override written by the script (`target/launcher-full.conf.json`):
  `webviewInstallMode = { "type": "fixedRuntime", "path": "./Microsoft.WebView2.FixedVersionRuntime.<ver>.x64/" }`
  and a `beforeBuildCommand` that runs `scripts/fetch-webview2.mjs` first. The NSIS bundler then installs the
  folder next to `zirtola-launcher.exe` (e.g. `%LOCALAPPDATA%\Zirtola Launcher\Microsoft.WebView2.FixedVersionRuntime.<ver>.x64\`).
- An update (`/UPDATE` mode) never uninstalls the previous version first: files are overwritten in place, and
  files the small setup doesn't contain (the runtime) are left alone. The launcher finds the runtime by folder
  name (below), so it keeps using it after any number of small updates. Players who installed before 0.2.11 get
  no runtime through updates and keep using the system's WebView2, as before.
- `src-tauri/installer/hooks.nsh` (`NSIS_HOOK_POSTUNINSTALL`): a real uninstall (not an `/UPDATE` run) removes
  every `Microsoft.WebView2.FixedVersionRuntime.*` folder in the install folder, because the uninstaller written
  by a small setup doesn't know those files.
- `scripts/launcher-bucket.mjs upload` uploads both; `release.json` describes the full installer at the top
  level (`file`, `key`, `sha256`, `size`, `signature`, as before) and the small one under `update`. The website's
  download page serves `file`; its update feed serves `update` when present (retail-store,
  `src/lib/launcher/installer.ts` `updateArtifact`). A website without that change still works: its feed then
  serves the full installer.

### Fetching the runtime

- The runtime is **not in git** (`.gitignore`: `/src-tauri/Microsoft.WebView2.FixedVersionRuntime.*/`).
- `scripts/fetch-webview2.mjs` downloads the CAB into `target/webview2/`, checks the SHA-256 above, unpacks it
  with Windows' `expand.exe` into `src-tauri/Microsoft.WebView2.FixedVersionRuntime.<ver>.x64/` and checks
  `msedgewebview2.exe` is there. It does nothing if that version is already unpacked. The Release workflow
  caches the CAB.

## How the launcher picks a WebView2 at start (src-tauri/src/startup.rs)

1. Looks next to its exe for `Microsoft.WebView2.FixedVersionRuntime.*` folders that contain
   `msedgewebview2.exe` (the newest wins). Found by name, not from the config, so a launcher whose update did
   not carry the runtime still uses the one already installed.
2. Points WebView2 at it (`WEBVIEW2_BROWSER_EXECUTABLE_FOLDER`) and asks its version. If that works, it is used.
3. Otherwise the variable is cleared and the system's WebView2 is asked (with the old "blocked by a debloat
   tool" checks).
4. Neither works: a native message box with the reason and the fixes (repair WebView2 / run the Evergreen
   Standalone x64 installer as administrator / reinstall the launcher), the same text in `startup.log`, and the
   launcher exits.
5. Window creation keeps the existing retries (second profile folder, no GPU, plain switches). The fixed runtime
   uses its own profile folders (`EBWebView-fixed`, ...; remembered in `webview_profile_fixed.txt`) because a
   profile written by a newer browser can't be opened by an older one. If every try fails with the fixed runtime,
   the same tries run with the system's WebView2.

Tauri itself also sets `WEBVIEW2_BROWSER_EXECUTABLE_FOLDER` (to `<exe dir>/<configured path>`) while building
the app; the launcher sets it again just before making the window, so the choice above is what is used.

`startup.log` (`%LOCALAPPDATA%\Zirtola Launcher\logs\startup.log`) says which one was used, e.g.
`WebView2: using the fixed runtime shipped with the launcher, version 158.0.4370.33, folder ...` and
`window created (try 1 of 4, WebView2 fixed runtime, profile EBWebView-fixed, ...)`.

Test switches (environment variables, for testing only):

- `ZIRTOLA_TEST_WEBVIEW_FIXED=missing`: act as if no fixed runtime were installed.
- `ZIRTOLA_TEST_WEBVIEW_SYSTEM=missing`: hide the system's WebView2 (points it at a folder that doesn't exist,
  which gives the same `0x80070002` as the player's PC).
- Both together reproduce the player's PC: the message box appears.


## Sizes

| | 0.2.10 | 0.2.11 |
|---|---|---|
| Full installer (download page) | 4.0 MB (one setup for both) | 316.6 MiB (332,016,587 bytes) |
| Update bundle (update feed) | 4.0 MB | 3.8 MiB (4,025,275 bytes) |
| Installed size | about 15 MB | about 960 MB with the runtime (945 MB of it) |
| Build time on the dev PC | about 5 minutes | about 20 minutes (two builds; LZMA of the runtime ~10 min) |

A fresh install from the full installer is the only time a player downloads the runtime. When we move to a newer
runtime, only new installs get it; installed launchers keep the one they have (or the system's) until reinstalled.
If that ever matters (e.g. a security fix in the runtime), a release can upload the full installer as the update
too: `launcher-bucket.mjs upload --no-update-bundle`.

## Moving to a newer runtime

1. On the WebView2 download page choose Fixed Version, the new version, x64; copy the CAB link.
2. Download it, check `Get-AuthenticodeSignature` says Valid / Microsoft Corporation, take its SHA-256.
3. Update `VERSION`, `URL`, `SHA256` in `scripts/fetch-webview2.mjs` and the table above. Run
   `node scripts/build-launcher.mjs --version <v> --only full`, install it, and check `startup.log` shows the new
   version.
