# Changelog

## 0.2.23

**Downloads and updates**
- Improved downloads on unstable connections: when the internet drops out, the launcher now waits up to 5 minutes, tells you so, and goes on by itself when the connection is back.
- Improved long downloads on slow connections.
- Improved resuming after a crash, a power cut or a restart: what is already downloaded is checked first, and only what is missing is downloaded again.
- Improved updating while an antivirus or backup program is looking at the game's files. If another program removes a file, the launcher gets it again, and tells you which file it is if that keeps happening.
- Clearer messages when the disk is full or a download stops, and the launcher's log now says why an update stopped.
- Improved the launcher's own update when the connection goes quiet.

**Friends**
- Improved typing a friend's username: the text stays while the page refreshes.

The launcher updates itself, so you don't need to do anything.

Let us know in #issues-and-bugs if you experience any issues.

## 0.2.22

- Library: all your games now stay in view at the bottom of the window, without scrolling.
- Crash reports can now include the graphics driver's own crash file, which helps us find the cause of graphics crashes.

## 0.2.21

- Small improvements to the library.
- When the version on offer is older than the one you have, the button now says "Go back" and warns that newer saves may not open.

## 0.2.20

**Signing in**
- If your web browser can't be opened (seen on Linux), signing in no longer stops with an error. The launcher shows the sign-in link with a Copy link button: open it in your browser and finish signing in there, and the launcher picks it up.
- Signing in on another device, or your browser says it can't connect after you sign in? Paste the address it ended on into the launcher to finish.

**Linux**
- The launcher finds your browser on more desktops (xdg-open, gio, your BROWSER setting, the desktop portal, or a common browser), also when it runs as an AppImage.
- zirtola:// links from the website open the launcher without extra packages (desktop-file-utils / xdg-utils no longer needed).

## 0.2.19

**Updates**
- Fixed the launcher trying to update itself again and again on some PCs ("stuck in a loop"). The fix in 0.2.18 that closes a launcher left running in the background never actually ran: the installer thought nothing was running and stopped at "Failed to kill Zirtola Launcher" as before. It now waits for the old launcher, closes it, asks Windows once when the old launcher runs as administrator (and carries on by itself after a minute if nobody answers), and as a last resort moves the old file aside so the update can finish.
- If an update started at launch didn't finish, the launcher no longer starts it again by itself at every start. It shows the update instead, and you can click it to try again.

## 0.2.18

**Updates and uninstalling**
- Fixed "Zirtola Launcher is running! Click OK to kill it" followed by "Failed to kill Zirtola Launcher" when the launcher updated itself or when you uninstalled it. The launcher now closes completely before its update starts, and the installer and uninstaller close a launcher that is still running (one that runs as administrator after a Windows prompt) instead of giving up.
- The launcher no longer updates itself while a game is running.

The launcher updates itself, so you don't need to do anything.

Let us know if you experience any issues.

## 0.2.17

**Languages**
- The launcher is now in 11 languages: English, Español, Português (Brasil), Deutsch, Français, Русский, Polski, Italiano, Türkçe, 简体中文 and 日本語. The first time it starts it asks which one you want, and you can change it any time in Settings > Language.
- Your choice is shared with Dirt Digger, so the game starts in the same language as its translations arrive.

**Downloads**
- Improved download speed: the launcher now downloads 32 pieces at once by default (was 8), and the Parallel downloads slider goes up to 32. If you had left it at the old default, it moves to 32 for you; a value you picked yourself stays.

The launcher updates itself, so you don't need to do anything.

Let us know if you experience any issues.

## 0.2.16

**Performance**
- The launcher checks for controllers less often and stops checking while it is minimised or hidden, so it uses less CPU in the background while you play.

**What's new**
- The What's new and update windows show the five newest releases, so they stay short.

The launcher updates itself, so you don't need to do anything.

Let us know if you experience any issues.

## 0.2.15

**Stats**
- Gold on your stats panel is shown to the milligram, the way the website keeps it; ounces are cut rather than rounded up.
- A refresh asked for while the panel is loading now runs, so the panel ends on your newest totals.
- Hours and gold from Dirt Digger versions before 0.4.33 are now counted from the launcher's own measure of your play.

**AI assistant**
- If an admin has switched off your access to the assistant, the launcher says so with the reason, instead of failing quietly.

The launcher updates itself, so you don't need to do anything.

Let us know if you experience more issues with this.

## 0.2.14

