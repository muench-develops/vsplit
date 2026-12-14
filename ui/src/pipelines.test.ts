import { describe, expect, it } from "vitest";
import type { PipelineEntry, Separated } from "./api";
import { ownPipeline, outputKind, pipelineMissing, pipelineTitle, stageLabel, stepLabel } from "./pipelines";
import type { Model } from "./selection";

const spleeter: Model = {
  id: "spleeter-2stems",
  name: "Spleeter 2-Stems (Deezer)",
  stems: ["vocals", "instrumental"],
  license: "MIT",
  commercial_use: true,
  license_note: null,
  requires_license_acceptance: false,
  installed: false,
};

const entry = (missing_models: string[], unavailable_steps: string[]): PipelineEntry => ({
  id: "lead_backing",
  name: "Lead and backing vocals",
  pipeline: { steps: [], keep_intermediates: false },
  missing_models,
  unavailable_steps,
});

const result = (outputs: string[], intermediates?: string[]): Separated => ({ outputs, notes: [], levels: [], reused: false, intermediates });

describe("pipelines", () => {
  it("labels the running stage", () => {
    expect(stageLabel({ current: 2, total: 3 })).toBe("Stufe 2 von 3");
    expect(stageLabel(undefined)).toBe("");
  });

  it("names missing models and steps without a model instead of hiding the pipeline", () => {
    expect(pipelineMissing(entry(["spleeter-2stems"], ["lead_backing"]), [spleeter])).toBe(
      "Fehlt: Spleeter 2-Stems (Deezer), Modell für die Lead/Backing-Trennung (noch keines freigegeben)",
    );
    expect(pipelineMissing(entry(["umx-hq"], []), [spleeter])).toBe("Fehlt: umx-hq");
    expect(pipelineMissing(entry([], []), [spleeter])).toBeNull();
  });

  it("titles known pipelines in German and falls back to the core name", () => {
    expect(pipelineTitle(entry([], []))).toBe("Lead- und Backing-Gesang");
    expect(pipelineTitle({ ...entry([], []), id: "custom", name: "Custom" })).toBe("Custom");
  });

  it("marks final and intermediate outputs only for pipeline results", () => {
    const run = result(["a_vocals.wav", "a_lead.wav"], ["a_vocals.wav"]);
    expect(outputKind("a_vocals.wav", run)).toBe("Zwischenergebnis");
    expect(outputKind("a_lead.wav", run)).toBe("Endergebnis");
    expect(outputKind("a_vocals.wav", result(["a_vocals.wav"]))).toBeNull();
  });
  it("labels each checked step with its model, stems and input track", () => {
    expect(stepLabel({ kind: "separate", input: "mix", model: "spleeter-2stems", stems: ["vocals", "instrumental"] }, [spleeter])).toBe(
      "Trennen mit Spleeter 2-Stems (Deezer) in vocals, instrumental (aus mix)",
    );
    expect(stepLabel({ kind: "separate", input: "mix", model: "umx-hq", stems: ["drums"] }, [spleeter])).toBe("Trennen mit umx-hq in drums (aus mix)");
    expect(stepLabel({ kind: "dereverb", input: "vocals" }, [])).toBe("Hall-Entfernung (aus vocals)");
    expect(stepLabel({ kind: "lead_backing", input: "vocals" }, [])).toBe("Lead/Backing-Trennung (aus vocals)");
  });

  it("turns a checked file into an entry named after the file", () => {
    const pipeline = { steps: [], keep_intermediates: false };
    const own = ownPipeline("C:\\pipes\\mine.toml", { pipeline, finals: [], intermediates: [] });
    expect(own).toEqual({ id: "file", name: "Aus Datei: mine.toml", pipeline, missing_models: [], unavailable_steps: [] });
    expect(pipelineTitle(own)).toBe("Aus Datei: mine.toml");
  });
});
