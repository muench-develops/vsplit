import { AlignCenterVertical } from "@phosphor-icons/react";
import { useState } from "react";
import { stemDc, type ErrorReport } from "./api";
import { dcTitle } from "./dc";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; path: string } | { kind: "failed"; error: ErrorReport };

/** "Gleichanteil entfernen": a copy of one written stem without its DC offset. */
export function StemDc({ path, name }: { path: string; name: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    stemDc(path).then(
      (cleaned) => setState({ kind: "done", path: cleaned.path }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <>
      <button type="button" className="btn" aria-label={`Gleichanteil entfernen: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <AlignCenterVertical size={18} aria-hidden="true" />
        {state.kind === "running" ? "Entferne …" : "Gleichanteil entfernen"}
      </button>
      <span role="status" className="text-sm text-muted">
        {state.kind === "done" && dcTitle(state.path)}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Gleichanteil entfernen fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
