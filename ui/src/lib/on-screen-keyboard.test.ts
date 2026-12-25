import { expect, it } from "vitest";
import { keyboardCover } from "./on-screen-keyboard";

it("counts what the keyboard covers, not a shorter page, a browser bar or zooming in", () => {
  expect(keyboardCover(844, { height: 508, offsetTop: 0, scale: 1 })).toBe(336);
  expect(keyboardCover(844, { height: 508, offsetTop: 40, scale: 1 })).toBe(296);
  expect(keyboardCover(508, { height: 508, offsetTop: 0, scale: 1 })).toBe(0);
  expect(keyboardCover(844, { height: 790, offsetTop: 0, scale: 1 })).toBe(0);
  expect(keyboardCover(844, { height: 422, offsetTop: 0, scale: 2 })).toBe(0);
  expect(keyboardCover(844, null)).toBe(0);
});
