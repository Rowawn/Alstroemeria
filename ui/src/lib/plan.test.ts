import { describe, expect, it } from "vitest";
import type { HomeOverview, HomeWork } from "./api";
import { about, canChange, change, clock, describe as say, follow, front, makePlan, partName, shelves, takeFirst, type Can, type Plan } from "./plan";
import { muteFor } from "./quiet";

const can: Can = { review: true, practice: true, quiet: false };
const quiet: Can = { ...can, quiet: true };

function work(id: string, over: Partial<HomeWork> = {}): HomeWork {
  return {
    id, title: id, kind: "epub", createdAt: 0, words: 5000, partCount: 5, partId: `${id}-p`, partTitle: null, partIndex: 0, offset: 0,
    wordsBefore: 0, media: false, timed: false, mediaMs: null, mediaLeftMs: null, finished: false, readAt: null, ...over,
  };
}
const sound = { kind: "audio", media: true, timed: true, mediaMs: 372_000, mediaLeftMs: 600_000 };
const book = work("book", { readAt: 9, partIndex: 1, wordsBefore: 1000 });
const podcast = work("podcast", { readAt: 8, ...sound });
const article = work("article", { readAt: 7, partCount: 1, words: 800 });
const fresh = work("fresh", { createdAt: 5, words: 300 });
const over = (works: HomeWork[], o: Partial<HomeOverview> = {}): HomeOverview => ({
  day: 1, works, week: [0, 0, 0, 0, 0, 0, 0], wordsPerMinute: { value: 100, own: false }, secondsPerCard: { value: 10, own: false },
  reviews: 0, shadowed: 0, listened: {}, due: 0, held: 0, ...o,
});
const o = over([fresh, article, podcast, book], { held: 9 });
const kinds = (p: Plan) => p.steps.map((s) => `${s.kind} ${s.work}`.trim());
const total = (p: Plan) => p.steps.reduce((n, s) => n + s.minutes, 0);

