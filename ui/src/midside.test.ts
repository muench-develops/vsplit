import { describe, expect, it } from "vitest";
import { midSideTitle } from "./midside";

describe("midSideTitle", () => {
  it("says both files were written", () => {
    expect(midSideTitle({ notes: [] })).toBe("Mitte und Seite geschrieben");
  });

  it("appends the notes of the core", () => {
    expect(midSideTitle({ notes: ["left and right are identical, so the side is silent"] })).toBe(
      "Mitte und Seite geschrieben · left and right are identical, so the side is silent",
    );
  });
});
