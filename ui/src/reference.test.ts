import { describe, expect, it } from "vitest";
import { referenceTitle } from "./reference";

describe("referenceTitle", () => {
  it("shows both scores with one decimal and a German comma", () => {
    expect(referenceTitle({ sdr_db: 7.43, si_sdr_db: 6.88 })).toBe("SDR 7,4 dB · SI-SDR 6,9 dB");
  });

  it("uses a real minus for negative scores", () => {
    expect(referenceTitle({ sdr_db: -2.04, si_sdr_db: -12.5 })).toBe("SDR −2,0 dB · SI-SDR −12,5 dB");
  });
});
