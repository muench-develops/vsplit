import { describe, expect, it } from "vitest";
import { dcTitle } from "./dc";

describe("dcTitle", () => {
  it("names the written copy without its folder", () => {
    expect(dcTitle("C:\\out\\song\\vocals_dc.wav")).toBe("Gleichanteil entfernt: vocals_dc.wav");
    expect(dcTitle("/out/song/bass_dc.wav")).toBe("Gleichanteil entfernt: bass_dc.wav");
  });
});
