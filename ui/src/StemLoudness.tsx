import { ChartLine } from "@phosphor-icons/react";
import { useState } from "react";
import { stemLoudness, type ErrorReport, type LoudnessTimeline } from "./api";
import { loudnessPath, loudnessSummary } from "./loudness";
import { stemOf } from "./waveform";

const HEIGHT = 32;

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; timeline: LoudnessTimeline } | { kind: "failed"; error: ErrorReport };

/** "Lautheitsverlauf": short-term loudness of one written stem as a curve; its loudest and quietest passage start the preview. */
export function StemLoudness({ path, name, onSeek }: { path: string; name: string; onSeek: (at: number) => void }) {
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    stemLoudness(path).then(
      (timeline) => setState({ kind: "done", timeline }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  const summary = state.kind === "done" ? loudnessSummary(state.timeline) : null;

  return (
    <>
      <button type="button" className="btn" aria-label={`Lautheitsverlauf: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <ChartLine size={18} aria-hidden="true" />
        {state.kind === "running" ? "Messe …" : "Lautheitsverlauf"}
      </button>
      {state.kind === "done" && state.timeline.points.length > 1 && (
        <svg aria-hidden="true" viewBox={`0 0 ${state.timeline.points.length - 1} ${HEIGHT}`} preserveAspectRatio="none" className="h-8 min-w-24 flex-1">
          <path d={loudnessPath(state.timeline.points, HEIGHT)} fill="none" stroke={`var(--stem-${stemOf(path)}, var(--stem-residual))`} strokeWidth={2} vectorEffect="non-scaling-stroke" />
        </svg>
      )}
      <span role="status" className="flex flex-wrap items-center gap-1 text-sm tabular-nums text-muted">
        {summary?.title}
        {[summary?.loudest, summary?.quietest].map(
          (passage) =>
            passage && (
              <button key={passage.label} type="button" className="rounded px-1 underline hover:text-fg" aria-label={`${name}: ${passage.label} vorhören`} onClick={() => onSeek(passage.at)}>
                {passage.label}
              </button>
            ),
        )}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Lautheitsverlauf fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </>
  );
}
