import { describe, expect, it } from "vitest";
import { offsetVerdict } from "./offset";

const report = (frames: number | null, seconds: number | null) => ({ offset_frames: frames, offset_s: seconds, correlation: null, notes: [] });

describe("offsetVerdict", () => {
  it("calls a stem without offset sample-accurate", () => {
    expect(offsetVerdict(report(0, 0))).toBe("sample-genau");
  });

  it("names a late stem with samples and milliseconds", () => {
    expect(offsetVerdict(report(12, 12 / 44_100))).toBe("+12 Samples (0,3 ms) später");
  });

  it("names an early stem with samples and milliseconds", () => {
    expect(offsetVerdict(report(-441, -0.01))).toBe("−441 Samples (10,0 ms) früher");
  });

  it("says when no offset could be measured", () => {
    expect(offsetVerdict(report(null, null))).toBe("kein Versatz messbar");
  });
});
