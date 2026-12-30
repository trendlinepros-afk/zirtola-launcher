// The launcher redraws whole pages (main.ts render), also from timers while the player types: the friends page every
// 15 s, any page on a new invite. The new field has to carry on where the old one was: focus, cursor, selection. (The
// text itself is kept by the page: a draft in its state, as the friend name, or a panel that keeps its own elements.)

export type Caret = { id: string; start: number | null; end: number | null; dir: "forward" | "backward" | "none" | null };

type Field = { dataset?: { id?: string }; value?: unknown; selectionStart?: number | null; selectionEnd?: number | null; selectionDirection?: string | null };

/** The focused element's name and, in a text field, its cursor. Null when nothing named has the focus. */
export function caretOf(el: unknown): Caret | null {
  const f = el as Field | null;
  const id = f?.dataset?.id;
  if (!f || !id) return null;
  // (null on fields without a cursor: checkboxes, sliders, buttons)
  const start = f.selectionStart ?? null;
  return { id, start, end: f.selectionEnd ?? start, dir: (f.selectionDirection as Caret["dir"]) ?? null };
}

/** Put the cursor back in the field that took the old one's place, never past the end of its text. */
export function restoreCaret(el: unknown, c: Caret): void {
  const f = el as (Field & { setSelectionRange?: (s: number, e: number, d?: string) => void }) | null;
  if (!f || c.start === null || typeof f.setSelectionRange !== "function" || typeof f.value !== "string") return;
  if ((f.selectionStart ?? null) === null) return;
  const n = f.value.length;
  f.setSelectionRange(Math.min(c.start, n), Math.min(c.end ?? c.start, n), c.dir ?? "none");
}

/** The draft after a send: cleared, unless the player typed something else while it was on its way. */
export const draftAfterSend = (draft: string, sent: string): string => (draft.trim() === sent ? "" : draft);
