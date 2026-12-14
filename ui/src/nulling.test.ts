import { describe, expect, it } from "vitest";
import { NULL_LIMITS, nullVerdict, partialRun } from "./nulling";
import type { Model } from "./selection";

describe("nullVerdict", () => {
  it("calls a residual far below the source practically identical", () => {
    expect(nullVerdict(-62.34)).toEqual({ text: "Restpegel −62,3 dB · praktisch identisch", tone: "success" });
  });

  it("calls a residual between the limits an audible deviation", () => {
    expect(nullVerdict(NULL_LIMITS.identical + 1).text).toMatch(/hörbare Abweichung$/);
    expect(nullVerdict(NULL_LIMITS.identical + 1).tone).toBe("warning");
  });

  it("calls a residual near the source a clear deviation", () => {
    expect(nullVerdict(-6.02)).toEqual({ text: "Restpegel −6,0 dB · deutliche Abweichung", tone: "danger" });
  });

  it("treats a residual of zero as identical", () => {
    expect(nullVerdict(null)).toEqual({ text: "Kein messbarer Rest · praktisch identisch", tone: "success" });
  });
});

const model = (stems: string[], aliases?: Record<string, string>): Model => ({
  id: "m",
  name: "M",
  stems,
  license: "MIT",
  commercial_use: true,
  license_note: null,
  requires_license_acceptance: false,
  installed: true,
  stem_aliases: aliases,
});

describe("partialRun", () => {
  it("is complete with all stems of the model", () => {
    expect(partialRun(model(["vocals", "drums", "bass", "other"]), ["vocals", "drums", "bass", "other"])).toBe(false);
  });

  it("is partial when a stem of the model is missing", () => {
    expect(partialRun(model(["vocals", "instrumental"]), ["vocals"])).toBe(true);
  });

  it("is complete with vocals and the instrumental residual", () => {
    expect(partialRun(model(["vocals", "drums", "bass", "other"], { instrumental: "residual" }), ["vocals", "instrumental"])).toBe(false);
  });

  it("is partial with the instrumental residual alone", () => {
    expect(partialRun(model(["vocals", "drums", "bass", "other"], { instrumental: "residual" }), ["instrumental"])).toBe(true);
  });
});
