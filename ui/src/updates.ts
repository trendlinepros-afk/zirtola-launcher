// Update prompts: what an "Update now / Later" window shows and when.
// Kept free of DOM and Tauri imports so it can be unit-tested (updates.test.ts).
//
// - The prompt lists every release between the installed version and the
//   newest one (newest first), so skipping three updates shows all three.
// - A required (mandatory) update has no "Later": the window says why, and
//   Play stays disabled until the game is updated. An install older than the
//   newest required release must update even when the newest release itself
//   is optional (the website works this out and sends min_version).
// - An optional update is offered once per version per session; "Later" means
//   "not this session", and the update button stays in the library.

import { compareVersions } from "./startup";
import { t } from "./i18n";

export interface PromptEntry {
  version: string;
  released_at: string;
  notes: string;
  channel?: string;
  mandatory?: boolean;
  mandatory_reason?: string | null;
}

/** Releases newer than `installed` and not newer than `latest`, newest first. */
export function entriesBetween<T extends PromptEntry>(entries: T[], installed: string | null, latest: string | null): T[] {
  return entries
    .filter((e) => (!installed || compareVersions(e.version, installed) > 0) && (!latest || compareVersions(e.version, latest) <= 0))
    .sort((a, b) => compareVersions(b.version, a.version));
}

export interface InstallState {
  version: string | null;
  latest_version: string | null;
  update_available: boolean;
  update_required?: boolean;
  min_version?: string | null;
  required_reason?: string | null;
}

/** The version on offer is older than the installed one: the button takes the player back, it isn't an update. */
export function goesBack(installed: string | null | undefined, offered: string | null | undefined): boolean {
  return Boolean(installed && offered) && compareVersions(offered!, installed!) < 0;
}

export type PromptKind = "required" | "optional" | null;

export function gamePromptKind(inst: InstallState | null | undefined): PromptKind {
  if (!inst?.version || !inst.update_available) return null;
  return inst.update_required ? "required" : "optional";
}

/** Tooltip and banner text for a required game update. */
export function requiredGameText(title: string, inst: InstallState): string {
  const why = inst.required_reason ? t("upd.requiredWhy", { reason: inst.required_reason }) : t("upd.required");
  const to = inst.min_version ?? inst.latest_version;
  return `${why} ${to ? t("upd.gameToVersion", { title, version: to }) : t("upd.gameToPlay", { title })}`;
}

/** Tooltip and banner text for a required launcher update. */
export function requiredLauncherText(version: string, reason: string | null | undefined, belowMinimum: boolean): string {
  if (reason) return t("upd.launcherWhy", { reason, version });
  if (belowMinimum) return t("upd.launcherUnsupported", { version });
  return t("upd.launcherRequired", { version });
}

/** Remembers which optional prompts were shown this session. Required ones always show. */
export class PromptMemo {
  private seen = new Set<string>();
  shouldShow(key: string, version: string, required: boolean): boolean {
    if (required) return true;
    const k = `${key}@${version}`;
    if (this.seen.has(k)) return false;
    this.seen.add(k);
    return true;
  }
}
