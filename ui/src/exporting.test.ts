import { describe, expect, it } from "vitest";
import { EXPORT_FORMATS, EXPORT_RATES, exportBlocker, exportTitle } from "./exporting";

describe("exportBlocker", () => {
  it("allows an export of written audio files", () => {
    expect(exportBlocker(2, false)).toBeNull();
  });

  it("needs at least one audio file", () => {
    expect(exportBlocker(0, false)).toBe("Der Lauf hat keine Audiodateien geschrieben.");
  });

  it("waits for a running export", () => {
    expect(exportBlocker(2, true)).toBe("Der Export läuft.");
  });
});

describe("export choices", () => {
  it("offers every lossless format but no 'like the source'", () => {
    expect(EXPORT_FORMATS.map((f) => f.value)).toEqual(["wav16", "wav24", "wav32f", "flac"]);
  });

  it("keeps the rate by default", () => {
    expect(EXPORT_RATES[0]).toEqual({ value: null, label: "Wie die Stems" });
  });
});

describe("exportTitle", () => {
  it("counts the written files", () => {
    expect(exportTitle(1)).toBe("Exportiert: 1 Datei");
    expect(exportTitle(3)).toBe("Exportiert: 3 Dateien");
  });
});
