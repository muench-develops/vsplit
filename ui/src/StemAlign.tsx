import { ArrowsLeftRight } from "@phosphor-icons/react";
import { useState } from "react";
import { stemAlign, type ErrorReport } from "./api";
import { alignTitle } from "./align";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; text: string } | { kind: "failed"; error: ErrorReport };

/** "Versatz korrigieren": a copy of one written stem moved onto the source of its run. */
export function StemAlign({ source, path, name }: { source: string; path: string; name: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    stemAlign(source, path).then(
      (shifted) => setState({ kind: "done", text: alignTitle(shifted) }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <>
      <button type="button" className="btn" aria-label={`Versatz korrigieren: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <ArrowsLeftRight size={18} aria-hidden="true" />
        {state.kind === "running" ? "Korrigiere …" : "Versatz korrigieren"}
      </button>
      <span role="status" className="text-sm tabular-nums text-muted">
        {state.kind === "done" && state.text}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Versatzkorrektur fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