**Buy Dirt Digger for a friend**
- **"Buy as a gift"** sits beside Buy on the store page. It opens the website's gift checkout; the game key comes on your receipt, and you can send it to your friend by email.
- Your gifts are listed on the website under **Settings > Orders**, with a link to it from the store page.

**Quitting and stats**
- Closing the game normally, including Save and quit to desktop, is never reported as a crash.
- Your stats and playtime are saved more safely, and the last good copy is kept, so your hours and stats stay put after you exit.
- A crash report you've already sent or declined isn't offered again on the next start.
- If Windows blocks the game from starting (antivirus, Smart App Control, a missing file), the launcher now tells you what happened and how to sort it out.

The launcher updates itself, so you don't need to do anything.

Let us know if you experience more issues with this.

## 0.2.13

**Ask about Dirt Digger, right in the launcher**
- **A new Assistant page:** ask how to do things in Dirt Digger (controls, machines, the wash plants, the gold room, Rags to Riches, what changed in an update) and get an answer from the game's own guides, catalog, controls and release notes. It comes with your copy of Dirt Digger, up to 20 questions a day.
- **It knows your setup:** with "Uses your stats and controls" ticked, it can use your hours, gold, level and achievements, your own control bindings and your game version to answer for you. Untick it and none of that is sent.
- **Your chats stay on your PC:** past chats are listed, searchable and deletable, and they're kept through launcher updates.
- If it isn't sure, it says so and points you to the Discord.

The launcher updates itself, so you don't need to do anything.

Let us know if you experience more issues with this.

## 0.2.12

**Your stats on the game page**
- **A stats panel for Dirt Digger:** Hours Played, gold recovered in Rags to Riches and gold recovered in Sandbox, for your Zirtola account across all your PCs, in grams and troy ounces. The Rags to Riches line also shows the gold from your current run.
- **Hours played counted more accurately:** hours waiting to be sent while you were offline are no longer added on top of what the website already has.

The launcher updates itself, so you don't need to do anything.

Let us know if you experience more issues with this.

## 0.2.11

**Improved starting on more PCs**
- **The launcher now brings its own copy of Microsoft Edge WebView2**, the part of Windows that draws its window. It no longer depends on the WebView2 installed in Windows, which improves starting on PCs where that is missing or damaged. If the launcher didn't open for you, download it again from zirtola.com/download/launcher and install it.
- **Clearer message if it still can't open.** The launcher shows what went wrong and the steps to fix it, and writes the same to its startup log.
- Launcher updates stay small: the copy of WebView2 comes with the installer from zirtola.com/download/launcher, and a launcher that is already working keeps using the WebView2 it has.

The launcher updates itself, so you don't need to do anything.

Let us know if you experience more issues with this.

## 0.2.10

**Friends and multiplayer invites**
- **New Friends panel** in the sidebar. Add friends by username, accept or decline friend requests, and see who's online, in a game, or playing with you.
- **Invite a friend to play** a multiplayer game you both own. They get a pop-up in their launcher with Accept and Decline, and Accept starts the game and joins your session.
- The Friends button shows a badge when you have a new invite or friend request.

**Release channels**
- **The Beta button is now a channel picker.** Choose Stable, Beta or Charlie on the game, and only the channels your licence includes are shown. Most players only have Stable, so nothing changes for them.
- **Charlie** is a new channel with advanced test builds for a small, hand-picked group of testers.
- The release notes ("What's new") follow the channel you picked.

The launcher updates itself, so you don't need to do anything.

Let us know if you experience more issues with this.

## 0.2.9

**Playtime**
- **Closing the launcher while you play no longer stops your playtime.** The launcher's window hides instead, your hours keep counting, and it closes itself once the game exits. If the game crashes, the window comes back with the crash report offer.
- Open the launcher again while it's hidden and it stays open after the game.

Hours played count the time the game is in front and you're using the keyboard, mouse or a controller, rounded down to the quarter hour.

Let us know if you experience more issues with this.

## 0.2.8

**Better crash reports**
- **A crash report now includes the game's log from that session** (once your game is on a version that writes one), so we can see what led up to the crash. Before, a game that closed with an error code sent no files at all.
- Only the last part of the log is sent, and only when you choose to send the report.

## 0.2.7

