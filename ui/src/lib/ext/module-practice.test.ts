// module.practice (SPEC §18.7): dictation checking, minimal-pair rounds, statistics, the worker, and the pair data.
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { existsSync, readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../../..");
const loadJs = (rel: string) => import(/* @vite-ignore */ join(root, rel));
const tok = (text: string, extra: Record<string, unknown> = {}) => ({ text, norm: text.toLowerCase(), isWord: true, reading: null, ...extra });
const punct = (text: string) => ({ text, norm: text, isWord: false, reading: null });

describe("dictation", () => {
  let lib: any;
  beforeEach(async () => (lib = await loadJs("extensions/module-practice/lib.js")));

  it("counts right words, ignoring case, punctuation and width", () => {
    const exp = [tok("Hola"), punct(","), tok("me"), tok("llamo"), tok("Ana"), punct(".")];
    const got = [tok("hola"), tok("me"), tok("llamo"), tok("ANA")];
    const r = lib.checkDictation(exp, got);
    expect([r.right, r.total, r.accuracy]).toEqual([4, 4, 1]);
    expect(r.extra).toEqual([]);
    // Full-width Latin letters normalise to plain ones.
    expect(lib.checkDictation([tok("ok")], [tok("ＯＫ")]).accuracy).toBe(1);
  });

  it("marks missing and wrong words and lists the extra ones", () => {
    const r = lib.checkDictation([tok("el"), tok("gato"), tok("duerme"), tok("mucho")], [tok("el"), tok("perro"), tok("duerme"), tok("bien"), tok("hoy")]);
    expect(r.words.map((w: any) => [w.text, w.ok])).toEqual([["el", true], ["gato", false], ["duerme", true], ["mucho", false]]);
    expect(r.extra).toEqual(["perro", "bien", "hoy"]);
    expect(r.accuracy).toBe(0.5);
  });

  it("aligns in order: a word typed twice counts once, and an empty answer scores zero", () => {
    expect(lib.checkDictation([tok("a"), tok("b")], [tok("b"), tok("b"), tok("b")]).right).toBe(1);
    expect(lib.checkDictation([tok("a"), tok("b")], []).accuracy).toBe(0);
    expect(lib.checkDictation([], [tok("a")]).accuracy).toBe(0);
  });

  it("accepts kana for kanji words through readings, and katakana for hiragana", () => {
    const exp = [tok("今日", { reading: "きょう" }), tok("は"), tok("天気", { reading: "てんき" })];
    const kana = [tok("きょう"), tok("は"), tok("てんき")];
    expect(lib.checkDictation(exp, kana).accuracy).toBe(1);
    expect(lib.checkDictation(exp, [tok("キョウ"), tok("ハ"), tok("天気")]).accuracy).toBe(1);
    expect(lib.checkDictation(exp, [tok("きょう"), tok("は"), tok("てんぎ")]).right).toBe(2);
    expect(lib.kata2hira("カタカナ")).toBe("かたかな");
  });

  it("character diff for languages without spaces", () => {
    const d = lib.charDiff("きょうは", "きようは");
    const text = (t: string) => d.filter((x: any) => x.type === t).map((x: any) => x.ch).join("");
    expect(text("same")).toBe("きうは");
    expect(text("missing")).toBe("ょ");
    expect(text("extra")).toBe("よ");
    expect(lib.charDiff("ab, c", "abc").every((x: any) => x.type === "same")).toBe(true);
  });
});

describe("minimal pairs", () => {
  let lib: any;
  const items = Array.from({ length: 30 }, (_, i) => ({ a: `a${i}`, b: `b${i}` }));
  const seeded = (seed = 1) => () => ((seed = (seed * 1664525 + 1013904223) % 4294967296) / 4294967296);
  beforeEach(async () => (lib = await loadJs("extensions/module-practice/lib.js")));

  it("builds rounds of 20 distinct items, each with a word to play", () => {
    const round = lib.buildRound("s", items, {}, 20, seeded());
    expect(round).toHaveLength(20);
    expect(new Set(round.map((i: any) => i.a)).size).toBe(20);
    expect(round.every((i: any) => i.play === "a" || i.play === "b")).toBe(true);
    expect(lib.buildRound("s", items.slice(0, 5), {}, 20, seeded())).toHaveLength(5);
    expect(new Set(round.map((i: any) => i.play)).size).toBe(2);
  });

  it("weights rounds toward items missed before", () => {
    const history = Object.fromEntries(items.slice(0, 5).map((i) => [lib.pairKey("s", i), { seen: 4, missed: 4 }]));
    for (const i of items.slice(5)) history[lib.pairKey("s", i)] = { seen: 4, missed: 0 };
    let hits = 0;
    for (let n = 0; n < 200; n++) hits += lib.buildRound("s", items, history, 10, seeded(n + 1)).filter((i: any) => Number(i.a.slice(1)) < 5).length;
    // Five of thirty items (17%) are the missed ones; with weights they should fill far more than that share of a round.
    expect(hits / (200 * 10)).toBeGreaterThan(0.3);
  });

  it("folds events into history and statistics", () => {
    const ev = (type: string, ts: number, payload: unknown) => ({ type: `module.practice/${type}`, ts, payload });
    const h = lib.pairHistory([ev("pairs", 1, { set: "s", item: { a: "x", b: "y" }, correct: false }), ev("pairs", 2, { set: "s", item: { a: "x", b: "y" }, correct: true }), ev("shadow", 3, { ms: 1 })]);
    expect(h["s|x|y"]).toEqual({ seen: 2, missed: 1 });
    const day = new Date(2026, 0, 5, 12).getTime();
    const s = lib.summarize([
      ev("shadow", day, { ms: 120_000, scores: { intonation: 80, rhythm: 60, overall: 70 } }),
      ev("dictation", day + 1, { accuracy: 0.75, ms: 60_000 }),
      ev("pairs", day + 2, { set: "r-rr", correct: true, ms: 30_000 }),
      ev("pairs", day + 3, { set: "r-rr", correct: false, ms: 30_000 }),
    ]);
    expect(s.minutesByDay).toEqual([{ day: "2026-01-05", minutes: 4 }]);
    expect(s.shadow).toEqual([{ ts: day, score: 70, intonation: 80, rhythm: 60 }]);
    expect(s.dictation[0].accuracy).toBe(0.75);
    expect(s.pairs).toEqual([{ set: "r-rr", seen: 2, correct: 1, accuracy: 0.5 }]);
  });

  it("keeps the newest recordings of a cue", () => {
    const list = [{ id: "5", source: { cueKey: "c1" } }, { id: "4", source: { cueKey: "c2" } }, { id: "3", source: { cueKey: "c1" } }, { id: "2", source: { cueKey: "c1" } }, { id: "1", source: { cueKey: "c1" } }];
    expect(lib.recordingsToDelete(list, "c1", 3)).toEqual(["1"]);
    expect(lib.recordingsToDelete(list, "c1", 1)).toEqual(["3", "2", "1"]);
    expect(lib.recordingsToDelete(list, "c1", 0)).toEqual(["5", "3", "2", "1"]);
    // Its times were corrected in the reader: the same line by its place in the text.
    const at = (id: string, cueKey: string, partId: string, a: number) => ({ id, source: { cueKey, partId, cue: { start: 0, end: 1, a } } });
    const moved = [at("4", "p:900", "p", 7), at("3", "p:100", "p", 7), at("2", "p:900", "p", 8), at("1", "q:100", "q", 7)];
    expect(lib.recordingsToDelete(moved, "p:100", 1, { partId: "p", a: 7 })).toEqual(["3"]);
  });
});

describe("module.practice worker", () => {
  let mod: any;
  let opened: [string, unknown][];

  beforeEach(async () => {
    opened = [];
    vi.stubGlobal("alst", {
      ui: { openScreen: async (id: string, payload: unknown) => void opened.push([id, payload]) },
      extensions: { contributions: async () => [{ extensionId: "lang.es", item: { id: "es-pairs", file: "minimal-pairs.json" }, baseUrl: "alstext://lang.es/" }] },
    });
    vi.stubGlobal("fetch", async (url: string) => ({ ok: url.endsWith("minimal-pairs.json"), json: async () => ({ sets: [{ id: "r-rr", title: "r / rr", items: [{ a: "pero", b: "perro" }] }] }) }));
    mod = await loadJs("extensions/module-practice/main.js");
  });
  afterEach(() => vi.unstubAllGlobals());

  it("cue actions open the practice screen at the cue", async () => {
    const cue = { start: 1000, end: 2500, mediaHash: "ab", text: "hola", a: 0, b: 4 };
    await mod.commands["shadow-cue"]({ workId: "w", partId: "p", language: "es", cue });
    await mod.commands["dictation-cue"]({ workId: "w", partId: "p", language: "es", cue });
    expect(opened).toEqual([
      ["practice", { mode: "shadow", workId: "w", partId: "p", language: "es", cue }],
      ["practice", { mode: "dictation", workId: "w", partId: "p", language: "es", cue }],
    ]);
  });

  it("serves the sets language extensions contribute, with where their files live", async () => {
    const r = await mod.onPanelMessage("practice", { type: "pairs", language: "es" });
    expect(r.sets).toEqual([{ id: "r-rr", title: "r / rr", items: [{ a: "pero", b: "perro" }], extensionId: "lang.es", baseUrl: "alstext://lang.es/" }]);
    await expect(mod.onPanelMessage("practice", { type: "nope" })).rejects.toThrow(/unknown message/);
  });
});

describe("the shipped minimal-pair sets", () => {
  for (const lang of ["es", "ja", "ko"]) {
    it(`lang-${lang}: declared in the manifest, well formed, no duplicates`, () => {
      const manifest = JSON.parse(readFileSync(join(root, `extensions/lang-${lang}/extension.json`), "utf8"));
      const decl = manifest.contributes.minimalPairs[0];
      const file = join(root, `extensions/lang-${lang}`, decl.file);
      expect(existsSync(file)).toBe(true);
      const data = JSON.parse(readFileSync(file, "utf8"));
      expect(data.sets.length).toBeGreaterThanOrEqual(2);
      const ids = new Set<string>();
      for (const set of data.sets) {
        expect(ids.has(set.id)).toBe(false);
        ids.add(set.id);
        expect(set.title && set.description).toBeTruthy();
        expect(set.items.length).toBeGreaterThanOrEqual(12);
        const seen = new Set<string>();
        for (const it of set.items) {
          expect(it.a && it.b && it.a !== it.b, `${set.id}: ${it.a}/${it.b}`).toBeTruthy();
          const key = [it.a, it.b].sort().join("|");
          expect(seen.has(key), `${set.id}: duplicate ${key}`).toBe(false);
          seen.add(key);
        }
      }
    });
  }

  it("Spanish has r/rr, stress and n/ñ; Japanese long vowels, geminates and ん; Korean stops and ㅓ/ㅗ", () => {
    const ids = (l: string) => JSON.parse(readFileSync(join(root, `extensions/lang-${l}/minimal-pairs.json`), "utf8")).sets.map((s: any) => s.id);
    expect(ids("es")).toEqual(["r-rr", "stress", "n-ny"]);
    expect(ids("ja")).toEqual(["long-vowels", "geminate", "n-vowel"]);
    expect(ids("ko")).toEqual(["stops", "eo-o"]);
  });
});
