// Practice's real screen (SPEC §18.7) in a stand-in for the page, driven by presses and by what the app tells it. It counts what would
// have been heard: nothing here makes sound.
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../../..");

class El extends EventTarget {
  kids: (El | string)[] = [];
  style = { setProperty() {} };
  dataset: Record<string, string> = {};
  className = "";
  disabled = false;
  constructor(readonly tag: string) {
    super();
  }
  append(...k: (El | string)[]) {
    this.kids.push(...k);
  }
  replaceChildren(...k: (El | string)[]) {
    this.kids = k;
  }
  get text(): string {
    return this.kids.map((k) => (typeof k === "string" ? k : k.text)).join("");
  }
  all(): El[] {
    return this.kids.flatMap((k) => (typeof k === "string" ? [] : [k, ...k.all()]));
  }
}

/** A media element: `play` before the data arrives sounds when it does; `pause` fires timeupdate a little later. */
class Media extends El {
  src_: string | null = null;
  paused = true;
  currentTime = 0;
  playbackRate = 1;
  heard: string[] = [];
  getAttribute = () => this.src_;
  removeAttribute = () => void (this.src_ = null);
  get src() {
    return this.src_ ?? "";
  }
  set src(v: string) {
    this.src_ = v;
  }
  load() {
    this.paused = true;
    this.currentTime = 0;
  }
  play() {
    this.paused = false;
    this.dispatchEvent(new Event("play"));
    if (!this.paused) this.heard.push(this.src);
    return Promise.resolve();
  }
  pause() {
    if (this.paused) return;
    this.paused = true;
    setTimeout(() => this.dispatchEvent(new Event("timeupdate")));
  }
  /** The data comes, whatever became of the request. */
  arrive() {
    this.dispatchEvent(new Event("loadedmetadata"));
  }
}

let app: El, player: Media, page: any, win: EventTarget;
let said: string[];
let recorder: { done: (v: unknown) => void; fail: (m: string) => void } | null;
let options: object;
const settle = (ms = 0) => vi.advanceTimersByTimeAsync(ms);
const button = (label: string) => app.all().find((e) => e.tag === "button" && e.text.startsWith(label));
const press = async (label: string) => {
  const b = button(label);
  if (!b || b.disabled) throw new Error(`no button ${label} in: ${app.text}`);
  b.dispatchEvent(new Event("click"));
  await settle();
};
const tell = async (name: string, payload: unknown) => {
  win.dispatchEvent(Object.assign(new Event("message"), { data: { type: "alst-event", name, payload } }));
  await settle();
};
const leave = () => tell("visible", false);

function answer(method: string, p: any): unknown {
  switch (method) {
    case "storage.get": return options;
    case "library.works": return [{ id: "w", language: "es", title: "W" }];
    case "library.parts": return [{ id: "p", timed: true }];
    case "library.part": return { id: "p", text: "Hola. Adios.", mediaHash: "orig", timing: { cues: [{ start: 1000, end: 2000, a: 0, b: 5 }, { start: 2000, end: 3000, a: 6, b: 12 }] } };
    case "panel.message": return { sets: [{ id: "s", title: "r and rr", items: [{ a: "pero", b: "perro" }, { a: "caro", b: "carro" }] }] };
    case "ui.record": return new Promise((done, fail) => (recorder = { done, fail: (m) => fail(new Error(m)) }));
    case "audio.compare": return { native: [], user: [], nativeDb: [], intonation: 80, rhythm: 80, overall: 80 };
    case "events.query": case "audio.recordings.list": return [];
    case "tts.speak": return void said.push(p.text);
    default: return null;
  }
}

beforeEach(async () => {
  vi.useFakeTimers();
  vi.resetModules();
  said = [];
  recorder = null;
  options = {};
  app = new El("div");
  player = new Media("audio");
  win = new EventTarget();
  page = Object.assign(new EventTarget(), { hidden: false, documentElement: new El("html"), createElement: (t: string) => new El(t), getElementById: (id: string) => (id === "app" ? app : player) });
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", win);
  vi.stubGlobal("queueMicrotask", () => {}); // the chart
  const reply = (id: number, r: object) => win.dispatchEvent(Object.assign(new Event("message"), { data: { type: "alst-result", id, ...r } }));
  vi.stubGlobal("parent", {
    postMessage: (m: any) => {
      if (m.type === "alst-call") void Promise.resolve(answer(m.method, m.params)).then((result) => reply(m.id, { result }), (e) => reply(m.id, { error: { message: e.message } }));
    },
  });
  await import(/* @vite-ignore */ join(process.env.PRACTICE ?? join(root, "extensions/module-practice"), "screen.js"));
  await settle();
  await tell("quiet", false);
  await tell("language", "es");
  await tell("visible", true);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});
