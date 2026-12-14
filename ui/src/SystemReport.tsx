import { Copy, Stethoscope, X } from "@phosphor-icons/react";
import { useRef, useState } from "react";
import { systemReport, type DoctorReport, type ErrorReport } from "./api";
import { MODEL_STATES, adviceStatus, cpuLine, dirState, providerState, reportText } from "./doctor";

type State = { kind: "loading" } | { kind: "done"; report: DoctorReport } | { kind: "failed"; error: ErrorReport };

/** "Systemdiagnose": the `doctor` report in a modal dialog (focus trap and Escape from `<dialog>`). */
export function SystemReport({ outDir }: { outDir: string | null }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [state, setState] = useState<State>({ kind: "loading" });
  const [copied, setCopied] = useState<string | null>(null);

  const open = () => {
    setState({ kind: "loading" });
    setCopied(null);
    dialog.current?.showModal();
    systemReport(outDir).then(
      (report) => setState({ kind: "done", report }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  const copy = (report: DoctorReport) =>
    navigator.clipboard.writeText(reportText(report)).then(
      () => setCopied("Bericht kopiert"),
      () => setCopied("Kopieren nicht möglich"),
    );

  return (
    <>
      <button type="button" className="btn ml-auto" onClick={open}>
        <Stethoscope size={18} aria-hidden="true" />
        Systemdiagnose
      </button>
      <dialog ref={dialog} aria-labelledby="system-report-title" className="m-auto max-h-[80vh] w-[560px] max-w-[90vw] overflow-y-auto rounded-sm border border-line bg-surface p-4 text-fg backdrop:bg-black/60">
        <div className="mb-3 flex items-center justify-between">
          <h2 id="system-report-title" className="font-semibold">
            Systemdiagnose
          </h2>
          <button type="button" className="btn w-9 justify-center px-0" aria-label="Systemdiagnose schließen" onClick={() => dialog.current?.close()}>
            <X size={18} aria-hidden="true" />
          </button>
        </div>
        {state.kind === "loading" && <p className="text-sm text-muted">Prüfe System …</p>}
        {state.kind === "failed" && (
          <p role="alert" className="border-l-4 border-danger-text pl-3 text-sm">
            Systemdiagnose fehlgeschlagen: {state.error.message} <span className="text-muted">{state.error.hint}</span> <span className="font-mono">({state.error.code})</span>
          </p>
        )}
        {state.kind === "done" && <ReportBody report={state.report} />}
        <div className="mt-4 flex items-center gap-3">
          <button type="button" className="btn" disabled={state.kind !== "done"} onClick={() => state.kind === "done" && copy(state.report)}>
            <Copy size={18} aria-hidden="true" />
            Bericht kopieren
          </button>
          <span role="status" className="text-sm text-muted">
            {copied}
          </span>
        </div>
      </dialog>
    </>
  );
}

function ReportBody({ report }: { report: DoctorReport }) {
  return (
    <div className="flex flex-col gap-3 text-sm">
      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
        <dt className="text-muted">Version</dt>
        <dd>vsplit {report.vsplit_version}</dd>
        <dt className="text-muted">CPU</dt>
        <dd>{cpuLine(report)}</dd>
        <dt className="text-muted">RAM</dt>
        <dd className="tabular-nums">{report.memory_mb} MB</dd>
        <dt className="text-muted">Provider</dt>
        <dd>{report.providers.map((p) => `${p.name} ${providerState(p)}`).join(", ")}</dd>
      </dl>
      <section aria-labelledby="system-report-models">
        <h3 id="system-report-models" className="font-semibold">Modelle</h3>
        <ul>
          {report.models.map((m) => (
            <li key={m.id}>
              <span className="font-mono">{m.id}</span>: {MODEL_STATES[m.state]}
            </li>
          ))}
        </ul>
      </section>
      <section aria-labelledby="system-report-dirs">
        <h3 id="system-report-dirs" className="font-semibold">Ordner</h3>
        <ul>
          {report.dirs.map((d) => (
            <li key={d.path}>
              <span className="break-all font-mono">{d.path}</span>: {dirState(d)}
            </li>
          ))}
        </ul>
      </section>
      <section aria-labelledby="system-report-advice">
        <h3 id="system-report-advice" className="font-semibold">Empfehlungen</h3>
        <p role="status" className="text-muted">{adviceStatus(report.advice)}</p>
        {report.advice.length > 0 && (
          <ul className="list-disc pl-5">
            {report.advice.map((a) => (
              <li key={a}>{a}</li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
