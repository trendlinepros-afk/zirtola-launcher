import { test } from "node:test";
import assert from "node:assert/strict";
import { gramsValue, hoursValue, ouncesValue, ragsNote, showsGold, statsFor, type PlayerStats } from "./stats";

const answer: PlayerStats = {
  hours_step: 0.25,
  total: { active_seconds: 19_400, hours: 5.25 },
  games: [
    {
      game_id: "dirt-simulator",
      title: "Dirt Digger",
      active_seconds: 19_400,
      hours: 5.25,
      last_played_at: "2026-11-27T10:00:00Z",
      sandbox: { gold_recovered_g: 31.103, gold_recovered_ozt: 0.999985, gold_mined_g: 40, gold_mined_ozt: 1.286030 },
      rags: {
        gold_recovered_g: 12.75, gold_recovered_ozt: 0.409928, gold_mined_g: 15, gold_mined_ozt: 0.48226, runs: 2,
        current_run: { run_id: "r", started_at: "2026-11-27T10:00:00Z", gold_recovered_g: 2.25, gold_recovered_ozt: 0.072339, gold_mined_g: 3, gold_mined_ozt: 0.096452 },
      },
    },
  ],
};

test("a game's stats come straight from the website's answer, modes kept apart", () => {
  const s = statsFor(answer, "dirt-simulator");
  assert.equal(s.hours, 5.25);
  assert.equal(s.sandbox.gold_recovered_g, 31.103);
  assert.equal(s.rags.gold_recovered_g, 12.75);
  assert.equal(s.rags.current_run?.gold_recovered_g, 2.25);
});

test("a game with nothing yet, or no answer at all, reads as zeros", () => {
  for (const s of [statsFor(answer, "alaskan-bush-simulator"), statsFor(null, "dirt-simulator")]) {
    assert.equal(s.hours, 0);
    assert.equal(s.sandbox.gold_recovered_g, 0);
    assert.equal(s.rags.gold_recovered_g, 0);
    assert.equal(s.rags.current_run, null);
  }
});

test("hours stay in the website's quarter hours, never rounded up", () => {
  assert.equal(hoursValue(0), "0");
  assert.equal(hoursValue(5.25), "5.25");
  assert.equal(hoursValue(0.75), "0.75");
  assert.equal(hoursValue(1204.5), "1,204.50");
  assert.equal(hoursValue(NaN), "0");
});

test("grams to the milligram as the website keeps them, never rounded up; ounces are troy, cut not rounded", () => {
  assert.equal(gramsValue(0.004), "0.004 g");
  assert.equal(gramsValue(12.75), "12.75 g");
  assert.equal(gramsValue(4.551), "4.551 g", "not 4.55 g beside the website's 4.551 g");
  assert.equal(gramsValue(1.995), "1.995 g", "not 2.00 g: more than was banked");
  assert.equal(gramsValue(1204.6), "1,204.60 g");
  assert.equal(gramsValue(-3), "0.00 g");
  assert.equal(ouncesValue(0.999985), "0.999 ozt", "31.103 g is not a whole ounce");
  assert.equal(ouncesValue(26.119), "26.11 ozt");
  assert.equal(ouncesValue(0.409928), "0.409 ozt");
  assert.equal(ouncesValue(1), "1.000 ozt");
});

test("the Rags to Riches note names the current run", () => {
  assert.equal(ragsNote(statsFor(answer, "dirt-simulator").rags), "2.25 g this run");
  assert.equal(ragsNote(statsFor(null, "x").rags), "No run yet");
  assert.equal(ragsNote({ ...statsFor(null, "x").rags, runs: 3 }), "Over 3 runs");
});

test("gold shows for Dirt Digger always, for another game only once it reports some", () => {
  assert.equal(showsGold(statsFor(answer, "dirt-simulator")), true);
  assert.equal(showsGold(statsFor(null, "dirt-simulator")), true, "also before the first answer, and with nothing yet");
  assert.equal(showsGold(statsFor(answer, "other-sample")), false);
  assert.equal(showsGold(statsFor(null, "other-sample")), false);
  const other = { ...answer, games: [{ ...answer.games[0]!, game_id: "other-sample" }] };
  assert.equal(showsGold(statsFor(other, "other-sample")), true);
});
