// Release channels a game can follow in the launcher. "live" is Stable and every
// licence has it; Beta and Charlie each need their own branch on the licence
// (one never implies the other). Pure, so it can be tested without the UI.

export type Channel = "live" | "beta" | "charlie";

export const CHANNELS: readonly { id: Channel; label: string; blurb: string }[] = [
  { id: "live", label: "Stable", blurb: "the tested release everyone plays" },
  { id: "beta", label: "Beta", blurb: "test builds before they reach Stable" },
  { id: "charlie", label: "Charlie", blurb: "advanced test builds for a hand-picked group" },
];

/** The channels to offer for a licence: Stable always, Beta and Charlie only when the licence has them. */
export function channelOptions(branches: readonly string[]) {
  return CHANNELS.filter((c) => c.id === "live" || branches.includes(c.id));
}

/** The channel an install is on, as shown: anything the licence doesn't allow reads as Stable. */
export function currentChannel(branch: string, branches: readonly string[]): Channel {
  return channelOptions(branches).find((c) => c.id === branch)?.id ?? "live";
}

/** The toast after switching. */
export function switchedText(title: string, to: Channel): string {
  if (to === "live") return `${title} follows the Stable channel again.`;
  return `${title} now gets ${to === "beta" ? "Beta" : "Charlie"} updates.`;
}

/** The pill on a release note, if it isn't a Stable release. */
export function channelPill(channel: string | undefined): { cls: string; label: string } | null {
  if (channel === "beta") return { cls: "beta", label: "Beta" };
  if (channel === "charlie") return { cls: "charlie", label: "Charlie" };
  return null;
}
