import { describe, expect, it } from "vitest";
import { alignTitle } from "./align";

describe("alignTitle", () => {
  it("reports a stem that is already sample-exact", () => {
    expect(alignTitle(null)).toBe("bereits sample-genau");
  });

  it("names the copy and how far it was moved", () => {
    expect(alignTitle({ path: "C:\\out\\song\\vocals_aligned.wav", offset_frames: -100 })).toBe("Ausgerichtet: vocals_aligned.wav (100 Samples nach vorn)");
    expect(alignTitle({ path: "/out/song/bass_aligned.wav", offset_frames: 12 })).toBe("Ausgerichtet: bass_aligned.wav (12 Samples nach hinten)");
  });
});
