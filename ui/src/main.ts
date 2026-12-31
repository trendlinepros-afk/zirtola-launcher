import "./styles.css";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  api,
  errorCode,
  errorMessage,
  onDeepLink,
  onGameCrashed,
  onPlaytimeUpdated,
  onSignInLink,
  type SignInLink,
  type CrashCandidate,
  onJobFinished,
  onJobProgress,
  onLauncherUpdateProgress,
  onPrereqProgress,
  type PrereqItem,
  type PrereqProgress,
  type AppInfo,
  type CatalogGame,
  type CmdError,
  type JobProgress,
  type LauncherUpdateInfo,
  type LibraryGame,
  type Me,
  type Settings,
} from "./api";
import { icons, keyArt, logoMark } from "./art";
import * as fmt from "./format";
import { focusFirst, onGamepadActive, onNavAction } from "./nav";
import { buyUrl, giftUrl, openLink, ordersUrl, storeUrl } from "./links";
import { launchBlocked, reportTitle, type LaunchHelp } from "./launch-help";
import { belowMinimum, needsRecheck, runStartupChecks } from "./startup";
import { MULTIPLAYER_GAMES, statusLabel, badgeCount, hostLine, joinLinkInvite, newIncoming, statusText, type Friend, type FriendsList, type GameInvite, type Inbox } from "./friends";
import { Pictures, fitted } from "./pictures";
import { PromptMemo, entriesBetween, gamePromptKind, goesBack, requiredGameText, requiredLauncherText } from "./updates";
import { parseNotes } from "./notes";
import { channelOptions, channelPill, currentChannel, switchedText } from "./channels";
import { blocking, installable, installLine, itemText, playBlockedReason } from "./requirements";
import { gramsValue, hoursValue, ouncesValue, ragsNote, showsGold, statsFor, type PlayerStats } from "./stats";
import { caretOf, draftAfterSend, restoreCaret } from "./typing";
import { createAssistantPanel } from "./assistant-panel";
import { DEFAULT_LOCALE, LOCALES, date, getLocale, normalizeLocale, setLocale, shortDate, t, tIn, tn, type Key, type Locale } from "./i18n";

// Open a website link; on failure (no URL yet, browser blocked) tell the player.
function openSite(url: string | null | undefined, what: string) {
  return openLink(url, what, { openUrl: api.openUrl, toast, describeError: errorMessage });
}

// ------------------------------------------------------------------ state

type View = "library" | "friends" | "assistant" | "settings" | "requirements";

// The language screen (docs/localization.md): shown at the first start, before anything else, until the player picks.
type LangPick = { highlighted: Locale; fromAccount: boolean; saving: boolean };

const S = {
  info: null as AppInfo | null,
  me: null as Me | null,
  booted: false,
  offline: null as string | null,
  view: "library" as View,
  library: [] as LibraryGame[],
  catalog: [] as CatalogGame[],
  selected: null as string | null,
  progress: new Map<string, JobProgress>(),
  signingIn: false,
  // The running sign-in's link (shown with Copy, and a box for the address the browser ended on).
  signInLink: null as SignInLink | null,
  signInPasteText: "",
  settings: null as Settings | null,
  launcherUpdate: null as LauncherUpdateInfo | null,
  launcherUpdating: null as { downloaded: number; total: number | null } | null,
  // Update checks: when the last one succeeded, and a small note if it couldn't run.
  lastUpdateCheck: null as number | null,
  checkingUpdates: false,
  // Requirements (prereqs.rs): last check, and the open requirements screen.
  prereqs: null as PrereqItem[] | null,
  req: null as null | { game: string | null; thenPlay: boolean; installing: boolean; checking: boolean; progress: Map<string, PrereqProgress>; errors: Map<string, string> },
  updateNote: null as string | null,
  gamepad: false,
  // Purchases the player started from the launcher: game id -> start time.
  pending: new Map<string, number>(),
  // Games that became owned while the launcher was open (highlighted).
  justOwned: new Set<string>(),
  // Friends and multiplayer invites (polled while signed in, see socialTick).
  friends: null as FriendsList | null,
  inbox: null as Inbox | null,
  invitesSeen: new Set<string>(),
  friendsError: null as string | null,
  // The username being typed on the friends page (the page redraws every 15 s), until it is sent or cleared.
  friendName: "",
  // The stats panel (GET /v1/me/stats): the website's answer, and whether it's being fetched / couldn't be.
  stats: null as PlayerStats | null,
  statsLoading: false,
  statsError: false,
  // The first-start language screen while it is open (no choice in the shared file yet).
  langPick: null as LangPick | null,
};

// ------------------------------------------------------------------ dom helpers

type Attrs = Record<string, unknown> & { class?: string; html?: string };
type Child = Node | string | null | undefined | false;

function h(tag: string, attrs: Attrs = {}, ...children: Child[]): HTMLElement {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null || v === false) continue;
    if (k === "class") el.className = String(v);
    else if (k === "html") el.innerHTML = String(v);
    else if (k.startsWith("on") && typeof v === "function") el.addEventListener(k.slice(2), v as EventListener);
    else if (v === true) el.setAttribute(k, "");
    else el.setAttribute(k, String(v));
  }
  for (const c of children) {
    if (c === null || c === undefined || c === false) continue;
    el.append(typeof c === "string" ? document.createTextNode(c) : c);
  }
  return el;
}

function btn(id: string, label: string, onclick: () => void, opts: { cls?: string; icon?: string; disabled?: boolean; title?: string } = {}) {
  return h(
    "button",
    { class: `btn ${opts.cls ?? ""}`, "data-id": id, onclick, disabled: opts.disabled, title: opts.title, type: "button" },
    opts.icon ? h("span", { class: "ico", html: opts.icon }) : null,
    label ? h("span", {}, label) : null,
  );
}

const app = document.getElementById("app")!;
let lastRefresh = Date.now();

function render() {
  const focused = caretOf(document.activeElement);
  const inModal = !!document.querySelector(".modal-backdrop");
  app.replaceChildren(...([titlebar(), body(), hints()].filter(Boolean) as Node[]));
  if (!inModal && focused) {
    const el = app.querySelector<HTMLElement>(`[data-id="${CSS.escape(focused.id)}"]`);
    el?.focus({ preventScroll: true });
    restoreCaret(el, focused);
  }
}

// ------------------------------------------------------------------ chrome

function titlebar() {
  const w = getCurrentWindow();
  return h(
    "header",
    { class: "titlebar", "data-tauri-drag-region": true },
    h("div", { class: "brand", "data-tauri-drag-region": true }, h("span", { class: "brand-mark", html: logoMark }), h("span", { class: "brand-word" }, "ZIRTOLA")),
    S.info?.dev_mode ? h("span", { class: "dev-pill", title: S.info.api_base }, "DEV") : null,
    h("div", { class: "spacer", "data-tauri-drag-region": true }),
    h(
      "div",
      { class: "winctl", "data-nav-skip": true },
      h("button", { class: "wc", title: t("win.minimize"), onclick: () => w.minimize(), html: icons.min, tabindex: "-1" }),
      h("button", { class: "wc", title: t("win.maximize"), onclick: () => w.toggleMaximize(), html: icons.max, tabindex: "-1" }),
      h("button", { class: "wc close", title: t("win.close"), onclick: () => w.close(), html: icons.close, tabindex: "-1" }),
    ),
  );
}

function hints(): HTMLElement | null {
  if (!S.gamepad) return null;
  const k = (b: string, t: string) => h("span", { class: "hint" }, h("kbd", {}, b), t);
  return h(
    "footer",
    { class: "hints" },
    k("A", t("hint.select")),
    S.langPick ? null : k("B", t("hint.back")),
    S.me && !S.langPick ? k("LB / RB", t("hint.switchGame")) : null,
    S.me && !S.langPick ? k("Start", t("hint.playInstall")) : null,
    S.me && !S.langPick ? k("Y", t("hint.redeem")) : null,
    S.me && !S.langPick ? k("View", t("hint.settings")) : null,
  );
}

function body() {
  if (!S.booted) return h("main", { class: "boot" }, h("div", { class: "spinner" }));
  if (S.langPick) return languageScreen(S.langPick);
  if (!S.me) return signInScreen();
  return h(
    "div",
    { class: "shell" },
    sidebar(),
    h("main", { class: "content" }, S.view === "settings" ? settingsView() : S.view === "requirements" ? requirementsView() : S.view === "friends" ? friendsView() : S.view === "assistant" ? assistantView() : libraryView()),
  );
}

// ------------------------------------------------------------------ assistant

// Dirt Digger help from zirtola.com (assistant-panel.ts). The panel keeps its own DOM between renders.
let panel: ReturnType<typeof createAssistantPanel> | null = null;
const ASSISTANT_GAME = "dirt-simulator";

function assistantPanel() {
  panel ??= createAssistantPanel({
    openUrl: (url, what) => void openSite(url, what),
    share: () => S.settings?.assistant_share ?? true,
    setShare: async (on) => {
      if (!S.settings) S.settings = await api.getSettings();
      S.settings = { ...S.settings, assistant_share: on };
      await api.setSettings(S.settings).catch(handleError);
    },
    game: () => {
      const g = S.library.find((x) => x.game.id === ASSISTANT_GAME)?.game ?? S.catalog.find((x) => x.id === ASSISTANT_GAME);
      return { id: ASSISTANT_GAME, saveLocation: g?.save_location ?? null };
    },
  });
  return panel;
}

function assistantView() {
  return assistantPanel().root;
}

// ------------------------------------------------------------------ sign in

function signInScreen() {
  const games = S.catalog;
  return h(
    "main",
    { class: "signin" },
    h(
      "section",
      { class: "signin-card" },
      h("div", { class: "signin-logo", html: logoMark }),
      h("h1", {}, t("signin.title")),
      h("p", { class: "muted" }, t("signin.body")),
      S.signingIn
        ? h(
            "div",
            { class: "waiting" },
            h("div", { class: "spinner small" }),
            h("span", {}, t("signin.waiting")),
            btn("cancel-signin", t("common.cancel"), () => api.cancelSignIn(), { cls: "ghost" }),
          )
        : btn("signin", t("signin.button"), signIn, { cls: "primary big" }),
      S.signingIn && S.signInLink ? signInLinkBox(S.signInLink) : null,
      S.offline ? h("p", { class: "error-text" }, S.offline) : null,
      S.offline ? btn("retry", t("common.retry"), boot, { cls: "ghost" }) : null,
      S.info?.account_url
        ? h("p", { class: "muted small" }, `${t("signin.noAccount")} `, h("a", { href: "#", "data-nav": true, "data-id": "create-account", onclick: (e: Event) => { e.preventDefault(); void openSite(S.info?.account_url, t("what.accountPage")); } }, t("signin.createAccount")))
        : null,
      languageSelect("signin-language"),
    ),
    h(
      "section",
      { class: "signin-showcase" },
      ...games.map((g) =>
        h(
          "div",
          { class: "showcase-card" },
          h("div", { class: "art", html: keyArt(g.id, g.art.accent, g.title) }),
          h("div", { class: "showcase-text" }, h("strong", {}, g.title), h("span", {}, g.tagline)),
        ),
      ),
    ),
  );
}

/** Copy text: the clipboard API, else a selected text box and execCommand (WebKitGTK can refuse the API). */
async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    let ok = false;
    try {
      ok = document.execCommand("copy");
    } catch {
      ok = false;
    }
    ta.remove();
    return ok;
  }
}

/** The sign-in link, always shown while signing in: Linux desktops where no browser can be started (no xdg-open,
 *  an AppImage environment) finish by hand. The paste box takes the address a browser on another device, or one
 *  that can't reach the launcher, ends on. */
function signInLinkBox(link: SignInLink) {
  const linkField = h("input", { class: "signin-link-url", id: "signin-link-url", type: "text", readonly: true, value: link.url, "aria-label": t("signin.copyLink") }) as HTMLInputElement;
  linkField.addEventListener("focus", () => linkField.select());
  const paste = h("input", { class: "signin-paste", id: "signin-paste", "data-id": "signin-paste", type: "text", placeholder: "http://127.0.0.1:…/callback?code=…", value: S.signInPasteText, "aria-label": t("signin.pasteButton") }) as HTMLInputElement;
  paste.addEventListener("input", () => (S.signInPasteText = paste.value));
  const usePaste = async () => {
    if (!(await api.signInPaste(paste.value))) toast(t("signin.pasteBad"), "error");
  };
  paste.addEventListener("keydown", (e) => {
    if (e.key === "Enter") void usePaste();
  });
  return h(
    "div",
    { class: "signin-link" },
    h("p", { class: link.opened ? "muted small" : "small" }, link.opened ? t("signin.linkHelp") : t("signin.noBrowser")),
    h(
      "div",
      { class: "signin-link-row" },
      linkField,
      btn("signin-copy", t("signin.copyLink"), async () => {
        if (await copyText(link.url)) toast(t("signin.copied"));
        else {
          linkField.focus();
          linkField.select();
          toast(t("lic.copyFailed"), "error");
        }
      }, { cls: link.opened ? "ghost" : "primary" }),
    ),
    link.opened ? null : h("p", { class: "muted small" }, link.detail),
    h("p", { class: "muted small" }, t("signin.pasteHelp")),
    h("div", { class: "signin-link-row" }, paste, btn("signin-paste-use", t("signin.pasteButton"), () => void usePaste(), { cls: "ghost" })),
  );
}

onSignInLink((l) => {
  if (!S.signingIn) return;
  S.signInLink = l;
  render();
});

