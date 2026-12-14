import { describe, expect, it } from "vitest";
import { inputNotes, tempoKey } from "./source";

const QUIET = { hum_hz: null, noise_floor_dbfs: null };

describe("inputNotes", () => {
  it("says nothing about a clean source", () => {
    expect(inputNotes({ flat_peaks: 0, cutoff_hz: null, ...QUIET })).toEqual([]);
  });

  it("counts clipped peaks with German digit grouping", () => {
    expect(inputNotes({ flat_peaks: 1234, cutoff_hz: null, ...QUIET })).toEqual([
      "Quelle übersteuert: 1.234 abgeschnittene Spitzen. Stems klingen an diesen Stellen kratzig.",
    ]);
  });

  it("names the cutoff in kHz with a decimal comma", () => {
    expect(inputNotes({ flat_peaks: 0, cutoff_hz: 16_050, ...QUIET })).toEqual([
      "Quelle bandbegrenzt: Inhalt endet bei 16,1 kHz. Höhen darüber kann kein Stem zurückholen.",
    ]);
  });

  it("names the mains hum frequency", () => {
    expect(inputNotes({ flat_peaks: 0, cutoff_hz: null, hum_hz: 50, noise_floor_dbfs: null })).toEqual([
      "Netzbrummen bei 50 Hz erkannt. Es bleibt als Dauerton im Bass- oder Rest-Stem.",
    ]);
  });

  it("names a loud noise floor with a true minus", () => {
    expect(inputNotes({ flat_peaks: 0, cutoff_hz: null, hum_hz: null, noise_floor_dbfs: -48 })).toEqual([
      "Rauschteppich −48,0 dBFS: Rauschen landet in den Stems.",
    ]);
  });

  it("reports both problems", () => {
    expect(inputNotes({ flat_peaks: 1, cutoff_hz: 11_000, ...QUIET })).toHaveLength(2);
  });
});

describe("tempoKey", () => {
  const unknown = { bpm: "unknown", bpm_confidence: 0, key: "unknown", key_confidence: 0 } as const;

  it("rounds the tempo and names a minor key in lower case", () => {
    expect(tempoKey({ bpm: 119.6, bpm_confidence: 0.8, key: "A minor", key_confidence: 0.7 })).toBe("120 BPM · a-Moll");
  });

  it("uses German note names for major keys", () => {
    expect(tempoKey({ ...unknown, bpm: 96, key: "F# major" })).toBe("96 BPM · Fis-Dur");
    expect(tempoKey({ ...unknown, bpm: 96, key: "B major" })).toBe("96 BPM · H-Dur");
    expect(tempoKey({ ...unknown, bpm: 96, key: "A# minor" })).toBe("96 BPM · b-Moll");
  });

  it("shows only what was found", () => {
    expect(tempoKey({ ...unknown, bpm: 140 })).toBe("140 BPM");
    expect(tempoKey({ ...unknown, key: "C major" })).toBe("C-Dur");
  });

  it("says when nothing was found", () => {
    expect(tempoKey(unknown)).toBe("nicht erkennbar");
  });
});
