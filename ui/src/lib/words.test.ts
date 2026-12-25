import { describe, expect, it } from "vitest";
import { sameTerm, withParent, withSense } from "./words";

describe("parents", () => {
  it("are the same whatever the case, spaces or accent encoding", () => {
    expect(withParent(withParent([], "Casa"), " casa ")).toEqual(["Casa"]);
    expect(withParent(["camión"], "CAMIO\u0301N")).toEqual(["camión"]);
    expect(sameTerm("dar  a luz", "Dar a luz")).toBe(true);
    expect(withParent(["casa"], "casar")).toEqual(["casa", "casar"]);
    expect(withParent(["casa"], "  ")).toEqual(["casa"]);
  });
});

describe("senses", () => {
  it("join with a semicolon, each once", () => {
    let t = withSense("", "to talk; to speak");
    t = withSense(t, "to use");
    expect(t).toBe("to talk; to speak; to use");
    expect(withSense(t, "to speak")).toBe(t);
    expect(withSense("casado", "casa")).toBe("casado; casa");
  });
});
