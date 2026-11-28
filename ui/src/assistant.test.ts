import { test } from "node:test";
import assert from "node:assert/strict";
import { NOT_LICENSED, UNAVAILABLE, blocks, inline, noticeFor, noticeFromStatus, remainingLabel, whenLabel } from "./assistant";

test("every way the assistant can be off reads as unavailable, and nothing else", () => {
  for (const code of ["assistant_unavailable", "network", "http_500", "error", null, undefined]) assert.deepEqual(noticeFor(code, "boom"), { kind: "unavailable", text: UNAVAILABLE });
  assert.deepEqual(noticeFor("not_licensed", "x", "https://www.zirtola.com/games/dirt-digger"), { kind: "unlicensed", text: NOT_LICENSED, storeUrl: "https://www.zirtola.com/games/dirt-digger" });
  assert.equal(noticeFor("daily_limit", "You've used today's 20 questions.").kind, "limit");
  assert.equal(noticeFor("too_long", "Questions are limited to 1,500 characters.").text, "Questions are limited to 1,500 characters.");
});

test("the status before the first question", () => {
  const base = { available: true, licensed: true, limit: 20, used: 3, remaining: 17, store_url: "https://s", message: null };
  assert.equal(noticeFromStatus(base), null);
  assert.equal(noticeFromStatus(null)!.text, UNAVAILABLE);
  assert.equal(noticeFromStatus({ ...base, available: false, licensed: false })!.text, UNAVAILABLE, "unavailable wins over the store link");
  assert.deepEqual(noticeFromStatus({ ...base, licensed: false }), { kind: "unlicensed", text: NOT_LICENSED, storeUrl: "https://s" });
  assert.equal(noticeFromStatus({ ...base, remaining: 0, used: 20 })!.kind, "limit");
  assert.equal(remainingLabel(17, 20), "17 of 20 questions left today");
  assert.equal(remainingLabel(0, 20), "No questions left today");
  assert.equal(remainingLabel(null, 20), "");
});

test("answers' light markdown becomes text blocks, never HTML", () => {
  assert.deepEqual(inline("Press **LT** then `F1`."), [{ text: "Press " }, { text: "LT", bold: true }, { text: " then " }, { text: "F1", code: true }, { text: "." }]);
  const b = blocks("Do this:\n\n1. Stop the plant\n2. **Use** at the sluice\n\n- one\n- two\n## Heading\n<img src=x onerror=alert(1)>");
  assert.deepEqual(b.map((x) => x.kind), ["p", "ol", "ul", "p", "p"]);
  assert.equal(b[1]!.kind === "ol" && b[1]!.items.length, 2);
  assert.deepEqual(b[4], { kind: "p", parts: [{ text: "<img src=x onerror=alert(1)>" }] }, "shown as text");
});

test("chat list dates", () => {
  const now = new Date(2026, 10, 27, 15, 0);
  assert.match(whenLabel(new Date(2026, 10, 27, 9, 5).toISOString(), now), /^Today /);
  assert.equal(whenLabel(new Date(2026, 10, 26, 9, 5).toISOString(), now), "Yesterday");
  assert.equal(whenLabel("nope", now), "");
});
