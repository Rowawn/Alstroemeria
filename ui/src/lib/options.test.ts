import { beforeEach, describe, expect, it, vi } from "vitest";

const saved = new Map<string, string>();
vi.stubGlobal("localStorage", {
  getItem: (k: string) => saved.get(k) ?? null,
  setItem: (k: string, v: string) => void saved.set(k, v),
});
const load = async () => {
  vi.resetModules();
  return await import("./options.svelte");
};

beforeEach(() => saved.clear());

describe("options", () => {
  it("start with a top bar and a list, and are remembered", async () => {
    const first = (await load()).options;
    expect([first.menu, first.libraryView, first.language]).toEqual(["top", "list", null]);
    first.set("menu", "side");
    first.set("libraryView", "covers");
    first.setLanguage("ja");
    const next = (await load()).options;
    expect([next.menu, next.libraryView, next.language]).toEqual(["side", "covers", "ja"]);
  });

  it("ignore a saved value nobody knows", async () => {
    saved.set("option.menu", "bottom");
    expect((await load()).options.menu).toBe("top");
  });
});

describe("activeLanguage", () => {
  const all = ["es", "ja", "ko"];
  it("is the picked one, then the last read, then the newest item's, then the first", async () => {
    const { activeLanguage } = await load();
    expect(activeLanguage("ko", all, "ja", "es")).toBe("ko");
    expect(activeLanguage(null, all, "ja", "es")).toBe("ja");
    expect(activeLanguage(null, all, null, "ko")).toBe("ko");
    expect(activeLanguage(null, all, null, null)).toBe("es");
  });
  it("skips a language that is no longer installed", async () => {
    const { activeLanguage } = await load();
    expect(activeLanguage("fr", all, "ja", null)).toBe("ja");
    expect(activeLanguage("fr", [], null, null)).toBe("");
  });
});
