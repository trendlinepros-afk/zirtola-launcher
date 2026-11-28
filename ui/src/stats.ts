// The stats panel: the signed-in player's hours played and gold recovered per game, as the website counts them
// (GET /v1/me/stats). Nothing is added up here: the numbers are the website's own, only formatted.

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

/** Hours as the website gives them (quarter hours): "0", "5.25", "1,204.5". */
export function hoursValue(h: number): string {
  const v = num(h);
  return v.toLocaleString("en-US", { minimumFractionDigits: v % 1 ? 2 : 0, maximumFractionDigits: 2 });
}

/** Grams to the hundredth, to the milligram under a gram (the website keeps milligrams): "0.004 g", "12.75 g", "1,204.60 g". */
export function gramsValue(g: number): string {
  const v = num(g);
  const digits = v > 0 && v < 1 ? 3 : 2;
  return `${v.toLocaleString("en-US", { minimumFractionDigits: digits, maximumFractionDigits: digits })} g`;
}

/** Troy ounces (31.1034768 g each), as the website works them out: "0.410 ozt", "26.12 ozt". */
export function ouncesValue(ozt: number): string {
  const v = num(ozt);
  const digits = v >= 10 ? 2 : 3;
  return `${v.toLocaleString("en-US", { minimumFractionDigits: digits, maximumFractionDigits: digits })} ozt`;
}

/** The small line under Rags to Riches gold: the current run, or how many runs it adds up. */
export function ragsNote(r: PlayerGameStats["rags"]): string {
  if (r.current_run) return `${gramsValue(r.current_run.gold_recovered_g)} this run`;
  if (r.runs > 0) return r.runs === 1 ? "No run going" : `Over ${r.runs} runs`;
  return "No run yet";
}
