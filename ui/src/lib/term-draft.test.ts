import { describe, expect, it } from "vitest";
import type { Term, TermView } from "./api";
import { addParent, editsOf, fieldsOf, merge, openDraft, removeParent, settle, shownParents, type Draft, type Edits, type Fields } from "./term-draft";

const fields = (f: Partial<Fields> = {}): Fields => ({ translation: "", notes: "", parents: [], ...f });
const open = (f: Partial<Fields> = {}, proposedParent: string | null = null): Draft => {
  const { translation, notes, parents } = fields(f);
  const term = { translation, notes, parents: parents.map((text) => ({ id: text, text })) } as unknown as Term;
  return openDraft({ term, proposedParent } as TermView);
};
const type = (d: Draft, f: Partial<Fields>): Draft => ({ ...d, now: { ...d.now, ...f } });
const none: Edits = { patch: {}, parents: { add: [], remove: [], proposed: null } };

/** The core's save (alst_srs::link::save_word), for a word that already has a status. */
const store = (s: Fields, e: Edits): Fields => settle({ stored: s, now: s, proposed: "", declined: "" }, e).stored;

describe("what a save sends", () => {
  it("is nothing for an untouched word", () => {
    expect(editsOf(open({ translation: "cat", notes: "n", parents: ["gato"] }))).toEqual(none);
  });
  it("is only the field that was changed, also when it was cleared", () => {
    const d = open({ translation: "cat", notes: "n" });
    expect(editsOf(type(d, { translation: "" })).patch).toEqual({ translation: "" });
    expect(editsOf(type(d, { notes: "m" })).patch).toEqual({ notes: "m" });
  });
  it("names only the parents added or removed", () => {
    const d = open({ parents: ["ir", "ser"] });
    expect(editsOf(addParent(d, "irse")).parents).toEqual({ add: ["irse"], remove: [], proposed: null });
    expect(editsOf(removeParent(d, "ser")).parents).toEqual({ add: [], remove: ["ser"], proposed: null });
    expect(editsOf(addParent(removeParent(d, "ser"), "Ser"))).toEqual(none);
  });
  it("has the proposed parent until the user takes it away", () => {
    const d = open({}, "hablar");
    expect(editsOf(d).parents).toEqual({ add: [], remove: [], proposed: "hablar" });
    expect(editsOf(addParent(d, "Hablar")).parents.add).toEqual([]);
    expect(editsOf(removeParent(d, "hablar"))).toEqual(none);
  });
  it("repeats what an unanswered save touched", () => {
    const typed = type(open(), { translation: "cat" });
    const first = editsOf(typed);
    expect(editsOf(type(typed, { translation: "" }), [first]).patch).toEqual({ translation: "" });
    const added = addParent(open({ parents: ["ser"] }), "ir");
    expect(editsOf(removeParent(added, "ir"), [editsOf(added)]).parents.remove).toEqual(["ir"]);
    const removed = removeParent(open({ parents: ["ser"] }), "ser");
    expect(editsOf(addParent(removed, "ser"), [editsOf(removed)]).parents.add).toEqual(["ser"]);
    const proposed = open({}, "hablar");
    expect(editsOf(removeParent(proposed, "hablar"), [editsOf(proposed)]).parents.remove).toEqual(["hablar"]);
  });
});

describe("newer data (review 1, finding 4)", () => {
  it("(a) a status key keeps the translation an automatic card filled in", () => {
    const d = open();
    const filled = fields({ translation: "cat" });
    expect(store(filled, editsOf(d))).toEqual(filled); // the key was faster than the news
    const shown = merge(d, filled, null);
    expect(shown.now.translation).toBe("cat");
    expect(store(filled, editsOf(shown))).toEqual(filled);
  });
  it("(b) a status key keeps the translation and parent a sync brought", () => {
    const d = open({ notes: "mine" });
    const synced = fields({ translation: "went", notes: "mine", parents: ["ir"] });
    expect(store(synced, editsOf(d))).toEqual(synced);
    expect(merge(d, synced, null).now).toEqual(synced);
  });
  it("a proposal goes when the word got a parent, and stays away once declined", () => {
    const d = open({}, "hablar");
    expect(shownParents(merge(d, fields({ parents: ["ir"] }), null))).toEqual(["ir"]);
    expect(shownParents(merge(removeParent(d, "hablar"), fields(), "hablar"))).toEqual([]);
    expect(shownParents(merge(open(), fields(), "hablar"))).toEqual(["hablar"]);
  });
  it("never replaces an edited field, or the one with the cursor", () => {
    const synced = fields({ translation: "cat", notes: "new" });
    const typed = merge(type(open(), { translation: "ca" }), synced, null);
    expect(typed.now).toEqual(fields({ translation: "ca", notes: "new" }));
    expect(editsOf(typed).patch).toEqual({ translation: "ca" });
    const held = merge(open(), synced, null, "translation");
    expect(held.now.translation).toBe("");
    expect(editsOf(held).patch).toEqual({}); // nothing typed: nothing to save
    expect(merge(held, synced, null).now.translation).toBe("cat"); // the cursor left
  });
  it("typing undone by hand is no edit", () => {
    const typed = merge(type(open(), { translation: "x" }), fields({ translation: "cat" }), null);
    expect(editsOf(type(typed, { translation: "" }))).toEqual(none);
  });
  it("keeps the user's parent changes and follows the others", () => {
    const d = addParent(removeParent(open({ parents: ["ir", "ser"] }), "ser"), "irse");
    const m = merge(d, fields({ parents: ["ser", "estar"] }), null);
    expect(m.now.parents).toEqual(["estar", "irse"]);
    expect(editsOf(m).parents).toEqual({ add: ["irse"], remove: ["ser"], proposed: null });
  });
});

describe("after a save", () => {
  it("nothing is left to save, and the proposed parent is a parent", () => {
    const d = type(open({}, "hablar"), { translation: "to talk" });
    const saved = merge(settle(d, editsOf(d)), fields({ translation: "to talk", parents: ["hablar"] }), null);
    expect(shownParents(saved)).toEqual(["hablar"]);
    expect(editsOf(saved)).toEqual(none);
  });
  it("text typed meanwhile is still an edit", () => {
    const d = type(open(), { translation: "cat" });
    const later = type(d, { translation: "cat, tomcat" });
    const saved = merge(settle(later, editsOf(d)), fields({ translation: "cat" }), null);
    expect(editsOf(saved).patch).toEqual({ translation: "cat, tomcat" });
  });
  it("a missing term has empty fields", () => expect(fieldsOf(null)).toEqual(fields()));
});
