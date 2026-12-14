import { ArrowsInLineHorizontal } from "@phosphor-icons/react";
import { useState } from "react";
import { stemTrim, type ErrorReport, type Trimmed } from "./api";
import { trimTitle } from "./trim";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; trimmed: Trimmed } | { kind: "failed"; error: ErrorReport };

/** "Stille abschneiden": a copy of one written stem without its silent edges. */
export function StemTrim({ path, name }: { path: string; name: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    stemTrim(path).then(
      (trimmed) => setState({ kind: "done", trimmed }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <>
      <button type="button" className="btn" aria-label={`Stille abschneiden: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <ArrowsInLineHorizontal size={18} aria-hidden="true" />
        {state.kind === "running" ? "Schneide …" : "Stille abschneiden"}
      </button>
      <span role="status" className="text-sm tabular-nums text-muted">
        {state.kind === "done" && trimTitle(state.trimmed)}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Stille abschneiden fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
