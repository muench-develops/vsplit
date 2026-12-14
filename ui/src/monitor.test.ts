import { describe, expect, it } from "vitest";
import { audible, combinePreset, monitorLabel, toggled, volumeFactor } from "./monitor";

const stems = ["a/song_vocals.wav", "a/song_drums.wav", "a/song_bass.wav"];

describe("audible", () => {
  it("plays every stem without mute or solo", () => {
    expect(audible(stems, new Set(), new Set())).toEqual(new Set(stems));
  });

  it("leaves out muted stems", () => {
    expect(audible(stems, new Set([stems[1]]), new Set())).toEqual(new Set([stems[0], stems[2]]));
  });

  it("plays only the soloed stems", () => {
    expect(audible(stems, new Set(), new Set([stems[0], stems[2]]))).toEqual(new Set([stems[0], stems[2]]));
  });

  it("lets solo win over mute like a mixing desk", () => {
    expect(audible(stems, new Set([stems[0]]), new Set([stems[0]]))).toEqual(new Set([stems[0]]));
  });
});

describe("toggled", () => {
  it("adds a missing entry and removes a present one", () => {
    expect(toggled(new Set(["x"]), "y")).toEqual(new Set(["x", "y"]));
    expect(toggled(new Set(["x"]), "x")).toEqual(new Set());
  });
});

describe("monitorLabel", () => {
  it("names the switch and the stem", () => {
    expect(monitorLabel("Stumm", "a/song_vocals.wav")).toBe("Stumm: song_vocals.wav");
    expect(monitorLabel("Solo", "a\\song_bass.wav")).toBe("Solo: song_bass.wav");
  });
});

describe("volumeFactor", () => {
  it("turns decibels into an <audio> volume", () => {
    expect(volumeFactor(0)).toBe(1);
    expect(volumeFactor(-6)).toBeCloseTo(0.501, 3);
    expect(volumeFactor(-24)).toBeCloseTo(0.0631, 4);
  });

  it("stays at 1 above 0 dB because <audio> cannot amplify", () => {
    expect(volumeFactor(6)).toBe(1);
  });
});

describe("combinePreset", () => {
  it("chooses the heard stems with their levels for Kombinieren", () => {
    const preset = combinePreset(stems, { heard: new Set([stems[0], stems[2]]), levels: { [stems[0]]: -6, [stems[1]]: 3 } });
    expect(preset.chosen).toEqual(new Set([stems[0], stems[2]]));
    expect(preset.gains).toEqual({ [stems[0]]: -6, [stems[2]]: 0 });
  });

  it("ignores stems of another run", () => {
    const preset = combinePreset(stems, { heard: new Set(["b/other_vocals.wav"]), levels: {} });
    expect(preset.chosen).toEqual(new Set());
    expect(preset.gains).toEqual({});
  });
});
