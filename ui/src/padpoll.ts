// Timing for the controller poll in nav.ts. The Gamepad API has no button events, so the launcher reads the pads on a
// timer. It used to read them on every animation frame (60+ times a second for as long as the window was open), which
// kept the renderer busy while nothing was happening. Now it reads them about 20 times a second while idle, at frame
// rate for a moment after any controller input (so quick taps and stick repeat feel the same as before), and not at all
// while the window is hidden, minimised or in the background.

export const PAD_POLL_IDLE_MS = 50; // ~20 Hz while no controller input is happening
export const PAD_POLL_ACTIVE_MS = 16; // ~60 Hz (the old frame rate) right after controller input
export const PAD_ACTIVE_FOR_MS = 1500; // how long the fast rate lasts after the last input

export const REPEAT_DELAY_MS = 380; // a held direction moves once, then again after this...
export const REPEAT_EVERY_MS = 110; // ...and then every this often

/** Time until the next poll: fast for a moment after controller input, slow otherwise. */
export function nextPollDelay(now: number, lastInputAt: number): number {
  return now - lastInputAt < PAD_ACTIVE_FOR_MS ? PAD_POLL_ACTIVE_MS : PAD_POLL_IDLE_MS;
}

/** Held-direction repeat, by timestamps (not by poll count), so it doesn't depend on the poll rate. */
export function held(repeatAt: Record<string, number>, key: string, down: boolean, now: number): boolean {
  if (!down) {
    delete repeatAt[key];
    return false;
  }
  if (repeatAt[key] === undefined) {
    repeatAt[key] = now + REPEAT_DELAY_MS;
    return true;
  }
  if (now >= repeatAt[key]!) {
    repeatAt[key] = now + REPEAT_EVERY_MS;
    return true;
  }
  return false;
}

export type Timers = {
  now: () => number;
  set: (fn: () => void, ms: number) => unknown;
  clear: (h: unknown) => void;
};

/**
 * A self-rescheduling poll. `tick` returns true when it saw controller input. `canRun` is checked before every tick:
 * when it says no (window hidden, minimised or unfocused) the loop parks itself and schedules nothing until `start`
 * is called again (from a focus / visibility event).
 */
export function padLoop(tick: (now: number) => boolean, canRun: () => boolean, t: Timers) {
  let handle: unknown = null;
  let lastInputAt = -Infinity;
  const run = () => {
    handle = null;
    if (!canRun()) return; // parked
    const now = t.now();
    if (tick(now)) lastInputAt = now;
    handle = t.set(run, nextPollDelay(t.now(), lastInputAt));
  };
  return {
    start() {
      if (handle === null) run();
    },
    stop() {
      if (handle !== null) t.clear(handle);
      handle = null;
    },
    get running() {
      return handle !== null;
    },
  };
}
