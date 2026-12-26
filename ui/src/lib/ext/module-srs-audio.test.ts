// Review's sound rules (SPEC §11.9) with a fake player: nothing here makes sound.
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../../..");

describe("module.srs audio", () => {
  let log: string[];
  let seen: { muted: boolean; countdown: number }[];
  let audio: any;

  beforeEach(async () => {
    vi.useFakeTimers();
    log = [];
    seen = [];
    const { createReviewAudio } = await import(/* @vite-ignore */ join(root, "extensions/module-srs/audio.js"));
    audio = createReviewAudio({
      start: (s: string) => (log.push(`play ${s}`), () => log.push(`stop ${s}`)),
      onChange: (s: any) => seen.push(s),
    });
    expect(audio.muted).toBe(true); // until told otherwise
    audio.setMuted(false);
    audio.newSession();
    seen = [];
  });
  afterEach(() => vi.useRealTimers());

  it("counts down 3-2-1 before the first sound of a session, then plays at once", () => {
    audio.autoplay("a");
    expect(seen.at(-1)).toEqual({ muted: false, countdown: 3 });
    vi.advanceTimersByTime(2999);
    expect(log).toEqual([]);
    expect(seen.map((s) => s.countdown)).toEqual([3, 2, 1]);
    vi.advanceTimersByTime(1);
    expect(log).toEqual(["play a"]);
    expect(seen.at(-1)!.countdown).toBe(0);
    audio.autoplay("b");
    expect(log).toEqual(["play a", "stop a", "play b"]);
    audio.newSession();
    audio.autoplay("c");
    expect(log.at(-1)).toBe("stop b");
  });

  it("muting during the countdown means nothing plays, then or on later cards", () => {
    audio.autoplay("a");
    vi.advanceTimersByTime(1500);
    audio.setMuted(true);
    audio.autoplay("b");
    expect(audio.play("c")).toBe(false);
    vi.advanceTimersByTime(60_000);
    expect(log).toEqual([]);
    expect(seen.at(-1)).toEqual({ muted: true, countdown: 0 });
  });

  it("leaving, or flipping on, drops the countdown", () => {
    audio.autoplay("front");
    audio.stop();
    vi.advanceTimersByTime(60_000);
    expect(log).toEqual([]);
    audio.autoplay("front");
    vi.advanceTimersByTime(2000);
    audio.autoplay("back"); // a fresh countdown, for the side now showing
    vi.advanceTimersByTime(2000);
    expect(log).toEqual([]);
    audio.autoplay(null); // a side without sound
    vi.advanceTimersByTime(60_000);
    expect(log).toEqual([]);
  });

  it("muting stops a sound that is playing; pressing play needs no countdown", () => {
    audio.autoplay("a");
    expect(audio.play("b")).toBe(true);
    vi.advanceTimersByTime(60_000);
    expect(log).toEqual(["play b"]);
    audio.setMuted(true);
    expect(log).toEqual(["play b", "stop b"]);
  });

  it("starts nothing while the screen is not in front, also when a countdown ends then", async () => {
    let front = true;
    const { createReviewAudio } = await import(/* @vite-ignore */ join(root, "extensions/module-srs/audio.js"));
    const a = createReviewAudio({ start: (s: string) => (log.push(`play ${s}`), () => {}), mayPlay: () => front });
    a.setMuted(false);
    a.newSession();
    a.autoplay("front");
    front = false;
    vi.advanceTimersByTime(5000);
    a.play("pressed");
    a.autoplay("back");
    vi.advanceTimersByTime(5000);
    expect(log).toEqual([]);
  });
});

describe("module.srs mute", () => {
  let kept: unknown;
  let load: () => Promise<unknown>;
  let told: boolean[];
  let mute: any;
  beforeEach(async () => {
    [kept, told] = [null, []];
    load = async () => kept;
    const { createMute } = await import(/* @vite-ignore */ join(root, "extensions/module-srs/audio.js"));
    mute = createMute({ load: () => load(), save: async (v: unknown) => void (kept = v), onChange: (s: boolean) => told.push(s) });
  });

  it("is silent until both the app and the kept mute have said that sound is fine", async () => {
    expect(mute.silent).toBe(true);
    await mute.read();
    expect(mute.silent).toBe(true);
    mute.setQuiet(false);
    expect([mute.silent, told.at(-1)]).toEqual([false, false]);
  });

  it("understands every kept value, and is silent for one it doesn't know", async () => {
    mute.setQuiet(false);
    for (const [value, silent] of [[null, false], [false, false], ["unquiet", false], [true, true], ["quiet", true], ["later", true], [0, true]]) {
      kept = value;
      await mute.read();
      expect([value, mute.silent]).toEqual([value, silent]);
    }
  });

  it("is silent while the kept mute is read again and when it can't be, until the speaker is pressed", async () => {
    mute.setQuiet(false);
    await mute.read();
    load = () => Promise.reject(new Error("disk"));
    const reading = mute.read();
    expect(mute.silent).toBe(true);
    await reading;
    expect(mute.silent).toBe(true);
    await mute.press();
    expect([mute.silent, kept]).toEqual([false, false]);
  });

  it("is silent during Quiet whatever is kept, also when Quiet comes on while the screen waits", async () => {
    kept = false;
    await mute.read();
    mute.setQuiet(false);
    mute.setQuiet(true);
    expect(mute.silent).toBe(true);
    await mute.read();
    expect(mute.silent).toBe(true);
    mute.setQuiet(false);
    expect(mute.silent).toBe(false);
  });

  it("a press during Quiet gives sound until the learner leaves, and says so to the app; a second one takes it back", async () => {
    mute.setQuiet(true);
    await mute.read();
    await mute.press();
    expect([mute.silent, kept]).toEqual([false, "unquiet"]);
    await mute.press();
    expect([mute.silent, kept]).toEqual([true, "quiet"]);
    await mute.press();
    mute.leave();
    await mute.read();
    expect(mute.silent).toBe(true); // Quiet still shows on
    mute.setQuiet(false);
    expect(mute.silent).toBe(false);
  });

  it("a slow read doesn't undo a press", async () => {
    let answer = (_: unknown) => {};
    load = () => new Promise((r) => (answer = r));
    mute.setQuiet(false);
    const reading = mute.read();
    await mute.press(); // on
    await mute.press(); // off
    answer(false);
    await reading;
    expect([mute.silent, kept]).toEqual([true, true]);
  });
});
