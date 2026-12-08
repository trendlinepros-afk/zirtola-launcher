// The Assistant view: Dirt Digger help from zirtola.com, streamed. Chats are kept on this PC by the Rust side
// (src-tauri/src/assistant.rs, the launcher's data folder, per account); this module draws them and owns its own DOM
// (it is kept between the app's renders, so typing and a streaming answer survive a re-render of the rest).

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  blocks, noticeFor, noticeFromStatus, noticeFromStatusError, remainingLabel, whenLabel,
  type AssistantEvent, type AssistantStatus, type Block, type Chat, type ChatMessage, type ChatSummary, type Inline, type Notice,
} from "./assistant";
import { t, type Key } from "./i18n";

export interface AssistantDeps {
  openUrl: (url: string, what: string) => void;
  /** The player's choice for "uses your stats and controls" (launcher settings). */
  share: () => boolean;
  setShare: (on: boolean) => Promise<void>;
  /** The game the assistant is for, and its save folder from the catalog (for Controls.json). */
  game: () => { id: string; saveLocation: string | null };
}

const SUGGESTIONS: Key[] = ["as.suggest1", "as.suggest2", "as.suggest3"];

function el(tag: string, attrs: Record<string, unknown> = {}, ...children: (Node | string | null | false | undefined)[]): HTMLElement {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null || v === false) continue;
    if (k === "class") e.className = String(v);
    else if (k.startsWith("on") && typeof v === "function") e.addEventListener(k.slice(2), v as EventListener);
    else if (v === true) e.setAttribute(k, "");
    else e.setAttribute(k, String(v));
  }
  for (const c of children) if (c !== null && c !== undefined && c !== false) e.append(typeof c === "string" ? document.createTextNode(c) : c);
  return e;
}

function inlineNodes(parts: Inline[]): Node[] {
  return parts.map((p) => (p.bold ? el("strong", {}, p.text) : p.code ? el("code", {}, p.text) : document.createTextNode(p.text)));
}

function blockNodes(bs: Block[]): Node[] {
  return bs.map((b) => (b.kind === "p" ? el("p", {}, ...inlineNodes(b.parts)) : el(b.kind, {}, ...b.items.map((it) => el("li", {}, ...inlineNodes(it))))));
}