async function signIn() {
  S.signingIn = true;
  S.signInLink = null;
  S.signInPasteText = "";
  render();
  // the event can come before the listener is ready: ask too
  setTimeout(() => {
    if (S.signingIn && !S.signInLink)
      void api.signInLink().then((l) => {
        if (l && S.signingIn && !S.signInLink) {
          S.signInLink = l;
          render();
        }
      }).catch(() => {});
  }, 4000);
  try {
    S.me = await api.signIn();
    S.offline = null;
    await loadLibrary();
    toast(t("signin.signedInAs", { name: S.me.display_name }));
  } catch (e) {
    if (!/cancel/i.test(errorMessage(e))) toast(errorMessage(e), "error");
  } finally {
    S.signingIn = false;
    S.signInLink = null;
    S.signInPasteText = "";
    render();
    focusFirst();
  }
}

// ------------------------------------------------------------------ sidebar

function sidebar() {
  const item = (id: View, label: string, ico: string, badge = 0) =>
    h(
      "button",
      {
        class: `nav-item ${S.view === id ? "active" : ""}`,
        "data-id": `nav-${id}`,
        onclick: () => {
          S.view = id;
          render();
          if (id === "library") void loadLibrary();
          if (id === "friends") void loadFriends();
          if (id === "assistant") void assistantPanel().show();
        },
        type: "button",
      },
      h("span", { class: "ico", html: ico }),
      h("span", {}, label),
      badge > 0 ? h("span", { class: "nav-badge" }, String(badge)) : null,
    );
  return h(
    "nav",
    { class: "sidebar" },
    item("library", t("nav.library"), icons.library),
    item("friends", t("nav.friends"), icons.friends, badgeCount(S.inbox)),
    item("assistant", t("nav.assistant"), icons.assistant),
    h(
      "button",
      { class: "nav-item", "data-id": "nav-store", type: "button", onclick: () => void openSite(storeUrl(S.info), t("what.store")) },
      h("span", { class: "ico", html: icons.store }),
      h("span", {}, t("nav.store")),
      h("span", { class: "ico trailing", html: icons.external }),
    ),
    h(
      "button",
      { class: "nav-item", "data-id": "nav-redeem", type: "button", onclick: () => redeemDialog() },
      h("span", { class: "ico", html: icons.key }),
      h("span", {}, t("nav.redeem")),
    ),
    item("settings", t("nav.settings"), icons.settings),
    h("div", { class: "grow" }),
    S.launcherUpdate
      ? h(
          "button",
          { class: `update-card ${launcherUpdateRequired() ? "required" : ""}`, "data-id": "launcher-update", type: "button", onclick: () => void launcherUpdatePrompt({ force: true }), disabled: !!S.launcherUpdating },
          h("span", { class: "ico", html: icons.update }),
          h(
            "span",
            {},
            h("strong", {}, S.launcherUpdating ? t("nav.updatingLauncher") : t("nav.launcherVersion", { version: S.launcherUpdate.version })),
            h(
              "small",
              {},
              S.launcherUpdating
                ? S.launcherUpdating.total
                  ? `${Math.round((S.launcherUpdating.downloaded / S.launcherUpdating.total) * 100)}%`
                  : fmt.bytes(S.launcherUpdating.downloaded)
                : launcherUpdateRequired() ? t("lib.requiredUpdate") : t("nav.restartToUpdate"),
            ),
          ),
        )
      : null,
    h(
      "div",
      { class: "account" },
      h("div", { class: "avatar" }, fmt.initials(S.me!.display_name)),
      h("div", { class: "account-name" }, h("strong", {}, S.me!.display_name), h("small", {}, t("nav.launcherVersion", { version: S.info?.version ?? "" }))),
      h("button", { class: "icon-btn", title: t("nav.signOut"), "data-id": "signout", onclick: signOut, html: icons.signout, type: "button" }),
    ),
  );
}

async function signOut() {
  if (S.progress.size) {
    toast(t("nav.pauseBeforeSignOut"), "error");
    return;
  }
  await api.socialPresence(false).catch(() => undefined);
  await api.signOut();
  S.me = null;
  S.library = [];
  S.stats = null;
  S.statsError = false;
  panel?.reset();
  S.friends = null;
  S.friendName = "";
  S.inbox = null;
  S.invitesSeen.clear();
  render();
  focusFirst();
}

// ------------------------------------------------------------------ library

// The games in the library: owned first, then the ones on sale now, in catalogue order. A game that isn't on sale (not
// released, or "Coming soon") shows only to someone who owns it, by key, grant or early access; one being bought stays
// while the purchase goes through.
function libraryShown(lib: LibraryGame[]): LibraryGame[] {
  const onSale = (g: LibraryGame) => Boolean(g.game.price) && g.game.sales_open !== false;
  return [...lib.filter((g) => g.owned), ...lib.filter((g) => !g.owned && (onSale(g) || S.pending.has(g.game.id)))];
}

function selectedGame(): LibraryGame | undefined {
  return S.library.find((g) => g.game.id === S.selected) ?? S.library[0];
}

function libraryView() {
  const g = selectedGame();
  if (!g) return h("div", { class: "empty" }, h("div", { class: "spinner" }));
  const note = S.checkingUpdates
    ? h("p", { class: "update-note", "data-id": "update-note" }, h("span", { class: "spinner small" }), t("lib.checkingUpdates"))
    : S.updateNote
      ? h("p", { class: "update-note", "data-id": "update-note" }, S.updateNote)
      : null;
  return h("div", { class: "library" }, note, hero(g), shelf());
}

// The website's picture of a game the launcher has no art of its own for (pictures.ts), else the drawn art.
const pictures = new Pictures({ fetch: api.gamePicture, shrink: shrinkPicture, changed: () => render() });

function gameArt(cls: string, g: CatalogGame) {
  const src = pictures.show(g.id, g.art.cover_url);
  return src ? h("div", { class: cls }, h("img", { src, alt: "" })) : h("div", { class: cls, html: keyArt(g.id, g.art.accent, g.title) });
}

async function shrinkPicture(data: string): Promise<string> {
  const img = new Image();
  img.src = data;
  await img.decode();
  const size = fitted(img.naturalWidth, img.naturalHeight);
  if (!size) throw new Error("picture size");
  const c = document.createElement("canvas");
  c.width = size.w;
  c.height = size.h;
  c.getContext("2d")!.drawImage(img, 0, 0, size.w, size.h);
  return c.toDataURL("image/jpeg", 0.88);
}

function hero(lg: LibraryGame) {
  const g = lg.game;
  const p = S.progress.get(g.id);
  const inst = lg.install;
  const meta: string[] = [];
  const showStats = Boolean(S.me) && (lg.owned || lg.hours_played > 0);
  // (hours and gold are in the stats panel; a game without career stats keeps its hours on this line)
  if (S.me && !showStats && lg.hours_played > 0) meta.push(fmt.hoursPlayed(lg.hours_played));
  if (inst?.version) meta.push(t("lib.installedVersion", { version: inst.version }));
  if (inst?.update_available && inst.latest_version) meta.push(t(inst.update_required ? "lib.updateRequiredMeta" : goesBack(inst.version, inst.latest_version) ? "upd.olderOffered" : "lib.updateAvailableMeta", { version: inst.latest_version }));
  if (!inst && g.install_size) meta.push(t("lib.downloadSize", { size: fmt.bytes(g.install_size) }));
  if (lg.entitlement) meta.push(lg.entitlement === "purchase" ? t("lib.purchased") : lg.entitlement === "key" ? t("lib.keyRedeemed") : t("lib.granted"));

  return h(
    "section",
    { class: "hero", style: `--accent:${g.art.accent}` },
    gameArt("hero-art", g),
    h("div", { class: "hero-shade" }),
    h(
      "div",
      { class: "hero-body" },
      h(
        "div",
        { class: "pills" },
        h("span", { class: `pill ${g.status}` }, fmt.statusLabel(g.status)),
        lg.owned && inst?.update_available
          ? h(
              "button",
              {
                class: `pill update ${inst.update_required ? "required" : ""}`,
                type: "button",
                "data-id": "update-available",
                title: inst.update_required ? requiredGameText(g.title, inst) : t("lib.seeWhatsNew"),
                onclick: () => void gameUpdatePrompt(lg, { force: true }),
              },
              goesBack(inst.version, inst.latest_version) && !inst.update_required
                ? t("act.goBackTo", { version: inst.latest_version ?? "" })
                : `${inst.update_required ? t("lib.requiredUpdate") : t("lib.updateAvailable")}${inst.latest_version ? ` · ${inst.latest_version}` : ""} · ${t("lib.whatsNew")}`,
            )
          : null,
      ),
      h("h1", {}, g.title),
      h("p", { class: "tagline" }, g.tagline),
      h("p", { class: "desc" }, fmt.summary(g.description)),
      meta.length ? h("p", { class: "meta" }, meta.join("  ·  ")) : null,
      showStats ? statsPanel(lg) : null,
      requirementsLine(g),
      lg.job || p ? progressPanel(lg, p) : actions(lg),
      giftLine(lg),
    ),
  );
}

// Hours played, and the gold recovered in each mode, for the signed-in player: the website's totals (the same as their
// profile), fetched with the library. Before the first answer the hours come from the library; offline, the last answer
// stays, marked as not current.
function statsPanel(lg: LibraryGame) {
  const s = statsFor(S.stats, lg.game.id);
  const known = S.stats !== null;
  const hours = known ? s.hours : lg.hours_played;
  const tile = (key: string, label: string, value: string, note: string, opts: { cls?: string; title?: string } = {}) =>
    h(
      "div",
      { class: `stat ${opts.cls ?? ""}`, "data-stat": key, title: opts.title },
      h("span", { class: "stat-label" }, label),
      h("strong", { class: `stat-value ${known || key === "hours" ? "" : "pending"}` }, value),
      h("span", { class: "stat-note" }, note),
    );
  const gold = (g: number) => (known ? gramsValue(g) : "—");
  return h(
    "div",
    { class: `stats-panel ${showsGold(s) ? "" : "hours-only"} ${S.statsLoading && !known ? "loading" : ""}`, "data-id": "stats-panel" },
    tile("hours", t("stats.hours"), hoursValue(hours), s.last_played_at ? t("stats.lastPlayed", { date: shortDate(s.last_played_at) }) : t("stats.countedWhilePlaying"), {
      title: t("stats.hoursTip"),
    }),
    showsGold(s) ? tile("rags-gold", t("stats.ragsGold"), gold(s.rags.gold_recovered_g), known ? `${ouncesValue(s.rags.gold_recovered_ozt)}  ·  ${ragsNote(s.rags)}` : " ", {
      cls: "gold",
      title: t("stats.ragsTip"),
    }) : null,
    showsGold(s) ? tile("sandbox-gold", t("stats.sandboxGold"), gold(s.sandbox.gold_recovered_g), known ? ouncesValue(s.sandbox.gold_recovered_ozt) : " ", {
      cls: "gold",
      title: t("stats.sandboxTip"),
    }) : null,
    S.statsError ? h("span", { class: "stats-stale" }, known ? t("stats.stale") : t("stats.failed")) : null,
  );
}

// (asked again while a fetch is out, e.g. the game exiting while the 5-minute refresh is still waiting on the website:
// one more fetch when it's back, so the panel ends on the newest totals. Until launcher 0.2.15 that ask was dropped and
// the panel kept the older answer until the next refresh: 15 minutes, a window focus or a channel switch.)
let statsAgain = false;
async function loadStats() {
  if (!S.me) return;
  if (S.statsLoading) {
    statsAgain = true;
    return;
  }
  S.statsLoading = true;
  try {
    const s = await api.playerStats();
    // (the launcher's last good answer when the website couldn't give one: shown, marked not up to date)
    S.stats = s;
    S.statsError = Boolean(s.stale);
  } catch {
    // (no answer and nothing kept: what was showing stays, never zeros)
    S.statsError = true;
  }
  S.statsLoading = false;
  render();
  if (statsAgain) {
    statsAgain = false;
    void loadStats();
  }
}

function progressPanel(lg: LibraryGame, p?: JobProgress) {
  const kind = p?.kind ?? lg.job ?? "install";
  const pct = p && p.total_bytes ? Math.min(100, (p.done_bytes / p.total_bytes) * 100) : 0;
  const label =
    !p || p.phase === "preparing"
      ? t("job.preparing")
      : p.phase === "verifying"
        ? t("job.verifying")
        : p.phase === "committing"
          ? t("job.finishing")
          : p.phase === "uninstalling"
            ? t("job.uninstalling")
            : kind === "update"
              ? t("job.updating")
              : kind === "verify"
                ? t("job.repairing")
                : t("job.downloading");
  return h(
    "div",
    { class: "progress-panel", "data-progress": lg.game.id },
    h(
      "div",
      { class: "progress-head" },
      h("strong", { class: "p-label" }, label),
      h("span", { class: "p-pct" }, p && p.phase !== "uninstalling" ? `${pct.toFixed(1)}%` : ""),
    ),
    h("div", { class: "bar" }, h("div", { class: "fill", style: `width:${pct}%` })),
    h("div", { class: "progress-foot" }, h("span", { class: "p-detail" }, progressDetail(p))),
    kind !== "uninstall" ? btn("pause", kind === "verify" ? t("common.cancel") : t("job.pause"), () => api.pause(lg.game.id), { cls: "ghost", icon: icons.pause }) : null,
  );
}

