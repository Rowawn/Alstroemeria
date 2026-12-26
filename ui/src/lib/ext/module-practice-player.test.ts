// What Practice may play and when (SPEC §18.7), with a fake media element: nothing here makes sound.
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../../..");
const settle = () => vi.advanceTimersByTimeAsync(0);

/** Behaves like the browser's: `play` before the data sounds once it is there, and `pause` fires a timeupdate, later. */
class FakeMedia extends EventTarget {
  attrs = new Map<string, string>();
  paused = true;
  currentTime = 0;
  playbackRate = 1;
  loaded = false;
  heard: string[] = [];
  getAttribute = (n: string) => this.attrs.get(n) ?? null;
  removeAttribute = (n: string) => void this.attrs.delete(n);
  set src(v: string) {
    this.attrs.set("src", v);
  }
  fire(name: string) {
    this.dispatchEvent(new Event(name));
  }
  load() {
    this.paused = true;
    this.loaded = false;
    this.currentTime = 0;
  }
  play() {
    this.paused = false;
    this.fire("play");
    if (!this.paused) this.heard.push(this.attrs.get("src") ?? "nothing");
    return Promise.resolve();
  }
  pause() {
    if (this.paused) return;
    this.paused = true;
    setTimeout(() => this.fire("timeupdate"), 0);
  }
  arrive() {
    this.loaded = true;
    this.fire("loadedmetadata");
  }
  at(ms: number) {
    this.currentTime = ms / 1000;
    this.fire("timeupdate");
  }
}

describe("module.practice player", () => {
  let media: FakeMedia;
  let visible: boolean;
  let said: { text: string; done: () => void; fail: (e: Error) => void }[];
  let hushed: number;
  let player: { run(steps: object[]): Promise<boolean>; stop(): void };
  const cue = { url: "cue", from: 1000, to: 2000, rate: 0.75 };

  beforeEach(async () => {
    vi.useFakeTimers();
    media = new FakeMedia();
    visible = true;
    said = [];
    hushed = 0;
    const { createPlayer } = await import(/* @vite-ignore */ join(root, "extensions/module-practice/player.js"));
    player = createPlayer({
      media,
      speak: ({ text }: { text: string }) => new Promise<void>((done, fail) => said.push({ text, done, fail })),
      hush: () => hushed++,
      mayPlay: () => visible,
    });
  });
  afterEach(() => vi.useRealTimers());

  it("plays a stretch of a file and stops at its end", async () => {
    const run = player.run([cue]);
    media.arrive();
    expect([media.heard, media.currentTime, media.playbackRate, media.paused]).toEqual([["cue"], 1, 0.75, false]);
    media.at(1900);
    expect(media.paused).toBe(false);
    media.at(2000);
    expect(media.paused).toBe(true);
    expect(await run).toBe(true);
  });

  it("stays silent when the file arrives after the learner left", async () => {
    const run = player.run([cue]);
    visible = false;
    player.stop();
    media.arrive();
    await settle();
    expect(await run).toBe(false);
    expect(media.heard).toEqual([]);
  });

  it("stays silent when the screen is hidden though nobody called stop", async () => {
    const run = player.run([cue]);
    visible = false;
    media.arrive();
    expect(await run).toBe(false);
    expect(media.heard).toEqual([]);
  });

  it("does not go on to the second sound when the first was cut off", async () => {
    const run = player.run([cue, { url: "mine" }]);
    media.arrive();
    player.stop(); // its timeupdate comes later
    await settle();
    media.arrive();
    expect(await run).toBe(false);
    expect(media.heard).toEqual(["cue"]);
  });

  it("plays both, one after the other", async () => {
    const run = player.run([cue, { url: "mine" }]);
    media.arrive();
    media.at(2000);
    await settle();
    media.arrive();
    media.fire("ended");
    expect(await run).toBe(true);
    expect(media.heard).toEqual(["cue", "mine"]);
  });

  it("a new request ends the one before, also one that is still loading", async () => {
    const first = player.run([cue, { url: "mine" }]);
    const second = player.run([{ url: "other" }]);
    media.arrive();
    expect(await first).toBe(false);
    media.fire("ended");
    expect(await second).toBe(true);
    expect(media.heard).toEqual(["other"]);
  });

  it("the original alongside a recording is dropped with the recording", async () => {
    const run = player.run([{ wait: 350 }, cue]);
    await vi.advanceTimersByTimeAsync(300);
    player.stop();
    await vi.advanceTimersByTimeAsync(1000);
    media.arrive();
    expect(await run).toBe(false);
    expect(media.heard).toEqual([]);
  });

  it("starts nothing while hidden, neither file nor speech", async () => {
    visible = false;
    expect(await player.run([cue])).toBe(false);
    expect(await player.run([{ text: "pero", language: "es" }])).toBe(false);
    expect([media.getAttribute("src"), said.length]).toEqual([null, 0]);
  });

  it("silences an element that starts on its own", () => {
    void media.play();
    expect([media.heard, media.paused]).toEqual([[], true]);
  });

  it("stops speech, and does not say the second word after leaving", async () => {
    const run = player.run([{ text: "pero", language: "es" }, { text: "perro", language: "es" }]);
    player.stop();
    said[0].done(); // a stopped voice reports that it is done
    expect(await run).toBe(false);
    await settle();
    expect([said.map((s) => s.text), hushed]).toEqual([["pero"], 1]);
  });

  it("passes on that there is no voice", async () => {
    const run = player.run([{ text: "pero", language: "es" }]);
    said[0].fail(new Error("no voice"));
    await expect(run).rejects.toThrow("no voice");
  });
});