describe("the plan", () => {
  it("fills 5, 15 and 30 minutes, starting with reviews and going on where the learner is", () => {
    expect(kinds(makePlan(o, 6, 5, can))).toEqual(["review", "read book"]);
    expect(kinds(makePlan(o, 6, 15, can))).toEqual(["review", "read book", "listen podcast"]);
    expect(kinds(makePlan(o, 6, 30, can))).toEqual(["review", "read book", "listen podcast", "shadow podcast"]);
    for (const n of [5, 15, 30] as const) expect(total(makePlan(o, 6, n, can))).toBe(n);
  });
  it("in Quiet reads instead of listening and adds meanings instead of shadowing", () => {
    expect(kinds(makePlan(o, 6, 30, quiet))).toEqual(["review", "read book", "read article", "meanings"]);
    expect(kinds(makePlan(over([podcast]), 0, 15, quiet))).toEqual(["read podcast"]);
    expect(makePlan(over([work("bare", { ...sound, words: 0 })]), 0, 15, quiet).steps).toEqual([]);
    expect(kinds(makePlan({ ...o, held: 0 }, 0, 30, quiet))).toEqual(["read book", "read article"]);
  });
  it("takes only as many of many cards as fit", () => {
    const [review] = makePlan(o, 500, 15, can).steps;
    expect([review.goal, review.minutes]).toEqual([30, 5]);
    expect(say(review, o, 500).title).toBe("Review 30 of 500 cards");
    expect(makePlan(over([]), 500, 15, can).steps).toMatchObject([{ kind: "review", goal: 90, minutes: 15 }]);
  });
  it("works with nothing, one item, and a short one", () => {
    expect(makePlan(over([]), 0, 30, can).steps).toEqual([]);
    expect(makePlan(over([work("done", { finished: true, readAt: 3 })]), 0, 15, can).steps).toEqual([]);
    expect(makePlan(over([book]), 0, 15, can).steps).toMatchObject([{ kind: "read", minutes: 15, goal: 1500, from: 1000 }]);
    expect(makePlan(over([fresh]), 0, 15, can).steps).toMatchObject([{ minutes: 3, goal: 300 }]);
    expect(makePlan(over([work("bare", { ...sound, timed: false, words: 0, mediaMs: null, mediaLeftMs: null })]), 0, 30, can).steps).toMatchObject([{ kind: "listen", minutes: 30 }]);
  });
  it("gives the time a short item leaves over to a longer one", () => {
    const short = work("clip", { readAt: 8, ...sound, partCount: 1, mediaLeftMs: 60_000 });
    expect(makePlan(over([book, short]), 0, 15, can).steps.map((s) => s.minutes)).toEqual([14, 1]);
  });
  it("adds items until the time is about what was chosen, when all of them are short", () => {
    const clip = work("clip", { readAt: 9, ...sound, partCount: 1, mediaLeftMs: 60_000 });
    const shorts = [1, 2, 3, 4].map((i) => work(`s${i}`, { createdAt: i, partCount: 1, words: 400 }));
    const plan = makePlan(over([clip, ...shorts]), 12, 15, can);
    expect(plan.steps[0]).toMatchObject({ kind: "review", minutes: 2 });
    expect(total(plan)).toBeGreaterThanOrEqual(13);
    expect(total(plan)).toBeLessThanOrEqual(15);
    expect(makePlan(over(shorts), 0, 5, can).steps.map((s) => s.minutes)).toEqual([4, 1]);
    // Many tiny ones: no endless list.
    const tiny = Array.from({ length: 30 }, (_, i) => work(`t${i}`, { partCount: 1, words: 90 }));
    expect(makePlan(over(tiny), 0, 30, can).steps.length).toBeLessThanOrEqual(6);
    // One short text and many cards: more cards.
    expect(makePlan(over([shorts[0]]), 500, 15, can).steps.map((s) => s.minutes)).toEqual([11, 4]);
  });
  it("leaves out Review and Practice when they are turned off", () => {
    expect(kinds(makePlan(o, 6, 30, { review: false, practice: false, quiet: false }))).toEqual(["read book", "listen podcast"]);
  });
});

describe("during the day", () => {
  const plan = makePlan(o, 6, 15, can);
  it("marks steps done by what happened, and keeps them so", () => {
    const works = [article, podcast, { ...book, wordsBefore: 1000 + plan.steps[1].goal * 0.8 }];
    const later = { ...o, works, reviews: 6, listened: { podcast: plan.steps[2].goal } };
    expect(follow(plan, later, 0, can).steps.map((s) => s.done)).toEqual([true, true, true]);
    expect(follow(plan, { ...o, reviews: 3 }, 3, can).steps[0].done).toBe(false);
    const done = follow(plan, later, 0, can);
    expect(follow(done, o, 9, can)).toEqual(done);
  });
  it("counts finishing an item as done, whatever was left", () => {
    const p = follow(plan, { ...o, works: [article, podcast, { ...book, finished: true }] }, 6, can);
    expect(p.steps[1]).toMatchObject({ work: "book", done: true });
  });
  it("is new on a new day, with the same length", () => {
    const p = follow({ ...makePlan(o, 6, 30, can), steps: [] }, { ...o, day: 2 }, 0, can);
    expect([p.day, p.minutes, p.steps[0].kind]).toEqual([2, 30, "read"]);
  });
  it("is made again without an item that is gone, or reviews that were taken away, and keeps what is done", () => {
    const read = follow(plan, { ...o, reviews: 6 }, 0, can);
    const p = follow(read, { ...o, reviews: 6, works: [article, podcast] }, 0, can);
    expect(kinds(p)).toEqual(["review", "listen podcast", "read article"]);
    expect(p.steps.map((s) => s.done)).toEqual([true, false, false]);
    expect(kinds(follow(plan, o, 0, can))).toEqual(["read book", "listen podcast"]);
  });
  it("gets longer by what is missing", () => {
    const done = { ...plan, steps: plan.steps.map((s) => ({ ...s, done: true })) };
    const p = makePlan(o, 0, 30, can, done);
    expect(kinds(p).slice(3)).toEqual(["read article", "shadow podcast"]);
    expect(total(p)).toBe(28);
    expect(makePlan(o, 0, 5, can, done).steps).toHaveLength(3);
  });
  it("Do this now puts a step first", () => {
    expect(kinds(takeFirst(plan, plan.steps[2]))).toEqual(["listen podcast", "review", "read book"]);
  });
});

