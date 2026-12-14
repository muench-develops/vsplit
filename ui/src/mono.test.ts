import { describe, expect, it } from "vitest";
import { monoTitle } from "./mono";

describe("monoTitle", () => {
  it("names the written copy without its folder", () => {
    expect(monoTitle("C:\\out\\song\\vocals_mono.wav")).toBe("Mono-Summe geschrieben: vocals_mono.wav");
    expect(monoTitle("/out/song/bass_mono.wav")).toBe("Mono-Summe geschrieben: bass_mono.wav");
  });
});
