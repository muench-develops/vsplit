import { describe, expect, it } from "vitest";
import { phaseVerdict } from "./phase";

describe("phaseVerdict", () => {
  it("shows correlation and mono loss of a mono-safe stem", () => {
    expect(phaseVerdict({ correlation: 0.8234, mono_loss_db: -1.24, notes: [] })).toEqual({ text: "Korrelation 0,82 · Mono −1,2 dB", warning: null });
  });

  it("warns about a negative correlation", () => {
    const verdict = phaseVerdict({ correlation: -0.5, mono_loss_db: -9.03, notes: ["negative correlation"] });
    expect(verdict.text).toBe("Korrelation −0,50 · Mono −9,0 dB");
    expect(verdict.warning).toMatch(/gegenphasig/i);
  });

  it("says when the mono sum cancels completely", () => {
    const verdict = phaseVerdict({ correlation: -1, mono_loss_db: null, notes: [] });
    expect(verdict.text).toBe("Korrelation −1,00 · Mono löscht sich aus");
    expect(verdict.warning).not.toBeNull();
  });

  it("calls a silent stem silent", () => {
    expect(phaseVerdict({ correlation: null, mono_loss_db: null, notes: [] })).toEqual({ text: "stumm", warning: null });
  });
});
