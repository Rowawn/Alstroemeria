// Leaving ends sound that is still loading: the reader's player, speech, recording, a card's own page. Fakes only.
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { stopsWithPage } from "../stops-with-page";
import { frameSound } from "./frame-sound";
import { cancelRecording, record, recording, stopRecording } from "./record.svelte";
import * as tts from "./tts";

vi.mock("../api", () => ({ api: { saveRecording: vi.fn() } }));
const root = join(dirname(fileURLToPath(import.meta.url)), "../../../..");
afterEach(() => vi.unstubAllGlobals());

class Media extends EventTarget {
  paused = true;
  pause() {
    this.paused = true;
  }
  start(name: string) {
    this.paused = false;
    this.dispatchEvent(new Event(name));
  }
}

it("the reader's player stops with the reader, and can't start afterwards", () => {
  const el = new Media();
  const action = stopsWithPage(el as unknown as HTMLMediaElement);
  el.start("play");
  expect(el.paused).toBe(false);
  action.destroy();
  expect(el.paused).toBe(true);
  for (const name of ["play", "playing"]) {
    el.start(name);
    expect(el.paused).toBe(true);
  }
});

describe("speech", () => {
  let spoken: string[];
  let voices: { lang: string }[];
  let arrive: () => void;
  beforeEach(() => {
    spoken = [];
    voices = [];
    vi.stubGlobal("SpeechSynthesisUtterance", class { onend?: () => void; constructor(readonly text: string) {} });
    vi.stubGlobal("speechSynthesis", {
      getVoices: () => voices,
      addEventListener: (_: string, fn: () => void) => (arrive = () => ((voices = [{ lang: "es-ES" }]), fn())),
      cancel: () => {},
      speak: (u: { text: string; onend?: () => void }) => (spoken.push(u.text), u.onend?.()),
    });
  });

  it("does not start when it was stopped while the voices were loading", async () => {
    const said = tts.speak("hola", "es");
    tts.stop();
    arrive();
    await said;
    expect(spoken).toEqual([]);
  });

  it("only the last of two requests is spoken", async () => {
    const first = tts.speak("uno", "es");
    const a = arrive;
    const second = tts.speak("dos", "es");
    a();
    arrive();
    await Promise.all([first, second]);
    expect(spoken).toEqual(["dos"]);
  });

  it("a page out of view can't speak or record, and its speech ends when it goes", async () => {
    const page = frameSound("module.x");
    page.check("tts.speak");
    const said = tts.speak("hola", "es");
    page.show(false);
    arrive();
    await said;
    expect(spoken).toEqual([]);
    expect(() => page.check("tts.speak")).toThrow("not in front");
    expect(() => page.check("ui.record")).toThrow("not in front");
    page.check("library.works");
    page.show(true);
    page.check("tts.speak");
  });
});

describe("recording", () => {
  let open: (s: unknown) => void;
  let tracks: number;
  beforeEach(() => {
    tracks = 0;
    vi.stubGlobal("navigator", { mediaDevices: { getUserMedia: () => new Promise((r) => (open = r)) } });
    vi.stubGlobal("AudioContext", class { constructor() { throw new Error("it went on to record"); } });
  });
  const stream = { getTracks: () => [{ stop: () => tracks++ }] };

  it.each([["the page went", () => cancelRecording("a")], ["Stop was pressed", stopRecording]])("does not begin when %s while the microphone was opening", async (_, stop) => {
    const rec = record("a", "A", 5000);
    cancelRecording("another"); // not its recording
    stop();
    open(stream);
    await expect(rec).rejects.toThrow("stopped");
    expect([tracks, recording.current]).toEqual([1, null]);
  });
});

describe("a card's own page", () => {
  let w: any;
  let doc: EventTarget;
  let started: number;
  let guard: (w: unknown, on: boolean) => void;
  const parent = {};
  const tell = (on: boolean, source: unknown = parent) => w.dispatchEvent(Object.assign(new Event("message"), { source, data: { type: "alst-sound", on } }));
  const press = () => {
    const e = new Event("pointerdown");
    Object.defineProperty(e, "isTrusted", { value: true });
    w.dispatchEvent(e);
  };
  beforeEach(async () => {
    vi.useFakeTimers({ now: 1_000_000 });
    started = 0;
    doc = new EventTarget();
    class El extends Media {
      play() {
        started++;
        this.paused = false;
        return Promise.resolve();
      }
    }
    w = Object.assign(new EventTarget(), { HTMLMediaElement: El, DOMException, document: doc, parent, AudioContext: class {} });
    const { guardCard } = await import(/* @vite-ignore */ join(root, "extensions/module-srs/audio.js"));
    guard = new Function(`return (${guardCard})`)(); // as in the page: from its text alone
  });
  afterEach(() => vi.useRealTimers());

  it("plays only what the learner pressed, and never while Review is silent", async () => {
    guard(w, true);
    const el = new w.HTMLMediaElement();
    await expect(el.play()).rejects.toThrow("sound is off");
    press();
    await el.play();
    expect([started, el.paused]).toEqual([1, false]);
    tell(false); // muted, or the learner left
    expect(el.paused).toBe(true);
    await expect(el.play()).rejects.toThrow();
    tell(true, {}); // not from the review screen
    await expect(el.play()).rejects.toThrow();
    tell(true);
    await el.play();
    vi.advanceTimersByTime(2000);
    await expect(el.play()).rejects.toThrow();
    expect(w.AudioContext).toBeUndefined();
  });

  it("stops an element that starts by itself", () => {
    guard(w, true);
    const el = new w.HTMLMediaElement();
    el.paused = false;
    doc.dispatchEvent(Object.defineProperty(new Event("play"), "target", { value: el }));
    expect(el.paused).toBe(true);
  });
});