function progressDetail(p?: JobProgress): string {
  if (!p) return "";
  if (p.phase === "verifying") return t("job.checked", { done: fmt.bytes(p.done_bytes), total: fmt.bytes(p.total_bytes) });
  if (p.phase !== "downloading") return "";
  if (p.waiting) return `${t("job.of", { done: fmt.bytes(p.done_bytes), total: fmt.bytes(p.total_bytes) })}  ·  ${t("job.waiting")}`;
  const parts = [t("job.of", { done: fmt.bytes(p.done_bytes), total: fmt.bytes(p.total_bytes) })];
  if (p.speed_bps > 0) parts.push(fmt.speed(p.speed_bps));
  if (p.eta_s != null && p.eta_s > 0) parts.push(t("job.left", { time: fmt.duration(p.eta_s) }));
  if (p.reused_bytes > 0) parts.push(t("job.reused", { size: fmt.bytes(p.reused_bytes) }));
  return parts.join("  ·  ");
}

function updateProgressDom(p: JobProgress) {
  const panel = app.querySelector<HTMLElement>(`[data-progress="${CSS.escape(p.game_id)}"]`);
  if (!panel) return false;
  const pct = p.total_bytes ? Math.min(100, (p.done_bytes / p.total_bytes) * 100) : 0;
  panel.querySelector<HTMLElement>(".fill")!.style.width = `${pct}%`;
  panel.querySelector<HTMLElement>(".p-pct")!.textContent = p.phase === "uninstalling" ? "" : `${pct.toFixed(1)}%`;
  panel.querySelector<HTMLElement>(".p-detail")!.textContent = progressDetail(p);
  const label = panel.querySelector<HTMLElement>(".p-label")!;
  const want =
    p.phase === "verifying" ? t("job.verifying") : p.phase === "committing" ? t("job.finishing") : p.phase === "preparing" ? t("job.preparing") : null;
  if (want) label.textContent = want;
  else if (p.phase === "downloading") label.textContent = p.kind === "update" ? t("job.updating") : p.kind === "verify" ? t("job.repairing") : t("job.downloading");
  return true;
}

// The website's FAQ about moving a licence between PCs.
function devicesFaqUrl(): string | null {
  try {
    return S.info ? `${new URL(S.info.api_base).origin}/terms#faq-devices` : null;
  } catch {
    return null;
  }
}

// Small links under the game info: "System requirements" (the website's
// section, with the minimum inline) and, while in early access, "Report a bug"
// (the game's bug forum). Crash reports stay in their own prompt.
function requirementsLine(g: CatalogGame) {
  const r = g.requirements;
  const bug = g.early_access && g.bug_report_url ? g.bug_report_url : null;
  if (!r?.url && !bug) return null;
  const link = (id: string, label: string, url: string, what: string, icon?: string) =>
    h("a", { href: "#", "data-id": id, onclick: (e: Event) => { e.preventDefault(); void openSite(url, what); } }, ...(icon ? [h("span", { class: "ico", html: icon })] : []), label);
  return h(
    "div",
    { class: "reqs" },
    h(
      "p",
      { class: "reqs-links" },
      r?.url ? link("requirements", t("req.link"), r.url, t("what.requirements")) : null,
      bug ? link("report-bug", t("req.reportBug"), bug, t("what.bugForum"), icons.bug) : null,
    ),
    r?.minimum_summary ? h("p", { class: "reqs-min" }, t("req.minimum", { summary: `${r.minimum_summary}${r.minimum_target ? ` (${r.minimum_target})` : ""}` })) : null,
  );
}

function buyLabel(g: CatalogGame, short = false): string {
  const price = fmt.price(g.price);
  if (short) return price ? t("buy.shortPrice", { price }) : t("buy.short");
  return price ? t("buy.onWebsitePrice", { price }) : t("buy.onWebsite");
}

function actions(lg: LibraryGame) {
  const g = lg.game;
  const inst = lg.install;
  const row = h("div", { class: "actions" });
  if (!lg.owned) {
    if (S.pending.has(g.id)) return waitingPanel(g);
    if (g.sales_open === false) {
      row.append(
        btn("store", buyLabel(g, true), () => {}, { cls: "primary big", icon: icons.store, disabled: true, title: t("buy.notOnSale") }),
        h("span", { class: "soon-badge" }, t("buy.comingSoon")),
        btn("store-page", t("buy.storePage"), () => void openSite(g.store_url, t("what.storePage")), { cls: "ghost big", icon: icons.external }),
        btn("redeem", t("nav.redeem"), () => redeemDialog(), { cls: "ghost big", icon: icons.key }),
      );
      return row;
    }
    const gift = giftUrl(g);
    row.append(
      btn("store", buyLabel(g), () => buy(g), { cls: "primary big", icon: icons.store }),
      ...(gift ? [btn("buy-gift", t("buy.gift"), () => buyGift(g), { cls: "ghost big", icon: icons.gift, title: t("buy.giftTip") })] : []),
      btn("redeem", t("nav.redeem"), () => redeemDialog(), { cls: "ghost big", icon: icons.key }),
    );
    return row;
  }
  const nothing = () => h("span", { class: "muted", "data-id": "no-download" }, t("act.noDownload"));
  if (!inst) {
    row.append(lg.no_download ? nothing() : btn("install", t("common.install"), () => installDialog(lg), { cls: "primary big", icon: icons.download }));
    row.append(btn("license", "", () => void licenseDialog(lg), { cls: "ghost square", icon: icons.key, title: t("act.viewLicense") }));
    if (S.justOwned.has(g.id)) row.append(h("span", { class: "ready-note" }, h("span", { class: "ico", html: icons.check }), t("buy.complete")));
    return row;
  }
  if (inst.folder_missing) {
    if (lg.no_download) {
      row.append(nothing(), btn("forget", t("act.remove"), async () => { await api.forget(g.id); await loadLibrary(); }, { cls: "ghost big", icon: icons.trash }));
      return row;
    }
    row.append(
      btn("reinstall", t("act.installAgain"), async () => { await api.forget(g.id); await loadLibrary(); installDialog(lg); }, { cls: "primary big", icon: icons.download }),
      h("span", { class: "warn-text" }, t("act.folderMissing", { path: inst.path })),
    );
    return row;
  }
  if (!inst.version) {
    row.append(lg.no_download ? nothing() : btn("resume", inst.paused_version ? t("act.resumeInstallVersion", { version: inst.paused_version }) : t("act.resumeInstall"), () => run(() => api.update(g.id)), { cls: "primary big", icon: icons.download }));
    row.append(btn("cancel-install", t("act.remove"), () => confirmUninstall(lg), { cls: "ghost big", icon: icons.trash }));
    return row;
  }
  if (inst.update_available || inst.paused_version) {
    const offered = inst.paused_version ?? inst.latest_version;
    const back = goesBack(inst.version, offered);
    const label = back ? t("act.goBackTo", { version: offered ?? "" }) : inst.paused_version ? t("act.resumeUpdate", { version: inst.paused_version }) : t("act.updateTo", { version: inst.latest_version ?? "" });
    if (back) row.append(h("p", { class: "muted go-back", "data-id": "go-back-note" }, t("upd.olderSaves", { version: inst.version })));
    row.append(btn("update", label, () => run(() => api.update(g.id)), { cls: "primary big", icon: icons.update }));
    row.append(...playButton(g, "ghost big", inst.update_required ? requiredGameText(g.title, inst) : null));
  } else {
    row.append(...playButton(g, "primary big play"));
  }
  // Channel picker: Stable plus whichever of Beta / Charlie the licence allows.
  const channels = channelOptions(lg.branches);
  if (channels.length > 1) {
    const on = currentChannel(lg.branch, lg.branches);
    row.append(
      h(
        "div",
        { class: "channel-pick", role: "radiogroup", "aria-label": t("act.channel"), title: t("act.channel") },
        ...channels.map((c) =>
          btn(`channel-${c.id}`, c.label, async () => {
            if (c.id === on) return;
            await run(() => api.setBranch(g.id, c.id));
            toast(switchedText(g.title, c.id));
          }, { cls: `seg ${c.id === on ? `on ${c.id}` : ""}`, title: t("ch.option", { label: c.label, blurb: c.blurb }) }),
        ),
      ),
    );
  }
  row.append(
    btn("whats-new", "", () => void whatsNew(lg), { cls: "ghost square", icon: icons.notes, title: t("act.whatsNewTip") }),
    btn("verify", "", () => run(() => api.verify(g.id)), { cls: "ghost square", icon: icons.check, title: t("act.verifyTip") }),
    btn("license", "", () => void licenseDialog(lg), { cls: "ghost square", icon: icons.key, title: t("act.viewLicense") }),
    btn("folder", "", () => api.openFolder(g.id), { cls: "ghost square", icon: icons.folder, title: t("act.folderTip") }),
    btn("uninstall", "", () => confirmUninstall(lg), { cls: "ghost square", icon: icons.trash, title: t("common.uninstall") }),
  );
  return row;
}

// Play, or a disabled Play (with the reason as a tooltip) plus Requirements
// while something the game needs is missing.
function playButton(g: CatalogGame, cls: string, updateReason: string | null = null): HTMLElement[] {
  // A required (mandatory) update blocks Play until it's installed.
  if (updateReason) {
    return [h("span", { class: "disabled-wrap", title: updateReason }, btn("play", t("common.play"), () => {}, { cls, icon: icons.play, disabled: true, title: updateReason }))];
  }
  const reason = playBlockedReason(S.prereqs);
  if (!reason) return [btn("play", t("common.play"), () => launch(g), { cls, icon: icons.play })];
  return [
    h("span", { class: "disabled-wrap", title: reason }, btn("play", t("common.play"), () => {}, { cls, icon: icons.play, disabled: true, title: reason })),
    btn("open-requirements", t("act.requirements"), () => openRequirements(g.id, true), { cls: "ghost big", icon: icons.cross, title: t("act.requirementsTip") }),
  ];
}

// ------------------------------------------------------------------ buying

// Games the player went to buy on the website. Remembered across restarts so a
// launcher that was closed while buying still notices the new game.
const PENDING_KEY = "zirtola.pendingPurchases";
const PENDING_MAX_MS = 15 * 60_000;
const PENDING_POLL_MS = 7_000;

function loadPending(): Map<string, number> {
  try {
    const raw = JSON.parse(localStorage.getItem(PENDING_KEY) || "{}") as Record<string, number>;
    return new Map(Object.entries(raw).filter(([, t]) => Date.now() - t < PENDING_MAX_MS));
  } catch {
    return new Map();
  }
}

function savePending() {
  try {
    localStorage.setItem(PENDING_KEY, JSON.stringify(Object.fromEntries(S.pending)));
  } catch {
    /* storage unavailable: polling still works for this session */
  }
}

function buy(g: CatalogGame) {
  S.pending.set(g.id, Date.now());
  savePending();
  void openSite(buyUrl(g), t("what.checkoutPage"));
  render();
  schedulePurchasePoll();
}

// "Buy as a gift": the website's gift checkout. Paying mints a key to pass on and never adds the game to this account,
// so unlike Buy it doesn't wait for a new game to appear.
function buyGift(g: CatalogGame) {
  void openSite(giftUrl(g), t("what.giftCheckoutPage"));
}

// Under the game's actions: "Buy as a gift" for a game the player already owns (or is waiting on; the Buy row has
// it otherwise), and where gift orders and their keys live on the website.
function giftLine(lg: LibraryGame) {
  const g = lg.game;
  if (!giftUrl(g)) return null;
  const inBuyRow = !lg.owned && !S.pending.has(g.id) && !lg.job && !S.progress.get(g.id);
  return h(
    "div",
    { class: "gift-line", "data-id": "gift-line" },
    inBuyRow ? null : btn("buy-gift", t("buy.gift"), () => buyGift(g), { cls: "ghost", icon: icons.gift, title: t("buy.giftTip") }),
    h(
      "a",
      { href: "#", "data-id": "gift-orders", onclick: (e: Event) => { e.preventDefault(); void openSite(ordersUrl(S.info), t("what.ordersPage")); } },
      t("buy.giftOrders"),
    ),
  );
}

function stopWaiting(id: string) {
  S.pending.delete(id);
  savePending();
  render();
}

function waitingPanel(g: CatalogGame) {
  return h(
    "div",
    { class: "waiting-panel" },
    h("div", { class: "spinner small" }),
    h(
      "div",
      { class: "waiting-text" },
      h("strong", {}, t("buy.waiting")),
      h("small", {}, t("buy.waitingBody")),
    ),
    btn("purchase-refresh", t("common.refresh"), () => void refreshNow(), { cls: "ghost", icon: icons.update }),
    btn("purchase-store", "", () => void openSite(buyUrl(g), t("what.checkoutPage")), { cls: "ghost square", icon: icons.external, title: t("buy.openAgain") }),
    btn("purchase-cancel", "", () => stopWaiting(g.id), { cls: "ghost square", icon: icons.close, title: t("buy.stopWaiting") }),
  );
}

let pollTimer: number | undefined;

// Poll entitlements every few seconds while a purchase is pending, for up to
// 15 minutes per game, then stop.
function schedulePurchasePoll() {
  if (pollTimer !== undefined) return;
  const tick = async () => {
    pollTimer = undefined;
    for (const [id, t] of S.pending) if (Date.now() - t > PENDING_MAX_MS) S.pending.delete(id);
    savePending();
    if (!S.pending.size || !S.me) {
      render();
      return;
    }
    await loadLibrary();
    if (S.pending.size) pollTimer = window.setTimeout(tick, PENDING_POLL_MS);
  };
  pollTimer = window.setTimeout(tick, PENDING_POLL_MS);
}

