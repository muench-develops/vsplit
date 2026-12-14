import { Pulse } from "@phosphor-icons/react";
import { useState } from "react";
import { stemClicks, type ErrorReport } from "./api";
import { clickList } from "./clicks";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; list: ReturnType<typeof clickList> } | { kind: "failed"; error: ErrorReport };

/** "Klicks suchen": times of clicks in one written stem; a time starts the preview there. */
export function StemClicks({ path, name, onSeek }: { path: string; name: string; onSeek: (at: number) => void }) {
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    stemClicks(path).then(
      (report) => setState({ kind: "done", list: clickList(report) }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <>
      <button type="button" className="btn" aria-label={`Klicks suchen: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <Pulse size={18} aria-hidden="true" />
        {state.kind === "running" ? "Suche …" : "Klicks suchen"}
      </button>
      <span role="status" className="flex flex-wrap items-center gap-1 text-sm tabular-nums text-muted">
        {state.kind === "done" && (
          <>
            {state.list.title}
            {state.list.times.map((time, i) => (
              <button key={i} type="button" className="rounded px-1 underline hover:text-fg" aria-label={`${name} ab ${time.label} vorhören`} onClick={() => onSeek(time.at)}>
                {time.label}
              </button>
            ))}
            {state.list.more > 0 && <span>+ {state.list.more} weitere</span>}
          </>
        )}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Klicksuche fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
