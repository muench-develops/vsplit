import { ChartBar } from "@phosphor-icons/react";
import { useState } from "react";
import { stemBands, type ErrorReport, type OctaveBand } from "./api";
import { bandBar, bandSummary } from "./octaves";
import { stemOf } from "./waveform";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; bands: OctaveBand[] } | { kind: "failed"; error: ErrorReport };

/** "Frequenzverteilung": energy per octave band of one written stem as a row of bars. */
export function StemOctaves({ path, name }: { path: string; name: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    stemBands(path).then(
      ({ bands }) => setState({ kind: "done", bands }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <>
      <button type="button" className="btn" aria-label={`Frequenzverteilung: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <ChartBar size={18} aria-hidden="true" />
        {state.kind === "running" ? "Messe …" : "Frequenzverteilung"}
      </button>
      {state.kind === "done" && (
        <ul aria-label={`Energie je Oktavband: ${name}`} className="flex items-end gap-1">
          {state.bands.map(bandBar).map((bar) => (
            <li key={bar.centre} className="flex w-9 flex-col items-center text-xs tabular-nums text-muted" title={bar.value}>
              <span aria-hidden="true" className="flex h-8 w-full items-end justify-center">
                {bar.value === "–" ? "–" : <span className="w-3 rounded-t-sm" style={{ height: `${bar.height * 100}%`, background: `var(--stem-${stemOf(path)}, var(--stem-residual))` }} />}
              </span>
              {bar.centre}
              <span className="sr-only">: {bar.value}</span>
            </li>
          ))}
        </ul>
      )}
      <span role="status" className="text-sm tabular-nums text-muted">
        {state.kind === "done" && bandSummary(state.bands)}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Frequenzverteilung fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
