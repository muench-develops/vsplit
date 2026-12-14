import { FileArrowUp } from "@phosphor-icons/react";
import { open } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { validatePipeline, type ErrorReport, type PipelineEntry } from "./api";
import { OWN_PIPELINE, ownPipeline, pipelineMissing, pipelineTitle, stepLabel } from "./pipelines";
import type { Model } from "./selection";

/**
 * "Mehrstufig": a ready-made pipeline or one loaded from a TOML file instead of the single model.
 * `chosen` is `null` while the switch is off and `""` while no pipeline can start; one that cannot
 * start names what it lacks. A file is offered only after `validate_pipeline` accepted it.
 */
export function PipelineChoice({ pipelines, models, chosen, onChange, onLoad }: { pipelines: PipelineEntry[]; models: Model[]; chosen: string | null; onChange: (id: string | null) => void; onLoad: (own: PipelineEntry | null) => void }) {
  const [error, setError] = useState<ErrorReport | null>(null);
  const ready = pipelines.find((p) => pipelineMissing(p, models) === null);

  const load = async () => {
    const path = await open({ title: "Pipeline-Datei", filters: [{ name: "Pipeline", extensions: ["toml"] }] });
    if (!path) return;
    validatePipeline(path).then(
      (plan) => {
        setError(null);
        onLoad(ownPipeline(path, plan));
        onChange(OWN_PIPELINE);
      },
      (failure: ErrorReport) => {
        setError(failure);
        onLoad(null);
        if (chosen === OWN_PIPELINE) onChange("");
      },
    );
  };

  return (
    <div className="flex flex-col gap-2">
      <label className="flex cursor-pointer items-center gap-2 text-sm">
        <input type="checkbox" className="accent-[var(--accent)]" checked={chosen !== null} onChange={(e) => onChange(e.target.checked ? (ready?.id ?? "") : null)} />
        Mehrstufig statt Einzelmodell
      </label>
      {chosen !== null && (
        <fieldset className="flex flex-col gap-2 pl-6 text-sm">
          <legend className="text-muted">Läuft Stufe für Stufe; Modell- und Stem-Auswahl gelten dann nicht. Zwischenergebnisse landen mit im Zielordner.</legend>
          {pipelines.map((p) => {
            const missing = pipelineMissing(p, models);
            const hint = `pipeline-${p.id}-missing`;
            return (
              <div key={p.id} className="flex flex-col">
                <label className={`flex items-center gap-2 ${missing ? "cursor-not-allowed opacity-50" : "cursor-pointer"}`}>
                  <input type="radio" name="pipeline" className="accent-[var(--accent)]" checked={chosen === p.id} disabled={missing !== null} aria-describedby={missing ? hint : undefined} onChange={() => onChange(p.id)} />
                  {pipelineTitle(p)}
                </label>
                {missing && (
                  <p id={hint} className="pl-6 text-muted">
                    {missing}
                  </p>
                )}
                {p.id === OWN_PIPELINE && (
                  <ol aria-label="Geprüfte Stufen" className="list-decimal pl-12 text-muted">
                    {p.pipeline.steps.map((step, i) => (
                      <li key={i}>{stepLabel(step, models)}</li>
                    ))}
                  </ol>
                )}
              </div>
            );
          })}
          <button type="button" className="btn self-start" onClick={load}>
            <FileArrowUp size={18} aria-hidden="true" />
            Pipeline aus Datei …
          </button>
          {error && (
            <p role="alert" className="border-l-4 border-danger-text pl-3">
              Pipeline-Datei abgelehnt: {error.message} <span className="text-muted">Aufbau der Datei: docs/architecture.md, Abschnitt Pipelines.</span> <span className="font-mono">({error.code})</span>
            </p>
          )}
        </fieldset>
      )}
    </div>
  );
}
