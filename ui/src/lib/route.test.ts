import { beforeEach, describe, expect, it, vi } from "vitest";

// A small browser history in place of SvelteKit's.
const h = vi.hoisted(() => ({ entries: [{}] as any[], at: 0 }));
vi.mock("$app/state", () => ({ page: { get state() { return h.entries[h.at]; } } }));
vi.mock("$app/navigation", () => ({
  pushState: (_: string, s: unknown) => { h.entries = [...h.entries.slice(0, h.at + 1), s]; h.at++; },
  replaceState: (_: string, s: unknown) => { h.entries[h.at] = s; },
}));
vi.stubGlobal("history", { go: (n: number) => { h.at += n; } });
/** The system's Back. */
const back = () => { h.at--; route.moved(); };
const soon = () => new Promise((r) => setTimeout(r, 2));

import { openDialog, route } from "./route.svelte";

const where = () => {
  const { place, section, reading, overlay } = route.now;
  return [place, section, reading?.partId, overlay && "overlay"].filter(Boolean).join(" ");
};

beforeEach(() => { h.entries = [{}]; h.at = 0; });

describe("route", () => {
  it("starts at Home, and Back retraces the steps", () => {
    expect(where()).toBe("home");
    route.open("settings");
    route.open("settings", "devices");
    route.back();
    expect(where()).toBe("settings");
    route.back();
    expect(where()).toBe("home");
  });

  it("goes from a section of Settings to the list, also when it was opened from elsewhere", () => {
    route.open("settings", "devices");
    route.list();
    expect(where()).toBe("settings");
    route.open("settings", "about");
    route.list();
    expect(where()).toBe("settings");
    route.back();
    expect(where()).toBe("home");
  });

  it("does not add a step for the place already open", () => {
    route.open("library");
    route.open("library");
    expect(h.at).toBe(1);
  });

  it("leaves the reader for the place it was opened from, however many parts were read", () => {
    route.open("library");
    route.read("p1");
    route.read("p2");
    expect(where()).toBe("library p2");
    route.back();
    expect(where()).toBe("library");
  });

  it("goes from the reader straight to a place", () => {
    route.read("p1");
    route.open("home");
    expect(where()).toBe("home");
  });

  it("opens the same part again at another sentence", () => {
    route.read("p1", 3);
    const before = route.now.reading!.asked;
    route.read("p1", 3);
    expect(route.now.reading!.asked).not.toBe(before);
  });

  it("closes an extension's screen, or gives way to the part it opens", () => {
    route.open("library");
    route.overlay();
    route.back();
    expect(where()).toBe("library");
    route.overlay();
    route.read("p1");
    expect(where()).toBe("library p1");
    route.back();
    expect(where()).toBe("library");
  });

  it("over the reader, goes back to the part being read", () => {
    route.read("p1");
    route.overlay();
    route.back();
    expect(where()).toBe("home p1");
  });

  describe("with dialogs", () => {
    const dialog = () => {
      const d = { open: true, gone: () => {} };
      d.gone = openDialog(() => { d.open = false; d.gone(); });
      return d;
    };

    it("Back closes the dialog and leaves the place alone, at Home too", async () => {
      const first = dialog();
      await soon();
      expect(h.at).toBe(1);
      back();
      await soon();
      expect([first.open, h.at, where()]).toEqual([false, 0, "home"]);
      route.open("library");
      route.read("p1");
      const second = dialog();
      await soon();
      back();
      await soon();
      expect([second.open, where()]).toEqual([false, "library p1"]);
      back();
      expect(where()).toBe("library");
    });

    it("one closed in another way takes its step along", async () => {
      route.open("library");
      dialog().gone();
      await soon();
      const d = dialog();
      await soon();
      expect(h.at).toBe(2);
      d.gone();
      await soon();
      expect([h.at, where()]).toEqual([1, "library"]);
    });

    it("a dialog in place of another, and one over another", async () => {
      const menu = dialog();
      await soon();
      menu.gone();
      const parts = dialog();
      await soon();
      expect(h.at).toBe(1);
      const over = dialog();
      await soon();
      back();
      await soon();
      expect([parts.open, over.open, h.at]).toEqual([true, false, 1]);
      back();
      await soon();
      expect([parts.open, h.at]).toEqual([false, 0]);
    });

    it("going somewhere from a dialog leaves no empty step behind", async () => {
      route.open("library");
      const d = dialog();
      await soon();
      route.read("p1");
      d.gone();
      await soon();
      expect(where()).toBe("library p1");
      route.back();
      expect(where()).toBe("library");
      expect(h.at).toBe(1);
    });

    it("a dialog that goes back a step of its own stays, with its step", async () => {
      let steps = 2;
      const gone = openDialog(() => steps--);
      await soon();
      back();
      await soon();
      expect([steps, h.at]).toEqual([1, 1]);
      gone();
      await soon();
      expect(h.at).toBe(0);
    });
  });
});
