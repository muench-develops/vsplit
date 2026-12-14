import { ArrowsDownUp } from "@phosphor-icons/react";
import { useState } from "react";
import { stemInvert, type ErrorReport } from "./api";
import { invertedTitle } from "./invert";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; path: string } | { kind: "failed"; error: ErrorReport };

/** "Polarität umkehren": a copy of one written stem with all channels negated. */
export function StemInvert({ path, name }: { path: string; name: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    stemInvert(path).then(
      (inverted) => setState({ kind: "done", path: inverted.path }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <>
      <button type="button" className="btn" aria-label={`Polarität umkehren: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <ArrowsDownUp size={18} aria-hidden="true" />
        {state.kind === "running" ? "Kehre um …" : "Polarität umkehren"}
      </button>
      <span role="status" className="text-sm text-muted">
        {state.kind === "done" && invertedTitle(state.path)}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Polarität umkehren fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