// Called after every library load: pending games that are now owned get
// highlighted and selected, with Install ready.
function settlePurchases() {
  for (const lg of S.library) {
    if (lg.owned && S.pending.has(lg.game.id)) {
      S.pending.delete(lg.game.id);
      S.justOwned.add(lg.game.id);
      S.selected = lg.game.id;
      S.view = "library";
      toast(t("buy.yours", { title: lg.game.title }));
    }
  }
  savePending();
}

async function refreshNow() {
  lastRefresh = Date.now();
  await loadLibrary();
}

function primaryAction() {
  const g = selectedGame();
  if (!g || S.view !== "library" || g.job) return;
  const b = app.querySelector<HTMLButtonElement>(".hero .btn.primary");
  b?.click();
}

function shelf() {
  return h(
    "section",
    { class: "shelf" },
    h("h2", {}, t("shelf.games")),
    h(
      "div",
      { class: "shelf-row", style: `--cols:${Math.min(6, Math.max(4, S.library.length))}` },
      ...S.library.map((lg) => {
        const p = S.progress.get(lg.game.id);
        const pending = !lg.owned && S.pending.has(lg.game.id);
        const fresh = lg.owned && S.justOwned.has(lg.game.id);
        const badge = lg.job
          ? lg.job === "verify" ? t("shelf.verifying") : lg.job === "uninstall" ? t("shelf.uninstalling") : t("shelf.downloading")
          : pending
            ? t("shelf.waiting")
            : !lg.owned
              ? fmt.price(lg.game.price) || t("shelf.locked")
              : lg.no_download
                ? t("shelf.noDownload")
                : fresh && !lg.install
                  ? t("shelf.newReady")
                  : lg.install?.update_available
                    ? goesBack(lg.install.version, lg.install.latest_version) ? t("upd.goBack") : t("shelf.update")
                    : lg.install?.version
                      ? t("common.installed")
                      : lg.install
                        ? t("shelf.paused")
                        : t("shelf.ready");
        const state = pending ? "pending" : !lg.owned ? "locked" : fresh ? "owned fresh" : "owned";
        return h(
          "button",
          {
            class: `game-card ${state} ${lg.game.id === selectedGame()?.game.id ? "selected" : ""}`,
            "data-id": `card-${lg.game.id}`,
            type: "button",
            style: `--accent:${lg.game.art.accent}`,
            title: lg.owned ? t("shelf.owned", { title: lg.game.title }) : t("shelf.notOwned", { title: lg.game.title }),
            onclick: () => { S.selected = lg.game.id; render(); },
          },
          gameArt("art", lg.game),
          !lg.owned ? h("span", { class: "lock", html: pending ? icons.update : icons.lock, title: pending ? t("shelf.waitingTip") : t("shelf.notOwnedTip") }) : null,
          lg.owned ? h("span", { class: "owned-tick", html: icons.check, title: t("shelf.ownedTip") }) : null,
          h("div", { class: "card-text" }, h("strong", {}, lg.game.title), h("span", { class: "badge" }, badge)),
          p && p.total_bytes ? h("div", { class: "mini-bar" }, h("div", { style: `width:${(p.done_bytes / p.total_bytes) * 100}%` })) : null,
        );
      }),
    ),
  );
}

async function run(fn: () => Promise<unknown>) {
  try {
    await fn();
    await loadLibrary();
  } catch (e) {
    handleError(e);
  }
}

async function launch(g: CatalogGame) {
  const items = await refreshPrereqs(g.id);
  if (blocking(items).length) {
    openRequirements(g.id, true);
    return;
  }
  // Re-check for a game update if the last check is more than ~10 minutes old.
  if (S.me && needsRecheck(S.lastUpdateCheck, Date.now())) {
    await loadLibrary();
    const lg = S.library.find((x) => x.game.id === g.id);
    if (lg?.install?.update_required && !lg.job) {
      void gameUpdatePrompt(lg, { force: true });
      return;
    }
    if (lg?.install?.update_available && !lg.job) {
      if (S.settings?.auto_update_games) {
        toast(t("launch.updatingFirst", { title: g.title, version: lg.install.latest_version ?? "" }));
        await run(() => api.update(g.id));
        return;
      }
      toast(t("launch.startingOld", { title: g.title, version: lg.install.latest_version ?? "" }));
    }
  }
  try {
    await api.launch(g.id, g.title);
    toast(t("launch.starting", { title: g.title }));
  } catch (e) {
    const blocked = launchBlocked<CrashCandidate>(e);
    if (blocked) launchBlockedDialog(g, blocked.help, blocked.report);
    else if (errorCode(e) === "device_conflict") deviceConflictDialog(g, e as CmdError);
    else if (errorCode(e) === "update_required") {
      // The website refused an install older than a required release.
      await loadLibrary();
      const lg = S.library.find((x) => x.game.id === g.id);
      if (lg?.install?.version) void gameUpdatePrompt(lg, { force: true, requiredMessage: errorMessage(e) });
      else toast(errorMessage(e), "error");
    } else handleError(e);
  }
}

// Windows refused to start the game (antivirus, Smart App Control, a missing file): what happened, the steps, the
// website's help page, then the report naming Windows' error code if crash reports are offered.
function launchBlockedDialog(g: CatalogGame, help: LaunchHelp, report: CrashCandidate | null) {
  const close = modal(
    help.title,
    h(
      "div",
      { "data-id": "launch-blocked" },
      h("p", {}, help.message),
      h("ol", { class: "steps" }, ...help.steps.map((s) => h("li", {}, s))),
      h("p", { class: "small muted" }, t("launch.windowsError", { title: g.title, code: String(help.code) })),
      h(
        "div",
        { class: "modal-actions" },
        help.help_url ? btn("launch-help", t("launch.openHelp"), () => void openSite(help.help_url, t("what.helpPage")), { cls: "ghost" }) : null,
        btn("launch-blocked-ok", t("common.ok"), () => close(), { cls: "primary" }),
      ),
    ),
    { onClose: () => { if (report) queueCrash(report); } },
  );
}

// One PC per licence: the server refused this PC because another one is
// active. Offer to deactivate it here (the player is signed in; they confirm).
function deviceConflictDialog(g: CatalogGame, e: CmdError) {
  const devices = e.details?.active_devices ?? [];
  const msg = h("p", { class: "muted" }, e.message);
  const list = h(
    "div",
    { class: "device-list" },
    ...devices.map((d) =>
      h(
        "div",
        { class: "device-row" },
        h("div", {}, h("strong", {}, d.name), h("small", {}, t("dev.activated", { date: date(d.activated_at), last: date(d.last_seen_at) }))),
        btn(`deactivate-${d.id}`, t("dev.deactivateAndPlay"), async () => {
          if (!confirmBox.checked) {
            note.textContent = t("dev.tickFirst");
            note.className = "error-text";
            return;
          }
          try {
            await api.deactivateDevice(d.id);
            close();
            toast(t("dev.movedStarting", { device: d.name, title: g.title }));
            await launch(g);
          } catch (err) {
            note.textContent = errorMessage(err);
            note.className = "error-text";
          }
        }, { cls: "primary" }),
      ),
    ),
  );
  const confirmBox = h("input", { type: "checkbox", "data-id": "confirm-deactivate" }) as HTMLInputElement;
  const note = h(
    "p",
    { class: "muted small" },
    `${t("dev.note")} `,
    h("a", { href: "#", "data-id": "devices-learn-more", onclick: (e: Event) => { e.preventDefault(); void openSite(devicesFaqUrl(), t("what.helpPage")); } }, t("common.learnMore")),
  );
  const close = modal(
    t("dev.title", { title: g.title }),
    h(
      "div",
      {},
      msg,
      list,
      h("label", { class: "confirm-row" }, confirmBox, h("span", {}, t("dev.confirm", { name: S.me?.display_name ?? t("dev.me"), title: g.title }))),
      note,
      h("div", { class: "modal-actions" }, btn("cancel", t("dev.notNow"), () => close(), { cls: "ghost" })),
    ),
  );
}

// ------------------------------------------------------------------ license key

const SOURCE_LABEL: Record<string, Key> = { purchase: "lic.purchase", key: "lic.key", grant: "lic.grant", early_access: "lic.earlyAccess" };

// Fetched live from the website for the signed-in account each time; the key
// is only kept in this dialog's memory, never written to disk.
async function licenseDialog(lg: LibraryGame) {
  let lic: Awaited<ReturnType<typeof api.license>>;
  try {
    lic = await api.license(lg.game.id);
  } catch (e) {
    handleError(e);
    return;
  }
  let shown = false;
  const keyText = h("code", { class: "license-key", "data-id": "license-key" }, lic.key_masked ?? "");
  const showBtn = btn("license-show", t("common.show"), () => {
    shown = !shown;
    keyText.textContent = shown ? lic.key : lic.key_masked;
    showBtn.querySelector("span:last-child")!.textContent = shown ? t("common.hide") : t("common.show");
  }, { cls: "ghost" });
  const keyBlock = lic.key
    ? h(
        "div",
        { class: "license-key-row" },
        keyText,
        showBtn,
        btn("license-copy", t("common.copy"), async () => {
          try {
            await navigator.clipboard.writeText(lic.key!);
            toast(t("lic.copied"));
          } catch {
            toast(t("lic.copyFailed"), "error");
          }
        }, { cls: "ghost" }),
      )
    : h("p", { class: "license-none" }, t("lic.noKey"));

  const details = h(
    "dl",
    { class: "license-details" },
    h("dt", {}, t("lic.game")), h("dd", {}, lic.game_title),
    h("dt", {}, t("lic.from")), h("dd", {}, SOURCE_LABEL[lic.source] ? t(SOURCE_LABEL[lic.source]!) : lic.source),
    h("dt", {}, t("lic.date")), h("dd", {}, date(lic.granted_at)),
    ...(lic.order_number ? [h("dt", {}, t("lic.order")), h("dd", {}, lic.order_number)] : []),
  );

  const act = h("div", { class: "license-activation" });
  const here = lic.activations.find((a) => a.this_device);
  const other = lic.activations.find((a) => !a.this_device);
  if (here) act.append(h("p", {}, h("strong", {}, t("lic.activeHere")), ` (${here.name})`));
  if (other) {
    act.append(
      h(
        "div",
        { class: "device-row" },
        h("div", {}, h("strong", {}, t("lic.activeOn", { device: other.name })), h("small", {}, t("lic.lastSeen", { date: date(other.last_seen_at) }))),
        btn("license-deactivate", t("lic.deactivate"), async () => {
          if (!window.confirm(t("lic.confirmDeactivate", { title: lg.game.title, device: other.name }))) return;
          try {
            await api.deactivateDevice(other.id);
            close();
            toast(t("lic.deactivated", { device: other.name }));
          } catch (e) {
            handleError(e);
          }
        }, { cls: "ghost" }),
      ),
    );
  }
  if (!here && !other) act.append(h("p", { class: "muted" }, t("lic.notActive")));
  act.append(
    h(
      "p",
      { class: "muted small" },
      `${t("lic.onePc")} `,
      h("a", { href: "#", onclick: (e: Event) => { e.preventDefault(); void openSite(devicesFaqUrl(), t("what.helpPage")); } }, t("common.learnMore")),
    ),
  );
  const accountUrl = (() => {
    try {
      return S.info ? `${new URL(S.info.api_base).origin}/settings/games` : null;
    } catch {
      return null;
    }
  })();
  act.append(
    h("a", { href: "#", class: "small", "data-nav": true, "data-id": "license-account", onclick: (e: Event) => { e.preventDefault(); void openSite(accountUrl, t("what.accountPage")); } }, t("lic.allDevices")),
  );

  const close = modal(
    t("lic.title", { title: lg.game.title }),
    h(
      "div",
      { class: "license" },
      keyBlock,
      details,
      h("h4", {}, t("lic.activation")),
      act,
      lic.key ? h("p", { class: "muted small license-safety" }, t("lic.keepPrivate")) : null,
      h("div", { class: "modal-actions" }, btn("license-close", t("common.close"), () => close(), { cls: "ghost" })),
    ),
  );
}

// ------------------------------------------------------------------ what's new

// Tiny Markdown subset for release notes: headings, lists, bold, code, links
// as text. Everything is escaped first; no HTML from the server is trusted.
function renderNotes(md: string): HTMLElement {
  const box = h("div", { class: "notes" });
  const inline = (text: string) => {
    const span = h("span", {});
    const parts = text.split(/(\*\*[^*]+\*\*|`[^`]+`)/g);
    for (const p of parts) {
      if (/^\*\*[^*]+\*\*$/.test(p)) span.append(h("strong", {}, p.slice(2, -2)));
      else if (/^`[^`]+`$/.test(p)) span.append(h("code", {}, p.slice(1, -1)));
      else span.append(p.replace(/\[([^\]]+)\]\([^)]+\)/g, "$1"));
    }
    return span;
  };
  for (const b of parseNotes(md)) {
    if (b.kind === "h") box.append(h("h4", {}, inline(b.text)));
    else if (b.kind === "p") box.append(h("p", {}, inline(b.text)));
    else box.append(h("ul", {}, ...b.items.map((t) => h("li", {}, inline(t)))));
  }
  return box;
}

function pillFor(channel: string | undefined) {
  const p = channelPill(channel);
  return p ? h("span", { class: `pill ${p.cls}` }, p.label) : null;
}

