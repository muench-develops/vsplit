import { describe, expect, it } from "vitest";
import { clock, estimateLabel } from "./estimate";

const base = { compute_seconds: 95, output_files: 2, output_bytes: 21_168_000 };

describe("estimateLabel", () => {
  it("shows time, files and size", () => {
    expect(estimateLabel(base, false)).toBe("etwa 1:35 · 2 Dateien · 21,2 MB");
  });

  it("says the time is unknown instead of making one up", () => {
    expect(estimateLabel({ ...base, compute_seconds: "unknown" }, false)).toBe("Dauer unbekannt · 2 Dateien · 21,2 MB");
  });

  it("marks the FLAC size as an upper bound and handles one file and an unknown size", () => {
    expect(estimateLabel({ ...base, output_files: 1 }, true)).toBe("etwa 1:35 · 1 Datei · bis 21,2 MB");
    expect(estimateLabel({ ...base, output_bytes: "unknown" }, false)).toBe("etwa 1:35 · 2 Dateien · Größe unbekannt");
  });
});

describe("clock", () => {
  it("never shows 60 seconds", () => {
    expect(clock(59.6)).toBe("1:00");
  });
});
