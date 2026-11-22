import { test } from "node:test";
import assert from "node:assert/strict";
import { channelOptions, channelPill, currentChannel, switchedText } from "./channels";

test("Stable always shows; Beta and Charlie only with their own branch", () => {
  assert.deepEqual(channelOptions(["live"]).map((c) => c.id), ["live"]);
  assert.deepEqual(channelOptions(["live", "beta"]).map((c) => c.id), ["live", "beta"]);
  assert.deepEqual(channelOptions(["live", "charlie"]).map((c) => c.id), ["live", "charlie"]);
  assert.deepEqual(channelOptions(["live", "charlie", "beta"]).map((c) => c.id), ["live", "beta", "charlie"]);
  assert.deepEqual(channelOptions([]).map((c) => c.id), ["live"]);
  assert.deepEqual(channelOptions(["live", "internal"]).map((c) => c.id), ["live"]);
});

test("a channel the licence no longer allows reads as Stable", () => {
  assert.equal(currentChannel("charlie", ["live", "charlie"]), "charlie");
  assert.equal(currentChannel("charlie", ["live", "beta"]), "live");
  assert.equal(currentChannel("beta", ["live", "beta"]), "beta");
  assert.equal(currentChannel("live", ["live", "beta"]), "live");
});

test("toasts and release-note pills", () => {
  assert.equal(switchedText("Dirt Digger", "charlie"), "Dirt Digger now gets Charlie updates.");
  assert.equal(switchedText("Dirt Digger", "live"), "Dirt Digger follows the Stable channel again.");
  assert.deepEqual(channelPill("charlie"), { cls: "charlie", label: "Charlie" });
  assert.deepEqual(channelPill("beta"), { cls: "beta", label: "Beta" });
  assert.equal(channelPill("stable"), null);
  assert.equal(channelPill(undefined), null);
});
