import { describe, expect, it } from "vitest";
import { CHANNEL_MODES, channelsTitle } from "./channels";

describe("CHANNEL_MODES", () => {
  it("offers swap, left on both and right on both in that order", () => {
    expect(CHANNEL_MODES).toEqual([
      { label: "Tauschen", mode: "swap" },
      { label: "Links auf beide", mode: "left_to_both" },
      { label: "Rechts auf beide", mode: "right_to_both" },
    ]);
  });
});

describe("channelsTitle", () => {
  it("names the written copy without its folder", () => {
    expect(channelsTitle("C:\\out\\song\\vocals_swap.wav")).toBe("Kanäle geschrieben: vocals_swap.wav");
    expect(channelsTitle("/out/song/bass_left_to_both.wav")).toBe("Kanäle geschrieben: bass_left_to_both.wav");
  });
});
