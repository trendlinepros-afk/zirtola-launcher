// Typed wrappers around the Rust commands in src-tauri/src/commands.rs.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { msgText, type Msg } from "./format";

export interface Me {
  id: string;
  display_name: string;
  avatar_url?: string | null;
  /** The website account's language (read-only; only preselects the first-start language screen). */
  locale?: string | null;
}

export interface CatalogGame {
  id: string;
  title: string;
  tagline: string;
  description: string;
  status: string;
  store_url: string;
  platforms: string[];
  latest_version?: string | null;
  install_size?: number | null;
  art: { accent: string; cover_url?: string | null };
  /** Price in minor units (cents) if the website sells it; absent = not for sale / not set. */
  price?: { amount: number; currency: string } | null;
  /** false = shown with a price but not on sale yet ("Coming soon"). */
  sales_open?: boolean | null;
  /** Website checkout page for this game, when it sells it directly. */
  checkout_url?: string | null;
  /** Website gift checkout ("Buy as a gift": a key to pass on), when the website sells gifts. */
  gift_checkout_url?: string | null;
  /** Still in early access: show "Report a bug". */
  early_access?: boolean | null;
  /** The game's bug-report forum on the website. */
  bug_report_url?: string | null;
  /** The website's system requirements section, with a one-line minimum. */
  requirements?: { url: string; minimum_target?: string | null; minimum_summary?: string | null } | null;
  /** Where the game keeps saves and settings, e.g. %LOCALAPPDATA%\GranitePit\Saved (never in the install folder). */
  save_location?: string | null;
}

export type JobKind = "install" | "update" | "verify" | "uninstall";

export interface InstallInfo {
  path: string;
  version: string | null;
  latest_version: string | null;
  update_available: boolean;
  paused_version: string | null;
  folder_missing: boolean;
  /** Older than a required (mandatory) release: must update before Play. */
  update_required: boolean;
  min_version: string | null;
  required_reason: string | null;
}

export interface LauncherUpdateInfo {
  version: string;
  notes: string | null;
  date: string | null;
  /** A required launcher update: offered without "Later". */
  mandatory: boolean;
  mandatory_reason: string | null;
}

export interface ChangelogEntry {
  version: string;
  channel: string;
  released_at: string;
  notes: string;
  current: boolean;
  mandatory?: boolean;
  mandatory_reason?: string | null;
}

export interface ActiveDevice {
  id: string;
  name: string;
  activated_at: string;
  last_seen_at: string;
}

export type { PrereqItem } from "./requirements";
import type { FriendsList, GameInvite, Inbox } from "./friends";
import type { PlayerStats } from "./stats";
import type { PrereqItem } from "./requirements";
import type { Channel } from "./channels";

export interface PrereqProgress {
  id: string;
  phase: "download" | "verify" | "install" | "done" | "error";
  done: number;
  total: number;
  message?: string | null;
  /** `message` for the player's language (shown with msgText). */
  message_msg?: Msg | null;
}

export interface LicenseInfo {
  game_id: string;
  game_title: string;
  source: "purchase" | "key" | "grant" | "early_access";
  granted_at: string;
  order_number: string | null;
  key: string | null;
  key_masked: string | null;
  activations: { id: string; name: string; activated_at: string; last_seen_at: string; this_device: boolean }[];
}

export interface LibraryGame {
  /** Channels the licence allows: "live" (stable), and "beta" and/or "charlie" when given. */
  branches: string[];
  /** Channel this install follows. */
  branch: string;
  /** Owned, but there is no build to download on any channel the licence allows. */
  no_download?: boolean;
  game: CatalogGame;
  owned: boolean;
  entitlement: string | null;
  install: InstallInfo | null;
  job: JobKind | null;
  /** Active play time in seconds (synced with the website). */
  playtime_seconds: number;
  /** The same in quarter-hour steps, rounded down. */
  hours_played: number;
  /** Gold mined over the player's career in this game (grams), when the game reports it. */
  gold_mined_g?: number | null;
}

export interface AppInfo {
  version: string;
  api_base: string;
  dev_mode: boolean;
  store_url: string | null;
  account_url: string | null;
  support_url: string | null;
  /** Oldest launcher the website supports; below it the update is required. */
  min_launcher_version?: string | null;
}

