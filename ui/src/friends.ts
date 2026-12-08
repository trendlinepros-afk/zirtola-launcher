// Friends and multiplayer invites: the shapes the website answers (docs/SOCIAL_API.md there) and the small rules the
// Friends view and the invite toasts use. No DOM here, so it can be tested on its own (friends.test.ts).

import { t } from "./i18n";

export type PresenceStatus = "in_session" | "in_game" | "online" | "offline";

/** Games with multiplayer (friends can be invited to play them). */
export const MULTIPLAYER_GAMES = ["dirt-simulator"];

export interface SocialUser {
  id: string;
  username: string;
  display_name: string;
  avatar_url: string | null;
}

export interface Friend extends SocialUser {
  presence: { status: PresenceStatus; game_id: string | null; since: string | null };
  can_invite: boolean;
  friends_since: string | null;
}

export interface FriendRequest {
  id: string;
  user: SocialUser;
  sent_at: string;
}

export interface FriendsList {
  friends: Friend[];
  incoming: FriendRequest[];
  outgoing: FriendRequest[];
  game_id: string | null;
}

export interface GameInvite {
  id: string;
  game_id: string;
  from: SocialUser;
  to: SocialUser;
  direction: "incoming" | "outgoing";
  host_user_id: string;
  you_host: boolean;
  guest_user_id: string;
  status: "pending" | "accepted" | "declined" | "cancelled" | "expired";
  site_name: string;
  connect: { transport: string; address: string; version: string } | null;
  session_ready: boolean;
  created_at: string;
  expires_at: string;
  join_ticket?: string | null;
}

export interface Inbox {
  incoming: GameInvite[];
  outgoing: GameInvite[];
  friend_requests: number;
  server_time: string;
  key: string;
}

const STATUS_KEY = { in_session: "fr.statusSession", in_game: "fr.statusInGame", online: "fr.statusOnline", offline: "fr.statusOffline" } as const;

/** "Online", "In game"... in the current language. */
export function statusLabel(s: PresenceStatus): string {
  return t(STATUS_KEY[s]);
}

/** "In game: Dirt Digger" when we know the game's title. */
export function statusText(f: Friend, titleOf: (id: string) => string | undefined): string {
  const s = f.presence.status;
  if ((s === "in_game" || s === "in_session") && f.presence.game_id) {
    const title = titleOf(f.presence.game_id);
    if (title) return t("fr.statusWithGame", { status: statusLabel(s), title });
  }
  return statusLabel(s);
}

/** New incoming invites since the last poll (by id), so each one gets one toast, not one per poll. */
export function newIncoming(prev: Set<string>, box: Inbox): GameInvite[] {
  return box.incoming.filter((i) => i.status === "pending" && !prev.has(i.id));
}

/** The line under an invite: who hosts and why. */
export function hostLine(i: GameInvite): string {
  const other = i.direction === "incoming" ? i.from.display_name : i.to.display_name;
  return i.you_host ? t("fr.youHost") : t("fr.theyHost", { name: other });
}

/** Badge on the Friends nav item: invites waiting for an answer plus friend requests. */
export function badgeCount(box: Inbox | null): number {
  if (!box) return 0;
  return box.incoming.filter((i) => i.status === "pending").length + box.friend_requests;
}

/** zirtola://join?invite=<id> (the website's "Join in the launcher" link): the invite id, if it's one. */
export function joinLinkInvite(raw: string): string | null {
  try {
    const u = new URL(raw);
    if (u.protocol !== "zirtola:") return null;
    // (WebView2 parses custom schemes with the host as "join"; some parsers put it in the path)
    const what = (u.host || u.pathname.replace(/^\/+/, "")).toLowerCase();
    if (what !== "join") return null;
    const id = u.searchParams.get("invite") || "";
    return /^[A-Za-z0-9_-]{1,64}$/.test(id) ? id : null;
  } catch {
    return null;
  }
}
