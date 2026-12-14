import { Scales } from "@phosphor-icons/react";
import { useId, useState } from "react";
import { nullTestOutputs, type ErrorReport, type NullReport } from "./api";
import { nullVerdict, type Tone } from "./nulling";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; report: NullReport } | { kind: "failed"; error: ErrorReport };

const BORDER: Record<Tone, string> = { success: "border-success", warning: "border-warning", danger: "border-danger-text" };

const PARTIAL_NOTE = "Nur ein Teil der Stems wurde geschrieben; ihre Summe kann das Original nicht vollständig ergeben.";

/** "Summe prüfen": how close the written stems of one run add up to its source. */
export function NullTest({ source, files, partial }: { source: string; files: string[]; partial: boolean }) {
  const id = useId();
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    nullTestOutputs({ original: source, stems: files }).then(
      (report) => setState({ kind: "done", report }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  const verdict = state.kind === "done" ? nullVerdict(state.report.residual_db) : null;

  return (
    <div className="flex flex-col gap-2">
      <button type="button" className="btn self-start" disabled={state.kind === "running"} aria-describedby={partial ? `${id}-partial` : undefined} onClick={run}>
        <Scales size={18} aria-hidden="true" />
        {state.kind === "running" ? "Prüfe Summe …" : "Summe prüfen"}
      </button>
      {partial && (
        <p id={`${id}-partial`} className="text-sm text-muted">
          {PARTIAL_NOTE}
        </p>
      )}
      <div role="status">
        {verdict && <p className={`border-l-4 pl-3 text-sm tabular-nums ${BORDER[verdict.tone]}`}>{verdict.text}</p>}
      </div>
      {state.kind === "failed" && (
        <div role="alert" className="border-l-4 border-danger-text pl-3">
          <p className="font-semibold">Prüfung fehlgeschlagen: {state.error.message}</p>
          <p className="text-sm text-muted">
            {state.error.hint} <span className="font-mono">({state.error.code})</span>
          </p>
        </div>
      )}
    </div>
  );
}
