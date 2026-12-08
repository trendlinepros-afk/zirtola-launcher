// node --import tsx --test ui/src/i18n.test.ts   (npm run test:ui)
// Every language has every English key, nothing extra, the same {placeholders}, and the plural forms its rules use.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { DICTS, LOCALES, getLocale, intlLocale, normalizeLocale, setLocale, t, tIn, tn, type Locale } from "./i18n";
import { en } from "./i18n/en";
import { msgParts, msgText } from "./format";

const EN = en as Record<string, string>;
const keys = Object.keys(EN);
// the set of names, not the count: a language may say a name twice ("{name}'s PC ... {name} hosts")
const placeholders = (s: string) => [...new Set([...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]))].sort();
const pluralBases = [...new Set(keys.filter((k) => k.endsWith(".other")).map((k) => k.slice(0, -".other".length)))];

for (const { code } of LOCALES) {
  const d = DICTS[code] as Record<string, string>;
  test(`${code}: every key, nothing extra, same placeholders`, () => {
    const missing = keys.filter((k) => typeof d[k] !== "string" || !d[k].trim());
    assert.deepEqual(missing, [], `${code} is missing ${missing.length} key(s)`);
    const extra = Object.keys(d).filter((k) => !(k in EN) && !pluralBases.some((b) => k === `${b}.few` || k === `${b}.many` || k === `${b}.zero` || k === `${b}.two`));
    assert.deepEqual(extra, [], `${code} has keys English doesn't`);
    for (const k of keys) {
      // a counted string may leave {n} out of a form (Japanese "other" can say it once in another way); every other key keeps them
      const want = placeholders(EN[k]!);
      const got = placeholders(d[k]!);
      if (pluralBases.some((b) => k.startsWith(`${b}.`))) assert.ok(got.every((p) => want.includes(p) || p === "n"), `${code} ${k}: unknown placeholder`);
      else assert.deepEqual(got, want, `${code} ${k}: placeholders`);
    }
  });

  test(`${code}: the plural forms its rules use`, () => {
    const cats = new Intl.PluralRules(intlLocale(code)).resolvedOptions().pluralCategories;
    // (French, Spanish, Italian and Portuguese "many" is for millions, "1 000 000 de"; those fall back to .other)
    const millionsOnly = ["fr", "es", "it", "pt-BR"].includes(code);
    for (const b of pluralBases) for (const c of cats) {
      if (c === "many" && millionsOnly) continue;
      assert.equal(typeof d[`${b}.${c}`], "string", `${code} needs ${b}.${c}`);
    }
  });
}

test("every language file is listed, and named in its own language", () => {
  const files = readdirSync(new URL("./i18n/", import.meta.url)).filter((f) => f.endsWith(".ts") && f !== "index.ts").map((f) => f.slice(0, -3));
  assert.deepEqual(files.sort(), LOCALES.map((l) => l.code).sort());
  assert.equal(LOCALES[0].code, "en", "English first (the default)");
  assert.equal(new Set(LOCALES.map((l) => l.name)).size, LOCALES.length);
});

test("product names stay as they are", () => {
  for (const { code } of LOCALES) {
    const d = DICTS[code] as Record<string, string>;
    for (const k of keys) for (const name of ["Dirt Digger", "Zirtola", "Rags to Riches"]) {
      if (EN[k]!.includes(name)) assert.ok(d[k]!.includes(name), `${code} ${k} should keep "${name}"`);
    }
  }
});

test("normalizeLocale", () => {
  assert.equal(normalizeLocale("de"), "de");
  assert.equal(normalizeLocale("DE_at"), "de");
  assert.equal(normalizeLocale("pt"), "pt-BR");
  assert.equal(normalizeLocale("pt-PT"), "pt-BR");
  assert.equal(normalizeLocale("zh-Hans"), "zh-CN");
  assert.equal(normalizeLocale("zh-TW"), null);
  assert.equal(normalizeLocale("en-GB"), "en");
  assert.equal(normalizeLocale("nl"), null);
  assert.equal(normalizeLocale(null), null);
});

