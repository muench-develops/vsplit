import { describe, expect, it } from "vitest";
import { bleedList } from "./bleed";

const report = (windows: [number, number][]) => ({
  correlation: 0.1,
  windows: windows.map(([start_s, correlation]) => ({ start_s, correlation })),
});

describe("bleedList", () => {
  it("shows the three strongest windows as time range and level", () => {
    expect(bleedList(report([[72, 0.125], [6, -0.5], [0, 0.1], [9, 0.05]]))).toEqual([
      "1:12–1:15 · −18 dB",
      "0:06–0:09 · −6 dB",
      "0:00–0:03 · −20 dB",
    ]);
  });

  it("floors a level without measurable bleed", () => {
    expect(bleedList(report([[3, 0]]))).toEqual(["0:03–0:06 · ≤ −60 dB"]);
  });

  it("shows full correlation as 0 dB", () => {
    expect(bleedList(report([[0, -1]]))).toEqual(["0:00–0:03 · 0 dB"]);
  });

  it("is empty when a stem is silent everywhere", () => {
    expect(bleedList({ correlation: null, windows: [] })).toEqual([]);
  });
});
