// Windows refused to start a game (src-tauri/src/ue_launch.rs): the launcher's error carries plain advice and,
// when crash reports are offered, a report naming Windows' error code. Kept free of DOM/Tauri imports so it can be
// unit-tested (launch-help.test.ts).

import { msgText, type Msg } from "./format";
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

/** The advice as Rust sends it: the English texts and, next to them, the same for the player's language. */
type SentHelp = Partial<LaunchHelp> & { title_msg?: Msg | null; message_msg?: Msg | null; steps_msg?: (Msg | null)[] | null };

/** The advice in a "launch_blocked" error, in the player's language (English where a text has no known key), or
 *  null for any other error. `reason` stays English: it is the crash report's summary for the studio. */
export function launchBlocked<R = unknown>(e: unknown): LaunchBlocked<R> | null {
  if (!e || typeof e !== "object") return null;
  const err = e as { code?: unknown; details?: { help?: unknown; report?: unknown } };
  if (err.code !== "launch_blocked") return null;
  const h = err.details?.help as SentHelp | undefined;
  if (!h || typeof h.title !== "string" || !Array.isArray(h.steps)) return null;
  return {
    help: {
      code: Number(h.code ?? 0),
      reason: String(h.reason ?? ""),
      title: msgText(h.title_msg, h.title),
      message: msgText(h.message_msg, String(h.message ?? "")),
      steps: h.steps.map((s, i) => msgText(Array.isArray(h.steps_msg) ? h.steps_msg[i] : null, String(s))),
      help_url: typeof h.help_url === "string" && /^https?:\/\//.test(h.help_url) ? h.help_url : null,
    },
    report: (err.details?.report as R | undefined) ?? null,
  };
}

/** Title of the report dialog: a game that never started didn't crash. */
export function reportTitle(gameTitle: string, c: { launch_failed?: boolean }): string {
  return c.launch_failed ? t("crash.couldntStart", { title: gameTitle }) : t("crash.crashed", { title: gameTitle });
}
