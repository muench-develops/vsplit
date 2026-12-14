import { describe, expect, it } from "vitest";
import { loudnessPath, loudnessSummary } from "./loudness";

const timeline = (values: [number | null, number | null][]) => ({
  duration_s: values.length,
  points: values.map(([momentary_lufs, short_term_lufs], i) => ({ time_s: i + 1, momentary_lufs, short_term_lufs })),
});

describe("loudnessSummary", () => {
  it("names the loudest and the quietest passage from the start of their window", () => {
    const summary = loudnessSummary(timeline([[-30, null], [-28, null], [-25, -26.5], [-9, -12.3], [-11, -14], [-20, -18]]));
    expect(summary.loudest).toEqual({ at: 1, label: "lautester Abschnitt ab 0:01 (−12,3 LUFS)" });
    expect(summary.quietest).toEqual({ at: 0, label: "leisester Abschnitt ab 0:00 (−30,0 LUFS)" });
  });

  it("calls a point at or under −70 LUFS silent and prefers it as the quietest", () => {
    const summary = loudnessSummary(timeline([[-20, null], [-20, null], [-20, -20], [-40, -45], [null, null], [-20, -30]]));
    expect(summary.quietest).toEqual({ at: 2, label: "leisester Abschnitt ab 0:02 (still)" });
  });

  it("has no passages for a silent or too short stem", () => {
    expect(loudnessSummary(timeline([[null, null], [null, null]]))).toEqual({ loudest: null, quietest: null, title: "durchgehend still" });
    expect(loudnessSummary(timeline([]))).toEqual({ loudest: null, quietest: null, title: "zu kurz für einen Verlauf" });
  });
});

describe("loudnessPath", () => {
  it("draws 0 LUFS at the top and silence at the bottom", () => {
    expect(loudnessPath(timeline([[0, null], [null, null], [-35, -35]]).points, 32)).toBe("M0 0 L1 32 L2 16");
  });
});