export function createAssistantPanel(deps: AssistantDeps) {
  const S = {
    status: null as AssistantStatus | null,
    /** The refusal GET /v1/assistant answered instead of a status (assistant_disabled), if any. */
    statusError: null as Notice | null,
    statusLoaded: false,
    notice: null as Notice | null,
    chats: [] as ChatSummary[],
    query: "",
    chat: null as Chat | null,
    streaming: null as null | { chatId: string; text: string },
    remaining: null as number | null,
    limit: null as number | null,
    sending: false,
  };

  // ---------------------------------------------------------------- the persistent DOM
  const listEl = el("div", { class: "as-list", "data-id": "as-list" });
  const search = el("input", { class: "as-search", type: "search", "data-id": "as-search", spellcheck: "false" }) as HTMLInputElement;
  let searchTimer: number | undefined;
  search.addEventListener("input", () => {
    clearTimeout(searchTimer);
    searchTimer = window.setTimeout(() => {
      S.query = search.value;
      void loadChats();
    }, 200);
  });
  const clearBtn = el("button", { class: "as-clear link-btn", type: "button", "data-id": "as-clear", onclick: () => void clearAll() });
  const newBtn = el("button", { class: "btn primary as-new", type: "button", "data-id": "as-new", onclick: () => newChat() });
  const side = el(
    "aside",
    { class: "as-side" },
    newBtn,
    search,
    listEl,
    clearBtn,
  );

  const remainingEl = el("span", { class: "as-remaining", "data-id": "as-remaining" });
  const noticeEl = el("div", { class: "as-notice", hidden: true });
  const thread = el("div", { class: "as-thread", "data-id": "as-thread" });
  const input = el("textarea", { class: "as-input", rows: "2", maxlength: "1500", "data-id": "as-input", "data-nav": "" }) as HTMLTextAreaElement;
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      void send();
    }
  });
  const sendBtn = el("button", { class: "btn primary as-send", type: "button", "data-id": "as-send", onclick: () => void send() }) as HTMLButtonElement;
  const shareBox = el("input", { type: "checkbox", "data-id": "as-share" }) as HTMLInputElement;
  shareBox.addEventListener("change", () => void deps.setShare(shareBox.checked));
  const shareLine = el(
    "label",
    { class: "as-share" },
    shareBox,
    el("span", { class: "as-share-line" }),
    el("small", { class: "as-share-small" }),
  );
  const main = el(
    "section",
    { class: "as-main" },
    el("header", { class: "as-head" }, el("div", {}, el("h1", { class: "as-title" }), el("p", { class: "muted small as-subtitle" })), remainingEl),
    noticeEl,
    thread,
    el("div", { class: "as-compose" }, input, sendBtn),
    shareLine,
  );
  const root = el("div", { class: "assistant", "data-id": "assistant" }, side, main);

  // ---------------------------------------------------------------- drawing

  function drawList() {
    listEl.replaceChildren(
      ...(S.chats.length
        ? S.chats.map((c) =>
            el(
              "div",
              { class: `as-item ${S.chat?.id === c.id ? "active" : ""}` },
              el(
                "button",
                { class: "as-item-open", type: "button", "data-id": `as-chat-${c.id}`, onclick: () => void openChat(c.id) },
                el("strong", {}, c.title),
                el("small", {}, whenLabel(c.updated_at)),
              ),
              el("button", { class: "icon-btn as-item-del", type: "button", title: t("as.deleteChat"), "aria-label": t("as.deleteNamed", { title: c.title }), "data-id": `as-del-${c.id}`, onclick: () => void deleteChat(c.id) }, "×"),
            ),
          )
        : [el("p", { class: "muted small as-empty-list" }, S.query ? t("as.noMatch") : t("as.keptHere"))]),
    );
    clearBtn.toggleAttribute("hidden", S.chats.length === 0 || !!S.query);
  }

  function bubble(m: ChatMessage | { role: "assistant"; text: string; streaming: true }) {
    const isUser = m.role === "user";
    return el(
      "div",
      { class: `as-msg ${isUser ? "user" : "bot"} ${"streaming" in m ? "streaming" : ""}` },
      isUser ? el("p", {}, m.text) : el("div", { class: "as-md" }, ...(m.text ? blockNodes(blocks(m.text)) : [el("span", { class: "as-typing" }, "…")])),
    );
  }

  function drawThread() {
    const msgs = S.chat?.messages ?? [];
    const streaming = S.streaming && S.streaming.chatId === S.chat?.id ? S.streaming : null;
    if (!msgs.length && !streaming) {
      thread.replaceChildren(
        el(
          "div",
          { class: "as-welcome" },
          el("h2", {}, t("as.welcome")),
          el("p", { class: "muted" }, t("as.welcomeBody")),
          el("div", { class: "as-suggest" }, ...SUGGESTIONS.map((k, i) => el("button", { class: "btn as-chip", type: "button", "data-id": `as-suggest-${i}`, onclick: () => { input.value = t(k); void send(); } }, t(k)))),
        ),
      );
    } else {
      thread.replaceChildren(...msgs.map((m) => bubble(m)), ...(streaming ? [bubble({ role: "assistant", text: streaming.text, streaming: true })] : []));
    }
    thread.scrollTop = thread.scrollHeight;
  }

  function drawNotice() {
    const n = S.notice;
    noticeEl.toggleAttribute("hidden", !n);
    if (!n) return;
    noticeEl.className = `as-notice ${n.kind}`;
    if (n.kind === "disabled") {
      // black and red: the studio turned the assistant off for this account; the admin's note is the reason
      noticeEl.setAttribute("role", "alert");
      noticeEl.replaceChildren(
        el(
          "div",
          { class: "as-disabled", "data-id": "as-disabled" },
          el("strong", { class: "as-disabled-title" }, n.text),
          n.note ? el("p", { class: "as-disabled-note", "data-id": "as-disabled-note" }, el("span", {}, `${t("as.reason")} `), n.note) : null,
        ),
      );
      return;
    }
    noticeEl.removeAttribute("role");
    const action =
      n.kind === "unlicensed" && n.storeUrl
        ? el("button", { class: "btn primary", type: "button", "data-id": "as-store", onclick: () => deps.openUrl(n.storeUrl!, "store") }, t("as.getGame"))
        : n.kind === "unavailable"
          ? el("button", { class: "btn", type: "button", "data-id": "as-retry", onclick: () => void loadStatus().then(draw) }, t("common.tryAgain"))
          : null;
    noticeEl.replaceChildren(el("span", {}, n.text), ...(action ? [action] : []));
  }

  function drawControls() {
    const blocked = !!S.notice && S.notice.kind !== "error";
    input.disabled = blocked || S.sending;
    sendBtn.disabled = blocked || S.sending;
    remainingEl.textContent = blocked && S.notice?.kind !== "limit" ? "" : remainingLabel(S.remaining, S.limit);
    thread.querySelectorAll<HTMLButtonElement>(".as-chip").forEach((b) => (b.disabled = blocked || S.sending));
    shareBox.checked = deps.share();
  }

  // The fixed labels, again on every draw so a language change shows at once.
  function drawLabels() {
    search.placeholder = t("as.search");
    clearBtn.textContent = t("as.clearAll");
    newBtn.textContent = t("as.newChat");
    input.placeholder = t("as.placeholder");
    sendBtn.textContent = t("as.send");
    shareLine.title = t("as.shareTip");
    shareLine.querySelector(".as-share-line")!.textContent = t("as.shareLine");
    shareLine.querySelector(".as-share-small")!.textContent = t("as.shareSmall");
    main.querySelector(".as-title")!.textContent = t("as.title");
    main.querySelector(".as-subtitle")!.textContent = t("as.subtitle");
  }

  function draw() {
    drawLabels();
    drawList();
    drawThread();
    drawNotice();
    drawControls();
  }

  // ---------------------------------------------------------------- data

  async function loadStatus() {
    S.statusError = null;
    try {
      S.status = await invoke<AssistantStatus>("assistant_status");
      S.remaining = S.status.remaining;
      S.limit = S.status.limit;
    } catch (e) {
      S.status = null;
      // 403 assistant_disabled with the admin's note (the command error carries the website's body in details)
      const n = noticeFromStatusError(e);
      if (n.kind === "disabled") S.statusError = n;
    }
    S.statusLoaded = true;
    S.notice = S.statusError ?? noticeFromStatus(S.status);
  }

  async function loadChats() {
    try {
      S.chats = await invoke<ChatSummary[]>("assistant_chats", { query: S.query || null });
    } catch {
      S.chats = [];
    }
    drawList();
  }

  async function openChat(id: string) {
    try {
      S.chat = await invoke<Chat>("assistant_chat", { id });
    } catch {
      S.chat = null;
      await loadChats();
    }
    draw();
    input.focus();
  }

  function newChat() {
    S.chat = null;
    if (S.notice?.kind === "error") S.notice = S.statusError ?? noticeFromStatus(S.status);
    draw();
    input.focus();
  }

  async function deleteChat(id: string) {
    await invoke("assistant_delete_chat", { id }).catch(() => {});
    if (S.chat?.id === id) S.chat = null;
    await loadChats();
    draw();
  }

  async function clearAll() {
    if (!window.confirm(t("as.confirmClear"))) return;
    await invoke("assistant_clear").catch(() => {});
    S.chat = null;
    await loadChats();
    draw();
  }

  async function send() {
    const q = input.value.trim();
    if (!q || S.sending || (S.notice && S.notice.kind !== "error")) return;
    S.sending = true;
    if (S.notice?.kind === "error") S.notice = null;
    input.value = "";
    const g = deps.game();
    // show the question at once; the Rust side saves it before asking
    const now = new Date().toISOString();
    if (!S.chat) S.chat = { version: 1, id: "", title: q, created_at: now, updated_at: now, messages: [] };
    S.chat.messages.push({ role: "user", text: q, at: now });
    S.streaming = { chatId: S.chat.id, text: "" };
    draw();
    try {
      const r = await invoke<{ chat_id: string }>("assistant_send", { chatId: S.chat.id || null, question: q, share: deps.share(), gameId: g.id, saveLocation: g.saveLocation });
      S.chat.id = r.chat_id;
      S.streaming = { chatId: r.chat_id, text: S.streaming?.text ?? "" };
      void loadChats();
    } catch (e) {
      const err = e as { code?: string; message?: string; details?: unknown };
      S.streaming = null;
      S.sending = false;
      S.notice = noticeFor(err.code, err.message, null, err.details);
      draw();
    }
  }

  function onEvent(ev: AssistantEvent) {
    if (!S.streaming || ev.chat_id !== S.streaming.chatId) return;
    if (ev.kind === "meta") {
      S.limit = ev.limit ?? S.limit;
      S.remaining = ev.remaining ?? S.remaining;
      drawControls();
    } else if (ev.kind === "delta") {
      S.streaming.text += ev.text;
      // redraw only the streaming bubble
      const last = thread.querySelector(".as-msg.streaming .as-md");
      if (last) last.replaceChildren(...blockNodes(blocks(S.streaming.text)));
      else drawThread();
      thread.scrollTop = thread.scrollHeight;
    } else if (ev.kind === "done" || ev.kind === "error") {
      const text = S.streaming.text;
      if (text && S.chat) S.chat.messages.push({ role: "assistant", text, at: new Date().toISOString(), outcome: ev.kind === "done" ? ev.outcome ?? null : "error" });
      if (ev.kind === "done") S.remaining = ev.remaining ?? S.remaining;
      else {
        S.notice = noticeFor(ev.code, ev.message, ev.store_url, ev);
        if (S.notice.kind === "limit") S.remaining = 0;
        // turned off while the page was open: the reply's error has no note, so the status (which has it) is asked again
        if (S.notice.kind === "disabled" && !S.notice.note) void loadStatus().then(draw);
      }
      S.streaming = null;
      S.sending = false;
      draw();
      void loadChats();
      if (ev.kind === "done") input.focus();
    }
  }
  void listen<AssistantEvent>("assistant-event", (e) => onEvent(e.payload));

  return {
    root,
    /** Draw again (a language change). */
    redraw: () => draw(),
    /** Called each time the view is shown: refresh the status and the list, keep the open chat. */
    async show() {
      draw();
      await Promise.all([loadStatus(), loadChats()]);
      draw();
    },
    /** Sign-out: forget everything shown (another account's chats are in their own folder). */
    reset() {
      S.status = null;
      S.statusError = null;
      S.statusLoaded = false;
      S.notice = null;
      S.chats = [];
      S.chat = null;
      S.streaming = null;
      S.sending = false;
      S.remaining = S.limit = null;
      S.query = search.value = "";
      input.value = "";
    },
  };
}
