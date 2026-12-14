import { FadersHorizontal } from "@phosphor-icons/react";
import { useState } from "react";
import { stemFade, type ErrorReport } from "./api";
import { FADE_MS, fadeTitle } from "./fade";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done" } | { kind: "failed"; error: ErrorReport };

/** "Ränder ausblenden": a copy of one written stem with short fades at both edges. */
export function StemFade({ path, name }: { path: string; name: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    stemFade(path).then(
      () => setState({ kind: "done" }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <>
      <button type="button" className="btn" aria-label={`Ränder ausblenden: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <FadersHorizontal size={18} aria-hidden="true" />
        {state.kind === "running" ? "Blende …" : "Ränder ausblenden"}
      </button>
      <span role="status" className="text-sm tabular-nums text-muted">
        {state.kind === "done" && fadeTitle(FADE_MS)}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Ränder ausblenden fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
