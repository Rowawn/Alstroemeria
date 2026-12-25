import { expect, it, vi } from "vitest";

const importDictionary = vi.fn();
vi.mock("./api", () => ({ api: { importDictionary } }));

it("one dictionary import at a time, whichever screen asks, and a failure can be tried again", async () => {
  const { dictionaryImport } = await import("./dictionary-import.svelte");
  const file = { name: "big.zip" } as File;
  let finish!: (r?: unknown) => void, fail!: (e: unknown) => void;
  importDictionary.mockImplementation(() => new Promise((ok, no) => ((finish = ok), (fail = no))));

  const first = dictionaryImport.run("es", file);
  expect([dictionaryImport.busy, dictionaryImport.file]).toEqual([true, "big.zip"]);
  expect(await dictionaryImport.run("es", file)).toBe(false);
  expect(importDictionary).toHaveBeenCalledTimes(1);
  fail("not a dictionary");
  expect(await first).toBe(false);
  expect([dictionaryImport.busy, dictionaryImport.error, dictionaryImport.done]).toEqual([false, "big.zip: not a dictionary", 0]);

  const again = dictionaryImport.run("es", file);
  expect(dictionaryImport.error).toBe("");
  finish();
  expect(await again).toBe(true);
  expect([dictionaryImport.busy, dictionaryImport.done]).toEqual([false, 1]);
});
