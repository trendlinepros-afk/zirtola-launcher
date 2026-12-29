import assert from "node:assert/strict";
import { test } from "node:test";
import { summary } from "./format";

test("a description ends before its first heading", () => {
  assert.equal(summary("Stake a claim.\n\n## Gold mining on Claim 1\nMore text."), "Stake a claim.");
});
test("a heading on top is left out, the text under it stays", () => {
  assert.equal(summary("# Dirt Digger\r\n\r\nReal **dirt**.\r\nReal gold."), "Real dirt.\nReal gold.");
});
test("plain text, a # inside a line, nothing at all", () => {
  assert.equal(summary("Rated #1 by moles."), "Rated #1 by moles.");
  assert.equal(summary(""), "");
  assert.equal(summary("## Only a heading"), "");
});
