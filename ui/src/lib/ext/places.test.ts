import { describe, expect, it } from "vitest";
import { placeScreens } from "./places";
import type { ExtInfo } from "./types";

const ext = (id: string, contributes: object, more: object = {}) =>
  ({ id, name: id, version: "1.0.0", enabled: true, blocked: null, platforms: null, contributes, ...more }) as unknown as ExtInfo;
const screen = (id: string, place?: string) => ({ screens: [{ id, title: id, entry: "s.html", place }] });
const names = (extensions: ExtInfo[]) => {
  const p = placeScreens({ extensions, platform: "macos" });
  return { review: p.review?.ext.id, practice: p.practice?.ext.id, transcription: p.transcription.map((s) => s.ext.id), others: p.others.map((s) => s.ext.id) };
};

describe("placeScreens", () => {
  it("puts each screen where its extension asks, transcribers under Transcription, the rest in a list", () => {
    const whisper = ext("whisper", { ...screen("models"), transcribers: [{ id: "w" }] });
    expect(names([ext("srs", screen("r", "review")), ext("drills", screen("p", "practice")), whisper, ext("maps", screen("m"))])).toEqual({
      review: "srs", practice: "drills", transcription: ["whisper"], others: ["maps"],
    });
  });

  it("gives a place to the first who asks; the next one is still reachable", () => {
    expect(names([ext("a", screen("r", "review")), ext("b", screen("r", "review"))])).toMatchObject({ review: "a", others: ["b"] });
  });

  it("leaves out what is off, blocked, or not for this system", () => {
    const s = screen("r", "review");
    const off = [ext("a", s, { enabled: false }), ext("b", s, { blocked: "why" }), ext("c", s, { platforms: ["android"] })];
    expect(names(off)).toEqual({ review: undefined, practice: undefined, transcription: [], others: [] });
  });
});
