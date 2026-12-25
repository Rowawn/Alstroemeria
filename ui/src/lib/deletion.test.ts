import { expect, test } from "vitest";
import { whatGoes } from "./deletion";

const media = (mime: string, size: number) => ({ id: "x", mime, size, originalName: null });

test("says what goes and what stays", () => {
  expect(whatGoes({ title: "t", parts: 1, media: [], mediaKept: 0 })).toEqual({
    goes: "the text",
    stays: "your words, cards, reviews and reading history",
  });
  expect(whatGoes({ title: "t", parts: 12, media: [media("audio/mpeg", 34.4e6)], mediaKept: 0 }).goes).toBe("the text (12 parts) and the audio (34 MB)");
  expect(whatGoes({ title: "t", parts: 1, media: [media("video/mp4", 1.25e9)], mediaKept: 0 }).goes).toBe("the text and the video (1.3 GB)");
  expect(whatGoes({ title: "t", parts: 1, media: [], mediaKept: 1 }).stays).toMatch(/recording also stays/);
});
