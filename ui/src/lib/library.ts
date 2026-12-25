// What the Library shows and in which order (SPEC §3.3). No DOM, no store. Home words its covers the same way.
import type { HomeWork, Work } from "./api";
import { about, partName } from "./plan";

/** A work and the learner's place in it. No place: its text has not arrived from another device yet. */
export type Item = Work & { place: HomeWork | null };
export type State = "progress" | "new" | "finished";
export type Sort = "opened" | "added" | "title" | "short";
/** What to show; "" is everything. `pack` is a pack's id, or "none" for works that came from no pack. */
export type Show = { search: string; kind: string; state: State | ""; pack: string };

export const EVERYTHING: Show = { search: "", kind: "", state: "", pack: "" };
export const STATES: { id: State; title: string }[] = [
  { id: "progress", title: "In progress" },
  { id: "new", title: "Not started" },
  { id: "finished", title: "Finished" },
];
export const SORTS: { id: Sort; title: string }[] = [
  { id: "opened", title: "Recently opened" },
  { id: "added", title: "Recently added" },
  { id: "title", title: "Title, A to Z" },
  { id: "short", title: "Shortest first" },
];

export const stateOf = (i: Pick<Item, "place">): State => (i.place?.finished ? "finished" : (i.place?.readAt ?? null) !== null ? "progress" : "new");

/** Case and accents don't count in a search. */
const plain = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

export function shown(items: Item[], show: Show, sort: Sort): Item[] {
  const words = plain(show.search).split(/\s+/).filter(Boolean);
  const list = items.filter((i) => {
    if (show.kind && i.kind !== show.kind) return false;
    if (show.state && stateOf(i) !== show.state) return false;
    if (show.pack && (show.pack === "none" ? i.packId : i.packId !== show.pack)) return false;
    if (!words.length) return true;
    const title = plain(`${i.title} ${i.author ?? ""}`);
    return words.every((w) => title.includes(w));
  });
  const added = (a: Item, b: Item) => b.createdAt - a.createdAt;
  const { compare } = new Intl.Collator(items[0]?.language, { numeric: true });
  const order: Record<Sort, (a: Item, b: Item) => number> = {
    opened: (a, b) => (b.place?.readAt ?? 0) - (a.place?.readAt ?? 0) || added(a, b),
    added,
    title: (a, b) => compare(a.title, b.title) || added(a, b),
    // A recording without a text has no known length.
    short: (a, b) => (a.place?.words || Infinity) - (b.place?.words || Infinity) || added(a, b),
  };
  return list.sort((a, b) => order[sort](a, b) || 0);
}

/** The items by how far the learner is, empty groups left out. */
export const groups = (list: Item[]) => STATES.map((s) => ({ ...s, items: list.filter((i) => stateOf(i) === s.id) })).filter((g) => g.items.length);

/** Percent of its words read. */
export const share = (w: HomeWork) => (w.finished ? 100 : Math.min(100, Math.round((100 * w.wordsBefore) / Math.max(1, w.words))));

/** How long a work is. */
export const size = (w: HomeWork) => (w.words ? `${about(w.words).toLocaleString("en")} words` : w.media ? "No text yet" : "");

/** Where the learner is in it: the part, then how much of the whole. */
export const where = (w: HomeWork) => (w.finished ? "Finished" : [partName(w), w.words ? `${share(w)}% read` : ""].filter(Boolean).join(" · "));

/** The line under a cover. */
export const caption = (w: HomeWork | null) => (!w ? "Not synced yet" : w.readAt === null ? size(w) : where(w) || "Started");
