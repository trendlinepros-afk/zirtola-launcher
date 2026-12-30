// node --import tsx --test ui/src/typing.test.ts   (npm run test:ui; the real page: npm run test:fields)
import { test } from "node:test";
import assert from "node:assert/strict";
import { caretOf, draftAfterSend, restoreCaret } from "./typing";

const field = (value: string, start: number | null = 0, end = start) => ({
  dataset: { id: "f" },
  value,
  selectionStart: start,
  selectionEnd: end,
  selectionDirection: "none" as string,
  setSelectionRange(s: number, e: number, d?: string) {
    if (this.selectionStart === null) throw new Error("InvalidStateError");
    this.selectionStart = s;
    this.selectionEnd = e;
    this.selectionDirection = d ?? "none";
  },
});

test("a redrawn field gets the cursor and the selection back", () => {
  const old = field("somebody", 2, 5);
  old.selectionDirection = "backward";
  const now = field("somebody");
  restoreCaret(now, caretOf(old)!);
  assert.deepEqual([now.selectionStart, now.selectionEnd, now.selectionDirection], [2, 5, "backward"]);
});

test("never past the end of the text; fields without a cursor are left alone", () => {
  const short = field("ab");
  restoreCaret(short, caretOf(field("abcdef", 6))!);
  assert.deepEqual([short.selectionStart, short.selectionEnd], [2, 2]);
  const box = field("on", null);
  restoreCaret(box, { id: "f", start: 1, end: 1, dir: "none" });
  assert.equal(box.selectionStart, null);
  assert.equal(caretOf(null), null);
  assert.equal(caretOf({ dataset: {} }), null);
});

test("a sent name leaves the field, a name typed meanwhile stays", () => {
  assert.equal(draftAfterSend(" somebody ", "somebody"), "");
  assert.equal(draftAfterSend("another", "somebody"), "another");
});
