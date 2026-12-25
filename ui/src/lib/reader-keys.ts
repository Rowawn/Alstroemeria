// The reader's keyboard shortcuts (SPEC §8.4): which key does what, and finding the word to go to. No layout here.

export type Dir = 1 | -1;
/** Which words a step stops at. */
export type Kind = "word" | "new" | "learning";
export type Action =
  | { do: "step"; dir: Dir; kind: Kind }
  | { do: "grow"; dir: Dir }
  | { do: "status"; status: number }
  | { do: "edit" | "play" | "close" | "help" };

/** What "?" lists. */
export const SHORTCUTS: { keys: string[]; does: string }[] = [
  { keys: ["←", "→"], does: "Previous / next word" },
  { keys: ["Shift ←", "Shift →"], does: "Grow or shrink the selection to make a phrase" },
  { keys: ["N", "Shift N"], does: "Next / previous new word" },
  { keys: ["L", "Shift L"], does: "Next / previous word you are learning" },
  { keys: ["1", "–", "5"], does: "Set the word's status" },
  { keys: ["K"], does: "Mark the word as known" },
  { keys: ["X"], does: "Ignore the word" },
  { keys: ["E"], does: "Edit the translation (Esc to leave the field)" },
  { keys: ["Space"], does: "Play / pause, if the part has audio" },
  { keys: ["Esc"], does: "Close the word window" },
  { keys: ["?"], does: "Show this list" },
];

type Press = Pick<KeyboardEvent, "key" | "code" | "shiftKey" | "ctrlKey" | "altKey" | "metaKey" | "repeat" | "isComposing">;

export function actionFor(e: Press): Action | null {
  if (e.ctrlKey || e.altKey || e.metaKey || e.isComposing) return null;
  const dir: Dir = e.shiftKey ? -1 : 1;
  switch (e.key) {
    case "ArrowRight":
      return e.shiftKey ? { do: "grow", dir: 1 } : { do: "step", dir: 1, kind: "word" };
    case "ArrowLeft":
      return e.shiftKey ? { do: "grow", dir: -1 } : { do: "step", dir: -1, kind: "word" };
    case "Escape":
      return { do: "close" };
    case "?":
      return { do: "help" };
    case " ":
      return e.shiftKey ? null : { do: "play" };
  }
  // Layouts without Latin letters (Russian), or with digits on Shift (French), go by the key's place.
  const digit = /^[1-5]$/.exec(e.key)?.[0] ?? (e.shiftKey ? undefined : /^Digit([1-5])$/.exec(e.code)?.[1]);
  if (digit) return { do: "status", status: Number(digit) };
  const letter = /^[a-z]$/i.test(e.key) ? e.key : /^[ -~]$/.test(e.key) ? undefined : /^Key([A-Z])$/.exec(e.code)?.[1];
  switch (letter?.toLowerCase()) {
    case "n":
      return { do: "step", dir, kind: "new" };
    case "l":
      return { do: "step", dir, kind: "learning" };
    case "k":
      return { do: "status", status: 99 };
    case "x":
      return { do: "status", status: 98 };
    case "e":
      return { do: "edit" };
  }
  return null;
}

/** What has the focus: a field takes every key but Esc; a button keeps Space; a player or slider also keeps the arrows. */
export type Focus = "field" | "slider" | "button" | "none";

export function focusOf(el: Element | null): Focus {
  if (!el?.closest) return "none";
  if (el.closest("audio, video, input[type=range]")) return "slider";
  if (el.closest("button, a[href], summary, [role=button], input[type=checkbox], input[type=radio], input[type=button]")) return "button";
  if (el.closest("input, textarea, select, [contenteditable]:not([contenteditable=false])")) return "field";
  return "none";
}

export function allowed(a: Action, focus: Focus): boolean {
  if (focus === "field") return a.do === "close";
  if (focus === "button") return a.do !== "play";
  if (focus === "slider") return a.do !== "play" && a.do !== "grow" && !(a.do === "step" && a.kind === "word");
  return true;
}

/** Holding a key down may only move. */
export const repeats = (a: Action) => a.do === "step" || a.do === "grow";

type Word = { isWord: boolean; status: number | null; sentence: number };

const stopsAt = (kind: Kind, status: number) =>
  kind === "word" || (kind === "new" ? status === 0 : status >= 1 && status <= 5);

/** The first matching word at or after `from` (at or before it, going back), or -1. A saved phrase is one unit, so one step. */
export function findWord<W extends Word>(
  units: W[],
  from: number,
  dir: Dir,
  kind: Kind = "word",
  statusOf: (u: W) => number = (u) => u.status ?? 0,
): number {
  for (let i = from; i >= 0 && i < units.length; i += dir) {
    if (units[i].isWord && stopsAt(kind, statusOf(units[i]))) return i;
  }
  return -1;
}

/** Said when a step finds nothing. `elsewhere`: there are such words in the other direction. */
export function nothingFound(kind: Kind, dir: Dir, elsewhere: boolean): string {
  if (kind === "word") return dir > 0 ? "This is the last word of the part" : "This is the first word of the part";
  const what = kind === "new" ? "new words" : "words you are learning";
  if (!elsewhere) return `No ${kind === "new" ? "other new words" : "other words you are learning"} in this part`;
  return `No more ${what} ${dir > 0 ? "after" : "before"} this one`;
}

/**
 * Where the moving end of a selection goes, one word on, or -1. A phrase stays inside the sentence it began in, because
 * the reader never recognises one across sentences; a mouse selection that already crosses one can still shrink.
 */
export function growTo(units: Word[], anchor: number, focus: number, dir: Dir): number {
  const i = findWord(units, focus + dir, dir);
  if (i < 0) return -1;
  const shrinks = Math.abs(i - anchor) < Math.abs(focus - anchor);
  return shrinks || units[i].sentence === units[anchor].sentence ? i : -1;
}

/** How far to scroll so that `box` lies between `top` and `bottom` with some room around it; 0 if it already does. */
export function scrollFor(box: { top: number; bottom: number }, top: number, bottom: number, room = 48): number {
  const pad = Math.max(0, Math.min(room, (bottom - top - (box.bottom - box.top)) / 2));
  if (box.top < top + pad) return box.top - top - pad;
  return Math.max(0, box.bottom - bottom + pad);
}
