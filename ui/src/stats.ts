// The stats panel: the signed-in player's hours played and gold recovered per game, as the website counts them
// (GET /v1/me/stats). Nothing is added up here: the numbers are the website's own, only formatted.

import { num as fmtNum, t, tn } from "./i18n";

export interface ModeGold {
  gold_recovered_g: number;
  gold_recovered_ozt: number;
  gold_mined_g: number;
  gold_mined_ozt: number;
}

export interface PlayerGameStats {
  game_id: string;
  title: string;
  active_seconds: number;
  /** Quarter hours, rounded down. */
  hours: number;
  last_played_at: string | null;
  sandbox: ModeGold;
  rags: ModeGold & { runs: number; current_run: (ModeGold & { run_id: string; started_at: string }) | null };
}

export interface PlayerStats {
  /** Set by the launcher when this is its last good answer, kept on this PC, because the website gave none. */
  stale?: boolean;
  hours_step: number;
  total: { active_seconds: number; hours: number };
  games: PlayerGameStats[];
}

const num = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) && v > 0 ? v : 0);

/** One game's stats out of the website's answer; zeros for a game with nothing yet. */
export function statsFor(s: PlayerStats | null | undefined, gameId: string): PlayerGameStats {
  const g = s?.games?.find((x) => x.game_id === gameId);
  const zero: ModeGold = { gold_recovered_g: 0, gold_recovered_ozt: 0, gold_mined_g: 0, gold_mined_ozt: 0 };
  return {
    game_id: gameId,
    title: g?.title ?? "",
    active_seconds: num(g?.active_seconds),
    hours: num(g?.hours),
    last_played_at: g?.last_played_at ?? null,
    sandbox: { ...zero, ...(g?.sandbox ?? {}) },
    rags: { ...zero, runs: 0, current_run: null, ...(g?.rags ?? {}) },
  };
}

/** Whether the panel shows gold: always for Dirt Digger, for another game only once the website reports some. */
export function showsGold(s: PlayerGameStats): boolean {
  return s.game_id === "dirt-simulator" || [s.rags, s.sandbox].some((m) => num(m.gold_recovered_g) > 0 || num(m.gold_mined_g) > 0) || s.rags.runs > 0;
}

/** Hours as the website gives them (quarter hours): "0", "5.25", "1,204.5". */
export function hoursValue(h: number): string {
  const v = num(h);
  return fmtNum(v, { minimumFractionDigits: v % 1 ? 2 : 0, maximumFractionDigits: 2 });
}

/** Grams as the website keeps them, to the milligram, never rounded: "0.004 g", "12.75 g", "4.551 g", "1,204.60 g".
 *  (Until launcher 0.2.15 they were rounded to the hundredth: 1.995 g showed as "2.00 g", more than was banked, and
 *  4.551 g as "4.55 g" beside the website's "4.551 g".) */
export function gramsValue(g: number): string {
  const v = Math.round(num(g) * 1000) / 1000;
  return t("unit.g", { n: fmtNum(v, { minimumFractionDigits: 2, maximumFractionDigits: 3 }) });
}

/** Troy ounces (31.1034768 g each), cut (never rounded up) to the digits shown: "0.409 ozt", "26.11 ozt". 31.103 g is
 *  "0.999 ozt", not "1.000 ozt": the panel never shows a whole ounce that wasn't banked. */
export function ouncesValue(ozt: number): string {
  const v = num(ozt);
  const digits = v >= 10 ? 2 : 3;
  const f = 10 ** digits;
  const cut = Math.floor(v * f + 1e-7) / f;
  return t("unit.ozt", { n: fmtNum(cut, { minimumFractionDigits: digits, maximumFractionDigits: digits }) });
}

/** The small line under Rags to Riches gold: the current run, or how many runs it adds up. */
export function ragsNote(r: PlayerGameStats["rags"]): string {
  if (r.current_run) return t("stats.thisRun", { grams: gramsValue(r.current_run.gold_recovered_g) });
  if (r.runs > 0) return r.runs === 1 ? t("stats.noRunGoing") : tn("stats.overRuns", r.runs);
  return t("stats.noRunYet");
}
