import { Metronome } from "@phosphor-icons/react";
import { useState } from "react";
import { analyzeSource, type ErrorReport } from "./api";
import { tempoKey } from "./source";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; label: string } | { kind: "failed"; error: ErrorReport };

/** "Tempo und Tonart" of a queued source, without a model and without network. */
export function SourceTempo({ path }: { path: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    analyzeSource(path).then(
      (analysis) => setState({ kind: "done", label: tempoKey(analysis) }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <div className="mt-3 flex flex-wrap items-center gap-3">
      <button type="button" className="btn" disabled={state.kind === "running"} onClick={run}>
        <Metronome size={18} aria-hidden="true" />
        {state.kind === "running" ? "Analysiere …" : "Tempo und Tonart"}
      </button>
      <span role="status" className="num text-sm">
        {state.kind === "done" && state.label}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Analyse fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </div>
  );
}
