// Release channels a game can follow in the launcher. "live" is Stable and every
// licence has it; Beta and Charlie each need their own branch on the licence
// (one never implies the other). Pure, so it can be tested without the UI.

import { t } from "./i18n";

export type Channel = "live" | "beta" | "charlie";

const IDS: readonly Channel[] = ["live", "beta", "charlie"];
const LABEL = { live: "ch.stable", beta: "ch.beta", charlie: "ch.charlie" } as const;
const BLURB = { live: "ch.stableBlurb", beta: "ch.betaBlurb", charlie: "ch.charlieBlurb" } as const;

/** The channels with their names and one-line descriptions, in the current language. */
export function channels(): { id: Channel; label: string; blurb: string }[] {
  return IDS.map((id) => ({ id, label: t(LABEL[id]), blurb: t(BLURB[id]) }));
}

/** The channels to offer for a licence: Stable always, Beta and Charlie only when the licence has them. */
export function channelOptions(branches: readonly string[]) {
  return channels().filter((c) => c.id === "live" || branches.includes(c.id));
}

/** The channel an install is on, as shown: anything the licence doesn't allow reads as Stable. */
export function currentChannel(branch: string, branches: readonly string[]): Channel {
  return channelOptions(branches).find((c) => c.id === branch)?.id ?? "live";
}

/** The toast after switching. */
export function switchedText(title: string, to: Channel): string {
  if (to === "live") return t("ch.backToStable", { title });
  return t("ch.nowGets", { title, channel: t(LABEL[to]) });
}

/** The pill on a release note, if it isn't a Stable release. */
export function channelPill(channel: string | undefined): { cls: string; label: string } | null {
  if (channel === "beta") return { cls: "beta", label: t("ch.beta") };
  if (channel === "charlie") return { cls: "charlie", label: t("ch.charlie") };
  return null;
}
