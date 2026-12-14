import { Pause, Play, Waveform } from "@phosphor-icons/react";
import { useState } from "react";
import { sourceMidSide, type ErrorReport, type MidSide } from "./api";
import { midSideTitle } from "./midside";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; split: MidSide } | { kind: "failed"; error: ErrorReport };

const baseName = (path: string) => path.split(/[\\/]/).pop() ?? path;

/** "Mitte/Seite (ohne Modell)": a queued source split into mid and side, playable at once. */
export function SourceMidSide({ path, outDir, playing, onToggle }: { path: string; outDir: string; playing: string | null; onToggle: (path: string) => void }) {
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    sourceMidSide(path, outDir).then(
      (split) => setState({ kind: "done", split }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <div className="mt-3 flex flex-wrap items-center gap-3">
      <button type="button" className="btn" disabled={state.kind === "running"} onClick={run}>
        <Waveform size={18} aria-hidden="true" />
        {state.kind === "running" ? "Zerlege …" : "Mitte/Seite (ohne Modell)"}
      </button>
      <span role="status" className="text-sm text-muted">
        {state.kind === "done" && midSideTitle(state.split)}
      </span>
      {state.kind === "done" && (
        <ul className="basis-full">
          {state.split.files.map((file) => (
            <li key={file} className="flex min-h-9 items-center gap-2">
              <button type="button" className="btn w-9 justify-center px-0" aria-label={`Vorhören: ${baseName(file)}`} aria-pressed={playing === file} onClick={() => onToggle(file)}>
                {playing === file ? <Pause size={18} aria-hidden="true" /> : <Play size={18} aria-hidden="true" />}
              </button>
              <span className="break-all font-mono text-sm">{baseName(file)}</span>
            </li>
          ))}
        </ul>
      )}
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Mitte/Seite fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </div>
  );
}