**Fixes**
- **More ways to open on PCs where WebView2 won't start.** One more try, starting WebView2 exactly as a plain app does.
- **A launcher that still can't open now records why.** The startup log gets WebView2's own error log, any crash reports it left, and overlay, audio-enhancer or RGB programs that are running, which are a common reason WebView2 fails on one PC. If yours won't open, send `%LOCALAPPDATA%\Zirtola Launcher\logs\startup.log` in #help.

## 0.2.6

**Fixes**
- **Says so when Microsoft Edge WebView2 is blocked.** Tools that disable or "debloat" Microsoft Edge usually block WebView2 too, and the launcher's window is drawn by WebView2, so it couldn't open. The launcher now recognises the usual block and shows what was found and how to fix it (re-enable WebView2 in that tool, or reinstall the WebView2 Runtime). You can keep using any browser you like.

## 0.2.5

**Fixes**
- **The launcher opens on PCs where WebView2 wouldn't start for it.** Some PCs refused to start Microsoft Edge WebView2 for the launcher ("Server execution failed"), so it closed straight away. It now tries again with a fresh WebView2 folder, and then without the graphics card, and remembers the setting that worked. If nothing works, it shows plain steps to fix it instead of an error.

## 0.2.4

**Fixes**
- **A launcher that opens and closes straight away now says why.** If it can't open its window, it shows a message with the reason (most often Microsoft Edge WebView2 missing or damaged, with the fix) instead of closing silently.
- **Startup log.** Every start is written to `%LOCALAPPDATA%\Zirtola Launcher\logs\startup.log`. If the launcher won't open for you, send that file to us in #help on Discord.
- **A launcher window left on a monitor that is no longer connected** comes back to the middle of your main screen when you start the launcher again.

## 0.2.3

**Fixes**
- **A game that only has a beta build can now be installed.** Install used to say there was nothing to download, because a first install only looked for a public build. If your account has Beta access, the launcher now installs the beta build and shows "Beta: on" for that game.
- **Clearer message** when a game has no public build yet and your account has no Beta access.

## 0.2.2

**Fixes**
- **Updates no longer fail with "the game exe is in use" when the game isn't on screen.** If the game closed but was left running in the background, the launcher now ends that leftover and finishes the update by itself (thanks Dis).
- **If the game really is open,** the launcher says so and asks you to close it. It never closes a game you can see.
- **A short lock on a new file** (an antivirus scan, for example) no longer fails the update at once: the launcher tries again for a few seconds.
- **Clearer message** when Windows refuses to replace a file and the game isn't running: it now points at antivirus or folder permissions.

## 0.2.1

**New**
- **Gold mined on the game page.** Next to your hours played, the launcher now shows how much gold you've mined in the game over all your sites.
- **Update prompts.** When a new version of the launcher or a game is out, a window shows what's new since your version, with **Update now** and **Later**. Automatic updates can be turned on in Settings.
- **Required updates.** If an update is required, the window says why, and Play waits until it's installed.

**Changed**
- **Your library shows your games and the ones on sale.** Games that aren't out yet only appear if you have a key for them.

**Fixes**
- **No more flickering with sim racing gear.** With a racing wheel, pedals or a flight stick plugged in, the controls bar at the bottom could flash between controller and keyboard mode every time the mouse moved. Only a standard controller switches the launcher into controller mode now, and a stick has to actually move before it counts.

- **Gold mined on the game page**, next to hours played (career total the game
  reports to the website; shown once there is some).
- **The library shows your games and the ones on sale.** A game that isn't on
  sale yet appears only for players who own it (key, grant or early access).
- **No more flickering with racing wheels, pedals or flight sticks.** Only a
  standard controller switches the launcher into controller mode, and a stick
  counts only once it moves off where it rests, so the controls bar no longer
  flashes between controller and keyboard mode as the mouse moves.
- **Update prompts.** A new launcher or game version opens a window with the
  release notes of every version since the installed one and **Update now** /
  **Later** (Later = not again this session; the update button stays).
  Automatic updates are now off by default; turning them on in Settings
  updates silently and shows What's new afterwards.
- **Required updates.** A release marked mandatory (Studio checkbox and
  reason, `--mandatory` in the publish scripts) has no Later and shows why.
  Below the newest required game release, Play is disabled with the reason
  as a tooltip, even when a newer optional release is live, and the website
  refuses the launch token. The launcher sends its installed version and
  channel when asking for one.
- Release notes: section names on their own line (New, Changed, Fixes, ...)
  are headings, also straight after a bullet.

