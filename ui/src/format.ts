import { intlLocale, num, t, tn } from "./i18n";

export function bytes(n: number | null | undefined): string {
  if (n == null || !isFinite(n)) return "?";
  const u = ["unit.B", "unit.KB", "unit.MB", "unit.GB", "unit.TB"] as const;
  let i = 0;
  let v = n;
  while (v >= 1000 && i < u.length - 1) {
    v /= 1000;
    i++;
  }
  const digits = v >= 100 || i === 0 ? 0 : 1;
  return `${num(v, { minimumFractionDigits: digits, maximumFractionDigits: digits, useGrouping: false })} ${t(u[i]!)}`;
}

export function speed(bps: number): string {
  return t("unit.perSecond", { size: bytes(bps) });
}

export function duration(s: number | null | undefined): string {
  if (s == null || !isFinite(s)) return "";
  s = Math.max(0, Math.round(s));
  if (s < 60) return t("dur.s", { s: String(s) });
  const m = Math.floor(s / 60);
  if (m < 60) return t("dur.ms", { m: String(m), s: String(s % 60) });
  return t("dur.hm", { h: String(Math.floor(m / 60)), m: String(m % 60) });
}

/** Hours played, already in quarter-hour steps: "5.25 hours played". */
export function hoursPlayed(h: number | null | undefined): string {
  const v = h != null && isFinite(h) && h > 0 ? h : 0;
  const text = v.toLocaleString(intlLocale(), { minimumFractionDigits: v % 1 ? 2 : 0, maximumFractionDigits: 2 });
  return tn("lib.hoursPlayed", v, { n: text });
}

export function price(p: { amount: number; currency: string } | null | undefined): string {
  if (!p || !Number.isFinite(p.amount)) return "";
  try {
    return new Intl.NumberFormat(intlLocale(), { style: "currency", currency: p.currency.toUpperCase() }).format(p.amount / 100);
  } catch {
    return `${(p.amount / 100).toFixed(2)} ${p.currency.toUpperCase()}`;
  }
}

export function statusLabel(status: string): string {
  switch (status) {
    case "released":
      return t("status.released");
    case "early_access":
      return t("status.earlyAccess");
    case "in_development":
      return t("status.inDevelopment");
    case "coming_soon":
      return t("status.comingSoon");
    default:
      return status.replace(/_/g, " ");
  }
}

export function initials(name: string): string {
  return name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((w) => w[0]!.toUpperCase())
    .join("");
}
