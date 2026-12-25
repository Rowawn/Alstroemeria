import { describe, expect, it } from "vitest";
import { actionFor, allowed, findWord, growTo, nothingFound, repeats, scrollFor, type Action } from "./reader-keys";

const press = (key: string, more: Partial<Parameters<typeof actionFor>[0]> = {}) =>
  actionFor({ key, code: "", shiftKey: false, ctrlKey: false, altKey: false, metaKey: false, repeat: false, isComposing: false, ...more });
const shift = { shiftKey: true };

describe("keys", () => {
  it("do what the list says", () => {
    expect(press("ArrowRight")).toEqual({ do: "step", dir: 1, kind: "word" });
    expect(press("ArrowLeft")).toEqual({ do: "step", dir: -1, kind: "word" });
    expect(press("ArrowRight", shift)).toEqual({ do: "grow", dir: 1 });
    expect(press("ArrowLeft", shift)).toEqual({ do: "grow", dir: -1 });
    expect(press("n")).toEqual({ do: "step", dir: 1, kind: "new" });
    expect(press("N", shift)).toEqual({ do: "step", dir: -1, kind: "new" });
    expect(press("l")).toEqual({ do: "step", dir: 1, kind: "learning" });
    expect(press("L", shift)).toEqual({ do: "step", dir: -1, kind: "learning" });
    for (const s of [1, 2, 3, 4, 5]) expect(press(String(s))).toEqual({ do: "status", status: s });
    expect(press("k")).toEqual({ do: "status", status: 99 });
    expect(press("x")).toEqual({ do: "status", status: 98 });
    expect(press("e")).toEqual({ do: "edit" });
    expect(press(" ")).toEqual({ do: "play" });
    expect(press("Escape")).toEqual({ do: "close" });
    expect(press("?", shift)).toEqual({ do: "help" });
  });
  it("go by Shift, not capitals, so Caps Lock changes nothing", () => {
    expect(press("N")).toEqual({ do: "step", dir: 1, kind: "new" });
    expect(press("n", shift)).toEqual({ do: "step", dir: -1, kind: "new" });
  });
  it("work on other keyboard layouts", () => {
    expect(press("т", { code: "KeyN" })).toEqual({ do: "step", dir: 1, kind: "new" }); // Russian
    expect(press("&", { code: "Digit1" })).toEqual({ do: "status", status: 1 }); // French
    expect(press("1", { code: "Digit1", ...shift })).toEqual({ do: "status", status: 1 });
    expect(press("!", { code: "Digit1", ...shift })).toBeNull();
    expect(press(",", { code: "KeyM" })).toBeNull();
    expect(press("b", { code: "KeyN" })).toBeNull(); // Dvorak: the letter counts
  });
  it("leave everything else to the system", () => {
    for (const m of ["ctrlKey", "altKey", "metaKey", "isComposing"]) expect(press("k", { [m]: true })).toBeNull();
    for (const k of ["0", "6", "a", "Enter", "Tab", "ArrowDown", "PageDown"]) expect(press(k)).toBeNull();
    expect(press(" ", shift)).toBeNull();
  });
  it("yield to what has the focus", () => {
    const [step, next, play, close, status] = [press("ArrowRight")!, press("n")!, press(" ")!, press("Escape")!, press("3")!];
    const passing = (f: Parameters<typeof allowed>[1]) => ([step, next, play, close, status] as Action[]).map((a) => allowed(a, f));
    expect(passing("none")).toEqual([true, true, true, true, true]);
    expect(passing("field")).toEqual([false, false, false, true, false]);
    expect(passing("button")).toEqual([true, true, false, true, true]);
    expect(passing("slider")).toEqual([false, true, false, true, true]);
  });
  it("only move when held", () => {
    expect([press("ArrowRight")!, press("ArrowLeft", shift)!, press("l")!].every(repeats)).toBe(true);
    expect([press("3")!, press(" ")!, press("?")!].some(repeats)).toBe(false);
  });
});

// "Ayer hablaron. Dar a luz es, eso!" with "Dar a luz" saved as one phrase.
const u = (isWord: boolean, status: number | null, sentence: number) => ({ isWord, status, sentence });
const units = [
  u(true, 0, 0), u(false, null, 0), u(true, 3, 0), u(false, null, 0),
  u(true, 1, 1), u(false, null, 1), u(true, 0, 1), u(false, null, 1), u(true, 99, 1), u(false, null, 1),
];

describe("finding words", () => {
  it("steps over spaces and punctuation, and a phrase in one step", () => {
    expect(findWord(units, 1, 1)).toBe(2);
    expect(findWord(units, 3, 1)).toBe(4);
    expect(findWord(units, 5, 1)).toBe(6);
    expect(findWord(units, 3, -1)).toBe(2);
  });
  it("stops at both ends instead of going round", () => {
    expect(findWord(units, 9, 1)).toBe(-1);
    expect(findWord(units, -1, -1)).toBe(-1);
    expect(findWord([], 0, 1)).toBe(-1);
  });
  it("finds new words and words being learned", () => {
    expect(findWord(units, 1, 1, "new")).toBe(6);
    expect(findWord(units, 7, 1, "new")).toBe(-1);
    expect(findWord(units, 5, -1, "new")).toBe(0);
    expect(findWord(units, 0, 1, "learning")).toBe(2);
    expect(findWord(units, 5, 1, "learning")).toBe(-1);
  });
  it("uses a status that is still being saved", () => {
    expect(findWord(units, 1, 1, "new", (w) => (w === units[6] ? 3 : (w.status ?? 0)))).toBe(-1);
  });
  it("says why it stayed", () => {
    expect(nothingFound("word", 1, true)).toBe("This is the last word of the part");
    expect(nothingFound("new", 1, true)).toBe("No more new words after this one");
    expect(nothingFound("learning", -1, false)).toBe("No other words you are learning in this part");
  });
});

describe("growing a phrase", () => {
  it("grows, shrinks back and passes its start", () => {
    expect(growTo(units, 4, 4, 1)).toBe(6);
    expect(growTo(units, 4, 6, 1)).toBe(8);
    expect(growTo(units, 4, 8, -1)).toBe(6);
    expect(growTo(units, 6, 6, -1)).toBe(4);
  });
  it("stays in its sentence, but a mouse selection across sentences can shrink", () => {
    expect(growTo(units, 4, 4, -1)).toBe(-1);
    expect(growTo(units, 2, 2, 1)).toBe(-1);
    expect(growTo(units, 0, 6, -1)).toBe(4);
    expect(growTo(units, 0, 4, 1)).toBe(-1);
  });
});

describe("scrolling to a word", () => {
  it("moves only as far as needed", () => {
    expect(scrollFor({ top: 300, bottom: 320 }, 0, 800)).toBe(0);
    expect(scrollFor({ top: 790, bottom: 810 }, 0, 800)).toBe(58);
    expect(scrollFor({ top: 90, bottom: 110 }, 100, 800)).toBe(-58);
  });
  it("centres a word in a gap too small for the room around it", () => {
    expect(scrollFor({ top: 500, bottom: 520 }, 100, 160)).toBe(380);
  });
});
