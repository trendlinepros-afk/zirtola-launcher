// Website links the launcher opens. Kept free of DOM/Tauri imports so they can
// be unit-tested (links.test.ts). Rule: a click never fails silently; if there
// is no URL or the browser can't be opened, the player gets a toast saying why.

export interface SiteInfo {
  api_base?: string | null;
  store_url?: string | null;
}

export interface GameLinks {
  store_url: string;
  checkout_url?: string | null;
  /** The website's gift checkout (the same page with ?gift=1): a key to pass on, never added to the buyer's account. */
  gift_checkout_url?: string | null;
  /** false = priced but not on sale yet. */
  sales_open?: boolean | null;
}

/** https://zirtola.com for an API base of https://zirtola.com/api/launcher. */
export function siteOrigin(info: SiteInfo | null | undefined): string | null {
  try {
    return info?.api_base ? new URL(info.api_base).origin : null;
  } catch {
    return null;
  }
}

/** The sidebar Store link: the configured store page, else the website's /games. */
export function storeUrl(info: SiteInfo | null | undefined): string | null {
  if (info?.store_url) return info.store_url;
  const origin = siteOrigin(info);
  return origin ? `${origin}/games` : null;
}

/** Where "Buy" goes: the checkout page when the website has one, else the game's store page. */
export function buyUrl(game: GameLinks): string {
  return game.checkout_url || game.store_url;
}

/**
 * Where "Buy as a gift" goes: the website's gift checkout, or null (no button) when the website doesn't offer one or
 * the game isn't on sale yet. Shown whether or not the player owns the game: gifts are for someone else.
 */
export function giftUrl(game: GameLinks): string | null {
  if (game.sales_open === false) return null;
  return game.gift_checkout_url || null;
}

/** The website's Settings > Orders page, where gift orders and their keys are. */
export function ordersUrl(info: SiteInfo | null | undefined): string | null {
  const origin = siteOrigin(info);
  return origin ? `${origin}/settings/orders` : null;
}

export type Toast = (text: string, kind?: "info" | "error") => void;

export async function openLink(
  url: string | null | undefined,
  what: string,
  deps: { openUrl: (url: string) => Promise<unknown>; toast: Toast; describeError: (e: unknown) => string },
): Promise<boolean> {
  if (!url) {
    deps.toast(`Can't open the ${what}: the Zirtola website isn't reachable right now. Check your connection and try again.`, "error");
    return false;
  }
  try {
    await deps.openUrl(url);
    return true;
  } catch (e) {
    deps.toast(deps.describeError(e), "error");
    return false;
  }
}
