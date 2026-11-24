# WebView2: the launcher ships its own

The launcher's window is drawn by Microsoft Edge WebView2. Up to 0.2.10 it used the WebView2 installed in
Windows (Evergreen) and the installer only ran Microsoft's bootstrapper if none was found. On PCs where that
install is missing or broken (seen on Windows 10 Home 22H2: `GetAvailableCoreWebView2BrowserVersionString`
fails with `0x80070002`, "The system cannot find the file specified", even after running the Evergreen
installer again) the launcher could not open at all.

From 0.2.11 the installer carries Microsoft's **fixed-version WebView2 runtime** and the launcher uses it, so it
no longer depends on the system install. The system's WebView2 is still the fallback.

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

## How it gets into the build

- The runtime is **not in git** (`.gitignore`: `/src-tauri/Microsoft.WebView2.FixedVersionRuntime.*/`).
- `scripts/fetch-webview2.mjs` downloads the CAB into `target/webview2/`, checks the SHA-256 above, unpacks it
  with Windows' `expand.exe` into `src-tauri/Microsoft.WebView2.FixedVersionRuntime.158.0.4370.33.x64/` and
  checks `msedgewebview2.exe` is there. It does nothing if that version is already unpacked.
- It runs automatically as part of `tauri build` (`build.beforeBuildCommand`), and as its own step in CI and the
  Release workflow (with the CAB cached). **`cargo build` / `cargo test` need the folder too** (tauri-build
  checks it exists), so on a fresh clone run `node scripts/fetch-webview2.mjs` once.
- `src-tauri/tauri.conf.json`: `bundle.windows.webviewInstallMode = { "type": "fixedRuntime", "path":
  "./Microsoft.WebView2.FixedVersionRuntime.158.0.4370.33.x64/" }`. The NSIS bundler then installs the folder
  next to `zirtola-launcher.exe` (`%LOCALAPPDATA%\Zirtola Launcher\Microsoft.WebView2.FixedVersionRuntime.<ver>.x64\`,
  or wherever the player installed it) and the uninstaller removes it.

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

## Size, and what Tauri allows for updates

| | 0.2.10 | 0.2.11 |
|---|---|---|
| Installer (= the update bundle) | 4.0 MB (4,018,429 bytes) | 316.7 MiB (332,101,463 bytes) |
| Installed size | about 15 MB | about 960 MB (runtime 945 MB) |
| Build time on the dev PC (makensis LZMA) | under a minute | about 10 minutes |

Tauri's Windows updater has no delta updates and no way to leave files out: the update **is** the NSIS setup
`.exe`, run in passive update mode. With `fixedRuntime` the runtime is inside that setup, so **every launcher
update downloads the whole runtime again**, even when its version didn't change. What Tauri does do:

- An update (`/UPDATE` mode) does not uninstall the previous version first; files are overwritten in place, and
  files the new setup doesn't contain are left alone.
- The runtime folder's name contains its version, so it is replaced only when we change the version (the old
  folder is then left behind by an update; the uninstaller removes only the current one).

Ways to keep updates small later (not done in 0.2.11):

1. **Two setups per version**: the full one (with the runtime) for zirtola.com/download/launcher, and a small
   one (same code, built with `webviewInstallMode` `skip`) as the update bundle. Because the launcher finds the
   runtime by folder name (above), a launcher updated by the small setup keeps using the runtime the full setup
   installed. Needs: a second `tauri build` with a config override, the bucket upload sending the small `.sig`
   setup as the update and the full one as the download, and an NSIS uninstall hook to remove
   `Microsoft.WebView2.FixedVersionRuntime.*` folders (the small setup's uninstaller doesn't know them).
2. **Download on demand**: ship no runtime; when neither WebView2 starts, the launcher (in Rust, before any
   window) downloads the CAB above from Microsoft, checks the hash and unpacks it under `%LOCALAPPDATA%`.

## Moving to a newer runtime

1. On the WebView2 download page choose Fixed Version, the new version, x64; copy the CAB link.
2. Download it, check `Get-AuthenticodeSignature` says Valid / Microsoft Corporation, take its SHA-256.
3. Update `VERSION`, `URL`, `SHA256` in `scripts/fetch-webview2.mjs`, the `path` in `tauri.conf.json` and the
   table above. Run `node scripts/fetch-webview2.mjs`, build, and check `startup.log` shows the new version.
