import { test } from "node:test";
import assert from "node:assert/strict";
import {
  PAD_ACTIVE_FOR_MS,
  PAD_POLL_ACTIVE_MS,
  PAD_POLL_IDLE_MS,
  REPEAT_DELAY_MS,
  REPEAT_EVERY_MS,
  held,
  nextPollDelay,
  padLoop,
} from "./padpoll";

// A fake clock: timers fire in order as time is advanced.
function fakeTimers() {
  let now = 0;
  let seq = 0;
  const pending = new Map<number, { at: number; fn: () => void }>();
  return {
    t: {
      now: () => now,
      set: (fn: () => void, ms: number) => {
        const id = ++seq;
        pending.set(id, { at: now + ms, fn });
        return id;
      },
      clear: (h: unknown) => void pending.delete(h as number),
    },
    advance(to: number) {
      for (;;) {
        let next: [number, { at: number; fn: () => void }] | undefined;
        for (const e of pending) if (e[1].at <= to && (!next || e[1].at < next[1].at)) next = e;
        if (!next) break;
        pending.delete(next[0]);
        now = next[1].at;
        next[1].fn();
      }
      now = to;
    },
    get pending() {
      return pending.size;
    },
  };
}

test("idle polling is about 20 Hz, not every frame", () => {
  assert.equal(PAD_POLL_IDLE_MS, 50);
  const f = fakeTimers();
  const ticks: number[] = [];
  const loop = padLoop((n) => (ticks.push(n), false), () => true, f.t);
  loop.start();
  f.advance(10_000);
  assert.ok(ticks.length >= 199 && ticks.length <= 201, `ticks in 10 s: ${ticks.length}`);
  loop.stop();
});

test("frame-rate polling for a moment after controller input, then back to idle", () => {
  assert.equal(nextPollDelay(1000, 900), PAD_POLL_ACTIVE_MS);
  assert.equal(nextPollDelay(1000 + PAD_ACTIVE_FOR_MS, 1000), PAD_POLL_IDLE_MS);
  const f = fakeTimers();
  const ticks: number[] = [];
  const loop = padLoop((n) => (ticks.push(n), n === 1000), () => true, f.t); // one press seen at t=1000
  loop.start();
  f.advance(1000 + PAD_ACTIVE_FOR_MS + 500);
  const gaps = ticks.slice(1).map((v, i) => v - ticks[i]!);
  const at = (t: number) => gaps[ticks.findIndex((v) => v >= t)]!;
  assert.equal(at(500), PAD_POLL_IDLE_MS);
  assert.equal(at(1000), PAD_POLL_ACTIVE_MS);
  assert.equal(at(1000 + PAD_ACTIVE_FOR_MS - 100), PAD_POLL_ACTIVE_MS);
  assert.equal(at(1000 + PAD_ACTIVE_FOR_MS + 100), PAD_POLL_IDLE_MS);
});

test("a quick tap (60 ms) is seen while idle, and taps after it at frame rate", () => {
  const f = fakeTimers();
  const presses: [number, number][] = [[1003, 1063], [1300, 1325], [1400, 1420]]; // second/third: 25 and 20 ms taps
  let was = false;
  let seen = 0;
  const loop = padLoop((n) => {
    const down = presses.some(([a, b]) => n >= a && n < b);
    const edge = down && !was;
    was = down;
    if (edge) seen++;
    return edge;
  }, () => true, f.t);
  loop.start();
  f.advance(3000);
  assert.equal(seen, 3);
});

test("held stick repeat keeps its timing (380 ms, then every 110 ms) at the new poll rates", () => {
  const f = fakeTimers();
  const repeatAt: Record<string, number> = {};
  const moves: number[] = [];
  const loop = padLoop((n) => {
    const down = n >= 1000 && n < 2500; // stick held for 1.5 s
    const m = held(repeatAt, "down", down, n);
    if (m) moves.push(n);
    return m;
  }, () => true, f.t);
  loop.start();
  f.advance(4000);
  // The old rAF poll (60 Hz) gave a first move, then one ~380 ms later, then every ~110 ms: 12 moves in 1.5 s.
  assert.ok(moves.length >= 11 && moves.length <= 12, `moves: ${moves.length}`);
  assert.ok(moves[0]! - 1000 <= PAD_POLL_IDLE_MS, "first move within one idle poll");
  const gaps = moves.slice(1).map((v, i) => v - moves[i]!);
  assert.ok(gaps[0]! >= REPEAT_DELAY_MS && gaps[0]! < REPEAT_DELAY_MS + PAD_POLL_ACTIVE_MS);
  for (const g of gaps.slice(1)) assert.ok(g >= REPEAT_EVERY_MS && g < REPEAT_EVERY_MS + PAD_POLL_ACTIVE_MS, `gap ${g}`);
});

test("parks while the window can't use pads, restarts once, never runs twice", () => {
  const f = fakeTimers();
  let ok = true;
  let ticks = 0;
  const loop = padLoop(() => (ticks++, false), () => ok, f.t);
  loop.start();
  loop.start(); // a second wake while running doesn't start a second loop
  f.advance(1000);
  assert.ok(ticks >= 20 && ticks <= 21, `ticks: ${ticks}`);
  ok = false; // minimised / hidden / unfocused
  f.advance(1100);
  assert.equal(loop.running, false);
  assert.equal(f.pending, 0, "nothing scheduled while parked");
  const parkedAt = ticks;
  f.advance(60_000);
  assert.equal(ticks, parkedAt);
  ok = true; // focus / visibilitychange -> wake
  loop.start();
  loop.start();
  f.advance(62_000);
  assert.ok(ticks - parkedAt >= 40 && ticks - parkedAt <= 41, `ticks after wake: ${ticks - parkedAt}`);
});
