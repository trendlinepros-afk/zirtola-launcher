// The picture the website has for a game, for a game the launcher has no art of its own for (art.ts). Kept free of DOM
// and Tauri imports so it can be unit-tested (pictures.test.ts): main.ts passes in the real calls. The launcher's Rust
// side fetches it (only from our website, limited in size), here it is made small once and kept for the session. Until
// it is there, and when it can't be had, the game shows its drawn scene.

import { hasOwnArt } from "./art";

export const RETRY_MS = 5 * 60_000;

export interface PictureDeps {
  fetch: (url: string) => Promise<string>;
  /** Decodes it and makes it no larger than the library needs; throws if it isn't a picture. */
  shrink: (data: string) => Promise<string>;
  /** A picture arrived: draw again. */
  changed: () => void;
  now?: () => number;
}

export class Pictures {
  private got = new Map<string, string>();
  private asking = new Set<string>();
  private failed = new Map<string, number>();
  constructor(private d: PictureDeps) {}

  /** The picture to show now, or null for the drawn one; asks for it the first time, and again some time after a failure. */
  show(gameId: string, url: string | null | undefined): string | null {
    if (!url || hasOwnArt(gameId)) return null;
    const have = this.got.get(url);
    if (have) return have;
    const now = (this.d.now ?? Date.now)();
    const failed = this.failed.get(url);
    if (!this.asking.has(url) && (failed === undefined || now - failed > RETRY_MS)) void this.load(url);
    return null;
  }

  private async load(url: string): Promise<void> {
    this.asking.add(url);
    try {
      this.got.set(url, await this.d.shrink(await this.d.fetch(url)));
      this.failed.delete(url);
    } catch {
      this.failed.set(url, (this.d.now ?? Date.now)());
    }
    this.asking.delete(url);
    if (this.got.has(url)) this.d.changed();
  }
}

/** Width and height inside 1600x900, never enlarged; null for something without a size or absurdly large. */
export function fitted(w: number, h: number): { w: number; h: number } | null {
  if (!(w > 0 && h > 0) || w * h > 50_000_000) return null;
  // (the smaller side is what has to fill the frame, so the picture may stand out over the other)
  const k = Math.min(1, Math.max(1600 / w, 900 / h));
  return { w: Math.round(w * k), h: Math.round(h * k) };
}
