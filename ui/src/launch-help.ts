// Windows refused to start a game (src-tauri/src/ue_launch.rs): the launcher's error carries plain advice and,
// when crash reports are offered, a report naming Windows' error code. Kept free of DOM/Tauri imports so it can be
// unit-tested (launch-help.test.ts).

import { t } from "./i18n";

export interface LaunchHelp {
  code: number;
  reason: string;
  title: string;
  message: string;
  steps: string[];
  help_url: string | null;
}

export interface LaunchBlocked<R> {
  help: LaunchHelp;
  /** The report to offer after the advice (null when crash reports are off). */
  report: R | null;
}

/** The advice in a "launch_blocked" error, or null for any other error. */
export function launchBlocked<R = unknown>(e: unknown): LaunchBlocked<R> | null {
  if (!e || typeof e !== "object") return null;
  const err = e as { code?: unknown; details?: { help?: unknown; report?: unknown } };
  if (err.code !== "launch_blocked") return null;
  const h = err.details?.help as Partial<LaunchHelp> | undefined;
  if (!h || typeof h.title !== "string" || !Array.isArray(h.steps)) return null;
  return {
    help: {
      code: Number(h.code ?? 0),
      reason: String(h.reason ?? ""),
      title: h.title,
      message: String(h.message ?? ""),
      steps: h.steps.map(String),
      help_url: typeof h.help_url === "string" && /^https?:\/\//.test(h.help_url) ? h.help_url : null,
    },
    report: (err.details?.report as R | undefined) ?? null,
  };
}

/** Title of the report dialog: a game that never started didn't crash. */
export function reportTitle(gameTitle: string, c: { launch_failed?: boolean }): string {
  return c.launch_failed ? t("crash.couldntStart", { title: gameTitle }) : t("crash.crashed", { title: gameTitle });
}