- The launcher is for game owners only: downloaded from zirtola.com
  (**Download Launcher**, signed in and owning a game) and updated from the
  website's update feed with the launcher's sign-in. Releases go to the private
  bucket (`scripts/launcher-bucket.mjs`: upload, promote, list; rollback =
  promote an older version). Nothing is downloaded from GitHub any more.
- **What it needs** screen: on the first start and before any launch where
  something is missing, one row per requirement (Windows 10 22H2+/11 64-bit,
  Microsoft Visual C++ Runtime 14.50+, DirectX 12 GPU with Shader Model 6 and
  its driver, free disk space) with a green tick or a red cross, what it is
  and what was found. Missing runtime: "Install the missing components" lists
  what and how big, asks first, installs with progress (Retry and a Microsoft
  link on failure) and re-checks. The installer is the copy Unreal ships in
  the game (verified against the signed manifest) or Microsoft's download,
  and must carry Microsoft's Authenticode signature. Play stays disabled with
  the reason while something required is red; GPU, Windows and disk problems
  show advice and links. DEV builds: ZIRTOLA_PREREQ_SIMULATE /
  ZIRTOLA_PREREQ_SIMULATE_FAIL.

## 0.2.0

- The launcher talks to https://www.zirtola.com (the bare zirtola.com only forwards
  its front page).
- One device per licence: playing on a second PC shows who has it ("Dirt Digger is
  active on <device> (last used <date>)") with **Deactivate and play here**; device ids
  come from the firmware UUID so reinstalls and upgrades keep the activation.
- Offline play keeps working for the licence's grace period (7 days by default).
- **What's new** per game (newest first, installed version marked), opened by itself
  after an update; **Beta** toggle for accounts with beta access.
- **View license key** button for owned games: masked key with Show and Copy, where
  the licence came from, and which PC it is active on. Fetched live, never stored.
- Games not on sale yet show a disabled **Buy · price** button with "Coming soon".
- Game page: **System requirements** link (opens the website's section) with the
  minimum spec inline, and **Report a bug** (the game's forum) while a game is in
  early access. Both come from the catalogue (`requirements`, `early_access`,
  `bug_report_url`).
- Device dialogs say plainly that a licence moves between your PCs, with a
  **Learn more** link to the website's FAQ.
- Every start checks for a launcher update and for game updates (entitlements and
  each owned game's latest manifest) in parallel before the library shows as
  current. Launcher updates install and restart when allowed, and always when the
  version is below the website's `min_launcher_version`. Game updates show
  "Update available · What's new" and start by themselves when **Update games
  automatically** is on (new setting). Play re-checks if the last check is over
  10 minutes old. Offline, a small "Couldn't check for updates" note; play is
  never blocked.
- Updates, verify, repair and uninstall only ever touch files the manifest lists
  inside the install folder, and never follow a link or junction out of it.
  Uninstall asks "Also delete saves?" (unticked) and shows where the saves are.
- Releases publish `installer.json` and `SHA256SUMS.txt` (the setup file's
  SHA-256) for the website's download page.
- The Store button never fails silently: it falls back to the site's games page and
  shows a message when the browser can't be opened.
- Production manifest and launch keys (2026-10) pinned; the repository is now
  `trendlinepros-afk/zirtola-launcher`.
- Buying: locked games show a lock badge and "Buy on the website" (with the price
  when the website provides one); after clicking it the launcher waits for the
  purchase (every 7 s for up to 15 minutes, immediately on window focus and on
  `zirtola://refresh` links) and highlights the game with Install when it is owned.
- `zirtola://` links: registered by the installer; `zirtola://refresh?game=<id>`
  refreshes the library and selects the game.
- Hardware info (Settings → Privacy, on by default, "Show what is sent").
- Crash reports: a prompt to send the Unreal crash folder (log, crash context,
  minidump) with an optional comment when a game crashes; recent unsent crashes
  are offered at start-up.
- Device names in the activations list are now a hardware label instead of the
  PC name.

## 0.1.0

First version of the Zirtola Launcher:

- Sign in with a Zirtola account in the system browser (OAuth 2.0 + PKCE).
- Library of the studio's games; owned games install, others link to the store.
- Chunked, parallel, resumable downloads with SHA-256 checks; pause and resume.
- Patching downloads only changed chunks; verify and repair; uninstall.
- Launch with a short-lived session token for the game's license check.
- Redeem game keys.
- Self-update from GitHub Releases with signed update metadata.
- Controller support (D-pad / stick navigation, A/B, LB/RB, Start, Y, View).