test("t, tIn, tn and switching", () => {
  assert.equal(getLocale(), "en");
  assert.equal(t("launch.starting", { title: "Dirt Digger" }), "Starting Dirt Digger…");
  assert.equal(tn("stats.overRuns", 3), "Over 3 runs");
  setLocale("ru");
  assert.match(tn("stats.overRuns", 3), /3/);
  assert.notEqual(tn("stats.overRuns", 5), tn("stats.overRuns", 3), "Russian has a different form for 5 than for 3");
  assert.equal(t("common.play"), DICTS.ru["common.play"]);
  setLocale("en");
  assert.equal(tIn("de" as Locale, "common.play"), DICTS.de["common.play"]);
  assert.equal(t("common.play"), "Play");
});

test("messages from the Rust side: a known key is translated, anything else shows the English sent with it", () => {
  setLocale("de");
  try {
    // key present: the language's text, values filled in (sizes formatted here, in the language's format)
    assert.equal(msgText({ key: "err.notInstalled" }, "This game is not installed."), DICTS.de["err.notInstalled"]);
    const disk = msgText({ key: "err.diskFull", vars: { needed: { bytes: 12_345_000_000 }, free: { bytes: 2_500_000_000 } } }, "Not enough disk space: 12.3 GB needed, 2.5 GB free.");
    assert.ok(disk.includes("12,3 GB") && disk.includes("2,5 GB"), disk);
    // a message inside a message
    const blocked = msgText(
      { key: "err.launchBlocked", vars: { title: { key: "lh.sac.title" }, message: { key: "lh.sac.message", vars: { exe: "Game.exe" } } } },
      "Smart App Control blocked the game Windows' Smart App Control refused to start Game.exe. …",
    );
    assert.ok(blocked.includes(DICTS.de["lh.sac.title"]) && blocked.includes("Game.exe"), blocked);
    // unknown key (a newer launcher), a missing value, a malformed value, nothing at all: the English
    assert.equal(msgText({ key: "err.fromTheFuture" }, "English"), "English");
    assert.equal(msgText({ key: "err.deleteFailed", vars: { path: "C:\\x" } }, "English"), "English", "{error} has no value");
    assert.equal(msgText({ key: "err.diskFull", vars: { needed: { bytes: "lots" } as never, free: { bytes: 1 } } }, "English"), "English");
    assert.equal(msgText({ key: "err.launchBlocked", vars: { title: { key: "nope" }, message: "x" } }, "English"), "English");
    assert.equal(msgText(null, "English"), "English");
    assert.equal(msgText({ key: "toString" }, "English"), "English", "not a key: an Object property");
    // the found line: every part known, or the English
    assert.equal(msgParts([{ key: "rq.gpu.noDx", vars: { gpu: "HD 4000" } }, { key: "rq.gpu.driver", vars: { version: "1.2" } }], "English"), `${tIn("de", "rq.gpu.noDx").replace("{gpu}", "HD 4000")} · ${tIn("de", "rq.gpu.driver").replace("{version}", "1.2")}`);
    assert.equal(msgParts([{ key: "rq.gpu.none" }, { key: "rq.gpu.newPart" }], "English"), "English");
    assert.equal(msgParts([], "English"), "English");
  } finally {
    setLocale("en");
  }
  // English players see the same text as before
  assert.equal(msgText({ key: "rq.disk.found", vars: { size: { bytes: 54_300_000_000 }, drive: "D:" } }, "54.3 GB free on D:"), "54.3 GB free on D:");
});

test("main.ts has no English left outside t()", () => {
  // a rough net: a capitalised phrase of 3+ words in quotes, outside comments
  const src = readFileSync(new URL("./main.ts", import.meta.url), "utf8")
    .split("\n")
    .filter((l) => !l.trim().startsWith("//"))
    .join("\n");
  const hits = [...src.matchAll(/["`]([A-Z][a-z']+ [a-z']+ [a-z']+[^"`]*)["`]/g)].map((m) => m[1]);
  assert.deepEqual(hits, []);
});
