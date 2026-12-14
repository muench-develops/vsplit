import { SpeakerHigh } from "@phosphor-icons/react";
import { useState } from "react";
import { stemNormalize, type ErrorReport, type NormalizeOutcome } from "./api";
import { NORMALIZE_TARGETS, normalizeTitle } from "./normalize";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; normalized: NormalizeOutcome } | { kind: "failed"; error: ErrorReport };

/** "Normalisieren": a copy of one written stem at a peak or loudness target. */
export function StemNormalize({ path, name }: { path: string; name: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });
  const [choice, setChoice] = useState(0);

  const run = () => {
    setState({ kind: "running" });
    stemNormalize(path, NORMALIZE_TARGETS[choice].target).then(
      (normalized) => setState({ kind: "done", normalized }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <>
      <select className="btn cursor-pointer font-normal" aria-label={`Normalisierungsziel: ${name}`} value={choice} onChange={(e) => setChoice(Number(e.target.value))}>
        {NORMALIZE_TARGETS.map((t, i) => (
          <option key={t.label} value={i}>
            {t.label}
          </option>
        ))}
      </select>
      <button type="button" className="btn" aria-label={`Normalisieren: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <SpeakerHigh size={18} aria-hidden="true" />
        {state.kind === "running" ? "Normalisiere …" : "Normalisieren"}
      </button>
      <span role="status" className="text-sm text-muted">
        {state.kind === "done" && [normalizeTitle(state.normalized), ...state.normalized.notes].join(" ")}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Normalisieren fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
