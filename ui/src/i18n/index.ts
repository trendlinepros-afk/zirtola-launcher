// The launcher's languages (docs/localization.md). `en.ts` is the source; every other language has every key
// (i18n.test.ts). No DOM or Tauri here, so the pure modules and their tests can use t() too.

import { en } from "./en";
import { es } from "./es";
import { ptBR } from "./pt-BR";
import { de } from "./de";
import { fr } from "./fr";
import { ru } from "./ru";
import { pl } from "./pl";
import { it } from "./it";
import { tr } from "./tr";
import { zhCN } from "./zh-CN";
import { ja } from "./ja";

export type Key = keyof typeof en;
/** A language file: every English key (the type check catches a missing one), plus the extra plural forms
 *  (`.few`, `.many`) some languages need. */
export type Dict = { readonly [K in Key]: string } & { readonly [extra: string]: string };

/** Codes and names as the website has them; each name in its own language. English first (the default). */
export const LOCALES = [
  { code: "en", name: "English" },
  { code: "es", name: "Español" },
  { code: "pt-BR", name: "Português (Brasil)" },
  { code: "de", name: "Deutsch" },
  { code: "fr", name: "Français" },
  { code: "ru", name: "Русский" },
  { code: "pl", name: "Polski" },
  { code: "it", name: "Italiano" },
  { code: "tr", name: "Türkçe" },
  { code: "zh-CN", name: "简体中文" },
  { code: "ja", name: "日本語" },
] as const;

export type Locale = (typeof LOCALES)[number]["code"];
export const DEFAULT_LOCALE: Locale = "en";

export const DICTS: Record<Locale, Dict> = { en, es, "pt-BR": ptBR, de, fr, ru, pl, it, tr, "zh-CN": zhCN, ja };

/** One of our codes for a tag from the file, the account or the command line; null when we don't have it.
 *  Case and `_` don't matter; `pt`/`pt-PT` -> pt-BR, `zh`/`zh-Hans`/`zh-SG` -> zh-CN, `de-AT` -> de. */
export function normalizeLocale(raw: unknown): Locale | null {
  if (typeof raw !== "string") return null;
  const tag = raw.trim().replace(/_/g, "-").toLowerCase();
  if (!tag || tag.length > 35) return null;
  const exact = LOCALES.find((l) => l.code.toLowerCase() === tag);
  if (exact) return exact.code;
  const base = tag.split("-")[0];
  if (base === "pt") return "pt-BR";
  if (base === "zh") return /^zh-(hant|tw|hk|mo)\b/.test(tag) ? null : "zh-CN";
  return LOCALES.find((l) => l.code === base)?.code ?? null;
}

export function localeName(code: Locale): string {
  return LOCALES.find((l) => l.code === code)?.name ?? code;
}

let current: Locale = DEFAULT_LOCALE;
const listeners = new Set<(l: Locale) => void>();

export function getLocale(): Locale {
  return current;
}

export function setLocale(l: Locale) {
  if (l === current) return;
  current = l;
  for (const f of listeners) f(l);
}

export function onLocaleChange(f: (l: Locale) => void): () => void {
  listeners.add(f);
  return () => listeners.delete(f);
}

/** The tag for Intl number and date formats ("en" formats as en-US, as the launcher always has). */
export function intlLocale(l: Locale = current): string {
  return l === "en" ? "en-US" : l;
}

type Vars = Record<string, string | number>;

function fill(text: string, vars?: Vars, l: Locale = current): string {
  if (!vars) return text;
  return text.replace(/\{(\w+)\}/g, (m, name: string) => {
    const v = vars[name];
    if (v === undefined) return m;
    return typeof v === "number" ? v.toLocaleString(intlLocale(l)) : v;
  });
}

function lookup(key: string, l: Locale): string {
  return DICTS[l][key] ?? (en as Record<string, string>)[key] ?? key;
}

/** The text for `key` in the current language (English when a language lacks it), with `{name}` filled in. */
export function t(key: Key, vars?: Vars): string {
  return fill(lookup(key, current), vars);
}

/** A key that came from outside the type check (the Rust side sends keys with its English text): the text in the
 *  current language, or null when English doesn't have the key or a `{placeholder}` has no value. The caller then
 *  shows the English it was sent, so an older or newer launcher never shows a raw key or a `{name}`. */
export function tKnown(key: string, vars: Vars = {}): string | null {
  if (!Object.prototype.hasOwnProperty.call(en, key)) return null;
  const text = lookup(key, current);
  for (const m of text.matchAll(/\{(\w+)\}/g)) if (vars[m[1]!] === undefined) return null;
  return fill(text, vars);
}

/** The same text in a given language (the first-start screen shows each language in itself). */
export function tIn(l: Locale, key: Key, vars?: Vars): string {
  return fill(lookup(key, l), vars, l);
}

/** Base names of the counted strings: `x` for the keys `x.one` and `x.other`. */
type PluralBase = { [K in Key]: K extends `${infer B}.other` ? B : never }[Key];

/** A counted string: `base.one`, `.few`, `.many` or `.other` as the language's plural rules pick for n (n also fills
 *  `{n}`). */
export function tn(base: PluralBase, n: number, vars?: Vars): string {
  const cat = new Intl.PluralRules(intlLocale()).select(n);
  const d = DICTS[current];
  const text = d[`${base}.${cat}`] ?? d[`${base}.other`] ?? (en as Record<string, string>)[`${base}.other`] ?? base;
  return fill(text, { n, ...vars });
}

/** Numbers in the current language's format ("1,204.6" / "1.204,6"). */
export function num(v: number, opts?: Intl.NumberFormatOptions): string {
  return v.toLocaleString(intlLocale(), opts);
}

/** Short dates ("Dec 8" / "8. Dez.") and full dates in the current language. */
export function shortDate(d: Date | string | number): string {
  return new Date(d).toLocaleDateString(intlLocale(), { month: "short", day: "numeric" });
}

export function date(d: Date | string | number): string {
  return new Date(d).toLocaleDateString(intlLocale());
}