export interface Settings {
  library_dir: string;
  parallel_downloads: number;
  /** The settings file's format (Rust's Settings::migrate); sent back as it came. */
  settings_version?: number;
  auto_update_launcher: boolean;
  auto_update_games: boolean;
  share_hardware_info: boolean;
  offer_crash_reports: boolean;
  /** The assistant attaches the player's stats, controls, version and last crash ("uses your stats and controls"). */
  assistant_share?: boolean;
}

export interface JobProgress {
  game_id: string;
  kind: JobKind;
  phase: "preparing" | "downloading" | "verifying" | "committing" | "uninstalling" | "done";
  total_bytes: number;
  done_bytes: number;
  network_bytes: number;
  reused_bytes: number;
  download_bytes: number;
  /** Nothing is coming in: the launcher keeps trying to reach the download server. */
  waiting?: boolean;
  speed_bps: number;
  eta_s: number | null;
}

export interface JobFinished {
  game_id: string;
  kind: JobKind;
  ok: boolean;
  paused: boolean;
  code: string | null;
  /** English; the fallback for `msg`. */
  message: string | null;
  msg?: Msg | null;
}

export interface CmdError {
  code: string;
  message: string;
  details?: { active_devices?: ActiveDevice[]; [k: string]: unknown };
  /** The message for the player's language; `message` is the English (and the website's own texts have none). */
  msg?: Msg | null;
}

export function errorMessage(e: unknown): string {
  if (e && typeof e === "object" && "message" in e) return msgText((e as CmdError).msg, String((e as CmdError).message));
  return String(e);
}

export function errorCode(e: unknown): string | null {
  if (e && typeof e === "object" && "code" in e) return String((e as CmdError).code);
  return null;
}

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  restoreSession: () => invoke<Me | null>("restore_session"),
  signIn: () => invoke<Me>("sign_in"),
  gamePicture: (url: string) => invoke<string>("game_picture", { url }),
  cancelSignIn: () => invoke<void>("cancel_sign_in"),
  signInLink: () => invoke<SignInLink | null>("sign_in_link"),
  signInPaste: (text: string) => invoke<boolean>("sign_in_paste", { text }),
  signOut: () => invoke<void>("sign_out"),
  redeemKey: (key: string) =>
    invoke<{ entitlement: { game_id: string }; game_title: string }>("redeem_key", { key }),
  library: () => invoke<LibraryGame[]>("library"),
  suggestInstallDir: (title: string, parent?: string) =>
    invoke<string>("suggest_install_dir", { title, parent: parent ?? null }),
  pickFolder: () => invoke<string | null>("pick_folder"),
  diskInfo: (path: string) => invoke<{ free_bytes: number }>("disk_info", { path }),
  install: (gameId: string, path: string) => invoke<void>("install_game", { gameId, path }),
  update: (gameId: string) => invoke<void>("update_game", { gameId }),
  verify: (gameId: string) => invoke<void>("verify_game", { gameId }),
  uninstall: (gameId: string) => invoke<void>("uninstall_game", { gameId }),
  deleteGameSaves: (gameId: string) => invoke<string>("delete_game_saves", { gameId }),
  prereqsCheck: (gameId: string | null, needBytes: number | null) => invoke<PrereqItem[]>("prereqs_check", { gameId, needBytes }),
  prereqsInstall: (ids: string[], gameId: string | null) => invoke<void>("prereqs_install", { ids, gameId }),
  resolveSaveLocation: (raw: string) => invoke<string>("resolve_save_location", { raw }),
  pause: (gameId: string) => invoke<void>("pause_job", { gameId }),
  forget: (gameId: string) => invoke<void>("forget_install", { gameId }),
  launch: (gameId: string, title?: string, join?: { invite_id: string; ticket: string | null }) =>
    invoke<void>("launch_game", { gameId, title: title ?? null, join: join ?? null }),
  // Friends and multiplayer invites (src-tauri/src/social.rs)
  socialFriends: (gameId: string | null) => invoke<FriendsList>("social_friends", { gameId }),
  socialInbox: () => invoke<Inbox>("social_inbox"),
  socialPresence: (online: boolean) => invoke<unknown>("social_presence", { online }),
  socialFriendRequest: (username: string) => invoke<{ state: string }>("social_friend_request", { username }),
  socialFriendRequestAction: (id: string, action: "accept" | "decline") => invoke<unknown>("social_friend_request_action", { id, action }),
  socialRemoveFriend: (userId: string) => invoke<unknown>("social_remove_friend", { userId }),
  socialBlock: (userId: string) => invoke<unknown>("social_block", { userId }),
  socialInvite: (userId: string, gameId: string) => invoke<{ invite: GameInvite }>("social_invite", { userId, gameId }),
  socialInviteAction: (id: string, action: "accept" | "decline" | "cancel") => invoke<{ invite: GameInvite }>("social_invite_action", { id, action }),
  deactivateDevice: (activationId: string) => invoke<void>("deactivate_device", { activationId }),
  /** The signed-in player's hours and gold recovered per game (the website's counted totals). */
  playerStats: () => invoke<PlayerStats>("player_stats"),
  changelog: (gameId: string) => invoke<{ game_id: string; entries: ChangelogEntry[] }>("game_changelog", { gameId }),
  setBranch: (gameId: string, branch: Channel) => invoke<void>("set_branch", { gameId, branch }),
  license: (gameId: string) => invoke<LicenseInfo>("game_license", { gameId }),
  hardwareReport: () => invoke<Record<string, unknown>>("hardware_report"),
  pendingCrashes: () => invoke<CrashCandidate[]>("pending_crashes"),
  sendCrashReport: (id: string, comment: string) => invoke<string>("send_crash_report", { id, comment }),
  dismissCrash: (id: string) => invoke<void>("dismiss_crash", { id }),
  openUrl: (url: string) => invoke<void>("open_url", { url }),
  openFolder: (gameId: string) => invoke<void>("open_install_folder", { gameId }),
  getSettings: () => invoke<Settings>("get_settings"),
  // The shared language choice, %LOCALAPPDATA%Zirtolasettingsanguage.json (language.rs)
  getLanguage: () => invoke<{ locale: string; set_by: string } | null>("get_language"),
  setLanguage: (locale: string) => invoke<void>("set_language", { locale }),
  setSettings: (settings: Settings) => invoke<void>("set_settings", { settings }),
  checkLauncherUpdate: () =>
    invoke<LauncherUpdateInfo | null>("check_launcher_update"),
  installLauncherUpdate: (auto = false) => invoke<void>("install_launcher_update", { auto }),
  startupDeepLink: () => invoke<string | null>("startup_deep_link"),
};

