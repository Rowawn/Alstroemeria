import { expect, it } from "vitest";
import { onScreenKeyboard } from "./on-screen-keyboard";

const none = { height: 0, cover: 0, above: 0 };

it("counts what the keyboard covers, not a shorter page, a browser bar or zooming in", () => {
  expect(onScreenKeyboard(844, { height: 508, offsetTop: 0, scale: 1 })).toEqual({ height: 336, cover: 336, above: 0 });
  expect(onScreenKeyboard(508, { height: 508, offsetTop: 0, scale: 1 })).toEqual(none);
  expect(onScreenKeyboard(844, { height: 790, offsetTop: 0, scale: 1 })).toEqual(none);
  expect(onScreenKeyboard(844, { height: 422, offsetTop: 0, scale: 2 })).toEqual(none);
  expect(onScreenKeyboard(844, null)).toEqual(none);
});

it("covers less of a page the browser moved up, and is as tall as before", () => {
  expect(onScreenKeyboard(891, { height: 514, offsetTop: 205, scale: 1 })).toEqual({ height: 377, cover: 172, above: 205 });
  expect(onScreenKeyboard(891, { height: 514, offsetTop: 400, scale: 1 })).toEqual({ height: 377, cover: 0, above: 377 });
});
