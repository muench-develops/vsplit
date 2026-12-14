import { describe, expect, it } from "vitest";
import { regionsTitle } from "./regions";

const file = (i: number) => ({ path: `/out/vocals_regions/vocals_region_00${i}.wav`, start_s: i, end_s: i + 1 });

describe("regionsTitle", () => {
  it("counts the written files", () => {
    expect(regionsTitle({ out_dir: "/out/vocals_regions", files: [file(1), file(2)] })).toBe("2 Abschnitte geschrieben");
  });

  it("uses the singular for one file", () => {
    expect(regionsTitle({ out_dir: "/out/vocals_regions", files: [file(1)] })).toBe("1 Abschnitt geschrieben");
  });

  it("says so when nothing is active", () => {
    expect(regionsTitle({ out_dir: "/out/vocals_regions", files: [] })).toBe("keine aktiven Abschnitte");
  });
});