export function onJobProgress(cb: (p: JobProgress) => void): Promise<UnlistenFn> {
  return listen<JobProgress>("job-progress", (e) => cb(e.payload));
}

export function onJobFinished(cb: (p: JobFinished) => void): Promise<UnlistenFn> {
  return listen<JobFinished>("job-finished", (e) => cb(e.payload));
}

export interface CrashCandidate {
  id: string;
  game_id: string;
  game_title: string;
  game_version: string;
  build_id: string;
  exit_code: number | null;
  error: string;
  files: { name: string; size: number }[];
  detected_at: string;
  /** Windows refused to start the game; exit_code is Windows' error code. */
  launch_failed?: boolean;
}

/** The running sign-in's link: shown with a Copy button whether or not the browser opened. */
export interface SignInLink {
  url: string;
  opened: boolean;
  /** how it was opened, or why not (English, for the details line) */
  detail: string;
}

export function onSignInLink(cb: (l: SignInLink) => void): Promise<UnlistenFn> {
  return listen<SignInLink>("sign-in-link", (e) => cb(e.payload));
}

/** Fired after playtime reached the website (new totals are available). */
export function onPlaytimeUpdated(cb: () => void): Promise<UnlistenFn> {
  return listen("playtime-updated", () => cb());
}

export function onGameCrashed(cb: (c: CrashCandidate) => void): Promise<UnlistenFn> {
  return listen<CrashCandidate>("game-crashed", (e) => cb(e.payload));
}

export function onDeepLink(cb: (url: string) => void): Promise<UnlistenFn> {
  return listen<string>("deep-link", (e) => cb(e.payload));
}

export function onPrereqProgress(cb: (p: PrereqProgress) => void) {
  return listen<PrereqProgress>("prereq-progress", (e) => cb(e.payload));
}

export function onLauncherUpdateProgress(cb: (p: { downloaded: number; total: number | null }) => void) {
  return listen<{ downloaded: number; total: number | null }>("launcher-update-progress", (e) => cb(e.payload));
}
