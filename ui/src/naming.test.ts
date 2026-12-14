import { describe, expect, it } from "vitest";
import { DEFAULT_NAMING, NAMING_KEY, loadNaming, namePreview } from "./naming";

describe("namePreview", () => {
  it("fills in title, stem and extension like core", () => {
    expect(namePreview(DEFAULT_NAMING, "C:\\Musik\\song.mp3", "vocals", "")).toBe("song_vocals.wav");
    expect(namePreview("{title}/{stem}.{ext}", "/home/a/my.song.flac", "drums", "flac")).toBe("my.song/drums.flac");
  });

  it("uses wav for every format but flac", () => {
    expect(namePreview(DEFAULT_NAMING, "a.wav", "bass", "wav24")).toBe("a_bass.wav");
  });

  it("fills every occurrence of a placeholder", () => {
    expect(namePreview("{title}/{title}_{stem}.{ext}", "a.wav", "bass", "")).toBe("a/a_bass.wav");
  });
});

describe("loadNaming", () => {
  it("returns the saved scheme or the default", () => {
    expect(loadNaming({ getItem: () => null })).toBe(DEFAULT_NAMING);
    expect(loadNaming({ getItem: (key) => (key === NAMING_KEY ? "{title}/{stem}.{ext}" : null) })).toBe("{title}/{stem}.{ext}");
  });
});