async function whatsNew(lg: LibraryGame, opts: { afterUpdate?: boolean } = {}) {
  let entries: Awaited<ReturnType<typeof api.changelog>>["entries"] = [];
  try {
    // (the newest five only: the full history made the window very long, owner 2026-12-02)
    entries = (await api.changelog(lg.game.id)).entries.slice(0, 5);
  } catch (e) {
    toast(errorMessage(e), "error");
    return;
  }
  const installed = lg.install?.version ?? null;
  const body = h(
    "div",
    { class: "changelog" },
    entries.length === 0
      ? h("p", { class: "muted" }, t("notes.none"))
      : h(
          "div",
          {},
          ...entries.map((en) =>
            h(
              "section",
              { class: `cl-entry ${en.version === installed ? "installed" : ""}` },
              h(
                "div",
                { class: "cl-head" },
                h("strong", {}, en.version),
                pillFor(en.channel),
                en.version === installed ? h("span", { class: "pill installed" }, t("common.installed")) : null,
                h("small", {}, date(en.released_at)),
              ),
              renderNotes(en.notes || t("notes.noneForVersion")),
            ),
          ),
        ),
  );
  // The notes follow the channel the game is on; say which when it isn't Stable.
  const ch = channelPill(currentChannel(lg.branch, lg.branches));
  const on = ch ? ` (${ch.label})` : "";
  modal(opts.afterUpdate ? t("notes.updatedTitle", { title: lg.game.title, on }) : t("notes.title", { title: lg.game.title, on }), h("div", {}, body));
}

// ------------------------------------------------------------------ update prompts

// "Update now / Later" with the notes of every release since the installed
// one (updates.ts). A required update has no Later and says why.
const prompts = new PromptMemo();

type NoteEntry = { version: string; released_at: string; notes: string; channel?: string; mandatory?: boolean; mandatory_reason?: string | null };

function changelogList(entries: NoteEntry[]) {
  return h(
    "div",
    { class: "changelog" },
    ...entries.map((en) =>
      h(
        "section",
        { class: "cl-entry" },
        h(
          "div",
          { class: "cl-head" },
          h("strong", {}, en.version),
          pillFor(en.channel),
          en.mandatory ? h("span", { class: "pill required", title: en.mandatory_reason ?? "" }, t("upd.requiredPill")) : null,
          en.released_at && !Number.isNaN(Date.parse(en.released_at)) ? h("small", {}, date(en.released_at)) : null,
        ),
        renderNotes(en.notes || t("notes.noneForVersion")),
      ),
    ),
  );
}

function updateWindow(o: { id: string; title: string; required: boolean; reason: string | null; intro: string; entries: NoteEntry[]; back?: boolean; onUpdate: () => unknown }): Promise<void> {
  return new Promise((resolve) => {
    const content = h(
      "div",
      { class: "update-prompt" },
      o.required && o.reason ? h("div", { class: "required-banner", "data-id": "required-reason" }, h("span", { class: "ico", html: icons.update }), h("span", {}, o.reason)) : null,
      h("p", { class: "muted" }, o.intro),
      o.entries.length ? changelogList(o.entries) : o.back ? null : h("p", { class: "muted" }, t("upd.noNotes")),
      h(
        "div",
        { class: "modal-actions" },
        o.required ? null : btn("update-later", t("upd.later"), () => close(), { cls: "ghost" }),
        btn("update-now", t(o.back ? "upd.goBack" : "upd.now"), () => { close(); void o.onUpdate(); }, { cls: "primary", icon: icons.update }),
      ),
    );
    const close = modal(o.title, content, { locked: o.required, id: o.id, onClose: resolve });
  });
}

/** Offer a game update. Optional ones show once per version per session unless forced. */
async function gameUpdatePrompt(lg: LibraryGame, opts: { force?: boolean; requiredMessage?: string } = {}) {
  const inst = lg.install;
  const kind = opts.requiredMessage ? "required" : gamePromptKind(inst);
  if (!kind || !inst?.version || !inst.latest_version || lg.job) return;
  if (!opts.force && !prompts.shouldShow(lg.game.id, inst.latest_version, kind === "required")) return;
  if (document.querySelector(`[data-id="game-update-${lg.game.id}"]`)) return;
  let entries: NoteEntry[] = [];
  try {
    entries = entriesBetween((await api.changelog(lg.game.id)).entries, inst.version, inst.latest_version).slice(0, 5);
  } catch {
    /* the window still offers the update */
  }
  const required = kind === "required";
  const back = goesBack(inst.version, inst.latest_version);
  await updateWindow({
    id: `game-update-${lg.game.id}`,
    title: required ? t("upd.gameRequiredTitle", { title: lg.game.title }) : back ? `${lg.game.title}: ${t("act.goBackTo", { version: inst.latest_version })}` : t("upd.gameAvailableTitle", { title: lg.game.title, version: inst.latest_version }),
    required,
    reason: required ? (opts.requiredMessage ?? requiredGameText(lg.game.title, inst)) : null,
    intro: back ? `${t("upd.youHave", { version: inst.version })} ${t("upd.olderSaves", { version: inst.version })}` : `${t("upd.youHave", { version: inst.version })} ${entries.length > 1 ? tn("upd.changedSince", entries.length) : t("upd.whatsNew")} ${t("upd.savesKept")}`,
    entries,
    back,
    onUpdate: () => run(() => api.update(lg.game.id)),
  });
}

function launcherUpdateRequired(): boolean {
  const u = S.launcherUpdate;
  return Boolean(u && (u.mandatory || belowMinimum(S.info?.version ?? "0.0.0", S.info?.min_launcher_version)));
}

async function launcherUpdatePrompt(opts: { force?: boolean } = {}) {
  const u = S.launcherUpdate;
  if (!u || S.launcherUpdating) return;
  const required = launcherUpdateRequired();
  if (!opts.force && !prompts.shouldShow("launcher", u.version, required)) return;
  if (document.querySelector('[data-id="launcher-update-prompt"]')) return;
  await updateWindow({
    id: "launcher-update-prompt",
    title: required ? t("upd.launcherRequiredTitle") : t("upd.launcherAvailableTitle", { version: u.version }),
    required,
    reason: required ? requiredLauncherText(u.version, u.mandatory_reason, belowMinimum(S.info?.version ?? "0.0.0", S.info?.min_launcher_version)) : null,
    intro: t("upd.launcherIntro", { version: S.info?.version ?? t("upd.olderVersion") }),
    entries: [{ version: u.version, released_at: u.date ?? "", notes: u.notes ?? "" }],
    onUpdate: installLauncherUpdate,
  });
}

function handleError(e: unknown) {
  if (errorCode(e) === "signed_out") {
    S.me = null;
    render();
  }
  toast(errorMessage(e), "error");
}

function step(delta: number) {
  if (!S.library.length || S.view !== "library") return;
  const i = Math.max(0, S.library.findIndex((g) => g.game.id === selectedGame()?.game.id));
  const n = (i + delta + S.library.length) % S.library.length;
  S.selected = S.library[n]!.game.id;
  render();
  focusFirst();
}

async function loadLibrary() {
  try {
    const lib = await api.library();
    S.library = libraryShown(lib);
    if (!S.selected || !S.library.some((g) => g.game.id === S.selected)) S.selected = S.library[0]?.game.id ?? null;
    S.offline = null;
    S.lastUpdateCheck = Date.now();
    S.updateNote = null;
    settlePurchases();
  } catch (e) {
    handleError(e);
  }
  render();
  void loadStats();
}

// ------------------------------------------------------------------ modals

// `locked`: a window that must be answered (a required update): no closing by
// clicking outside, Escape or the gamepad's B button.
function modal(title: string, content: HTMLElement, opts: { onClose?: () => void; locked?: boolean; id?: string } = {}) {
  const close = () => {
    backdrop.remove();
    opts.onClose?.();
    render();
    focusFirst();
  };
  const backdrop = h(
    "div",
    { class: "modal-backdrop", onclick: (e: Event) => { if (e.target === backdrop && !opts.locked) close(); } },
    h("div", { class: "modal", role: "dialog", "aria-modal": "true", ...(opts.id ? { "data-id": opts.id } : {}) }, h("h2", {}, title), content),
  );
  if (opts.locked) backdrop.dataset.locked = "1";
  (backdrop as HTMLElement & { close?: () => void }).close = close;
  document.body.append(backdrop);
  setTimeout(() => focusFirst(), 0);
  return close;
}

function closeTopModal(): boolean {
  const all = document.querySelectorAll<HTMLElement & { close?: () => void }>(".modal-backdrop");
  const top = all[all.length - 1];
  if (top?.dataset.locked) return true; // answered with its own buttons only
  if (top?.close) {
    top.close();
    return true;
  }
  return false;
}

