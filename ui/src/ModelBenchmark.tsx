import { Gauge } from "@phosphor-icons/react";
import { useState } from "react";
import { benchmarkModel, type Benchmark, type Device, type ErrorReport } from "./api";
import { benchmarkTitle } from "./benchmark";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; result: Benchmark } | { kind: "failed"; error: ErrorReport };

/** "Geschwindigkeit messen": real-time factor of one installed model on the chosen device. */
export function ModelBenchmark({ model, name, device, onMeasured }: { model: string; name: string; device: Device; onMeasured: () => void }) {
  const [state, setState] = useState<State>({ kind: "idle" });

  const run = () => {
    setState({ kind: "running" });
    benchmarkModel(model, device).then(
      (result) => {
        setState({ kind: "done", result });
        onMeasured();
      },
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <div className="flex flex-wrap items-center gap-2 px-3 pb-3 pl-10">
      <button type="button" className="btn" aria-label={`Geschwindigkeit messen: ${name}`} disabled={state.kind === "running"} onClick={run}>
        <Gauge size={18} aria-hidden="true" />
        {state.kind === "running" ? "Misst … (10 s Testsignal)" : "Geschwindigkeit messen"}
      </button>
      <span role="status" className="num text-sm text-muted">
        {state.kind === "done" && benchmarkTitle(state.result)}
      </span>
      {state.kind === "failed" && (
        <p role="alert" className="basis-full border-l-4 border-danger-text pl-3 text-sm">
          Messung fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
        </p>
      )}
    </div>
  );
}
