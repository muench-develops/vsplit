import { ArrowsMerge } from "@phosphor-icons/react";
import { useState } from "react";
import { stemMono, type ErrorReport } from "./api";
import { monoTitle } from "./mono";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; path: string } | { kind: "failed"; error: ErrorReport };

/** "Auf Mono summieren": a mono copy of one written stereo stem, the mean of left and right. */
export function StemMono({ path, name }: { path: string; name: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    stemMono(path).then(
      (mono) => setState({ kind: "done", path: mono.path }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <>
      <button type="button" className="btn" aria-label={`Auf Mono summieren: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <ArrowsMerge size={18} aria-hidden="true" />
        {state.kind === "running" ? "Summiere …" : "Auf Mono summieren"}
      </button>
      <span role="status" className="text-sm text-muted">
        {state.kind === "done" && monoTitle(state.path)}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Auf Mono summieren fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
