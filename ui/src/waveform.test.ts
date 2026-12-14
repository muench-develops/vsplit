import { describe, expect, it } from "vitest";
import { peaksPath, stemOf } from "./waveform";

describe("peaksPath", () => {
  it("is empty without peaks", () => {
    expect(peaksPath([], 10)).toBe("");
  });

  it("outlines the peaks mirrored around the middle and closes the shape", () => {
    expect(peaksPath([0, 1], 10)).toBe("M0 5L1 0L1 10L0 5Z");
  });

  it("clamps peaks to the box", () => {
    expect(peaksPath([2, -1], 10)).toBe("M0 0L1 5L1 5L0 10Z");
  });
});

describe("stemOf", () => {
  it("takes the stem from the default name <title>_<stem>.<ext>", () => {
    expect(stemOf("C:\\out\\my_song_vocals.wav")).toBe("vocals");
    expect(stemOf("/out/song_drums.flac")).toBe("drums");
  });

  it("is empty for names without a stem part", () => {
    expect(stemOf("/out/mix.wav")).toBe("");
  });
});
