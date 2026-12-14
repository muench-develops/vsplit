import { describe, expect, it } from "vitest";
import { activitySummary, regionLabel, tenths } from "./activity";

describe("tenths", () => {
  it("writes mm:ss,d with a decimal comma", () => {
    expect(tenths(0)).toBe("00:00,0");
    expect(tenths(1.04)).toBe("00:01,0");
    expect(tenths(59.96)).toBe("01:00,0");
    expect(tenths(754.25)).toBe("12:34,3");
  });
});

describe("regionLabel", () => {
  it("joins start and end with an en dash", () => {
    expect(regionLabel({ start_s: 1, end_s: 2.05 })).toBe("00:01,0–00:02,1");
  });
});

describe("activitySummary", () => {
  it("counts the regions and adds up their active time", () => {
    expect(activitySummary([{ start_s: 1, end_s: 2 }])).toBe("1 Abschnitt, zusammen 00:01,0 aktiv");
    expect(activitySummary([{ start_s: 0, end_s: 30.5 }, { start_s: 40, end_s: 70 }])).toBe("2 Abschnitte, zusammen 01:00,5 aktiv");
  });

  it("calls a stem without regions silent", () => {
    expect(activitySummary([])).toBe("durchgehend still");
  });
});
