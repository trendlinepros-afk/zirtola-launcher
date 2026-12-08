// Requirements screen logic, kept pure for tests (requirements.test.ts).
// The checks themselves run in Rust (src-tauri/src/prereqs.rs).

import { msgParts, msgText, type Msg } from "./format";
import { num, t } from "./i18n";

export interface PrereqItem {
  id: string;
  name: string;
  description: string;
  /** ok = installed/met; missing = can be installed here; unsupported = advice only */
  status: "ok" | "missing" | "unsupported";
  found: string;
  required: boolean;
  fixable: boolean;
  size_bytes?: number | null;
  source?: string | null;
  advice?: string | null;
  advice_url?: string | null;
  manual_url?: string | null;
  // The texts above for the player's language; the English stays the fallback (format.ts msgText).
  name_msg?: Msg | null;
  description_msg?: Msg | null;
  /** The parts of `found`, joined with " · ". */
  found_msg?: Msg[] | null;
  source_msg?: Msg | null;
  advice_msg?: Msg | null;
}

/** An item's texts in the player's language. */
export function itemText(i: PrereqItem): { name: string; description: string; found: string; source: string | null; advice: string | null } {
  return {
    name: msgText(i.name_msg, i.name),
    description: msgText(i.description_msg, i.description),
    found: msgParts(i.found_msg, i.found),
    source: i.source ? msgText(i.source_msg, i.source) : null,
    advice: i.advice ? msgText(i.advice_msg, i.advice) : null,
  };
}

/** Items that stop a game from launching. */
export function blocking(items: PrereqItem[] | null | undefined): PrereqItem[] {
  return (items ?? []).filter((i) => i.required && i.status !== "ok");
}

/** Items the launcher can install (after the player says yes). */
export function installable(items: PrereqItem[] | null | undefined): PrereqItem[] {
  return (items ?? []).filter((i) => i.status === "missing" && i.fixable);
}

export function sizeLabel(bytes: number | null | undefined): string {
  if (!bytes) return "";
  const mb = bytes / (1024 * 1024);
  return mb >= 1024 ? t("reqs.aboutGB", { n: num(mb / 1024, { minimumFractionDigits: 1, maximumFractionDigits: 1 }) }) : t("reqs.aboutMB", { n: Math.max(1, Math.round(mb)) });
}

/** "Microsoft Visual C++ Runtime: about 18 MB, included with the game" */
export function installLine(i: PrereqItem): string {
  const { name, source } = itemText(i);
  const parts = [sizeLabel(i.size_bytes), source ?? ""].filter(Boolean);
  return parts.length ? `${name}: ${parts.join(", ")}` : name;
}

/** Tooltip on a disabled Play button. */
export function playBlockedReason(items: PrereqItem[] | null | undefined): string | null {
  const b = blocking(items);
  if (!b.length) return null;
  return t("reqs.cantPlay", { items: b.map((i) => itemText(i).name).join("; ") });
}
