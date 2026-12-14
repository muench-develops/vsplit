import { describe, expect, it } from "vitest";
import { bandBar, bandSummary } from "./octaves";

const band = (centre: number, energy_db: number | null) => ({ low_hz: centre / Math.SQRT2, high_hz: centre * Math.SQRT2, energy_db });

describe("bandSummary", () => {
  it("names the strongest band by its centre frequency", () => {
    expect(bandSummary([band(62.5, -12), band(125, -0.4), band(250, null), band(2000, -30)])).toBe("Schwerpunkt 125 Hz");
    expect(bandSummary([band(125, -20), band(2000, -1)])).toBe("Schwerpunkt 2 kHz");
  });

  it("calls a stem without any band value silent", () => {
    expect(bandSummary([band(125, null), band(250, null)])).toBe("durchgehend still");
  });
});

describe("bandBar", () => {
  it("labels the centre, gives the share in dB and scales the bar from −60 dB to 0 dB", () => {
    expect(bandBar(band(62.5, -15))).toEqual({ centre: "63 Hz", value: "−15,0 dB", height: 0.75 });
    expect(bandBar(band(16000, -80))).toEqual({ centre: "16 kHz", value: "−80,0 dB", height: 0 });
  });

  it("shows a silent band as a dash without a bar", () => {
    expect(bandBar(band(31.25, null))).toEqual({ centre: "31 Hz", value: "–", height: 0 });
  });
});
