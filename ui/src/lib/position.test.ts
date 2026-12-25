import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Place } from "./api";
import { createSaver, firstBelow } from "./position";

const at = (offset: number): Place => ({ partId: "p", offset, mediaMs: null, finished: false });

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

test("scrolling saves once, where it stopped", () => {
  const save = vi.fn(async () => {});
  const s = createSaver(save);
  for (let i = 0; i < 50; i++) {
    s.note(at(i));
    vi.advanceTimersByTime(16);
  }
  expect(save).not.toHaveBeenCalled();
  vi.advanceTimersByTime(1000);
  expect(save.mock.calls).toEqual([[at(49)]]);
  // Back at the same place: nothing to write.
  s.note(at(49));
  vi.advanceTimersByTime(1000);
  expect(save).toHaveBeenCalledTimes(1);
});

test("moving without a pause saves every 15 seconds", () => {
  const save = vi.fn(async () => {});
  const s = createSaver(save);
  for (let ms = 0; ms < 60_000; ms += 250) {
    s.note(at(ms));
    vi.advanceTimersByTime(250);
  }
  expect(save.mock.calls.length).toBeGreaterThanOrEqual(3);
  expect(save.mock.calls.length).toBeLessThanOrEqual(4);
});

test("closing saves at once, and stopping drops what waits", () => {
  const save = vi.fn(async () => {});
  const s = createSaver(save);
  s.note(at(1));
  s.flush();
  s.flush();
  expect(save).toHaveBeenCalledTimes(1);
  s.note(at(2));
  s.stop();
  s.note(at(3));
  s.flush();
  vi.advanceTimersByTime(60_000);
  expect(save).toHaveBeenCalledTimes(1);
});

test("a place that could not be saved is tried again", async () => {
  const save = vi.fn().mockRejectedValueOnce("busy").mockResolvedValue(true);
  const s = createSaver(save);
  s.note(at(1));
  await vi.advanceTimersByTimeAsync(1000);
  s.note(at(1));
  await vi.advanceTimersByTimeAsync(1000);
  expect(save).toHaveBeenCalledTimes(2);
});

test("finds the first box that is still visible", () => {
  const bottoms = [10, 10, 20, 30, 30];
  const find = (top: number) => firstBelow(bottoms.length, (i) => bottoms[i], top);
  expect([find(0), find(10), find(25), find(30)]).toEqual([0, 2, 3, -1]);
});
