import { describe, expect, it } from "vitest";
import { invertedTitle } from "./invert";

describe("invertedTitle", () => {
  it("names the written copy without its folder", () => {
    expect(invertedTitle("C:\\out\\song\\vocals_inverted.wav")).toBe("Polarität umgekehrt: vocals_inverted.wav");
    expect(invertedTitle("/out/song/bass_inverted.wav")).toBe("Polarität umgekehrt: bass_inverted.wav");
  });
});
