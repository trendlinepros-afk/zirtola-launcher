// node --import tsx --test ui/src/friends.test.ts   (npm run test:ui)
import { test } from "node:test";
import assert from "node:assert/strict";
import { badgeCount, hostLine, joinLinkInvite, newIncoming, statusText, type Friend, type GameInvite, type Inbox } from "./friends";

const user = (id: string) => ({ id, username: id, display_name: id.toUpperCase(), avatar_url: null });
const invite = (id: string, over: Partial<GameInvite> = {}): GameInvite => ({
  id,
  game_id: "dirt-simulator",
  from: user("ann"),
  to: user("bob"),
  direction: "incoming",
  host_user_id: "ann",
  you_host: false,
  guest_user_id: "bob",
  status: "pending",
  site_name: "",
  connect: null,
  session_ready: false,
  created_at: "2026-11-21T10:00:00Z",
  expires_at: "2026-11-21T10:10:00Z",
  ...over,
});
const box = (incoming: GameInvite[], friend_requests = 0): Inbox => ({ incoming, outgoing: [], friend_requests, server_time: "", key: "" });

test("each new invite toasts once", () => {
  const seen = new Set(["a"]);
  assert.deepEqual(newIncoming(seen, box([invite("a"), invite("b"), invite("c", { status: "accepted" })])).map((i) => i.id), ["b"]);
});

test("badge counts pending invites and friend requests", () => {
  assert.equal(badgeCount(null), 0);
  assert.equal(badgeCount(box([invite("a"), invite("b", { status: "accepted" })], 2)), 3);
});

test("status text names the game when known", () => {
  const f: Friend = { ...user("cy"), presence: { status: "in_game", game_id: "dirt-simulator", since: null }, can_invite: true, friends_since: null };
  assert.equal(statusText(f, (id) => (id === "dirt-simulator" ? "Dirt Digger" : undefined)), "In game: Dirt Digger");
  assert.equal(statusText({ ...f, presence: { status: "online", game_id: null, since: null } }, () => undefined), "Online");
});

test("host line", () => {
  assert.equal(hostLine(invite("a")), "ANN hosts");
  assert.equal(hostLine(invite("a", { you_host: true })), "You host (your PC is the stronger one)");
});

test("join links", () => {
  assert.equal(joinLinkInvite("zirtola://join?invite=cm123_abc"), "cm123_abc");
  assert.equal(joinLinkInvite("zirtola://refresh?game=x"), null);
  assert.equal(joinLinkInvite("zirtola://join?invite=../x"), null);
  assert.equal(joinLinkInvite("https://join?invite=abc"), null);
});
