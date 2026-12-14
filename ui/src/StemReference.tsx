import { Target } from "@phosphor-icons/react";
import { open } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { stemReference, type ErrorReport, type ReferenceComparison } from "./api";
import { referenceTitle } from "./reference";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; scores: ReferenceComparison } | { kind: "failed"; error: ErrorReport };

/** "Mit Referenz vergleichen": SDR and SI-SDR of one written stem against a file the user picks. */
export function StemReference({ path, name, extensions }: { path: string; name: string; extensions: string[] }) {
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = async () => {
    const reference = await open({ filters: [{ name: "Audio", extensions }] });
    if (typeof reference !== "string") return;
    setState({ kind: "running" });
    stemReference(path, reference).then(
      (scores) => setState({ kind: "done", scores }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <>
      <button type="button" className="btn" aria-label={`Mit Referenz vergleichen: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <Target size={18} aria-hidden="true" />
        {state.kind === "running" ? "Vergleiche …" : "Mit Referenz vergleichen"}
      </button>
      <span role="status" className="text-sm tabular-nums text-muted">
        {state.kind === "done" && referenceTitle(state.scores)}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Vergleich fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
