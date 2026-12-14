import { describe, expect, it } from "vitest";
import { DEFAULT_WEIGHT, addMember, candidates, ensembleArg, removeMember } from "./ensemble";
import type { Model } from "./selection";

const model = (id: string, installed = true): Model => ({
  id,
  name: id,
  stems: ["vocals"],
  license: "MIT",
  commercial_use: true,
  license_note: null,
  requires_license_acceptance: false,
  installed,
});

describe("ensemble members", () => {
  it("adds a model once with the default weight 1.0", () => {
    const one = addMember([], "umx-hq");
    expect(one).toEqual([{ model: "umx-hq", weight: "1" }]);
    expect(DEFAULT_WEIGHT).toBe("1");
    expect(addMember(one, "umx-hq")).toEqual(one);
  });

  it("removes only the given model", () => {
    const two = addMember(addMember([], "umx-hq"), "htdemucs-6s");
    expect(removeMember(two, "umx-hq")).toEqual([{ model: "htdemucs-6s", weight: "1" }]);
  });

  it("offers installed models other than the chosen and the added ones", () => {
    const models = [model("htdemucs"), model("umx-hq"), model("htdemucs-6s"), model("spleeter-2stems", false)];
    expect(candidates(models, "htdemucs", [{ model: "umx-hq", weight: "1" }]).map((m) => m.id)).toEqual(["htdemucs-6s"]);
  });
});

describe("ensembleArg", () => {
  it("is empty when switched off or without another model", () => {
    expect(ensembleArg("htdemucs", null)).toEqual([]);
    expect(ensembleArg("htdemucs", [])).toEqual([]);
  });

  it("puts the chosen model first with weight 1 and leaves it out of the added ones", () => {
    const members = [
      { model: "umx-hq", weight: "0.5" },
      { model: "htdemucs", weight: "3" },
    ];
    expect(ensembleArg("htdemucs", members)).toEqual([
      { model: "htdemucs", weight: 1 },
      { model: "umx-hq", weight: 0.5 },
    ]);
  });

  it("turns an empty or invalid weight into 0", () => {
    expect(ensembleArg("htdemucs", [{ model: "umx-hq", weight: "" }])[1].weight).toBe(0);
  });
});