const openCue = (mode = "shadow") => tell("open", { workId: "w", partId: "p", mode, language: "es", cue: { start: 1000, a: 0 } });
const record = async () => {
  await press("● Record");
  recorder!.done({ recordingId: "mine" });
  await settle();
};

it("plays the cue when pressed", async () => {
  await openCue();
  await press("▶ Play");
  player.arrive();
  expect(player.heard).toHaveLength(1);
});

it.each([["shadow", "▶ Play"], ["dictation", "▶ Play"], ["dictation", "▶ Slower"]])("%s: %s, then leaving before the file is there, is silent", async (mode, label) => {
  await openCue(mode);
  await press(label);
  await leave();
  player.arrive();
  await settle(1000);
  expect(player.heard).toEqual([]);
  expect(player.paused).toBe(true);
});

it("leaving during the first of both doesn't start the second", async () => {
  await openCue();
  await record();
  await press("▶ Both");
  player.arrive();
  await leave();
  player.arrive();
  await settle(1000);
  expect(player.heard).toHaveLength(1);
  expect(player.paused).toBe(true);
});

it("the learner's own recording doesn't start after leaving", async () => {
  await openCue();
  await record();
  await press("▶ Yours");
  await leave();
  player.arrive();
  expect(player.heard).toEqual([]);
});

it.each(["leaving", "a refused microphone"])("speak along: %s drops the original that was about to play", async (how) => {
  options = { mode: "along" };
  vi.resetModules();
  await import(/* @vite-ignore */ join(process.env.PRACTICE ?? join(root, "extensions/module-practice"), "screen.js"));
  await settle();
  await tell("quiet", false);
  await tell("visible", true);
  await openCue();
  await press("● Play and record");
  if (how === "leaving") await leave();
  else recorder!.fail("not allowed");
  await settle(1000);
  player.arrive();
  expect(player.heard).toEqual([]);
  expect(button("● Play and record")!.disabled).toBe(false);
});

it("another cue, another tab or a hidden window end what was loading", async () => {
  await openCue();
  for (const end of [() => press("›"), () => press("Dictation"), () => press("Stats").then(() => press("Practice")), async () => { page.hidden = true; page.dispatchEvent(new Event("visibilitychange")); page.hidden = false; }]) {
    await press("▶ Play");
    await end();
    player.arrive();
    await settle();
    expect(player.heard).toEqual([]);
  }
});

it("a word of a round speaks by itself, but not when the learner left meanwhile", async () => {
  await press("Minimal pairs");
  await press("Start");
  expect(said).toHaveLength(1);
  await press(said[0]); // the right answer
  button("Next")!.dispatchEvent(new Event("click"));
  await settle();
  expect(said).toHaveLength(2);
  await press(said[1]);
  await press("Finish");
  button("Another round")!.dispatchEvent(new Event("click"));
  win.dispatchEvent(Object.assign(new Event("message"), { data: { type: "alst-event", name: "visible", payload: false } }));
  win.dispatchEvent(Object.assign(new Event("message"), { data: { type: "alst-event", name: "visible", payload: true } }));
  await settle();
  expect(said).toHaveLength(2);
});

it("Quiet: a word is said only when Play is pressed, and can't be answered before", async () => {
  await tell("quiet", true);
  await press("Minimal pairs");
  await press("Start");
  await settle(1000);
  expect(said).toEqual([]);
  expect(app.text).toContain("Quiet is on");
  expect(button("pero") ?? button("caro")).toMatchObject({ disabled: true });
  await press("▶ Play");
  expect(said).toHaveLength(1);
  await press(said[0]);
  await press("Next");
  expect(said).toHaveLength(1);
});
