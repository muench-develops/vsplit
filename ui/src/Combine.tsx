import { FolderOpen, Stack } from "@phosphor-icons/react";
import { open } from "@tauri-apps/plugin-dialog";
import { useEffect, useId, useState } from "react";
import { mixOutputs, openFolder, type ErrorReport, type Mixed } from "./api";
import { EXPORT_FORMATS } from "./exporting";
import { MIX_GAIN, clampGain, clipNote, mixBlocker, mixName, peakLabel } from "./mixing";
import { combinePreset, type Heard } from "./monitor";

type State = { kind: "idle" } | { kind: "running" } | { kind: "done"; done: Mixed } | { kind: "failed"; error: ErrorReport };

const baseName = (path: string) => path.split(/[\\/]/).pop() ?? path;

/** "Kombinieren …": mixes chosen stems of one run, each with its own level, into one file. */
export function Combine({ files, preset, onError }: { files: string[]; preset: Heard | null; onError: (message: string) => void }) {
  const id = useId();
  const [expanded, setExpanded] = useState(false);
  const [chosen, setChosen] = useState<Set<string>>(new Set());
  const [gains, setGains] = useState<Record<string, number>>({});
  const [format, setFormat] = useState(EXPORT_FORMATS[0].value);
  const [name, setName] = useState(() => mixName(files));
  const [outDir, setOutDir] = useState<string | null>(null);
  const [state, setState] = useState<State>({ kind: "idle" });
  const blocker = mixBlocker(chosen.size, name, state.kind === "running");

  // "In Kombinieren übernehmen" from "Zusammen abhören"; only a new preset applies (App passes a new `files` array on every render).
  useEffect(() => {
    if (!preset) return;
    const next = combinePreset(files, preset);
    if (next.chosen.size === 0) return;
    setChosen(next.chosen);
    setGains(next.gains);
    setExpanded(true);
  }, [preset]);

  const toggle = (file: string) => {
    const next = new Set(chosen);
    if (!next.delete(file)) next.add(file);
    setChosen(next);
  };

  const pickFolder = async () => {
    const folder = await open({ directory: true });
    if (folder) setOutDir(folder);
  };

  const run = () => {
    setState({ kind: "running" });
    const inputs = files.filter((f) => chosen.has(f)).map((path) => ({ path, gain_db: gains[path] ?? MIX_GAIN.initial }));
    mixOutputs({ inputs, format, name: name.trim(), out_dir: outDir }).then(
      (done) => setState({ kind: "done", done }),
      (error: ErrorReport) => setState({ kind: "failed", error }),
    );
  };

  const clip = state.kind === "done" ? clipNote(state.done.level) : null;

  return (
    <div className="flex flex-col gap-3">
      <button type="button" className="btn self-start" aria-expanded={expanded} aria-controls={id} onClick={() => setExpanded(!expanded)}>
        <Stack size={18} aria-hidden="true" />
        Kombinieren …
      </button>
      {expanded && (
        <fieldset id={id} className="flex flex-col gap-3 rounded border border-control p-3">
          <legend className="px-1 font-semibold">Kombinieren</legend>
          <ul className="flex flex-col gap-2">
            {files.map((file) => (
              <li key={file} className="flex flex-wrap items-center gap-4">
                <label className="flex min-w-0 cursor-pointer items-center gap-2">
                  <input type="checkbox" checked={chosen.has(file)} onChange={() => toggle(file)} />
                  <span className="break-all font-mono text-sm">{baseName(file)}</span>
                </label>
                <label className="flex items-center gap-2 text-sm">
                  Pegel (dB)
                  <input
                    type="number"
                    className="btn w-24 tabular-nums"
                    min={MIX_GAIN.min}
                    max={MIX_GAIN.max}
                    step={0.5}
                    disabled={!chosen.has(file)}
                    value={gains[file] ?? MIX_GAIN.initial}
                    aria-label={`Pegel (dB) für ${baseName(file)}`}
                    onChange={(e) => {
                      // An unfinished entry such as "-" reads as NaN; keep it until a number follows.
                      if (!Number.isNaN(e.target.valueAsNumber)) setGains({ ...gains, [file]: clampGain(e.target.valueAsNumber) });
                    }}
                  />
                </label>
              </li>
            ))}
          </ul>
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
              Dateiname
              <input type="text" className="btn font-mono" value={name} onChange={(e) => setName(e.target.value)} />
            </label>
            <div className="flex min-w-0 flex-col gap-1 text-sm">
              <span>
                Zielordner: <span className="break-all font-mono">{outDir ?? "Neben den Stems"}</span>
              </span>
              <button type="button" className="btn self-start" onClick={pickFolder}>
                Ordner wählen …
              </button>
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-3">
            <button type="button" className="btn self-start" disabled={blocker !== null} aria-describedby={`${id}-blocker`} onClick={run}>
              Mischen
            </button>
            {blocker && (
              <p id={`${id}-blocker`} className="text-sm text-muted">
                {blocker}
              </p>
            )}
          </div>
          {state.kind === "done" && (
            <div role="status" className="flex flex-col gap-2">
              <p className="font-semibold">Gemischt: {baseName(state.done.path)}</p>
              <p className="text-sm tabular-nums">{peakLabel(state.done.level.peak_dbfs)}</p>
              {clip && <p className="border-l-4 border-danger-text pl-3 text-sm">{clip}</p>}
              <button type="button" className="btn self-start" onClick={() => openFolder(state.done.out_dir).catch((e) => onError(`Ordner lässt sich nicht öffnen: ${e}`))}>
                <FolderOpen size={18} aria-hidden="true" />
                Ordner öffnen
              </button>
            </div>
          )}
          {state.kind === "failed" && (
            <div role="alert" className="border-l-4 border-danger-text pl-3">
              <p className="font-semibold">Mischen fehlgeschlagen: {state.error.message}</p>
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
