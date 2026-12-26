import { beforeEach, describe, expect, it, vi } from "vitest";

const calls: [string, Record<string, unknown>][] = [];
const answers: Record<string, (a: any) => unknown> = {};
vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (cmd: string, args: Record<string, unknown>) => {
    calls.push([cmd, structuredClone(args)]);
    return answers[cmd]?.(args);
  },
}));

import { advice, Setup } from "./setup.svelte";

const page = (at: number, end = at + 50) => ({ start: at, end, words: Array.from({ length: end - at }, (_, i) => ({ text: `w${at + i}`, key: `w${at + i}` })) });
const last = (cmd: string) => calls.findLast((c) => c[0] === cmd)?.[1];
let round = 0;

beforeEach(() => {
  calls.length = 0;
  round = 0;
  Object.assign(answers, {
    setup_state: () => ({ marked: 0, ownList: "a.txt", package: null, batches: [] }),
    setup_list: () => ({ words: 5000 }),
    setup_questions: () => (round++, Array.from({ length: 20 }, (_, i) => ({ text: `q${round}-${i}`, rank: i % 4 === 3 ? null : i * 10 }))),
    setup_estimate: () => ({ known: 1000, low: 700, high: 1500, wholeList: false, start: 400, invented: 10, inventedYes: 0 }),
    setup_page: ({ at, before }: any) => (before ? page(Math.max(0, at - 50), at) : page(at, Math.min(at + 50, 5000))),
    setup_preview: () => ({ words: 3 }),
    setup_save: () => ({ marked: 1234, undo: "7" }),
    setup_undo: () => 1234,
  });
});

describe("the quick check", () => {
  it("asks two rounds, the second made from the first, and ends with an estimate", async () => {
    const s = new Setup("es");
    await s.start();
    expect([s.stage, s.questions.length]).toEqual(["check", 20]);
    for (let i = 0; i < 20; i++) await s.answer(i < 10);
    expect([s.stage, s.at, s.questions.length]).toEqual(["check", 20, 40]);
    const second = last("setup_questions")!;
    expect((second.answers as unknown[]).length).toBe(20);
    expect((second.shown as string[])[19]).toBe("q1-19");
    for (let i = 0; i < 20; i++) await s.answer(false);
    expect(s.stage).toBe("estimate");
    expect((last("setup_estimate")!.answers as unknown[]).length).toBe(40);
  });

  it("goes back to change an answer without asking for new words", async () => {
    const s = new Setup("es");
    await s.start();
    for (let i = 0; i < 20; i++) await s.answer(true);
    s.back();
    s.back();
    expect(s.at).toBe(18);
    await s.answer(false);
    await s.answer(false);
    expect([s.at, s.questions.length, s.questions[18].yes]).toEqual([20, 40, false]);
    s.at = 0;
    s.back();
    expect(s.at).toBe(0);
  });

  it("can stop once there are enough answers, and takes one answer for two quick presses", async () => {
    const s = new Setup("es");
    await s.start();
    await Promise.all([s.answer(true), s.answer(true)]);
    expect(s.at).toBe(1);
    for (let i = 0; i < 13; i++) await s.answer(true);
    expect(s.canStop).toBe(false); // 11 real ones, the others invented
    await s.answer(true);
    expect(s.canStop).toBe(true);
    await s.stop();
    expect(s.stage).toBe("estimate");
  });

  it("says what went wrong and stays where it is", async () => {
    answers.setup_list = () => {
      throw "there is no frequency list for this language";
    };
    const s = new Setup("es");
    await s.start();
    expect([s.stage, s.error, s.busy]).toEqual(["start", "there is no frequency list for this language", false]);
  });
});

describe("the sweep", () => {
  const swept = async () => {
    const s = new Setup("es");
    await s.start();
    for (let i = 0; i < 40; i++) await s.answer(true);
    await s.sweep();
    return s;
  };

  it("takes every page that was shown, and easier ones before the first", async () => {
    const s = await swept();
    s.toggle("w401");
    s.toggle("w402");
    s.toggle("w402");
    await s.next();
    await s.next();
    await s.before();
    await s.review("sweep");
    expect(last("setup_preview")!.pick).toMatchObject({ from: "sweep", total: 5000, start: 400, end: 550, unknown: ["w401"] });
    s.stage = "sweep";
    await s.before();
    await s.before();
    expect([s.page, s.pages[0].start]).toEqual([0, 350]);
    await s.review("sweep");
    expect(last("setup_preview")!.pick).toMatchObject({ start: 350, end: 550 });
  });

  it("saves only when told to, and undoes the whole of it", async () => {
    const s = await swept();
    await s.review("sweep");
    expect(calls.some((c) => c[0] === "setup_save")).toBe(false);
    await s.save();
    expect([s.stage, s.done, s.pages.length]).toEqual(["start", "1,234 words are now marked as known.", 0]);
    await s.undo("7");
    expect(last("setup_undo")).toEqual({ undo: "7" });
    expect(s.done).toMatch(/^Undone: 1,234 words are new again/);
  });

  it("keeps a pasted list apart from a sweep under way", async () => {
    const s = await swept();
    s.text = "casa";
    await s.review("paste");
    expect(last("setup_preview")!.pick).toEqual({ from: "pasted", text: "casa" });
    await s.save();
    expect([s.text, s.pages.length]).toEqual(["", 1]);
  });

  it("advises easier words or an end", () => {
    const some = (n: number) => new Set(page(400).words.slice(0, n).map((w) => w.key));
    expect(advice(page(400), some(10), true)).toBe(null);
    expect(advice(page(400), some(11), true)).toBe("easier");
    expect(advice(page(0), some(0), true)).toBe(null);
    expect(advice(page(400), some(20), false)).toBe(null);
    expect(advice(page(400), some(26), false)).toBe("finish");
  });
});
