// The player assistant's UI logic (no DOM): types, what each server answer means to the player, and the light
// markdown the answers use, turned into blocks the panel draws as text nodes (never HTML). See src-tauri/src/assistant.rs.

export interface AssistantStatus {
  available: boolean;
  licensed: boolean;
  limit: number;
  used: number;
  remaining: number;
  store_url: string;
  message: string | null;
}

export interface ChatSummary {
  id: string;
  title: string;
  updated_at: string;
  messages: number;
  preview: string;
}

export interface ChatMessage {
  role: "user" | "assistant";
  text: string;
  at: string;
  outcome?: string | null;
}

export interface Chat {
  version: number;
  id: string;
  title: string;
  created_at: string;
  updated_at: string;
  messages: ChatMessage[];
}

export type AssistantEvent =
  | { chat_id: string; kind: "meta"; limit?: number; remaining?: number }
  | { chat_id: string; kind: "delta"; text: string }
  | { chat_id: string; kind: "done"; outcome?: string | null; remaining?: number }
  | { chat_id: string; kind: "error"; code: string; message: string; store_url?: string | null; note?: string | null; partial?: boolean };

export const UNAVAILABLE = "The assistant is unavailable right now.";
export const NOT_LICENSED = "The assistant comes with Dirt Digger.";
/** The banner when the studio turned the assistant off for this account (403 assistant_disabled, with the admin's note). */
export const DISABLED = "Your access to the assistant has been disabled";
export const SHARE_LINE = "Uses your stats and controls";

/**
 * What the panel shows for a failure: unavailable covers a missing or revoked key, the switch, and no connection;
 * disabled is the studio turning the assistant off for this account (a black and red banner, the admin's note under it
 * as the reason, the input disabled).
 */
export type Notice = { kind: "unavailable" | "unlicensed" | "limit" | "error" | "disabled"; text: string; storeUrl?: string; note?: string | null };

/** The admin's note from an error body ({ note }), cleaned for display: text only, at most 500 characters. */
export function disabledNote(details: unknown): string | null {
  const n = details && typeof details === "object" ? (details as { note?: unknown }).note : null;
  if (typeof n !== "string") return null;
  const t = n.replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f]/g, "").trim().slice(0, 500);
  return t || null;
}

export function noticeFor(code: string | null | undefined, message: string | null | undefined, storeUrl?: string | null, details?: unknown): Notice {
  switch (code) {
    case "assistant_disabled":
      return { kind: "disabled", text: DISABLED, note: disabledNote(details) };
    case "not_licensed":
      return { kind: "unlicensed", text: NOT_LICENSED, storeUrl: storeUrl || undefined };
    case "daily_limit":
      return { kind: "limit", text: message || "You've used today's questions. They come back tomorrow." };
    case "slow_down":
    case "bad_request":
    case "too_long":
      return { kind: "error", text: message || "Try that again." };
    case "not_signed_in":
      return { kind: "error", text: "Sign in to use the assistant." };
    default:
      // assistant_unavailable, network errors, 5xx, anything unexpected
      return { kind: "unavailable", text: UNAVAILABLE };
  }
}

/**
 * The panel's state when GET /v1/assistant itself was refused: the website answers 403 assistant_disabled { message,
 * note } for an account the studio turned the assistant off for (the launcher's command error carries the body in
 * details); anything else reads as unavailable.
 */
export function noticeFromStatusError(e: unknown): Notice {
  const err = (e && typeof e === "object" ? e : {}) as { code?: string; message?: string; details?: unknown };
  if (err.code === "assistant_disabled") return noticeFor(err.code, err.message, null, err.details);
  return { kind: "unavailable", text: UNAVAILABLE };
}

/** The panel's state before the first question, from GET /v1/assistant (null: couldn't reach it). */
export function noticeFromStatus(s: AssistantStatus | null): Notice | null {
  if (!s || !s.available) return { kind: "unavailable", text: UNAVAILABLE };
  if (!s.licensed) return { kind: "unlicensed", text: NOT_LICENSED, storeUrl: s.store_url };
  if (s.remaining <= 0) return { kind: "limit", text: `You've used today's ${s.limit} questions. They come back tomorrow.` };
  return null;
}

export function remainingLabel(remaining: number | null, limit: number | null): string {
  if (remaining === null || limit === null) return "";
  if (remaining <= 0) return "No questions left today";
  return `${remaining} of ${limit} questions left today`;
}

// ---------------------------------------------------------------- the answers' light markdown

export type Inline = { text: string; bold?: boolean; code?: boolean };
export type Block = { kind: "p"; parts: Inline[] } | { kind: "ul" | "ol"; items: Inline[][] };

export function inline(text: string): Inline[] {
  const out: Inline[] = [];
  const re = /\*\*([^*]+)\*\*|`([^`]+)`/g;
  let last = 0;
  let m: RegExpExecArray | null;
  while ((m = re.exec(text))) {
    if (m.index > last) out.push({ text: text.slice(last, m.index) });
    out.push(m[1] !== undefined ? { text: m[1], bold: true } : { text: m[2]!, code: true });
    last = m.index + m[0].length;
  }
  if (last < text.length) out.push({ text: text.slice(last) });
  return out;
}

/** Paragraphs, bullet lists and numbered lists; headings read as bold paragraphs; anything else is plain text. */
export function blocks(md: string): Block[] {
  const out: Block[] = [];
  let para: string[] = [];
  const flush = () => {
    if (para.length) out.push({ kind: "p", parts: inline(para.join(" ")) });
    para = [];
  };
  for (const raw of md.replace(/\r\n/g, "\n").split("\n")) {
    const line = raw.trim();
    const bullet = line.match(/^[-*•]\s+(.*)$/);
    const num = line.match(/^\d+[.)]\s+(.*)$/);
    const head = line.match(/^#{1,6}\s+(.*)$/);
    if (!line) flush();
    else if (bullet || num) {
      flush();
      const kind = bullet ? "ul" : "ol";
      const prev = out[out.length - 1];
      const item = inline((bullet ?? num)![1]!);
      if (prev && prev.kind === kind) prev.items.push(item);
      else out.push({ kind, items: [item] });
    } else if (head) {
      flush();
      out.push({ kind: "p", parts: [{ text: head[1]!, bold: true }] });
    } else para.push(line);
  }
  flush();
  return out;
}

/** "Today 14:05", "Yesterday", "Nov 20" for the chat list. */
export function whenLabel(iso: string, now = new Date()): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  const day = (x: Date) => `${x.getFullYear()}-${x.getMonth()}-${x.getDate()}`;
  if (day(d) === day(now)) return `Today ${d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}`;
  const y = new Date(now);
  y.setDate(y.getDate() - 1);
  if (day(d) === day(y)) return "Yesterday";
  return d.toLocaleDateString(undefined, { month: "short", day: "numeric", ...(d.getFullYear() !== now.getFullYear() ? { year: "numeric" } : {}) });
}
