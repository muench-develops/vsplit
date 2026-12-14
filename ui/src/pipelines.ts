import type { PipelineEntry, PipelinePlan, Separated, Stage, Step } from "./api";
import type { Model } from "./selection";

const TITLES: Record<string, string> = {
  lead_backing: "Lead- und Backing-Gesang",
  dereverb_vocals: "Gesang ohne Hall",
  vocals_then_instruments: "Erst Gesang, dann Schlagzeug, Bass und Rest aus dem Instrumental",
};

const STEPS: Record<string, string> = {
  lead_backing: "Lead/Backing-Trennung",
  dereverb: "Hall-Entfernung",
};

/** Selection id of the pipeline loaded from a file. */
export const OWN_PIPELINE = "file";

const baseName = (path: string) => path.split(/[\\/]/).pop() ?? path;

export const pipelineTitle = (entry: PipelineEntry) => TITLES[entry.id] ?? entry.name;

/** Why `entry` cannot start, `null` if it can. */
export function pipelineMissing(entry: PipelineEntry, models: Model[]): string | null {
  const parts = [
    ...entry.missing_models.map((id) => models.find((m) => m.id === id)?.name ?? id),
    ...entry.unavailable_steps.map((kind) => `Modell für ${STEPS[kind] ? `die ${STEPS[kind]}` : kind} (noch keines freigegeben)`),
  ];
  return parts.length ? `Fehlt: ${parts.join(", ")}` : null;
}

/** One step of a checked pipeline, e.g. "Hall-Entfernung (aus vocals)". */
export function stepLabel(step: Step, models: Model[]): string {
  const what =
    step.kind === "separate"
      ? `Trennen mit ${models.find((m) => m.id === step.model)?.name ?? step.model} in ${step.stems?.join(", ")}`
      : (STEPS[step.kind] ?? step.kind);
  return `${what} (aus ${step.input})`;
}

/**
 * A pipeline file that passed `validate_pipeline`, offered like a ready-made one.
 * shortcut: missing models are downloaded and steps without a model fail only during the run; mark them here once core reports them for any pipeline.
 */
export const ownPipeline = (path: string, plan: PipelinePlan): PipelineEntry => ({
  id: OWN_PIPELINE,
  name: `Aus Datei: ${baseName(path)}`,
  pipeline: plan.pipeline,
  missing_models: [],
  unavailable_steps: [],
});

export const stageLabel = (stage: Stage | undefined) => (stage ? `Stufe ${stage.current} von ${stage.total}` : "");

/** `null` for results that are not from a pipeline. */
export function outputKind(path: string, result: Separated): string | null {
  if (!result.intermediates?.length) return null;
  return result.intermediates.includes(path) ? "Zwischenergebnis" : "Endergebnis";
}
