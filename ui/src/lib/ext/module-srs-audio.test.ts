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
    audio.newSession();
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
});
