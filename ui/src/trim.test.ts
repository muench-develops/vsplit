import { describe, expect, it } from "vitest";
import { trimTitle } from "./trim";

const outcome = (start: number, end: number) => ({ path: "/out/vocals_trimmed.wav", removed_start_s: start, removed_end_s: end });

describe("trimTitle", () => {
  it("names both edges", () => {
    expect(trimTitle(outcome(1.234, 3.4))).toBe("1,2 s vorn · 3,4 s hinten entfernt");
  });

  it("names a single edge", () => {
    expect(trimTitle(outcome(0, 0.5))).toBe("0,5 s hinten entfernt");
  });

  it("says when nothing was cut", () => {
    expect(trimTitle(outcome(0.01, 0.02))).toBe("keine Stille an den Rändern");
  });
});
