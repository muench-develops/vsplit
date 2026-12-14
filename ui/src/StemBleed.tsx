import { Intersect } from "@phosphor-icons/react";
import { useState } from "react";
import { stemBleed, type ErrorReport } from "./api";
import { bleedList } from "./bleed";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; list: string[] } | { kind: "failed"; error: ErrorReport };

/** "Übersprechen prüfen": the three windows where this stem and another of the run share the most signal. */
export function StemBleed({ path, name, others }: { path: string; name: string; others: { path: string; name: string }[] }) {
  const [other, setOther] = useState(others[0].path);
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    stemBleed(path, other).then(
      (report) => setState({ kind: "done", list: bleedList(report) }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <>
      <select className="btn cursor-pointer font-normal" aria-label={`Übersprechen von ${name} mit`} value={other} onChange={(e) => {
          setOther(e.target.value);
          setState({ kind: "idle" });
        }}>
        {others.map((o) => (
          <option key={o.path} value={o.path}>
            {o.name}
          </option>
        ))}
      </select>
      <button type="button" className="btn" aria-label={`Übersprechen prüfen: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <Intersect size={18} aria-hidden="true" />
        {state.kind === "running" ? "Prüfe …" : "Übersprechen prüfen"}
      </button>
      <span role="status" className="text-sm tabular-nums text-muted">
        {state.kind === "done" && (state.list.length ? state.list.join(", ") : "kein Übersprechen messbar")}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Übersprechen-Prüfung fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
