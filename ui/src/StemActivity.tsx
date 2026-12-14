import { ListChecks } from "@phosphor-icons/react";
import { useState } from "react";
import { activitySummary, regionLabel } from "./activity";
import { stemActivity, type ErrorReport, type Region } from "./api";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; regions: Region[] } | { kind: "failed"; error: ErrorReport };

/** "Aktive Abschnitte": time ranges with audible content of one written stem as text. */
export function StemActivity({ path, name }: { path: string; name: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    stemActivity(path).then(
      (regions) => setState({ kind: "done", regions }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <>
      <button type="button" className="btn" aria-label={`Aktive Abschnitte: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <ListChecks size={18} aria-hidden="true" />
        {state.kind === "running" ? "Suche …" : "Aktive Abschnitte"}
      </button>
      {state.kind === "done" && state.regions.length > 0 && (
        <ul aria-label={`Aktive Abschnitte: ${name}`} className="flex flex-wrap gap-x-3 text-sm tabular-nums">
          {state.regions.map((region) => (
            <li key={region.start_s}>{regionLabel(region)}</li>
          ))}
        </ul>
      )}
      <span role="status" className="text-sm tabular-nums text-muted">
        {state.kind === "done" && activitySummary(state.regions)}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Aktive Abschnitte fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
