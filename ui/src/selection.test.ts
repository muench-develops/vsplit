import { describe, expect, it } from "vitest";
import {
  addFiles,
  chooseStem,
  downloadState,
  fromRecommendation,
  modelBadges,
  offeredStems,
  selectModel,
  startBlocker,
  toggleStem,
  type Model,
} from "./selection";

const model = (id: string, stems: string[], extra: Partial<Model> = {}): Model => ({
  id,
  name: id,
  stems,
  license: "MIT",
  commercial_use: true,
  license_note: null,
  requires_license_acceptance: false,
  installed: true,
  ...extra,
});

const twoStems = model("two", ["vocals", "instrumental"]);
const fourStems = model("four", ["vocals", "drums", "bass", "other"]);
const aliased = model("alias", fourStems.stems, { stem_aliases: { instrumental: "residual" } });

describe("addFiles", () => {
  const extensions = ["wav", "mp3"];

  it("keeps supported files and reports the rest", () => {
    const result = addFiles([], ["C:/a/song.wav", "C:/a/notes.txt", "C:/a/b.MP3"], extensions);
    expect(result.queue).toEqual(["C:/a/song.wav", "C:/a/b.MP3"]);
    expect(result.rejected).toEqual(["C:/a/notes.txt"]);
  });

  it("does not add a file twice", () => {
    const result = addFiles(["C:/a/song.wav"], ["C:/a/song.wav", "C:/a/x.wav"], extensions);
    expect(result.queue).toEqual(["C:/a/song.wav", "C:/a/x.wav"]);
  });

  it("rejects files without an extension", () => {
    expect(addFiles([], ["C:/a/README"], extensions).rejected).toEqual(["C:/a/README"]);
  });
});

describe("selectModel", () => {
  it("selects all stems of the first chosen model", () => {
    expect(selectModel(fourStems, [])).toEqual({ model: "four", stems: fourStems.stems });
  });

  it("keeps previously chosen stems the new model also has", () => {
    expect(selectModel(fourStems, ["vocals", "instrumental"])).toEqual({
      model: "four",
      stems: ["vocals"],
    });
  });

  it("falls back to all stems if none of the old ones fit", () => {
    expect(selectModel(twoStems, ["drums"]).stems).toEqual(twoStems.stems);
  });
});

describe("toggleStem", () => {
  it("removes a chosen stem and adds it back in model order", () => {
    const without = toggleStem(fourStems, ["vocals", "drums", "bass"], "drums");
    expect(without).toEqual(["vocals", "bass"]);
    expect(toggleStem(fourStems, without, "drums")).toEqual(["vocals", "drums", "bass"]);
  });

  it("ignores stems the model cannot produce", () => {
    expect(toggleStem(twoStems, ["vocals"], "drums")).toEqual(["vocals"]);
  });
});

describe("purpose", () => {
  const recommended = fromRecommendation({
    preset: "four_stems",
    model: "four",
    stems: ["vocals", "drums", "bass", "other"],
    installed: false,
    reason: "four produces vocals, drums, bass, other.",
  });

  it("takes model, stems and reason from the core recommendation", () => {
    expect(recommended).toEqual({
      model: "four",
      stems: ["vocals", "drums", "bass", "other"],
      purpose: "four_stems",
      reason: "four produces vocals, drums, bass, other.",
    });
  });

  it("falls back to choosing by hand when the model changes", () => {
    expect(selectModel(twoStems, recommended.stems).purpose).toBeUndefined();
  });

  it("falls back to choosing by hand when a stem changes", () => {
    const changed = chooseStem(fourStems, recommended, "bass");
    expect(changed).toEqual({ model: "four", stems: ["vocals", "drums", "other"] });
  });
});

describe("instrumental alias", () => {
  it("offers the alias after the model's own stems", () => {
    expect(offeredStems(aliased)).toEqual([...fourStems.stems, "instrumental"]);
    expect(offeredStems(fourStems)).toEqual(fourStems.stems);
  });

  it("can be chosen and kept, but is not chosen by default", () => {
    expect(toggleStem(aliased, ["vocals"], "instrumental")).toEqual(["vocals", "instrumental"]);
    expect(selectModel(aliased, ["vocals", "instrumental"]).stems).toEqual(["vocals", "instrumental"]);
    expect(selectModel(aliased, []).stems).toEqual(fourStems.stems);
  });
});

describe("modelBadges", () => {
  it("names install state and a missing commercial licence in words", () => {
    expect(modelBadges(twoStems)).toEqual([{ label: "installiert", tone: "success" }]);
    expect(modelBadges(model("x", [], { installed: false, commercial_use: false }))).toEqual([
      { label: "Download", tone: "muted" },
      { label: "nicht kommerziell", tone: "warning" },
    ]);
  });
});

describe("startBlocker", () => {
  it("allows the start once an installed model and a stem are chosen", () => {
    expect(startBlocker(twoStems, ["vocals"])).toBeNull();
  });

  it("names why the start is not possible yet", () => {
    expect(startBlocker(undefined, ["vocals"])).toBe("Kein Modell gewählt.");
    expect(startBlocker(twoStems, [])).toBe("Mindestens einen Stem wählen.");
    expect(startBlocker(model("x", ["vocals"], { installed: false }), ["vocals"])).toMatch(/nicht installiert/);
  });
});

describe("downloadState", () => {
  const missing = model("x", ["vocals"], { installed: false });
  const licensed = { ...missing, requires_license_acceptance: true };

  it("offers nothing for an installed model", () => {
    expect(downloadState(twoStems, false, false)).toEqual({ kind: "none" });
  });

  it("shows the import hint instead of a download for import-only models", () => {
    expect(downloadState({ ...missing, import_hint: "export it" }, false, true)).toEqual({ kind: "import", hint: "export it" });
  });

  it("blocks downloads in offline mode with a visible reason", () => {
    expect(downloadState(missing, true, true)).toMatchObject({ kind: "blocked", reason: expect.stringMatching(/Offline/) });
  });

  it("needs an explicit license confirmation where the model requires one", () => {
    expect(downloadState(licensed, false, false)).toMatchObject({ kind: "blocked", reason: expect.stringMatching(/Lizenz/) });
    expect(downloadState(licensed, false, true)).toEqual({ kind: "ready" });
    expect(downloadState(missing, false, false)).toEqual({ kind: "ready" });
  });
});
