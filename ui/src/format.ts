import { intlLocale, num, t, tKnown, tn } from "./i18n";

/** A message from the Rust side (src-tauri/src/state.rs `Msg`): a key from en.ts and its values. A value is text
 *  shown as it is, a size in bytes, or another message. */
export interface Msg {
  key: string;
  vars?: Record<string, MsgVar>;
}
export type MsgVar = string | { bytes: number } | Msg;

/** The message in the player's language, or `english` (the text Rust sent next to it) when there is no message,
 *  the key is unknown here, or a value is missing or malformed. */
export function msgText(m: Msg | null | undefined, english: string): string {
  return (m && translate(m)) ?? english;
}

/** Several messages joined (the Requirements "found" line: "RTX 3070 · DirectX 12 … · driver …"); `english` unless
 *  every part translates. */
export function msgParts(ms: Msg[] | null | undefined, english: string, sep = " · "): string {
  if (!Array.isArray(ms) || !ms.length) return english;
  const parts = ms.map(translate);
  return parts.every((p) => p !== null) ? parts.join(sep) : english;
}

function translate(m: unknown): string | null {
  if (!m || typeof m !== "object" || typeof (m as Msg).key !== "string") return null;
  const vars: Record<string, string> = {};
  for (const [name, v] of Object.entries((m as Msg).vars ?? {})) {
    if (typeof v === "string") vars[name] = v;
    else if (v && typeof v === "object" && "bytes" in v && typeof v.bytes === "number") vars[name] = bytes(v.bytes);
    else {
      const inner = translate(v);
      if (inner === null) return null;
      vars[name] = inner;
    }
  }
  return tKnown((m as Msg).key, vars);
}

export function bytes(n: number | null | undefined): string {
  if (n == null || !isFinite(n)) return "?";
  const u = ["unit.B", "unit.KB", "unit.MB", "unit.GB", "unit.TB"] as const;
  let i = 0;
  let v = n;
  while (v >= 1000 && i < u.length - 1) {
    v /= 1000;
    i++;
  }
  const digits = v >= 100 || i === 0 ? 0 : 1;
  return `${num(v, { minimumFractionDigits: digits, maximumFractionDigits: digits, useGrouping: false })} ${t(u[i]!)}`;
}

export function speed(bps: number): string {
  return t("unit.perSecond", { size: bytes(bps) });
}

export function duration(s: number | null | undefined): string {
  if (s == null || !isFinite(s)) return "";
  s = Math.max(0, Math.round(s));
  if (s < 60) return t("dur.s", { s: String(s) });
  const m = Math.floor(s / 60);
  if (m < 60) return t("dur.ms", { m: String(m), s: String(s % 60) });
  return t("dur.hm", { h: String(Math.floor(m / 60)), m: String(m % 60) });
}

/** Hours played, already in quarter-hour steps: "5.25 hours played". */
export function hoursPlayed(h: number | null | undefined): string {
  const v = h != null && isFinite(h) && h > 0 ? h : 0;
  const text = v.toLocaleString(intlLocale(), { minimumFractionDigits: v % 1 ? 2 : 0, maximumFractionDigits: 2 });
  return tn("lib.hoursPlayed", v, { n: text });
}

export function price(p: { amount: number; currency: string } | null | undefined): string {
  if (!p || !Number.isFinite(p.amount)) return "";
  try {
    return new Intl.NumberFormat(intlLocale(), { style: "currency", currency: p.currency.toUpperCase() }).format(p.amount / 100);
  } catch {
    return `${(p.amount / 100).toFixed(2)} ${p.currency.toUpperCase()}`;
  }
}

export function statusLabel(status: string): string {
  switch (status) {
    case "released":
      return t("status.released");
    case "early_access":
      return t("status.earlyAccess");
    case "in_development":
      return t("status.inDevelopment");
    case "coming_soon":
      return t("status.comingSoon");
    default:
      return status.replace(/_/g, " ");
  }
}

export function initials(name: string): string {
  return name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((w) => w[0]!.toUpperCase())
    .join("");
}

/** A game's short text for the library: the website's description up to its first heading ("## Gold mining on Claim 1"
 *  opens the long part, which belongs to the store page), without Markdown's bold marks. */
export function summary(description: string): string {
  const lines = description.split(/\r?\n/);
  const start = lines.findIndex((l) => l.trim() && !/^\s*#/.test(l));
  if (start < 0) return "";
  const end = lines.findIndex((l, i) => i > start && /^\s*#{1,6}\s/.test(l));
  return lines.slice(start, end < 0 ? undefined : end).join("\n").replace(/\*\*/g, "").trim();
}
