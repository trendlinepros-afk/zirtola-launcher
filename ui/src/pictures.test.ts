// npm run test:ui
import { test } from "node:test";
import assert from "node:assert/strict";
import { Pictures, RETRY_MS, fitted } from "./pictures";

const URL = "https://www.example.test/media/games/a.png";
const settle = () => new Promise((r) => setTimeout(r, 0));

function harness(fetch: (url: string) => Promise<string> = async () => "raw") {
  const h = { asked: [] as string[], drawn: 0, time: 0 };
  const p = new Pictures({
    fetch: (u) => (h.asked.push(u), fetch(u)),
    shrink: async (d) => { if (d === "broken") throw new Error("no picture"); return `small:${d}`; },
    changed: () => h.drawn++,
    now: () => h.time,
  });
  return { h, p };
}

test("asked for once, the drawn scene until it is there, then the picture on every redraw", async () => {
  const { h, p } = harness();
  assert.equal(p.show("sample", URL), null);
  assert.equal(p.show("sample", URL), null, "the tile and the page ask in the same redraw");
  await settle();
  assert.equal(h.drawn, 1);
  assert.equal(p.show("sample", URL), "small:raw");
  assert.deepEqual(h.asked, [URL]);
});

test("a game with its own art, or without a picture, never asks", async () => {
  const { h, p } = harness();
  for (const id of ["dirt-simulator", "dirt-digger", "alaskan-bush-simulator", "bush-pilot"]) assert.equal(p.show(id, URL), null);
  assert.equal(p.show("sample", null), null);
  assert.equal(p.show("sample", ""), null);
  await settle();
  assert.deepEqual(h.asked, []);
});

test("one that fails or isn't a picture leaves the drawn scene, and is asked for again only after a while", async () => {
  for (const f of [async () => { throw new Error("offline"); }, async () => "broken"]) {
    const { h, p } = harness(f);
    p.show("sample", URL);
    await settle();
    assert.equal(p.show("sample", URL), null);
    assert.deepEqual([h.asked.length, h.drawn], [1, 0], "no redraw, so no loop");
    h.time = RETRY_MS + 1;
    p.show("sample", URL);
    assert.equal(h.asked.length, 2);
  }
});

test("made to fill 1600x900 without enlarging; nonsense sizes are refused", () => {
  assert.deepEqual(fitted(2560, 1440), { w: 1600, h: 900 });
  assert.deepEqual(fitted(3200, 900), { w: 3200, h: 900 }, "a wide one keeps its height");
  assert.deepEqual(fitted(800, 450), { w: 800, h: 450 });
  for (const [w, h] of [[0, 0], [NaN, 5], [20000, 20000]] as const) assert.equal(fitted(w, h), null);
});
