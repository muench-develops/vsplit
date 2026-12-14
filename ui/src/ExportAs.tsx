import { Export, FolderOpen } from "@phosphor-icons/react";
import { open } from "@tauri-apps/plugin-dialog";
import { useId, useState } from "react";
import { exportOutputs, openFolder, type ErrorReport, type Exported } from "./api";
import { EXPORT_FORMATS, EXPORT_RATES, exportBlocker, exportTitle } from "./exporting";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; done: Exported } | { kind: "failed"; error: ErrorReport };

const baseName = (path: string) => path.split(/[\\/]/).pop() ?? path;

/** "Exportieren als …": converts the written stems of one run without separating again. */
export function ExportAs({ files, onError }: { files: string[]; onError: (message: string) => void }) {
  const id = useId();
  const [expanded, setExpanded] = useState(false);
  const [format, setFormat] = useState(EXPORT_FORMATS[0].value);
  const [rate, setRate] = useState<number | null>(null);
  const [outDir, setOutDir] = useState<string | null>(null);
  const [state, setState] = useState<State>({ kind: "idle" });
  const blocker = exportBlocker(files.length, state.kind === "running");

  const pickFolder = async () => {
    const folder = await open({ directory: true });
    if (folder) setOutDir(folder);
  };

  const run = () => {
    setState({ kind: "running" });
    exportOutputs({ files, format, sample_rate: rate, out_dir: outDir }).then(
      (done) => setState({ kind: "done", done }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  return (
    <div className="flex flex-col gap-3">
      <button type="button" className="btn self-start" aria-expanded={expanded} aria-controls={id} onClick={() => setExpanded(!expanded)}>
        <Export size={18} aria-hidden="true" />
        Exportieren als …
      </button>
      {expanded && (
        <fieldset id={id} className="flex flex-col gap-3 rounded border border-control p-3">
          <legend className="px-1 font-semibold">Exportieren als</legend>
          <div className="flex flex-wrap items-end gap-4">
            <label className="flex flex-col gap-1 text-sm">
              Format
              <select className="btn cursor-pointer" value={format} onChange={(e) => setFormat(e.target.value)}>
                {EXPORT_FORMATS.map((f) => (
                  <option key={f.value} value={f.value}>
                    {f.label}
                  </option>
                ))}
              </select>
            </label>
            <label className="flex flex-col gap-1 text-sm">
              Samplerate
              <select className="btn cursor-pointer" value={rate ?? ""} onChange={(e) => setRate(e.target.value ? Number(e.target.value) : null)}>
                {EXPORT_RATES.map((r) => (
                  <option key={r.label} value={r.value ?? ""}>
                    {r.label}
                  </option>
                ))}
              </select>
            </label>
            <div className="flex min-w-0 flex-col gap-1 text-sm">
              <span>
                Zielordner: <span className="break-all font-mono">{outDir ?? "Unterordner neben den Stems"}</span>
              </span>
              <button type="button" className="btn self-start" onClick={pickFolder}>
                Ordner wählen …
              </button>
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-3">
            <button type="button" className="btn self-start" disabled={blocker !== null} aria-describedby={`${id}-blocker`} onClick={run}>
              Exportieren
            </button>
            {blocker && (
              <p id={`${id}-blocker`} className="text-sm text-muted">
                {blocker}
              </p>
            )}
          </div>
          {state.kind === "done" && (
            <div role="status" className="flex flex-col gap-2">
              <p className="font-semibold">{exportTitle(state.done.outputs.length)}</p>
              <ul className="font-mono text-sm">
                {state.done.outputs.map((path) => (
                  <li key={path} className="break-all">
                    {baseName(path)}
                  </li>
                ))}
              </ul>
              {state.done.notes.length > 0 && (
                <ul className="text-sm text-muted">
                  {state.done.notes.map((note) => (
                    <li key={note}>{note}</li>
                  ))}
                </ul>
              )}
              <button type="button" className="btn self-start" onClick={() => openFolder(state.done.out_dir).catch((e) => onError(`Ordner lässt sich nicht öffnen: ${e}`))}>
                <FolderOpen size={18} aria-hidden="true" />
                Ordner öffnen
              </button>
            </div>
          )}
          {state.kind === "failed" && (
            <div role="alert" className="border-l-4 border-danger-text pl-3">
              <p className="font-semibold">Export fehlgeschlagen: {state.error.message}</p>
              <p className="text-sm text-muted">
                {state.error.hint} <span className="font-mono">({state.error.code})</span>
              </p>
            </div>
          )}
        </fieldset>
      )}
    </div>
  );
}
