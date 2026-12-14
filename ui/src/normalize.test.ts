import { describe, expect, it } from "vitest";
import { NORMALIZE_TARGETS, normalizeTitle } from "./normalize";

describe("normalizeTitle", () => {
  it("names the copy and the gain with a decimal comma", () => {
    expect(normalizeTitle({ path: "C:\\out\\song\\vocals_norm.wav", gain_db: 19.04 })).toBe("Normalisiert: vocals_norm.wav (+19,0 dB)");
    expect(normalizeTitle({ path: "/out/song/drums_norm.wav", gain_db: -3.26 })).toBe("Normalisiert: drums_norm.wav (−3,3 dB)");
  });
});

describe("NORMALIZE_TARGETS", () => {
  it("offers a peak of -1 dBFS first and -14 LUFS", () => {
    expect(NORMALIZE_TARGETS.map((t) => t.label)).toEqual(["Spitze −1 dBFS", "−14 LUFS"]);
    expect(NORMALIZE_TARGETS[0].target).toEqual({ peakDbfs: -1 });
    expect(NORMALIZE_TARGETS[1].target).toEqual({ lufs: -14 });
  });
});
