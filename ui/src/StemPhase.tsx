import { Warning, WaveSine } from "@phosphor-icons/react";
import { useState } from "react";
import { stemPhase, type ErrorReport } from "./api";
import { phaseVerdict } from "./phase";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; text: string; warning: string | null } | { kind: "failed"; error: ErrorReport };

/** "Phase prüfen": L/R correlation and mono loss of one written stem. */
export function StemPhase({ path, name }: { path: string; name: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    stemPhase(path).then(
      (report) => setState({ kind: "done", ...phaseVerdict(report) }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <>
      <button type="button" className="btn" aria-label={`Phase prüfen: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <WaveSine size={18} aria-hidden="true" />
        {state.kind === "running" ? "Prüfe …" : "Phase prüfen"}
      </button>
      <span role="status" className="text-sm tabular-nums text-muted">
        {state.kind === "done" && state.text}
      </span>
      {state.kind === "done" && state.warning && (
        <p className="flex basis-full items-start gap-2 text-sm">
          <Warning size={18} className="shrink-0 text-warning" aria-hidden="true" />
          {state.warning}
        </p>
      )}
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Phasenprüfung fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
