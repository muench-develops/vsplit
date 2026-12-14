import { describe, expect, it } from "vitest";
import { MIX_GAIN, clampGain, clipNote, mixBlocker, mixName, peakLabel, stemLevelLabel } from "./mixing";

describe("mixBlocker", () => {
  it("allows a mix of one or more chosen stems with a name", () => {
    expect(mixBlocker(1, "song_mix", false)).toBeNull();
  });

  it("needs at least one stem", () => {
    expect(mixBlocker(0, "song_mix", false)).toBe("Mindestens einen Stem wählen.");
  });

  it("needs a target name", () => {
    expect(mixBlocker(2, "  ", false)).toBe("Zielnamen eingeben.");
  });

  it("waits for a running mix", () => {
    expect(mixBlocker(2, "song_mix", true)).toBe("Die Mischung läuft.");
  });
});

describe("clampGain", () => {
  it("keeps the level between -24 and +6 dB, 0 by default", () => {
    expect(MIX_GAIN).toEqual({ min: -24, max: 6, initial: 0 });
    expect(clampGain(-30)).toBe(-24);
    expect(clampGain(9)).toBe(6);
    expect(clampGain(-3.5)).toBe(-3.5);
  });
});

describe("mixName", () => {
  it("replaces the stem of the first file with 'mix'", () => {
    expect(mixName(["C:\\out\\Song A_vocals.wav", "C:\\out\\Song A_drums.wav"])).toBe("Song A_mix");
    expect(mixName(["/out/song.flac"])).toBe("song_mix");
  });
});

describe("level of the mix", () => {
  it("names the peak in dBFS or silence", () => {
    expect(peakLabel(-6.02)).toBe("Spitze −6,0 dBFS");
    expect(peakLabel(null)).toBe("Stille");
  });

  it("warns only when samples were clipped", () => {
    expect(clipNote({ peak_dbfs: -1, clipped_samples: 0 })).toBeNull();
    expect(clipNote({ peak_dbfs: 2.34, clipped_samples: 120 })).toBe(
      "Übersteuert: Spitze +2,3 dBFS, 120 Samples abgeschnitten. Pegel senken oder WAV 32 Bit Float wählen.",
    );
  });
});

describe("stemLevelLabel", () => {
  it("shows peak, true peak and loudness with a comma and a real minus sign", () => {
    expect(stemLevelLabel({ peak_dbfs: -3.04, true_peak_dbtp: 0.5, loudness_lufs: -14.25 })).toBe(
      "Spitze −3,0 dBFS · True Peak +0,5 dBTP · −14,3 LUFS",
    );
  });

  it("leaves out loudness the core could not measure", () => {
    expect(stemLevelLabel({ peak_dbfs: -1, true_peak_dbtp: -0.9, loudness_lufs: null })).toBe("Spitze −1,0 dBFS · True Peak −0,9 dBTP");
  });

  it("says Stille for a silent stem", () => {
    expect(stemLevelLabel({ peak_dbfs: null, true_peak_dbtp: null, loudness_lufs: null })).toBe("Stille");
  });
});
