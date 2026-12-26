import { beforeEach, expect, it, vi } from "vitest";

// The stored mute, with calls that take as long as each test says.
let stored: unknown;
let waits: number[] = [];
let failing = false;
vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (_: string, a: any) => {
    const { method, params } = { method: a.method, params: a.params };
    await new Promise((r) => setTimeout(r, waits.shift() ?? 0));
    if (failing) throw new Error("disk");
    if (method.endsWith(".get")) return stored ?? null;
    stored = params.value;
  },
}));
import { applyQuiet, checkQuiet, type Muted } from "./quiet";

beforeEach(() => {
  [stored, waits, failing] = [undefined, [], false];
});

it("the last of several quick switches wins, however long each takes", async () => {
  for (const [last, value] of [[true, "quiet"], [false, false]] as const) {
    stored = undefined;
    waits = [30, 20, 5, 0, 10, 0, 0, 0];
    await Promise.all([applyQuiet("e", last), applyQuiet("e", !last), applyQuiet("e", last)]);
    expect(stored ?? false).toBe(value);
  }
});

const check = async (quiet: boolean) => {
  const end = vi.fn();
  const muted = await checkQuiet("e", () => quiet, end);
  return [muted, stored, end.mock.calls.length];
};

it("a mute left at false by switching Quiet off does not end Quiet later", async () => {
  await applyQuiet("e", true);
  await applyQuiet("e", false);
  expect(stored).toBe(false);
  expect(await check(true)).toEqual(["quiet", "quiet", 0]);
});

it("turning the sound on in Review during Quiet ends it, once", async () => {
  stored = "unquiet";
  expect(await check(true)).toEqual(["unquiet", "unquiet", 1]);
  await applyQuiet("e", false); // what the end of Quiet does
  expect(stored).toBe(false);
  stored = "unquiet"; // and never one that was switched on after it
  await applyQuiet("e", true);
  expect(await check(true)).toEqual(["quiet", "quiet", 0]);
});

it("keeps the learner's own mute, as stored before too, and tidies one that Quiet left behind", async () => {
  stored = true;
  expect(await check(true)).toEqual([true, true, 0]);
  await applyQuiet("e", false);
  expect(stored).toBe(true);
  stored = "quiet" satisfies Muted;
  expect(await check(false)).toEqual([false, false, 0]);
});

it("a failure is reported and does not block the next switch", async () => {
  failing = true;
  await expect(applyQuiet("e", true)).rejects.toThrow("disk");
  failing = false;
  await applyQuiet("e", true);
  expect(stored).toBe("quiet");
});