async function installDialog(lg: LibraryGame) {
  const g = lg.game;
  let path = await api.suggestInstallDir(g.title);
  const pathInput = h("input", { class: "text", value: path, "data-id": "install-path", spellcheck: "false" }) as HTMLInputElement;
  const space = h("div", { class: "space" });
  const installBtn = btn("do-install", t("common.install"), () => void doInstall(), { cls: "primary" });

  const refreshSpace = async () => {
    path = pathInput.value.trim();
    try {
      const { free_bytes } = await api.diskInfo(path);
      const need = g.install_size ?? 0;
      const ok = free_bytes > need + 1e9;
      space.replaceChildren(
        h("div", {}, h("span", { class: "muted" }, t("inst.downloadSize")), h("strong", {}, fmt.bytes(need))),
        h("div", {}, h("span", { class: "muted" }, t("inst.freeSpace")), h("strong", { class: ok ? "" : "error-text" }, fmt.bytes(free_bytes))),
      );
      (installBtn as HTMLButtonElement).disabled = !ok;
      if (!ok) space.append(h("p", { class: "error-text" }, t("inst.noSpace")));
    } catch (e) {
      space.replaceChildren(h("p", { class: "error-text" }, errorMessage(e)));
    }
  };
  pathInput.addEventListener("change", refreshSpace);

  const doInstall = async () => {
    try {
      await api.install(g.id, pathInput.value.trim());
      close();
      await loadLibrary();
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };

  const content = h(
    "div",
    {},
    h("p", { class: "muted" }, t("inst.choose", { title: g.title })),
    h("label", { class: "field" }, h("span", {}, t("inst.folder")), h("div", { class: "row" }, pathInput, btn("browse", t("inst.browse"), async () => {
      const parent = await api.pickFolder();
      if (parent) {
        pathInput.value = await api.suggestInstallDir(g.title, parent);
        refreshSpace();
      }
    }, { cls: "ghost", icon: icons.folder }))),
    space,
    h("div", { class: "modal-actions" }, btn("cancel", t("common.cancel"), () => close(), { cls: "ghost" }), installBtn),
  );
  const close = modal(t("inst.title", { title: g.title }), content);
  refreshSpace();
}

function redeemDialog() {
  if (document.querySelector(".modal-backdrop")) return;
  const input = h("input", { class: "text key", placeholder: "XXXX-XXXX-XXXX-XXXX", "data-id": "key-input", maxlength: "64", spellcheck: "false", autocomplete: "off" }) as HTMLInputElement;
  const msg = h("p", { class: "muted" }, t("redeem.body"));
  const submit = async () => {
    try {
      const r = await api.redeemKey(input.value);
      close();
      toast(t("redeem.added", { title: r.game_title }));
      S.selected = r.entitlement.game_id;
      S.view = "library";
      await loadLibrary();
    } catch (e) {
      msg.className = "error-text";
      msg.textContent = errorMessage(e);
    }
  };
  input.addEventListener("keydown", (e) => { if (e.key === "Enter") submit(); });
  input.addEventListener("input", () => {
    const raw = input.value.toUpperCase().replace(/[^A-Z0-9]/g, "").slice(0, 16);
    input.value = raw.match(/.{1,4}/g)?.join("-") ?? "";
  });
  const close = modal(
    t("redeem.title"),
    h("div", {}, msg, input, h("div", { class: "modal-actions" }, btn("cancel", t("common.cancel"), () => close(), { cls: "ghost" }), btn("redeem-go", t("redeem.go"), submit, { cls: "primary" }))),
  );
  setTimeout(() => input.focus(), 0);
}

async function confirmUninstall(lg: LibraryGame) {
  const raw = lg.game.save_location ?? null;
  const where = raw ? await api.resolveSaveLocation(raw).catch(() => null) : null;
  const alsoSaves = h("input", { type: "checkbox", "data-id": "delete-saves" }) as HTMLInputElement;
  const close = modal(
    t("un.title", { title: lg.game.title }),
    h(
      "div",
      {},
      h("p", { class: "muted" }, t("un.body", { path: lg.install?.path ?? "" })),
      where
        ? h(
            "div",
            { class: "saves-box" },
            h("p", {}, t("un.savesKept")),
            h("code", { class: "path", "data-id": "save-path" }, where),
            h("label", { class: "confirm-row" }, alsoSaves, h("span", {}, t("un.alsoSaves"))),
          )
        : h("p", { class: "muted small" }, t("un.savesOutside")),
      h(
        "div",
        { class: "modal-actions" },
        btn("cancel", t("un.keep"), () => close(), { cls: "ghost" }),
        btn("confirm-uninstall", t("common.uninstall"), async () => {
          const deleteSaves = alsoSaves.checked;
          close();
          await run(() => api.uninstall(lg.game.id));
          if (deleteSaves) {
            try {
              const gone = await api.deleteGameSaves(lg.game.id);
              toast(t("un.savesDeleted", { path: gone }));
            } catch (e) {
              toast(errorMessage(e), "error");
            }
          }
        }, { cls: "danger" }),
      ),
    ),
  );
}

// ------------------------------------------------------------------ settings

function settingsView() {
  const s = S.settings;
  if (!s) return h("div", { class: "empty" }, h("div", { class: "spinner" }));
  const save = async (patch: Partial<Settings>) => {
    const next = { ...s, ...patch };
    try {
      await api.setSettings(next);
      S.settings = next;
      render();
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };
  const par = h("input", { type: "range", min: "1", max: "32", step: "1", value: String(s.parallel_downloads), "data-id": "parallel" }) as HTMLInputElement;
  const parVal = h("strong", {}, String(s.parallel_downloads));
  par.addEventListener("input", () => (parVal.textContent = par.value));
  par.addEventListener("change", () => save({ parallel_downloads: +par.value }));
  const auto = h("input", { type: "checkbox", "data-id": "auto-update", checked: s.auto_update_launcher }) as HTMLInputElement;
  auto.addEventListener("change", () => save({ auto_update_launcher: auto.checked }));
  const autoGames = h("input", { type: "checkbox", "data-id": "auto-update-games", checked: s.auto_update_games }) as HTMLInputElement;
  autoGames.addEventListener("change", () => save({ auto_update_games: autoGames.checked }));
  const hw = h("input", { type: "checkbox", "data-id": "share-hw", checked: s.share_hardware_info }) as HTMLInputElement;
  hw.addEventListener("change", () => save({ share_hardware_info: hw.checked }));
  const crashes = h("input", { type: "checkbox", "data-id": "offer-crash", checked: s.offer_crash_reports }) as HTMLInputElement;
  crashes.addEventListener("change", () => save({ offer_crash_reports: crashes.checked }));

  return h(
    "div",
    { class: "settings" },
    h("h1", {}, t("set.title")),
    h(
      "section",
      { class: "card", "data-id": "settings-language" },
      h("h3", {}, t("lang.setting")),
      h(
        "div",
        { class: "setting" },
        h("div", {}, h("strong", {}, t("lang.setting")), h("small", { class: "wrap" }, t("lang.settingBody"))),
        languageSelect("language"),
      ),
    ),
    h(
      "section",
      { class: "card" },
      h("h3", {}, t("set.downloads")),
      h(
        "div",
        { class: "setting" },
        h("div", {}, h("strong", {}, t("set.libraryFolder")), h("small", {}, s.library_dir)),
        btn("change-lib", t("set.change"), async () => {
          const p = await api.pickFolder();
          if (p) save({ library_dir: p });
        }, { cls: "ghost", icon: icons.folder }),
      ),
      h("div", { class: "setting" }, h("div", {}, h("strong", {}, t("set.parallel")), h("small", {}, t("set.parallelBody"))), h("div", { class: "range" }, par, parVal)),
    ),
    h(
      "section",
      { class: "card" },
      h("h3", {}, t("set.launcher")),
      h("label", { class: "setting" }, h("div", {}, h("strong", {}, t("set.autoLauncher")), h("small", {}, t("set.autoLauncherBody"))), auto),
      h("label", { class: "setting" }, h("div", {}, h("strong", {}, t("set.autoGames")), h("small", {}, t("set.autoGamesBody"))), autoGames),
      h(
        "div",
        { class: "setting" },
        h("div", {}, h("strong", {}, t("set.version", { version: S.info?.version ?? "" })), h("small", {}, S.info?.dev_mode ? t("set.devBuild", { api: S.info.api_base }) : t("set.releaseBuild"))),
        btn("check-update", t("set.checkUpdates"), checkLauncherUpdate, { cls: "ghost", icon: icons.update }),
      ),
      S.info?.support_url ? h("div", { class: "setting" }, h("div", {}, h("strong", {}, t("set.help")), h("small", {}, t("set.helpBody"))), btn("support", t("set.openSupport"), () => void openSite(S.info?.support_url, t("what.supportPage")), { cls: "ghost", icon: icons.external })) : null,
    ),
    h(
      "section",
      { class: "card" },
      h("h3", {}, t("set.privacy")),
      h(
        "label",
        { class: "setting" },
        h(
          "div",
          {},
          h("strong", {}, t("set.shareHw")),
          h("small", { class: "wrap" }, t("set.shareHwBody")),
        ),
        hw,
      ),
      h("div", { class: "setting" }, h("div", {}, h("strong", {}, t("set.whatIsSent")), h("small", {}, t("set.whatIsSentBody"))), btn("show-hw", t("common.show"), showHardware, { cls: "ghost" })),
      h(
        "label",
        { class: "setting" },
        h(
          "div",
          {},
          h("strong", {}, t("set.crash")),
          h("small", { class: "wrap" }, t("set.crashBody")),
        ),
        crashes,
      ),
      h("p", { class: "privacy-note" }, t("set.privacyNote")),
    ),
  );
}

async function showHardware() {
  try {
    const report = await api.hardwareReport();
    modal(
      t("hw.title"),
      h(
        "div",
        {},
        h("p", { class: "muted" }, S.settings?.share_hardware_info ? t("hw.sent") : t("hw.off")),
        h("pre", { class: "json" }, JSON.stringify(report, null, 2)),
        h("div", { class: "modal-actions" }, btn("close-hw", t("common.close"), () => void closeTopModal(), { cls: "primary" })),
      ),
    );
  } catch (e) {
    toast(errorMessage(e), "error");
  }
}

// ------------------------------------------------------------------ crash reports

const crashQueue: CrashCandidate[] = [];

function queueCrash(c: CrashCandidate) {
  if (crashQueue.some((x) => x.id === c.id)) return;
  crashQueue.push(c);
  if (crashQueue.length === 1) crashDialog(c);
}

function nextCrash() {
  crashQueue.shift();
  if (crashQueue[0]) setTimeout(() => crashDialog(crashQueue[0]!), 300);
}

function crashDialog(c: CrashCandidate) {
  const title = S.library.find((g) => g.game.id === c.game_id)?.game.title ?? c.game_title;
  const comment = h("textarea", { class: "text comment", rows: "3", maxlength: "2000", placeholder: t("crash.comment"), "data-id": "crash-comment" }) as HTMLTextAreaElement;
  let done = false;
  const sendBtn = btn("crash-send", t("crash.send"), () => void send(), { cls: "primary" }) as HTMLButtonElement;
  const send = async () => {
    sendBtn.disabled = true;
    sendBtn.textContent = t("crash.sending");
    try {
      await api.sendCrashReport(c.id, comment.value);
      done = true;
      close();
      toast(t("crash.sent"));
    } catch (e) {
      sendBtn.disabled = false;
      sendBtn.textContent = t("crash.send");
      toast(errorMessage(e), "error");
    }
  };
  const what = c.files.length
    ? c.files.map((f) => h("li", {}, t("crash.file", { name: f.name, size: fmt.bytes(f.size) })))
    : [h("li", {}, c.exit_code != null ? t("crash.exitCode", { code: String(c.exit_code) }) : t("crash.noFiles"))];
  const close = modal(
    reportTitle(title, c),
    h(
      "div",
      {},
      h("p", { class: "muted" }, c.error ? `"${c.error}"` : c.launch_failed ? t("crash.notStarted") : t("crash.closed")),
      h("p", {}, t("crash.ask")),
      h("p", { class: "small muted" }, t("crash.contains")),
      h(
        "ul",
        { class: "crash-files" },
        ...what,
        S.settings?.share_hardware_info ? h("li", {}, t("crash.hardware")) : null,
        h("li", {}, `${title} ${c.game_version}`),
      ),
      comment,
      h("div", { class: "modal-actions" }, btn("crash-skip", t("crash.dontSend"), () => close(), { cls: "ghost" }), sendBtn),
    ),
    {
      onClose: () => {
        if (!done) api.dismissCrash(c.id).catch(() => undefined);
        nextCrash();
      },
    },
  );
}

onGameCrashed(queueCrash);
// A game exited (or a heartbeat landed): show the new hours played.
onPlaytimeUpdated(() => {
  refreshSoon(0);
  // (a game exited: the player may have changed the language in it)
  void loadLanguage();
});

async function checkLauncherUpdate(manual = true) {
  try {
    const u = await api.checkLauncherUpdate();
    S.launcherUpdate = u;
    render();
    if (u) void launcherUpdatePrompt({ force: manual });
    else if (manual) toast(t("upd.upToDate"));
  } catch (e) {
    if (manual) toast(t("upd.checkFailed", { error: errorMessage(e) }), "error");
  }
}

async function installLauncherUpdate() {
  S.launcherUpdating = { downloaded: 0, total: null };
  render();
  try {
    await api.installLauncherUpdate(); // restarts the app on success
  } catch (e) {
    S.launcherUpdating = null;
    toast(errorMessage(e), "error");
    render();
  }
}

// ------------------------------------------------------------------ requirements

// What a game needs on this PC (src-tauri/src/prereqs.rs). Shown on the first
// start and before a launch whenever something is missing. Nothing is
// installed until the player clicks "Install the missing components".
const REQ_SEEN_KEY = "zirtola.requirementsSeen";

function requirementsSeen(): boolean {
  try {
    return localStorage.getItem(REQ_SEEN_KEY) === "1";
  } catch {
    return true;
  }
}

function markRequirementsSeen() {
  try {
    localStorage.setItem(REQ_SEEN_KEY, "1");
  } catch {
    /* fine */
  }
}

async function refreshPrereqs(gameId: string | null): Promise<PrereqItem[] | null> {
  const lg = gameId ? S.library.find((g) => g.game.id === gameId) : null;
  const need = lg && !lg.install ? lg.game.install_size ?? null : null;
  try {
    S.prereqs = await api.prereqsCheck(gameId, need);
  } catch (e) {
    toast(t("reqs.checkFailed", { error: errorMessage(e) }), "error");
  }
  return S.prereqs;
}

function openRequirements(gameId: string | null, thenPlay = false) {
  S.req = { game: gameId, thenPlay, installing: false, progress: new Map(), errors: new Map(), checking: true };
  S.view = "requirements";
  render();
  void refreshPrereqs(gameId).then(() => {
    if (S.req) S.req.checking = false;
    render();
    focusFirst();
  });
}

function closeRequirements() {
  markRequirementsSeen();
  S.req = null;
  S.view = "library";
  render();
  focusFirst();
}

async function installMissing(ids: string[]) {
  if (!S.req || !ids.length) return;
  S.req.installing = true;
  for (const id of ids) {
    S.req.errors.delete(id);
    S.req.progress.delete(id);
  }
  render();
  try {
    await api.prereqsInstall(ids, S.req.game);
  } catch {
    /* the failing item's row shows the error (prereq-progress "error") */
  }
  if (!S.req) return;
  S.req.installing = false;
  S.req.checking = true;
  render();
  await refreshPrereqs(S.req.game);
  if (S.req) S.req.checking = false;
  render();
  focusFirst();
}

function requirementsView() {
  const r = S.req;
  const game = r?.game ? S.library.find((g) => g.game.id === r.game)?.game ?? null : null;
  const items = S.prereqs ?? [];
  const missing = installable(items);
  const blockers = blocking(items);
  const advisory = blockers.filter((i) => !i.fixable);
  const title = game ? t("reqs.gameTitle", { title: game.title }) : t("reqs.title");

  const row = (i: PrereqItem) => {
    const ok = i.status === "ok";
    const p = r?.progress.get(i.id);
    const err = r?.errors.get(i.id);
    const pct = p && p.total ? Math.min(100, (p.done / p.total) * 100) : p?.phase === "install" || p?.phase === "verify" ? 100 : 0;
    const tx = itemText(i);
    return h(
      "div",
      { class: `req-row ${ok ? "ok" : "bad"}`, "data-req": i.id },
      h("span", { class: "req-mark", "aria-label": ok ? t("reqs.installed") : t("reqs.missing"), html: ok ? icons.check : icons.cross }),
      h(
        "div",
        { class: "req-text" },
        h("strong", {}, tx.name),
        h("small", {}, tx.description),
        h("span", { class: "req-found" }, tx.found),
        !ok && tx.advice
          ? h(
              "p",
              { class: "req-advice" },
              tx.advice,
              " ",
              i.advice_url ? h("a", { href: "#", "data-id": `advice-${i.id}`, onclick: (e: Event) => { e.preventDefault(); void openSite(i.advice_url, t("what.helpPage")); } }, i.id === "gpu" ? t("reqs.drivers") : t("reqs.howTo")) : null,
            )
          : null,
        p && !err && p.phase !== "done"
          ? h(
              "div",
              { class: "req-progress" },
              h("div", { class: "bar" }, h("div", { class: `fill ${p.phase === "install" ? "pulse" : ""}`, style: `width:${pct}%` })),
              h("small", {}, `${p.message ? fmt.msgText(p.message_msg, p.message) : p.phase}${p.total && p.phase === "download" ? ` · ${t("job.of", { done: fmt.bytes(p.done), total: fmt.bytes(p.total) })}` : ""}`),
            )
          : null,
        err
          ? h(
              "div",
              { class: "req-error" },
              h("p", { class: "error-text" }, err),
              h(
                "div",
                { class: "req-error-actions" },
                btn(`retry-${i.id}`, t("common.retry"), () => void installMissing([i.id]), { cls: "primary", disabled: r?.installing }),
                i.manual_url ? btn(`manual-${i.id}`, t("reqs.manual"), () => void openSite(i.manual_url, t("what.msDownload")), { cls: "ghost", icon: icons.external }) : null,
              ),
            )
          : null,
      ),
    );
  };

  const busy = r?.installing || r?.checking;
  let footer: HTMLElement | null = null;
  if (!busy && missing.length && !missing.some((i) => r?.errors.has(i.id))) {
    footer = h(
      "div",
      { class: "req-ask", "data-id": "req-ask" },
      h("strong", {}, t("reqs.ask")),
      h("p", { class: "muted" }, t("reqs.willInstall")),
      h("ul", {}, ...missing.map((i) => h("li", {}, installLine(i)))),
      h("p", { class: "muted small" }, t("reqs.fromMicrosoft")),
      h(
        "div",
        { class: "modal-actions" },
        btn("req-cancel", t("common.cancel"), closeRequirements, { cls: "ghost" }),
        btn("req-install", t("reqs.installButton"), () => void installMissing(missing.map((i) => i.id)), { cls: "primary" }),
      ),
    );
  } else if (!busy && !blockers.length && items.length) {
    footer = h(
      "div",
      { class: "req-done" },
      h("p", {}, h("span", { class: "ok-text" }, t("reqs.allSet")), ` ${t("reqs.allSetBody")}`),
      r?.thenPlay && game
        ? btn("req-play", t("reqs.playGame", { title: game.title }), () => { closeRequirements(); void launch(game); }, { cls: "primary big play", icon: icons.play })
        : btn("req-continue", t("common.continue"), closeRequirements, { cls: "primary" }),
    );
  } else if (!busy && advisory.length) {
    footer = h(
      "div",
      { class: "req-done" },
      h("p", { class: "muted" }, t("reqs.advisory")),
      h("div", { class: "modal-actions" }, btn("req-back", t("reqs.back"), closeRequirements, { cls: "ghost" }), btn("req-recheck", t("reqs.checkAgain"), () => openRequirements(r?.game ?? null, r?.thenPlay ?? false), { cls: "primary" })),
    );
  }

  return h(
    "div",
    { class: "settings requirements" },
    h("h1", {}, title),
    h("p", { class: "muted" }, t("reqs.intro")),
    r?.checking && !items.length ? h("div", { class: "waiting" }, h("div", { class: "spinner small" }), h("span", {}, t("reqs.checking"))) : null,
    h("div", { class: "req-list" }, ...items.map(row)),
    r?.checking && items.length ? h("p", { class: "muted small" }, t("reqs.checkingAgain")) : null,
    footer,
  );
}

// ------------------------------------------------------------------ friends & multiplayer invites

const SOCIAL_POLL_MS = 15_000;
const PRESENCE_EVERY_MS = 30_000;
let lastPresence = 0;

function gameTitle(id: string): string | undefined {
  return S.catalog.find((g) => g.id === id)?.title ?? S.library.find((g) => g.game.id === id)?.game.title;
}

// The game to invite friends to: the selected one if it has multiplayer and is owned, else the first owned one that has.
function inviteGame(): string | null {
  const owned = (id: string | null) => !!id && S.library.some((g) => g.game.id === id && g.owned);
  if (S.selected && MULTIPLAYER_GAMES.includes(S.selected) && owned(S.selected)) return S.selected;
  return MULTIPLAYER_GAMES.find((id) => owned(id)) ?? null;
}

async function loadFriends() {
  if (!S.me) return;
  try {
    S.friends = await api.socialFriends(inviteGame());
    S.friendsError = null;
  } catch (e) {
    S.friendsError = errorMessage(e);
  }
  if (S.view === "friends") render();
}

// Every 15 s while signed in: invites and requests (a toast for each new invite), the heartbeat every 30 s, and the
// friends list while it's open. The launcher stays running hidden while a game plays, so invites still arrive; the
// game shows its own toast then, so the launcher only flashes its taskbar button.
async function socialTick() {
  if (!S.me) return;
  try {
    if (Date.now() - lastPresence >= PRESENCE_EVERY_MS) {
      lastPresence = Date.now();
      await api.socialPresence(true);
    }
    const box = await api.socialInbox();
    const fresh = newIncoming(S.invitesSeen, box);
    const before = badgeCount(S.inbox);
    S.inbox = box;
    for (const i of box.incoming) S.invitesSeen.add(i.id);
    for (const i of fresh) announceInvite(i);
    if (S.view === "friends") await loadFriends();
    else if (badgeCount(box) !== before) render();
  } catch {
    /* offline or signed out: the next tick tries again */
  }
}
setInterval(() => void socialTick(), SOCIAL_POLL_MS);

function announceInvite(i: GameInvite) {
  const title = gameTitle(i.game_id) ?? t("fr.aGame");
  toast(t("fr.invitedToast", { name: i.from.display_name, title }));
  void getCurrentWindow().requestUserAttention(2).catch(() => undefined); // (2 = informational: flashes the taskbar)
  if (!document.querySelector(".modal-backdrop")) inviteDialog(i);
}

function inviteDialog(i: GameInvite) {
  const title = gameTitle(i.game_id) ?? i.game_id;
  const close = modal(
    t("fr.invitedTitle", { name: i.from.display_name }),
    h(
      "div",
      { "data-id": `invite-${i.id}` },
      h("p", {}, h("strong", {}, title), i.site_name ? ` · ${i.site_name}` : ""),
      h("p", { class: "muted" }, `${hostLine(i)}. ${i.you_host ? t("fr.hostStarts") : t("fr.joinStarts")}`),
      h(
        "div",
        { class: "modal-actions" },
        btn("invite-decline", t("common.decline"), () => {
          close();
          void answerInvite(i, "decline");
        }, { cls: "ghost" }),
        btn("invite-accept", i.you_host ? t("fr.acceptHost") : t("fr.acceptJoin"), () => {
          close();
          void acceptInvite(i);
        }, { cls: "primary", icon: icons.play }),
      ),
    ),
  );
}

async function answerInvite(i: GameInvite, action: "decline" | "cancel") {
  try {
    await api.socialInviteAction(i.id, action);
  } catch (e) {
    handleError(e);
  }
  void socialTick();
}

// Accept, then start the game with the invite (it shows "joining" and connects once the host's session is open).
async function acceptInvite(i: GameInvite) {
  const lg = S.library.find((g) => g.game.id === i.game_id);
  if (!lg?.owned) return toast(t("fr.dontOwn", { title: gameTitle(i.game_id) ?? t("fr.thisGame") }), "error");
  if (!lg.install?.version) {
    S.selected = i.game_id;
    S.view = "library";
    render();
    return toast(t("fr.installFirst", { title: lg.game.title }), "error");
  }
  if (lg.install.update_required || lg.job) {
    S.selected = i.game_id;
    S.view = "library";
    render();
    return toast(t("fr.updateFirst", { title: lg.game.title }), "error");
  }
  try {
    const r = await api.socialInviteAction(i.id, "accept");
    await api.launch(lg.game.id, lg.game.title, { invite_id: i.id, ticket: r.invite.join_ticket ?? null });
    toast(i.you_host ? t("fr.startingHost", { title: lg.game.title }) : t("fr.startingJoin", { title: lg.game.title, name: i.from.display_name }));
  } catch (e) {
    if (errorCode(e) === "device_conflict") deviceConflictDialog(lg.game, e as CmdError);
    else handleError(e);
  }
  void socialTick();
}

async function joinFromLink(inviteId: string) {
  if (!S.me) return toast(t("fr.signInFirst"), "error");
  await socialTick();
  const i = S.inbox?.incoming.find((x) => x.id === inviteId);
  if (!i) return toast(t("fr.inviteGone"), "error");
  S.view = "friends";
  render();
  await acceptInvite(i);
}

async function inviteFriend(f: Friend) {
  const game = inviteGame();
  if (!game) return toast(t("fr.needGame"), "error");
  try {
    const r = await api.socialInvite(f.id, game);
    const lg = S.library.find((g) => g.game.id === game);
    if (r.invite.you_host && lg?.install?.version) {
      toast(t("fr.sentYouHost", { title: lg.game.title }));
      await api.launch(lg.game.id, lg.game.title, { invite_id: r.invite.id, ticket: null });
    } else if (r.invite.you_host) {
      toast(t("fr.sentInstall", { title: lg?.game.title ?? t("fr.theGame") }));
    } else {
      toast(t("fr.sentTheyHost", { name: f.display_name }));
    }
  } catch (e) {
    handleError(e);
  }
  void socialTick();
}

function friendsView() {
  if (!S.friends && !S.friendsError) {
    void loadFriends();
    return h("div", { class: "empty" }, h("div", { class: "spinner" }));
  }
  const game = inviteGame();
  const input = h("input", { class: "text", placeholder: t("fr.username"), "data-id": "friend-name", maxlength: "64", spellcheck: "false", autocomplete: "off", value: S.friendName }) as HTMLInputElement;
  input.addEventListener("input", () => (S.friendName = input.value));
  const add = async () => {
    const name = S.friendName.trim();
    if (!name) return;
    try {
      const r = await api.socialFriendRequest(name);
      toast(r.state === "friends" ? t("fr.nowFriends", { name }) : t("fr.requestSent", { name }));
      S.friendName = draftAfterSend(S.friendName, name);
      if (S.view === "friends") render();
      await loadFriends();
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };
  input.addEventListener("keydown", (e) => { if (e.key === "Enter") void add(); });
  const fl = S.friends;
  const inv = S.inbox;
  const invites = [...(inv?.incoming ?? []), ...(inv?.outgoing ?? [])];
  return h(
    "div",
    { class: "friends" },
    h("h1", {}, t("fr.title")),
    h("p", { class: "muted" }, game ? t("fr.introGame", { title: gameTitle(game) ?? game }) : t("fr.introNoGame")),
    S.friendsError ? h("p", { class: "error-text" }, S.friendsError) : null,
    h("div", { class: "friend-add" }, input, btn("friend-add", t("fr.add"), () => void add(), { cls: "secondary" })),
    invites.length
      ? h(
          "section",
          {},
          h("h2", {}, t("fr.invites")),
          ...invites.map((i) =>
            h(
              "div",
              { class: "friend-row invite" },
              h("div", { class: "friend-main" }, h("strong", {}, i.direction === "incoming" ? t("fr.invitedYou", { name: i.from.display_name }) : t("fr.youInvited", { name: i.to.display_name })), h("small", {}, `${gameTitle(i.game_id) ?? i.game_id} · ${hostLine(i)}${i.status === "accepted" ? ` · ${t("fr.accepted")}` : ""}`)),
              i.direction === "incoming" && i.status === "pending" ? btn(`inv-accept-${i.id}`, i.you_host ? t("fr.acceptHost") : t("fr.acceptJoin"), () => void acceptInvite(i), { cls: "primary" }) : null,
              i.direction === "incoming" && i.status === "accepted" && !i.you_host ? btn(`inv-join-${i.id}`, t("fr.joinAgain"), () => void acceptInvite(i), { cls: "secondary" }) : null,
              btn(`inv-x-${i.id}`, i.direction === "incoming" && i.status === "pending" ? t("common.decline") : i.status === "accepted" ? t("fr.leave") : t("common.cancel"), () => void answerInvite(i, i.direction === "incoming" && i.status === "pending" ? "decline" : "cancel"), { cls: "ghost" }),
            ),
          ),
        )
      : null,
    fl?.incoming.length
      ? h(
          "section",
          {},
          h("h2", {}, t("fr.requests")),
          ...fl.incoming.map((r) =>
            h(
              "div",
              { class: "friend-row" },
              h("div", { class: "avatar" }, fmt.initials(r.user.display_name)),
              h("div", { class: "friend-main" }, h("strong", {}, r.user.display_name), h("small", {}, `@${r.user.username}`)),
              btn(`req-accept-${r.id}`, t("common.accept"), async () => { await api.socialFriendRequestAction(r.id, "accept").catch(handleError); await loadFriends(); void socialTick(); }, { cls: "primary" }),
              btn(`req-decline-${r.id}`, t("common.decline"), async () => { await api.socialFriendRequestAction(r.id, "decline").catch(handleError); await loadFriends(); void socialTick(); }, { cls: "ghost" }),
            ),
          ),
        )
      : null,
    h(
      "section",
      {},
      h("h2", {}, fl ? t("fr.online", { n: fl.friends.filter((f) => f.presence.status !== "offline").length }) : t("fr.title")),
      fl && fl.friends.length
        ? h(
            "div",
            {},
            ...fl.friends.map((f) =>
              h(
                "div",
                { class: `friend-row ${f.presence.status}` },
                h("div", { class: "avatar" }, fmt.initials(f.display_name), h("span", { class: `presence-dot ${f.presence.status}`, title: statusLabel(f.presence.status) })),
                h("div", { class: "friend-main" }, h("strong", {}, f.display_name), h("small", {}, statusText(f, gameTitle))),
                game
                  ? btn(`invite-${f.id}`, t("fr.invite"), () => void inviteFriend(f), {
                      cls: f.presence.status === "offline" ? "ghost" : "secondary",
                      icon: icons.play,
                      disabled: !f.can_invite,
                      title: f.can_invite ? undefined : t("fr.cantInvite", { name: f.display_name, title: gameTitle(game) ?? game }),
                    })
                  : null,
              ),
            ),
          )
        : h("p", { class: "muted" }, t("fr.none")),
      fl?.outgoing.length ? h("p", { class: "muted" }, t("fr.waitingFor", { names: fl.outgoing.map((r) => r.user.display_name).join(", ") })) : null,
    ),
  );
}

// ------------------------------------------------------------------ language

// One choice for the launcher and the game, kept in %LOCALAPPDATA%\Zirtola\settings\language.json (language.rs,
// docs/localization.md). Changing it here takes effect at once and the next game start gets -culture=<code>.

let resolveLanguageChosen: () => void = () => {};
const languageChosen = new Promise<void>((r) => (resolveLanguageChosen = r));

function applyLocale(l: Locale) {
  setLocale(l);
  document.documentElement.lang = l;
}

/** Read the shared file and follow it. Null when there is no choice yet (or it can't be read). */
async function loadLanguage(): Promise<Locale | null> {
  let l: Locale | null = null;
  try {
    l = normalizeLocale((await api.getLanguage())?.locale);
  } catch {
    /* no file, or the Rust side couldn't read it: no choice */
  }
  if (l && l !== getLocale()) {
    applyLocale(l);
    panel?.redraw();
    if (S.booted) render();
  }
  return l;
}

/** Save a choice the player made, then show everything in it. */
async function chooseLanguage(l: Locale): Promise<boolean> {
  try {
    await api.setLanguage(l);
  } catch (e) {
    toast(t("lang.saveFailed", { error: errorMessage(e) }), "error");
    return false;
  }
  applyLocale(l);
  panel?.redraw();
  render();
  return true;
}

function langOption(id: string, l: (typeof LOCALES)[number], on: boolean, onPick: () => void, onFocus?: () => void) {
  const b = h(
    "button",
    { class: `lang-option ${on ? "on" : ""}`, type: "button", "data-id": id, lang: l.code, role: "radio", "aria-checked": on ? "true" : "false", onclick: onPick },
    h("span", { class: "lang-name" }, l.name),
    h("span", { class: "ico lang-tick", html: icons.check }),
  );
  if (onFocus) b.addEventListener("focus", onFocus);
  return b;
}

// The first start: every language in its own name, the text above them in the highlighted one.
function languageScreen(p: LangPick) {
  const L = p.highlighted;
  const title = h("h1", { "data-lp": "title", lang: L }, tIn(L, "lang.title"));
  const body = h("p", { class: "muted", "data-lp": "body", lang: L }, tIn(L, "lang.body"));
  const acct = p.fromAccount ? h("p", { class: "muted small", "data-lp": "account", lang: L }, tIn(L, "lang.fromAccount")) : null;
  const go = btn("lang-continue", tIn(L, "common.continue"), () => void confirm(), { cls: "primary big", disabled: p.saving });
  go.setAttribute("lang", L);
  const preview = (l: Locale) => {
    if (!S.langPick || S.langPick.highlighted === l) return;
    S.langPick.highlighted = l;
    // in place (no re-render), so focus and the pad's repeat aren't disturbed
    for (const [el, key] of [[title, "lang.title"], [body, "lang.body"], [acct, "lang.fromAccount"]] as const) {
      if (el) {
        el.textContent = tIn(l, key);
        el.setAttribute("lang", l);
      }
    }
    go.querySelector("span:last-child")!.textContent = tIn(l, "common.continue");
    go.setAttribute("lang", l);
    app.querySelectorAll<HTMLElement>(".lang-option").forEach((b) => {
      const on = b.getAttribute("lang") === l;
      b.classList.toggle("on", on);
      b.setAttribute("aria-checked", on ? "true" : "false");
    });
  };
  const confirm = async () => {
    if (!S.langPick || S.langPick.saving) return;
    S.langPick.saving = true;
    const l = S.langPick.highlighted;
    if (await chooseLanguage(l)) {
      S.langPick = null;
      resolveLanguageChosen();
    } else if (S.langPick) {
      S.langPick.saving = false;
    }
  };
  return h(
    "main",
    { class: "langpick", "data-id": "language-screen" },
    h(
      "section",
      { class: "langpick-card" },
      h("div", { class: "signin-logo", html: icons.globe }),
      title,
      body,
      acct,
      h(
        "div",
        { class: "lang-grid", role: "radiogroup" },
        ...LOCALES.map((l) => langOption(`lang-${l.code}`, l, l.code === L, () => { preview(l.code); void confirm(); }, () => preview(l.code))),
      ),
      go,
    ),
  );
}

function focusLanguage() {
  const want = S.langPick ? `lang-${S.langPick.highlighted}` : undefined;
  setTimeout(() => focusFirst(want), 0);
}

// Settings and the sign-in screen: the current language; it opens the list.
function languageSelect(id: string) {
  const cur = LOCALES.find((l) => l.code === getLocale())!;
  return btn(id, cur.name, () => languageDialog(), { cls: "ghost lang-current", icon: icons.globe, title: t("lang.setting") });
}

function languageDialog() {
  if (document.querySelector(".modal-backdrop")) return;
  const now = getLocale();
  const close = modal(
    t("lang.setting"),
    h(
      "div",
      { "data-id": "language-dialog" },
      h("p", { class: "muted" }, t("lang.settingBody")),
      h(
        "div",
        { class: "lang-grid", role: "radiogroup" },
        ...LOCALES.map((l) =>
          langOption(`langdlg-${l.code}`, l, l.code === now, async () => {
            close();
            if (l.code !== now && (await chooseLanguage(l.code)) && S.view === "settings") focusFirst("language");
          }),
        ),
      ),
      h("div", { class: "modal-actions" }, btn("lang-close", t("common.close"), () => close(), { cls: "ghost" })),
    ),
  );
  setTimeout(() => focusFirst(`langdlg-${now}`), 0);
}

// ------------------------------------------------------------------ toasts

function toast(text: string, kind: "info" | "error" = "info") {
  let box = document.querySelector(".toasts");
  if (!box) {
    box = h("div", { class: "toasts", "aria-live": "polite" });
    document.body.append(box);
  }
  const t = h("div", { class: `toast ${kind}` }, text);
  box.append(t);
  setTimeout(() => t.classList.add("out"), kind === "error" ? 7000 : 4000);
  setTimeout(() => t.remove(), kind === "error" ? 7400 : 4400);
}

// ------------------------------------------------------------------ events & boot

onNavAction((a) => {
  if (S.langPick) {
    // the language screen takes no shortcuts (it has nothing behind it to go back to)
    return;
  }
  if (a === "back") {
    if (closeTopModal()) return;
    if (S.view === "requirements") {
      if (!S.req?.installing) closeRequirements();
      return;
    }
    if (S.view !== "library") {
      S.view = "library";
      render();
      focusFirst();
    }
  } else if (document.querySelector(".modal-backdrop") || !S.me) {
    return;
  } else if (a === "prevGame") step(-1);
  else if (a === "nextGame") step(1);
  else if (a === "primary") primaryAction();
  else if (a === "redeem") redeemDialog();
  else if (a === "settings") {
    S.view = S.view === "settings" ? "library" : "settings";
    render();
    focusFirst();
  }
});

onGamepadActive((v) => {
  S.gamepad = v;
  render();
});

onJobProgress((p) => {
  const had = S.progress.has(p.game_id);
  S.progress.set(p.game_id, p);
  if (!had || !updateProgressDom(p)) render();
});

onJobFinished(async (f) => {
  S.progress.delete(f.game_id);
  const ended = S.library.find((g) => g.game.id === f.game_id);
  // (known here already: the library is asked for again below, and with no connection that brings nothing. The game then
  // stood at "Preparing…" with no button to go on until the launcher was restarted.)
  if (ended) ended.job = null;
  const title = ended?.game.title ?? f.game_id;
  if (f.ok) {
    const verified = f.message ? fmt.msgText(f.msg, f.message) : t("done.verified", { title });
    const done = { install: t("done.installed", { title }), update: t("done.updated", { title }), verify: verified, uninstall: t("done.uninstalled", { title }) }[f.kind];
    toast(done);
    if (f.kind === "update") {
      // Offer the release notes right after an update.
      await loadLibrary();
      const lg = S.library.find((g) => g.game.id === f.game_id);
      if (lg) void whatsNew(lg, { afterUpdate: true });
      return;
    }
  } else if (f.paused) {
    toast(f.kind === "verify" ? t("done.verifyCancelled") : t("done.paused", { title }));
  } else {
    if (f.code === "signed_out") S.me = null;
    toast(t("done.failed", { title, message: f.message ? fmt.msgText(f.msg, f.message) : t("common.failed") }), "error");
  }
  if (S.me) await loadLibrary();
  else render();
});

onPrereqProgress((p) => {
  if (!S.req) return;
  S.req.progress.set(p.id, p);
  if (p.phase === "error") S.req.errors.set(p.id, p.message ? fmt.msgText(p.message_msg, p.message) : t("reqs.installFailed"));
  render();
});

onLauncherUpdateProgress((p) => {
  S.launcherUpdating = p;
  render();
});

async function boot() {
  S.booted = false;
  render();
  // The shared language file first (docs/localization.md), so everything after is in the player's language.
  const choice = await loadLanguage();
  try {
    S.info = await api.appInfo();
  } catch (e) {
    S.offline = errorMessage(e);
  }
  try {
    S.settings = await api.getSettings();
  } catch {
    /* defaults on the Rust side */
  }
  try {
    S.catalog = (await api.library()).map((g) => g.game);
  } catch {
    S.catalog = [];
  }
  try {
    S.me = await api.restoreSession();
    S.offline = null;
  } catch (e) {
    S.offline = t("signin.offline", { error: errorMessage(e) });
  }
  // No choice yet: the language screen before anything else (the account's language preselected when it has one).
  if (!choice) {
    const fromAccount = normalizeLocale(S.me?.locale);
    S.langPick = { highlighted: fromAccount ?? DEFAULT_LOCALE, fromAccount: Boolean(fromAccount), saving: false };
    applyLocale(S.langPick.highlighted);
    S.booted = true;
    render();
    focusLanguage();
    await languageChosen;
  }
  S.booted = true;
  await startupUpdateChecks();
  await refreshPrereqs(selectedGame()?.owned ? S.selected : null);
  if (!requirementsSeen()) openRequirements(selectedGame()?.owned ? S.selected : null);
  render();
  focusFirst();
  if (S.pending.size) schedulePurchasePoll();
  if (S.me) api.pendingCrashes().then((list) => list.forEach(queueCrash)).catch(() => undefined);
  if (S.me) void socialTick();
  const link = await api.startupDeepLink().catch(() => null);
  if (link) handleDeepLink(link);
}

// Every start: the launcher's own update and every owned game's update, in
// parallel, before the library is shown as current. Offline never blocks.
async function startupUpdateChecks() {
  S.checkingUpdates = true;
  render();
  const res = await runStartupChecks({
    currentVersion: S.info?.version ?? "0.0.0",
    minLauncherVersion: S.info?.min_launcher_version ?? null,
    autoUpdateLauncher: S.settings?.auto_update_launcher ?? false,
    autoUpdateGames: S.settings?.auto_update_games ?? false,
    signedIn: Boolean(S.me),
    checkLauncherUpdate: async () => {
      const u = await api.checkLauncherUpdate();
      S.launcherUpdate = u;
      return u;
    },
    installLauncherUpdate: async () => {
      S.launcherUpdating = { downloaded: 0, total: null };
      render();
      try {
        await api.installLauncherUpdate(true); // restarts the launcher (automatic: not again if its last setup failed)
      } catch (e) {
        S.launcherUpdating = null;
        throw e;
      }
    },
    refreshLibrary: async () => {
      const lib = await api.library();
      S.library = libraryShown(lib);
      if (!S.selected || !S.library.some((g) => g.game.id === S.selected)) S.selected = S.library[0]?.game.id ?? null;
      settlePurchases();
      return lib.map((g) => ({ id: g.game.id, owned: g.owned, updateAvailable: Boolean(g.install?.update_available), busy: Boolean(g.job) }));
    },
    startGameUpdate: (id) => api.update(id),
  });
  S.checkingUpdates = false;
  if (res.gamesChecked) S.lastUpdateCheck = res.checkedAt;
  S.updateNote = res.note;
  if (res.autoUpdating.length) {
    const names = res.autoUpdating.map((id) => S.library.find((g) => g.game.id === id)?.game.title ?? id);
    toast(t("upd.autoUpdating", { names: names.join(", ") }));
  }
  render();
  // Offer what was found, one window at a time: the launcher first.
  if (res.launcherPrompt) await launcherUpdatePrompt();
  for (const id of res.gamePrompts) {
    const lg = S.library.find((g) => g.game.id === id);
    if (lg) await gameUpdatePrompt(lg);
  }
}

// Keep ownership and update status fresh: when the window regains focus (at
// most once a minute, or immediately while a purchase is pending) and every 15
// minutes in the background.
function refreshSoon(minGapMs: number) {
  if (!S.me || Date.now() - lastRefresh < minGapMs) return;
  lastRefresh = Date.now();
  void loadLibrary();
}
window.addEventListener("focus", () => {
  refreshSoon(S.pending.size ? 0 : 60_000);
  // (the game may have changed the language while the launcher was in the background)
  if (S.booted && !S.langPick) void loadLanguage();
});
setInterval(() => refreshSoon(0), 15 * 60_000);

// zirtola://refresh[?game=<id>] (the website's "Return to the launcher" link):
// refresh right away and select the game.
function handleDeepLink(raw: string) {
  // zirtola://join?invite=<id> (the website's "Join in the launcher"): accept the invite and start the game
  const invite = joinLinkInvite(raw);
  if (invite) {
    void joinFromLink(invite);
    return;
  }
  try {
    const u = new URL(raw);
    if (u.protocol !== "zirtola:") return;
    const game = u.searchParams.get("game");
    if (game && /^[a-z0-9-]{1,64}$/.test(game)) {
      S.selected = game;
      S.view = "library";
    }
    void refreshNow();
  } catch {
    /* ignore malformed links */
  }
}
onDeepLink(handleDeepLink);

S.pending = loadPending();
boot();