describe("Change", () => {
  const plan = makePlan(o, 6, 15, can);
  it("goes through all other items of the kind first, and comes back", () => {
    let p = plan;
    const seen = [1, 2, 3].map(() => (p = change(p, p.steps[1], o, can)).steps[1].work);
    expect(seen).toEqual(["article", "fresh", "book"]);
    expect(p.steps[1].minutes).toBe(plan.steps[1].minutes);
  });
  it("works for listening, with something to read when there is no other recording", () => {
    expect(change(plan, plan.steps[2], o, can).steps[2]).toMatchObject({ kind: "read", work: "article", slot: "listen" });
    const two = { ...o, works: [...o.works, work("radio", sound)] };
    expect(change(plan, plan.steps[2], two, can).steps[2]).toMatchObject({ kind: "listen", work: "radio" });
  });
  it("is not offered when there is nothing else, and is remembered when the plan is made again", () => {
    const one = over([book]);
    const p = makePlan(one, 0, 15, can);
    expect(canChange(p, p.steps[0], one, can)).toBe(false);
    expect(canChange(plan, plan.steps[0], o, can)).toBe(false);
    const swapped = change(plan, plan.steps[1], o, can);
    expect(kinds(makePlan(o, 6, 30, can, swapped))).toContain("read article");
  });
});

describe("what Home shows", () => {
  it("continues with the last one read, else starts with the shortest", () => {
    expect(front(o)?.id).toBe("book");
    expect(front(over([work("long"), fresh]))?.id).toBe("fresh");
    expect(front(over([{ ...book, finished: true }]))).toBeNull();
  });
  it("leaves what is named above out of the rows", () => {
    const row = (p: Plan) => { const s = shelves(o, p.steps); return [s.started.map((w) => w.id), s.waiting.map((w) => w.id)]; };
    expect(row(makePlan(o, 6, 15, can))).toEqual([["article"], ["fresh"]]);
    expect(row(makePlan(o, 6, 5, can))).toEqual([["podcast", "article"], ["fresh"]]);
  });
  it("says what a step is", () => {
    const p = makePlan(o, 6, 30, can);
    expect(p.steps.map((s) => say(s, o, 6))).toEqual([
      { title: "Review 6 cards", foreign: false, detail: "About 1 minute" },
      { title: "book", foreign: true, detail: "Read · Part 2 of 5 · about 1,200 words, 12 minutes" },
      { title: "podcast", foreign: true, detail: "Listen from 6:12 · Part 1 of 5 · about 12 minutes" },
      { title: "podcast", foreign: true, detail: "Shadow 5 lines · Part 1 of 5 · about 5 minutes, uses the microphone" },
    ]);
    expect(partName(article)).toBe("");
    expect([7, 43, 317, 1234, 12345].map(about)).toEqual([10, 40, 300, 1200, 12000]);
    expect([clock(372_000), clock(3_723_000)]).toEqual(["6:12", "1:02:03"]);
  });
});

it("Quiet takes back its own mute and no other", () => {
  expect([muteFor(true, false), muteFor(true, true), muteFor(true, "quiet"), muteFor(true, "unquiet")]).toEqual(["quiet", null, null, "quiet"]);
  expect([muteFor(false, "quiet"), muteFor(false, true), muteFor(false, false), muteFor(false, "unquiet")]).toEqual([false, null, null, false]);
});
