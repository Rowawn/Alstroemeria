// What the word editor holds: the word as it was loaded, and what the user made of it (SPEC §7). Pure functions; the
// component only carries them out. Only changes are saved, so a newer value from a sync or an extension is never overwritten.
import type { ParentEdits, Term, TermView } from "./api";
import { sameTerm, withParent } from "./words";

export type Fields = { translation: string; notes: string; parents: string[] };
export type TextField = "translation" | "notes";
export type Draft = {
  /** What the app stored, as far as the fields know. A field is edited when it differs from this. */
  stored: Fields;
  now: Fields;
  /** The parent the app suggests, shown but not saved yet; "" if none. It isn't in `now.parents`. */
  proposed: string;
  /** A suggestion the user took away. */
  declined: string;
};
export type Edits = { patch: { translation?: string; notes?: string }; parents: ParentEdits };

const TEXTS: TextField[] = ["translation", "notes"];
const has = (list: string[], text: string) => list.some((x) => sameTerm(x, text));
const without = (list: string[], gone: string[]) => list.filter((x) => !has(gone, x));

export const fieldsOf = (t: Term | null): Fields => ({
  translation: t?.translation ?? "",
  notes: t?.notes ?? "",
  parents: t?.parents.map((p) => p.text) ?? [],
});

export const emptyDraft = (): Draft => ({ stored: fieldsOf(null), now: fieldsOf(null), proposed: "", declined: "" });

export const openDraft = (v: TermView): Draft => ({
  stored: fieldsOf(v.term),
  now: fieldsOf(v.term),
  proposed: v.proposedParent ?? "",
  declined: "",
});

/** The parents to show. */
export const shownParents = (d: Draft) => (d.proposed ? [d.proposed, ...d.now.parents] : d.now.parents);

export const addParent = (d: Draft, text: string): Draft =>
  sameTerm(d.proposed, text) ? d : { ...d, now: { ...d.now, parents: withParent(d.now.parents, text) } };

export function removeParent(d: Draft, text: string): Draft {
  if (d.proposed && sameTerm(d.proposed, text)) return { ...d, proposed: "", declined: text };
  return { ...d, now: { ...d.now, parents: without(d.now.parents, [text]) } };
}

/**
 * What to save: the fields the user changed, and the suggested parent. `pending` are saves not answered yet. They may or may
 * not be stored, so what they touched is sent again: typing "cat", saving, clearing the field and saving must end up empty.
 */
export function editsOf(d: Draft, pending: Edits[] = []): Edits {
  const patch: Edits["patch"] = {};
  for (const f of TEXTS) if (d.now[f] !== d.stored[f] || pending.some((p) => p.patch[f] !== undefined)) patch[f] = d.now[f];
  const maybeGone = pending.flatMap((p) => p.parents.remove);
  const maybeThere = pending.flatMap((p) => [...p.parents.add, ...(p.parents.proposed ? [p.parents.proposed] : [])]);
  const known = maybeThere.reduce(withParent, d.stored.parents);
  return {
    patch,
    parents: {
      add: d.now.parents.filter((p) => !has(d.stored.parents, p) || has(maybeGone, p)),
      remove: without(known, shownParents(d)),
      proposed: d.proposed || null,
    },
  };
}

/** The draft after `e` was stored. The user may have typed on meanwhile; that stays an edit. */
export function settle(d: Draft, e: Edits): Draft {
  const parents = e.parents.add.reduce(withParent, without(d.stored.parents, e.parents.remove));
  return { ...d, stored: { ...d.stored, ...e.patch, parents } };
}

/**
 * Take over a newer version of the word. Edited fields stay, and so does `held`, the field the cursor is in, even if nothing
 * was typed yet. Parents the user added or removed stay added or removed; the others follow `fresh`.
 */
export function merge(d: Draft, fresh: Fields, proposed: string | null, held?: TextField | null): Draft {
  const stored = { ...d.stored, parents: fresh.parents };
  const added = without(d.now.parents, d.stored.parents);
  const removed = without(d.stored.parents, d.now.parents);
  const now = { ...d.now, parents: added.reduce(withParent, without(fresh.parents, removed)) };
  for (const f of TEXTS) if (f !== held && d.now[f] === d.stored[f]) stored[f] = now[f] = fresh[f];
  const p = proposed ?? "";
  return { ...d, stored, now, proposed: p && !sameTerm(p, d.declined) && !has(now.parents, p) ? p : "" };
}
