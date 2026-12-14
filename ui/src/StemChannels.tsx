import { ArrowsLeftRight } from "@phosphor-icons/react";
import { useState } from "react";
import { stemChannels, type ErrorReport } from "./api";
import { CHANNEL_MODES, channelsTitle } from "./channels";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; path: string } | { kind: "failed"; error: ErrorReport };

/** "Kanäle": a copy of one written stereo stem with its channels swapped or one channel on both. */
export function StemChannels({ path, name }: { path: string; name: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });
  const [choice, setChoice] = useState(0);

  const run = () => {
    setState({ kind: "running" });
    stemChannels(path, CHANNEL_MODES[choice].mode).then(
      (copy) => setState({ kind: "done", path: copy.path }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <>
      <select className="btn cursor-pointer font-normal" aria-label={`Kanäle: ${name}`} value={choice} onChange={(e) => setChoice(Number(e.target.value))}>
        {CHANNEL_MODES.map((m, i) => (
          <option key={m.mode} value={i}>
            {m.label}
          </option>
        ))}
      </select>
      <button type="button" className="btn" aria-label={`Kanäle anwenden: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <ArrowsLeftRight size={18} aria-hidden="true" />
        {state.kind === "running" ? "Schreibe …" : "Kanäle anwenden"}
      </button>
      <span role="status" className="text-sm text-muted">
        {state.kind === "done" && channelsTitle(state.path)}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Kanäle anwenden fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
