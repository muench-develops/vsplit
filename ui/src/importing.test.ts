import { describe, expect, it } from "vitest";
import { importFailureHint, importedTitle, offersImport } from "./importing";
import type { Model } from "./selection";

const model: Model = {
  id: "umx-hq",
  name: "Open-Unmix HQ",
  stems: ["vocals"],
  license: "MIT",
  commercial_use: true,
  license_note: null,
  requires_license_acceptance: false,
  installed: false,
};
const error = (code: string) => ({ code, message: "m", hint: "h" });

describe("offersImport", () => {
  it("offers the import for a missing model without download", () => {
    expect(offersImport({ ...model, import_hint: "export it" })).toBe(true);
  });

  it("offers the import after a download answered import_required", () => {
    expect(offersImport(model, error("import_required"))).toBe(true);
  });

  it("offers nothing for installed or downloadable models", () => {
    expect(offersImport({ ...model, installed: true, import_hint: "export it" })).toBe(false);
    expect(offersImport(model)).toBe(false);
    expect(offersImport(model, error("download"))).toBe(false);
  });
});

describe("import lines", () => {
  it("names the model and the checksum on success", () => {
    expect(importedTitle("Open-Unmix HQ")).toBe("Open-Unmix HQ importiert (SHA-256 geprüft).");
  });

  it("points to tools/export in the error hint", () => {
    expect(importFailureHint(error("checksum"))).toMatch(/^h .*tools\/export/);
  });
});
