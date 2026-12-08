// node --import tsx --test ui/src/launch-help.test.ts   (npm run test:ui)
import { test } from "node:test";
import assert from "node:assert/strict";
import { DICTS, setLocale } from "./i18n";
import { launchBlocked, reportTitle } from "./launch-help";

const help = {
  code: 225,
  reason: "Windows blocked the game: antivirus (Windows error 225)",
  title: "Your antivirus blocked the game",
  message: "Windows reported that an antivirus blocked GranitePit-Win64-Shipping.exe as a threat.",
  steps: ["Open Windows Security", "Allow it"],
  help_url: "https://www.zirtola.com/help/installing-on-windows#game-blocked",
};

test("a launch_blocked error carries the advice and the report", () => {
  const report = { id: "dirt-simulator-1", exit_code: 225, launch_failed: true };
  const r = launchBlocked<typeof report>({ code: "launch_blocked", message: "x", details: { help, report } });
  assert.ok(r);
  assert.equal(r.help.title, "Your antivirus blocked the game");
  assert.equal(r.help.code, 225);
  assert.deepEqual(r.help.steps, ["Open Windows Security", "Allow it"]);
  assert.equal(r.help.help_url, help.help_url);
  assert.equal(r.report?.exit_code, 225);
});

test("the advice follows the language when it carries keys; the report's reason stays English", () => {
  const withKeys = {
    ...help,
    title_msg: { key: "lh.antivirus.title" },
    message_msg: { key: "lh.antivirus.message", vars: { exe: "GranitePit-Win64-Shipping.exe" } },
    steps_msg: [{ key: "lh.antivirus.step1" }, { key: "lh.fromANewerLauncher" }],
  };
  setLocale("es");
  try {
    const r = launchBlocked({ code: "launch_blocked", message: "x", details: { help: withKeys, report: null } });
    assert.equal(r?.help.title, DICTS.es["lh.antivirus.title"]);
    assert.ok(r?.help.message.includes("GranitePit-Win64-Shipping.exe"));
    assert.notEqual(r?.help.message, help.message);
    assert.deepEqual(r?.help.steps, [DICTS.es["lh.antivirus.step1"], "Allow it"], "an unknown key keeps its English step");
    assert.equal(r?.help.reason, help.reason);
  } finally {
    setLocale("en");
  }
});

test("crash reports off: advice without a report", () => {
  const r = launchBlocked({ code: "launch_blocked", message: "x", details: { help, report: null } });
  assert.equal(r?.report, null);
});

test("other errors and malformed details are not launch help", () => {
  assert.equal(launchBlocked({ code: "launch_failed", message: "x" }), null);
  assert.equal(launchBlocked({ code: "launch_blocked", message: "x" }), null);
  assert.equal(launchBlocked({ code: "launch_blocked", message: "x", details: { help: { title: 1 } } }), null);
  assert.equal(launchBlocked("boom"), null);
  assert.equal(launchBlocked(null), null);
});

test("only web links are opened from the advice", () => {
  const r = launchBlocked({ code: "launch_blocked", message: "x", details: { help: { ...help, help_url: "file:///c:/x" } } });
  assert.equal(r?.help.help_url, null);
});

test("the report dialog says 'couldn't start' for a game that never started", () => {
  assert.equal(reportTitle("Dirt Digger", { launch_failed: true }), "Dirt Digger couldn't start");
  assert.equal(reportTitle("Dirt Digger", { launch_failed: false }), "Dirt Digger crashed");
  assert.equal(reportTitle("Dirt Digger", {}), "Dirt Digger crashed");
});
