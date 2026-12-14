import { Timer, Warning } from "@phosphor-icons/react";
import { useState } from "react";
import { stemOffset, type ErrorReport } from "./api";
import { offsetVerdict } from "./offset";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; text: string; notes: string[] } | { kind: "failed"; error: ErrorReport };

/** "Versatz zur Quelle prüfen": time offset of one written stem against the source of its run. */
export function StemOffset({ source, path, name }: { source: string; path: string; name: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    stemOffset(source, path).then(
      (report) => setState({ kind: "done", text: offsetVerdict(report), notes: report.notes }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <>
      <button type="button" className="btn" aria-label={`Versatz zur Quelle prüfen: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <Timer size={18} aria-hidden="true" />
        {state.kind === "running" ? "Prüfe …" : "Versatz zur Quelle prüfen"}
      </button>
      <span role="status" className="text-sm tabular-nums text-muted">
        {state.kind === "done" && state.text}
      </span>
      {state.kind === "done" && state.notes.length > 0 && (
        <p className="flex basis-full items-start gap-2 text-sm">
          <Warning size={18} className="shrink-0 text-warning" aria-hidden="true" />
          {state.notes.join(" ")}
        </p>
      )}
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Versatzprüfung fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
