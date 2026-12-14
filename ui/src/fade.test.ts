import { describe, expect, it } from "vitest";
import { FADE_MS, fadeTitle } from "./fade";

describe("fadeTitle", () => {
  it("names the fade length of the MCP tool's default", () => {
    expect(fadeTitle(FADE_MS)).toBe("10 ms ein- und ausgeblendet");
  });
});
