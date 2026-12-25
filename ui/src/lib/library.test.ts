import { describe, expect, it } from "vitest";
import type { HomeWork } from "./api";
import { caption, EVERYTHING, groups, shown, stateOf, type Item } from "./library";

const place = (over: Partial<HomeWork>): HomeWork =>
  ({ words: 1000, partCount: 1, partTitle: null, partIndex: 0, wordsBefore: 0, media: false, finished: false, readAt: null, ...over }) as HomeWork;
let n = 0;
const item = (title: string, over: Partial<Item> = {}, at: Partial<HomeWork> | null = {}): Item =>
  ({ id: title, title, language: "es", kind: "text", author: null, packId: null, createdAt: ++n, ...over, place: at && place(at) }) as Item;
const titles = (l: Item[]) => l.map((i) => i.title);

const items = [
  item("Árboles", { kind: "epub", author: "Inés Arriaga" }, { readAt: 5, wordsBefore: 100, words: 9000 }),
  item("zapatos", { packId: "p" }, { words: 0, media: true }),
  item("Capítulo 10", {}, { finished: true, readAt: 9, words: 300 }),
  item("Capítulo 2", { kind: "epub" }, { words: 500 }),
  item("Lejos", {}, null),
];

describe("the library", () => {
  it("knows how far each item is, also one whose text has not arrived", () => {
    expect(items.map(stateOf)).toEqual(["progress", "new", "finished", "new", "new"]);
    expect(groups(items).map((g) => [g.title, g.items.length])).toEqual([["In progress", 1], ["Not started", 3], ["Finished", 1]]);
    expect(groups([])).toEqual([]);
  });
  it("sorts by last opened, added, title and length", () => {
    expect(titles(shown(items, EVERYTHING, "opened"))).toEqual(["Capítulo 10", "Árboles", "Lejos", "Capítulo 2", "zapatos"]);
    expect(titles(shown(items, EVERYTHING, "added"))).toEqual(["Lejos", "Capítulo 2", "Capítulo 10", "zapatos", "Árboles"]);
    expect(titles(shown(items, EVERYTHING, "title"))).toEqual(["Árboles", "Capítulo 2", "Capítulo 10", "Lejos", "zapatos"]);
    // What has no known length goes last.
    expect(titles(shown(items, EVERYTHING, "short"))).toEqual(["Capítulo 10", "Capítulo 2", "Árboles", "Lejos", "zapatos"]);
  });
  it("finds words of the title or author in any order, whatever their case and accents", () => {
    const find = (search: string) => titles(shown(items, { ...EVERYTHING, search }, "title"));
    expect(find("arboles")).toEqual(["Árboles"]);
    expect(find("10 CAPITULO")).toEqual(["Capítulo 10"]);
    expect(find(" ines ")).toEqual(["Árboles"]);
    expect(find("nada")).toEqual([]);
  });
  it("filters by kind, state and pack together", () => {
    const only = (over: object) => titles(shown(items, { ...EVERYTHING, ...over }, "title"));
    expect(only({ kind: "epub" })).toEqual(["Árboles", "Capítulo 2"]);
    expect(only({ kind: "epub", state: "new" })).toEqual(["Capítulo 2"]);
    expect(only({ pack: "p" })).toEqual(["zapatos"]);
    expect(only({ pack: "none" })).toHaveLength(4);
  });
  it("says where the learner is, or how long an item is", () => {
    const say = (at: Partial<HomeWork>) => caption(place(at));
    expect(say({})).toBe("1,000 words");
    expect(say({ words: 0, media: true })).toBe("No text yet");
    expect(say({ readAt: 1, wordsBefore: 250 })).toBe("25% read");
    expect(say({ readAt: 1, wordsBefore: 250, partCount: 4, partIndex: 1 })).toBe("Part 2 of 4 · 25% read");
    expect(say({ readAt: 1, finished: true, partCount: 4 })).toBe("Finished");
    expect(say({ readAt: 1, words: 0, media: true })).toBe("Started");
    expect(caption(null)).toBe("Not synced yet");
  });
});
